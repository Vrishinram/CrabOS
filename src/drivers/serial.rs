use crate::arch::io::{inb, outb};
use crate::drivers::console;

const COM1: u16 = 0x3F8;

pub fn init() {
    unsafe {
        outb(COM1 + 1, 0x00); // Disable interrupts during setup
        outb(COM1 + 3, 0x80); // Enable DLAB to set baud divisor
        outb(COM1 + 0, 0x01); // Divisor low = 1 (115200 baud)
        outb(COM1 + 1, 0x00); // Divisor high = 0
        outb(COM1 + 3, 0x03); // 8 bits, no parity, 1 stop bit (8N1)
        outb(COM1 + 2, 0xC7); // Enable FIFO, clear TX/RX, 14-byte threshold
        outb(COM1 + 4, 0x0B); // DTR | RTS | OUT2 (enables IRQ4 routing)
        outb(COM1 + 1, 0x01); // Enable RX data available interrupt
    }
}

#[inline]
pub fn write_byte(byte: u8) {
    if byte == b'\n' {
        write_raw(b'\r');
    }
    write_raw(byte);
}

#[inline]
fn write_raw(byte: u8) {
    unsafe {
        let mut spins = 100_000u32;
        while spins > 0 && (inb(COM1 + 5) & 0x20) == 0 {
            spins -= 1;
        }
        outb(COM1, byte);
    }
}

pub fn write_str(s: &str) {
    for b in s.bytes() {
        write_byte(b);
    }
}

pub fn handle_irq() {
    unsafe {
        while (inb(COM1 + 5) & 0x01) != 0 {
            let b = inb(COM1);
            let normalized = match b {
                b'\r' => b'\n',
                0x7F => 0x08,
                other => other,
            };
            console::push_input(normalized);
        }
    }
}
