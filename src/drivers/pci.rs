use alloc::vec::Vec;

use crate::arch::io::{inl, outl};

const CONFIG_ADDR: u16 = 0xCF8;
const CONFIG_DATA: u16 = 0xCFC;

#[derive(Clone, Copy)]
pub struct PciDevice {
    pub bus: u8,
    pub dev: u8,
    pub func: u8,
    pub vendor_id: u16,
    pub device_id: u16,
    pub class: u8,
    pub subclass: u8,
    pub bar0: u32,
}

#[inline]
fn config_address(bus: u8, dev: u8, func: u8, offset: u8) -> u32 {
    0x8000_0000
        | ((bus as u32) << 16)
        | ((dev as u32) << 11)
        | ((func as u32) << 8)
        | ((offset as u32) & 0xFC)
}

pub fn read_u32(bus: u8, dev: u8, func: u8, offset: u8) -> u32 {
    unsafe {
        outl(CONFIG_ADDR, config_address(bus, dev, func, offset));
        inl(CONFIG_DATA)
    }
}

pub fn write_u32(bus: u8, dev: u8, func: u8, offset: u8, val: u32) {
    unsafe {
        outl(CONFIG_ADDR, config_address(bus, dev, func, offset));
        outl(CONFIG_DATA, val);
    }
}

pub fn read_u16(bus: u8, dev: u8, func: u8, offset: u8) -> u16 {
    let dword = read_u32(bus, dev, func, offset);
    ((dword >> ((offset & 2) * 8)) & 0xFFFF) as u16
}

pub fn enable_bus_master(dev: &PciDevice) {
    let cmd = read_u32(dev.bus, dev.dev, dev.func, 0x04);
    // Bit 1: Memory Space Enable, Bit 2: Bus Master Enable
    write_u32(dev.bus, dev.dev, dev.func, 0x04, cmd | 0x06);
}

pub fn scan() -> Vec<PciDevice> {
    let mut devices = Vec::new();
    for bus in 0..=3u8 {
        for dev in 0..32u8 {
            let vendor = read_u16(bus, dev, 0, 0x00);
            if vendor == 0xFFFF {
                continue;
            }
            let header_type = ((read_u32(bus, dev, 0, 0x0C) >> 16) & 0xFF) as u8;
            let funcs = if (header_type & 0x80) != 0 { 8u8 } else { 1u8 };

            for func in 0..funcs {
                let id = read_u32(bus, dev, func, 0x00);
                let vid = (id & 0xFFFF) as u16;
                if vid == 0xFFFF {
                    continue;
                }
                let did = (id >> 16) as u16;
                let class_reg = read_u32(bus, dev, func, 0x08);
                let class = (class_reg >> 24) as u8;
                let subclass = ((class_reg >> 16) & 0xFF) as u8;
                let bar0 = read_u32(bus, dev, func, 0x10);
                devices.push(PciDevice {
                    bus,
                    dev,
                    func,
                    vendor_id: vid,
                    device_id: did,
                    class,
                    subclass,
                    bar0,
                });
            }
        }
    }
    devices
}

pub fn class_name(class: u8, subclass: u8) -> &'static str {
    match (class, subclass) {
        (0x01, 0x01) => "IDE Controller",
        (0x01, 0x06) => "SATA AHCI",
        (0x02, 0x00) => "Ethernet NIC",
        (0x03, 0x00) => "VGA Display",
        (0x04, 0x01) => "Audio Device",
        (0x06, 0x00) => "Host Bridge",
        (0x06, 0x01) => "ISA Bridge",
        (0x06, 0x04) => "PCI Bridge",
        (0x06, 0x80) => "Other Bridge",
        (0x0C, 0x03) => "USB Controller",
        _ => "PCI Device",
    }
}
