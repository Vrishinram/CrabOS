use alloc::vec::Vec;
use core::sync::atomic::{fence, Ordering};

use super::pci::{self, PciDevice};
use crate::mm::frame::{self, PAGE_SIZE};
use crate::mm::paging::{self, CACHE_DISABLE, NO_EXECUTE, PRESENT, WRITABLE, WRITE_THROUGH};
use crate::sync::IrqSpinLock;

const E1000_MMIO_VIRT: u64 = 0x6100_0000;
const MMIO_PAGES: u64 = 32; // 128 KiB

const NUM_RX_DESC: usize = 32;
const NUM_TX_DESC: usize = 8;

const REG_CTRL: usize = 0x0000;
const REG_EERD: usize = 0x0014;
const REG_IMC: usize = 0x00D8;
const REG_RCTL: usize = 0x0100;
const REG_TCTL: usize = 0x0400;
const REG_TIPG: usize = 0x0410;
const REG_RDBAL: usize = 0x2800;
const REG_RDBAH: usize = 0x2804;
const REG_RDLEN: usize = 0x2808;
const REG_RDH: usize = 0x2810;
const REG_RDT: usize = 0x2818;
const REG_TDBAL: usize = 0x3800;
const REG_TDBAH: usize = 0x3804;
const REG_TDLEN: usize = 0x3808;
const REG_TDH: usize = 0x3810;
const REG_TDT: usize = 0x3818;
const REG_MTA: usize = 0x5200;
const REG_RAL0: usize = 0x5400;
const REG_RAH0: usize = 0x5404;

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct RxDesc {
    addr: u64,
    length: u16,
    checksum: u16,
    status: u8,
    errors: u8,
    special: u16,
}

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct TxDesc {
    addr: u64,
    length: u16,
    cso: u8,
    cmd: u8,
    status: u8,
    css: u8,
    special: u16,
}

struct E1000State {
    mmio: *mut u8,
    mac: [u8; 6],
    rx_ring_phys: u64,
    tx_ring_phys: u64,
    rx_bufs: [u64; NUM_RX_DESC],
    tx_bufs: [u64; NUM_TX_DESC],
    rx_cur: usize,
    tx_cur: usize,
    rx_packets: u64,
    tx_packets: u64,
}

unsafe impl Send for E1000State {}

impl E1000State {
    #[inline]
    unsafe fn rd(&self, reg: usize) -> u32 {
        (self.mmio.add(reg) as *const u32).read_volatile()
    }

    #[inline]
    unsafe fn wr(&self, reg: usize, val: u32) {
        (self.mmio.add(reg) as *mut u32).write_volatile(val);
    }

    unsafe fn eeprom_read(&self, addr: u8) -> u16 {
        self.wr(REG_EERD, 1 | ((addr as u32) << 8));
        for _ in 0..100_000u32 {
            let val = self.rd(REG_EERD);
            if (val & (1 << 4)) != 0 {
                return (val >> 16) as u16;
            }
        }
        0
    }
}

static NIC: IrqSpinLock<Option<E1000State>> = IrqSpinLock::new(None);

fn is_e1000(dev: &PciDevice) -> bool {
    dev.vendor_id == 0x8086 && matches!(dev.device_id, 0x100E | 0x100F | 0x10D3 | 0x10EA)
}

