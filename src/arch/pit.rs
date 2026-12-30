use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use super::io::outb;

const PIT_BASE_HZ: u32 = 1_193_182;
const PIT_CHANNEL0: u16 = 0x40;
const PIT_COMMAND: u16 = 0x43;

static TICKS: AtomicU64 = AtomicU64::new(0);
static HZ: AtomicU32 = AtomicU32::new(100);

pub fn init(hz: u32) {
    let target_hz = hz.clamp(19, 1000);
    let divisor = (PIT_BASE_HZ / target_hz) as u16;
    HZ.store(target_hz, Ordering::Relaxed);
    unsafe {
        outb(PIT_COMMAND, 0x36); // Channel 0, lobyte/hibyte, mode 3 square wave
        outb(PIT_CHANNEL0, (divisor & 0xFF) as u8);
        outb(PIT_CHANNEL0, (divisor >> 8) as u8);
    }
}

#[inline]
pub fn on_tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
}

#[inline]
pub fn ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

#[inline]
pub fn hz() -> u32 {
    HZ.load(Ordering::Relaxed)
}

#[inline]
pub fn uptime_ms() -> u64 {
    let t = ticks();
    let h = hz() as u64;
    if h == 0 {
        0
    } else {
        (t * 1000) / h
    }
}
