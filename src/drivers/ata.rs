use alloc::string::String;

use crate::arch::io::{inb, inw, outb, outw};
use crate::sync::IrqSpinLock;

pub const SECTOR_SIZE: usize = 512;

#[derive(Clone)]
pub struct DiskInfo {
    pub base: u16,
    pub ctrl: u16,
    pub slave: bool,
    pub sectors: u32,
    pub model: String,
}

static DISK: IrqSpinLock<Option<DiskInfo>> = IrqSpinLock::new(None);

#[inline]
fn io_delay(ctrl: u16) {
    unsafe {
        let _ = inb(ctrl);
        let _ = inb(ctrl);
        let _ = inb(ctrl);
        let _ = inb(ctrl);
    }
}

fn wait_not_busy(base: u16, ctrl: u16) -> Result<u8, &'static str> {
    io_delay(ctrl);
    for _ in 0..500_000u32 {
        let st = unsafe { inb(base + 7) };
        if (st & 0x80) == 0 {
            return Ok(st);
        }
    }
    Err("ATA timeout waiting for BSY clear")
}

fn wait_drq(base: u16, ctrl: u16) -> Result<(), &'static str> {
    let st = wait_not_busy(base, ctrl)?;
    if (st & 0x01) != 0 {
        return Err("ATA error status");
    }
    if (st & 0x20) != 0 {
        return Err("ATA device fault");
    }
    if (st & 0x08) != 0 {
        return Ok(());
    }
    for _ in 0..500_000u32 {
        let s = unsafe { inb(base + 7) };
        if (s & 0x01) != 0 {
            return Err("ATA error waiting for DRQ");
        }
        if (s & 0x08) != 0 {
            return Ok(());
        }
    }
    Err("ATA timeout waiting for DRQ")
}

fn probe_slot(base: u16, ctrl: u16, slave: bool) -> Option<DiskInfo> {
    unsafe {
        let sel = if slave { 0xB0 } else { 0xA0 };
        outb(base + 6, sel);
        io_delay(ctrl);

        outb(base + 2, 0);
        outb(base + 3, 0);
        outb(base + 4, 0);
        outb(base + 5, 0);
        outb(base + 7, 0xEC); // IDENTIFY DEVICE

        let status = inb(base + 7);
        if status == 0 || status == 0xFF {
            return None;
        }

        if wait_not_busy(base, ctrl).is_err() {
            return None;
        }

        // Non-zero signature indicates ATAPI / SATA / non-ATA device
        let lba_mid = inb(base + 4);
        let lba_hi = inb(base + 5);
        if lba_mid != 0 || lba_hi != 0 {
            return None;
        }

        if wait_drq(base, ctrl).is_err() {
            return None;
        }

        let mut ident = [0u16; 256];
        for word in &mut ident {
            *word = inw(base);
        }

        let sectors = ((ident[61] as u32) << 16) | (ident[60] as u32);
        if sectors == 0 {
            return None;
        }

        let mut model_bytes = [0u8; 40];
        for i in 0..20 {
            let w = ident[27 + i];
            model_bytes[i * 2] = (w >> 8) as u8;
            model_bytes[i * 2 + 1] = (w & 0xFF) as u8;
        }
        let mut len = model_bytes.len();
        while len > 0 && (model_bytes[len - 1] == b' ' || model_bytes[len - 1] == 0) {
            len -= 1;
        }
        let model_str = core::str::from_utf8(&model_bytes[..len]).unwrap_or("ATA Disk");

        Some(DiskInfo {
            base,
            ctrl,
            slave,
            sectors,
            model: String::from(model_str),
        })
    }
}

pub fn init() -> Option<DiskInfo> {
    let slots = [
        (0x1F0u16, 0x3F6u16, false),
        (0x1F0u16, 0x3F6u16, true),
        (0x170u16, 0x376u16, false),
        (0x170u16, 0x376u16, true),
    ];

    for (base, ctrl, slave) in slots {
        if let Some(info) = probe_slot(base, ctrl, slave) {
            *DISK.lock() = Some(info.clone());
            return Some(info);
        }
    }
    None
}