pub fn init(devices: &[PciDevice]) -> Result<[u8; 6], &'static str> {
    let dev = devices
        .iter()
        .find(|d| is_e1000(d))
        .ok_or("no Intel e1000 NIC found")?;

    let bar0_phys = (dev.bar0 & !0xF) as u64;
    if bar0_phys == 0 {
        return Err("e1000 BAR0 is zero");
    }

    pci::enable_bus_master(dev);

    let flags = PRESENT | WRITABLE | NO_EXECUTE | WRITE_THROUGH | CACHE_DISABLE;
    for i in 0..MMIO_PAGES {
        paging::map_page(
            E1000_MMIO_VIRT + i * PAGE_SIZE,
            bar0_phys + i * PAGE_SIZE,
            flags,
        )?;
    }

    let rx_ring_phys = frame::alloc_zeroed_frame().ok_or("no frame for e1000 RX ring")?;
    let tx_ring_phys = frame::alloc_zeroed_frame().ok_or("no frame for e1000 TX ring")?;
    let mut rx_bufs = [0u64; NUM_RX_DESC];
    let mut tx_bufs = [0u64; NUM_TX_DESC];

    for slot in &mut rx_bufs {
        *slot = frame::alloc_zeroed_frame().ok_or("no frame for e1000 RX buf")?;
    }
    for slot in &mut tx_bufs {
        *slot = frame::alloc_zeroed_frame().ok_or("no frame for e1000 TX buf")?;
    }

    let mut st = E1000State {
        mmio: E1000_MMIO_VIRT as *mut u8,
        mac: [0; 6],
        rx_ring_phys,
        tx_ring_phys,
        rx_bufs,
        tx_bufs,
        rx_cur: 0,
        tx_cur: 0,
        rx_packets: 0,
        tx_packets: 0,
    };

    unsafe {
        // Mask all NIC interrupts (we poll cleanly in async net_task + ping)
        st.wr(REG_IMC, 0xFFFF_FFFF);

        // Set Link Up
        let ctrl = st.rd(REG_CTRL);
        st.wr(REG_CTRL, ctrl | (1 << 6));

        // Read MAC from RAL0/RAH0 or fallback to EEPROM
        let ral = st.rd(REG_RAL0);
        let rah = st.rd(REG_RAH0);
        if ral != 0 || (rah & 0xFFFF) != 0 {
            st.mac[0] = (ral & 0xFF) as u8;
            st.mac[1] = ((ral >> 8) & 0xFF) as u8;
            st.mac[2] = ((ral >> 16) & 0xFF) as u8;
            st.mac[3] = ((ral >> 24) & 0xFF) as u8;
            st.mac[4] = (rah & 0xFF) as u8;
            st.mac[5] = ((rah >> 8) & 0xFF) as u8;
        } else {
            let w0 = st.eeprom_read(0);
            let w1 = st.eeprom_read(1);
            let w2 = st.eeprom_read(2);
            st.mac = [
                (w0 & 0xFF) as u8,
                (w0 >> 8) as u8,
                (w1 & 0xFF) as u8,
                (w1 >> 8) as u8,
                (w2 & 0xFF) as u8,
                (w2 >> 8) as u8,
            ];
            let lo = u32::from_le_bytes([st.mac[0], st.mac[1], st.mac[2], st.mac[3]]);
            let hi = (st.mac[4] as u32) | ((st.mac[5] as u32) << 8) | (1 << 31);
            st.wr(REG_RAL0, lo);
            st.wr(REG_RAH0, hi);
        }

        // Clear multicast table
        for i in 0..128 {
            st.wr(REG_MTA + i * 4, 0);
        }

        // Program RX descriptor ring (identity-mapped frames < 1 GiB)
        let rx_descs = st.rx_ring_phys as usize as *mut RxDesc;
        for i in 0..NUM_RX_DESC {
            rx_descs.add(i).write_volatile(RxDesc {
                addr: st.rx_bufs[i],
                length: 0,
                checksum: 0,
                status: 0,
                errors: 0,
                special: 0,
            });
        }
        st.wr(REG_RDBAL, st.rx_ring_phys as u32);
        st.wr(REG_RDBAH, (st.rx_ring_phys >> 32) as u32);
        st.wr(REG_RDLEN, (NUM_RX_DESC * core::mem::size_of::<RxDesc>()) as u32);
        st.wr(REG_RDH, 0);
        st.wr(REG_RDT, (NUM_RX_DESC - 1) as u32);

        // Enable Receiver: EN | SBP | UPE | MPE | BAM | SECRC
        st.wr(
            REG_RCTL,
            (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 15) | (1 << 26),
        );

        // Program TX descriptor ring
        let tx_descs = st.tx_ring_phys as usize as *mut TxDesc;
        for i in 0..NUM_TX_DESC {
            tx_descs.add(i).write_volatile(TxDesc {
                addr: st.tx_bufs[i],
                length: 0,
                cso: 0,
                cmd: 0,
                status: 0x01, // DD = done
                css: 0,
                special: 0,
            });
        }
        st.wr(REG_TDBAL, st.tx_ring_phys as u32);
        st.wr(REG_TDBAH, (st.tx_ring_phys >> 32) as u32);
        st.wr(REG_TDLEN, (NUM_TX_DESC * core::mem::size_of::<TxDesc>()) as u32);
        st.wr(REG_TDH, 0);
        st.wr(REG_TDT, 0);

        // Enable Transmitter: EN | PSP | CT=15 | COLD=64
        st.wr(REG_TCTL, (1 << 1) | (1 << 3) | (15 << 4) | (64 << 12));
        st.wr(REG_TIPG, 10 | (8 << 10) | (6 << 20));
    }

    let mac = st.mac;
    *NIC.lock() = Some(st);
    Ok(mac)
}

