use crate::arch::io::{inb, outb};

const CMOS_ADDR: u16 = 0x70;
const CMOS_DATA: u16 = 0x71;

#[derive(Clone, Copy)]
pub struct DateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

#[inline]
fn read_reg(reg: u8) -> u8 {
    unsafe {
        // Keep NMI enabled (bit 7 = 0)
        outb(CMOS_ADDR, reg & 0x7F);
        inb(CMOS_DATA)
    }
}

#[inline]
fn is_updating() -> bool {
    (read_reg(0x0A) & 0x80) != 0
}

#[inline]
fn bcd_to_bin(val: u8) -> u8 {
    (val & 0x0F) + ((val >> 4) * 10)
}

pub fn read() -> DateTime {
    // Wait until CMOS RTC is not mid-update (bounded spin)
    let mut spins = 100_000u32;
    while is_updating() && spins > 0 {
        spins -= 1;
    }

    let mut sec = read_reg(0x00);
    let mut min = read_reg(0x02);
    let mut hour = read_reg(0x04);
    let mut day = read_reg(0x07);
    let mut month = read_reg(0x08);
    let mut year = read_reg(0x09) as u16;
    let reg_b = read_reg(0x0B);

    let is_bcd = (reg_b & 0x04) == 0;
    let is_24h = (reg_b & 0x02) != 0;
    let is_pm = (hour & 0x80) != 0;

    if is_bcd {
        sec = bcd_to_bin(sec);
        min = bcd_to_bin(min);
        hour = bcd_to_bin(hour & 0x7F);
        day = bcd_to_bin(day);
        month = bcd_to_bin(month);
        year = bcd_to_bin(year as u8) as u16;
    } else {
        hour &= 0x7F;
    }

    if !is_24h {
        if is_pm && hour < 12 {
            hour += 12;
        } else if !is_pm && hour == 12 {
            hour = 0;
        }
    }

    DateTime {
        year: 2000 + year,
        month: month.clamp(1, 12),
        day: day.clamp(1, 31),
        hour: hour % 24,
        minute: min % 60,
        second: sec % 60,
    }
}