#[inline]
pub fn is_present() -> bool {
    DISK.lock().is_some()
}

pub fn info() -> Option<DiskInfo> {
    DISK.lock().clone()
}

fn read_one_sector(disk: &DiskInfo, lba: u32, buf: &mut [u8]) -> Result<(), &'static str> {
    if buf.len() < SECTOR_SIZE {
        return Err("buffer too small");
    }
    if lba >= disk.sectors {
        return Err("LBA out of range");
    }

    let drive_bits = if disk.slave { 0xF0u8 } else { 0xE0u8 };
    unsafe {
        wait_not_busy(disk.base, disk.ctrl)?;
        outb(disk.base + 6, drive_bits | (((lba >> 24) & 0x0F) as u8));
        io_delay(disk.ctrl);
        outb(disk.base + 2, 1);
        outb(disk.base + 3, (lba & 0xFF) as u8);
        outb(disk.base + 4, ((lba >> 8) & 0xFF) as u8);
        outb(disk.base + 5, ((lba >> 16) & 0xFF) as u8);
        outb(disk.base + 7, 0x20); // READ SECTORS

        wait_drq(disk.base, disk.ctrl)?;
        for i in 0..256 {
            let w = inw(disk.base);
            buf[i * 2] = (w & 0xFF) as u8;
            buf[i * 2 + 1] = (w >> 8) as u8;
        }
    }
    Ok(())
}

fn write_one_sector(disk: &DiskInfo, lba: u32, buf: &[u8]) -> Result<(), &'static str> {
    if buf.len() < SECTOR_SIZE {
        return Err("buffer too small");
    }
    if lba >= disk.sectors {
        return Err("LBA out of range");
    }

    let drive_bits = if disk.slave { 0xF0u8 } else { 0xE0u8 };
    unsafe {
        wait_not_busy(disk.base, disk.ctrl)?;
        outb(disk.base + 6, drive_bits | (((lba >> 24) & 0x0F) as u8));
        io_delay(disk.ctrl);
        outb(disk.base + 2, 1);
        outb(disk.base + 3, (lba & 0xFF) as u8);
        outb(disk.base + 4, ((lba >> 8) & 0xFF) as u8);
        outb(disk.base + 5, ((lba >> 16) & 0xFF) as u8);
        outb(disk.base + 7, 0x30); // WRITE SECTORS

        wait_drq(disk.base, disk.ctrl)?;
        for i in 0..256 {
            let w = (buf[i * 2] as u16) | ((buf[i * 2 + 1] as u16) << 8);
            outw(disk.base, w);
        }
    }
    Ok(())
}

pub fn read_sectors(lba: u32, count: u8, buf: &mut [u8]) -> Result<(), &'static str> {
    let guard = DISK.lock();
    let disk = guard.as_ref().ok_or("no ATA disk present")?;
    for i in 0..(count as usize) {
        let start = i * SECTOR_SIZE;
        read_one_sector(disk, lba + i as u32, &mut buf[start..start + SECTOR_SIZE])?;
    }
    Ok(())
}

pub fn write_sectors(lba: u32, count: u8, buf: &[u8]) -> Result<(), &'static str> {
    let guard = DISK.lock();
    let disk = guard.as_ref().ok_or("no ATA disk present")?;
    for i in 0..(count as usize) {
        let start = i * SECTOR_SIZE;
        write_one_sector(disk, lba + i as u32, &buf[start..start + SECTOR_SIZE])?;
    }
    // Flush disk write cache so data persists reliably across poweroff
    unsafe {
        let drive_bits = if disk.slave { 0xF0u8 } else { 0xE0u8 };
        outb(disk.base + 6, drive_bits);
        io_delay(disk.ctrl);
        outb(disk.base + 7, 0xE7); // CACHE FLUSH
        let _ = wait_not_busy(disk.base, disk.ctrl);
    }
    Ok(())
}