#[inline]
pub fn is_present() -> bool {
    NIC.lock().is_some()
}

pub fn mac() -> Option<[u8; 6]> {
    NIC.lock().as_ref().map(|s| s.mac)
}

pub fn stats() -> (u64, u64) {
    NIC.lock()
        .as_ref()
        .map(|s| (s.rx_packets, s.tx_packets))
        .unwrap_or((0, 0))
}

pub fn send_frame(frame: &[u8]) -> bool {
    if frame.is_empty() || frame.len() > 1514 {
        return false;
    }
    let mut guard = NIC.lock();
    let Some(st) = guard.as_mut() else {
        return false;
    };

    let idx = st.tx_cur;
    let buf_ptr = st.tx_bufs[idx] as usize as *mut u8;
    let desc_ptr = unsafe { (st.tx_ring_phys as usize as *mut TxDesc).add(idx) };

    unsafe {
        core::ptr::copy_nonoverlapping(frame.as_ptr(), buf_ptr, frame.len());
        desc_ptr.write_volatile(TxDesc {
            addr: st.tx_bufs[idx],
            length: frame.len() as u16,
            cso: 0,
            cmd: 0x0B, // EOP | IFCS | RS
            status: 0,
            css: 0,
            special: 0,
        });
        fence(Ordering::SeqCst);
        let next = (idx + 1) % NUM_TX_DESC;
        st.tx_cur = next;
        st.wr(REG_TDT, next as u32);

        // Brief spin waiting for DD (Descriptor Done)
        for _ in 0..500_000u32 {
            if (desc_ptr.read_volatile().status & 0x01) != 0 {
                break;
            }
            core::hint::spin_loop();
        }
    }

    st.tx_packets += 1;
    true
}

pub fn recv_frame() -> Option<Vec<u8>> {
    let mut guard = NIC.lock();
    let st = guard.as_mut()?;

    let idx = st.rx_cur;
    let desc_ptr = unsafe { (st.rx_ring_phys as usize as *mut RxDesc).add(idx) };
    let status = unsafe { desc_ptr.read_volatile().status };
    if (status & 0x01) == 0 {
        return None;
    }

    let len = unsafe { desc_ptr.read_volatile().length as usize };
    let buf_ptr = st.rx_bufs[idx] as usize as *const u8;
    let out = if len > 0 && len <= 2048 {
        let mut v = alloc::vec![0u8; len];
        unsafe {
            core::ptr::copy_nonoverlapping(buf_ptr, v.as_mut_ptr(), len);
        }
        Some(v)
    } else {
        None
    };

    unsafe {
        desc_ptr.write_volatile(RxDesc {
            addr: st.rx_bufs[idx],
            length: 0,
            checksum: 0,
            status: 0,
            errors: 0,
            special: 0,
        });
        fence(Ordering::SeqCst);
        st.wr(REG_RDT, idx as u32);
    }

    st.rx_cur = (idx + 1) % NUM_RX_DESC;
    if out.is_some() {
        st.rx_packets += 1;
    }
    out
}
