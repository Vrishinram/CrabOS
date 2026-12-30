use core::fmt::{self, Write};
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll};

use super::serial;
use super::vga::{Color, VgaWriter};
use crate::gui;
use crate::sync::{IrqSpinLock, RingBuffer};

pub const KEY_UP: u8 = 0x80;
pub const KEY_DOWN: u8 = 0x81;
pub const KEY_LEFT: u8 = 0x82;
pub const KEY_RIGHT: u8 = 0x83;
pub const KEY_F1: u8 = 0x84;
pub const KEY_F2: u8 = 0x85;
pub const KEY_F3: u8 = 0x86;
pub const KEY_F4: u8 = 0x87;

struct Console {
    vga: VgaWriter,
}

impl Write for Console {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        serial::write_str(s);
        if gui::is_active() {
            gui::terminal_write(s);
        } else {
            self.vga.write_str(s);
        }
        Ok(())
    }
}

static CONSOLE: IrqSpinLock<Console> = IrqSpinLock::new(Console {
    vga: VgaWriter::new(),
});

static INPUT_QUEUE: RingBuffer<256> = RingBuffer::new();

pub fn init() {
    serial::init();
    let mut con = CONSOLE.lock();
    con.vga.set_color(Color::LightGray, Color::Black);
    con.vga.clear();
}

pub fn set_color(fg: Color, bg: Color) {
    if !gui::is_active() {
        CONSOLE.lock().vga.set_color(fg, bg);
    }
}

pub fn clear_screen() {
    // Send ANSI clear sequence over serial as well as clearing active display
    serial::write_str("\x1b[2J\x1b[H");
    if gui::is_active() {
        gui::terminal_clear();
    } else {
        CONSOLE.lock().vga.clear();
    }
}

pub fn write_byte(byte: u8) {
    let mut con = CONSOLE.lock();
    serial::write_byte(byte);
    if gui::is_active() {
        let buf = [byte];
        if let Ok(s) = core::str::from_utf8(&buf) {
            gui::terminal_write(s);
        }
    } else {
        con.vga.write_byte(byte);
    }
}

pub fn _print(args: fmt::Arguments<'_>) {
    let mut con = CONSOLE.lock();
    let _ = con.write_fmt(args);
}

/// Only for fatal exception / panic recovery where interrupts are disabled.
pub fn emergency_println(args: fmt::Arguments<'_>) {
    unsafe {
        CONSOLE.force_unlock();
    }
    let mut con = CONSOLE.lock();
    let _ = con.write_fmt(args);
    let _ = con.write_str("\n");
}

#[inline]
pub fn push_input(byte: u8) {
    let _ = INPUT_QUEUE.push(byte);
}

#[inline]
pub fn has_input() -> bool {
    !INPUT_QUEUE.is_empty()
}

pub struct ReadByteFuture;

impl Future for ReadByteFuture {
    type Output = u8;

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        match INPUT_QUEUE.pop() {
            Some(b) => Poll::Ready(b),
            None => Poll::Pending,
        }
    }
}

pub fn read_byte() -> ReadByteFuture {
    ReadByteFuture
}

#[macro_export]
macro_rules! kprint {
    ($($arg:tt)*) => {
        $crate::drivers::console::_print(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! kprintln {
    () => {
        $crate::kprint!("\n")
    };
    ($($arg:tt)*) => {
        $crate::drivers::console::_print(format_args!("{}\n", format_args!($($arg)*)))
    };
}
