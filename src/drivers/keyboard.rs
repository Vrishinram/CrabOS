use core::sync::atomic::{AtomicBool, Ordering};

use crate::arch::io::inb;
use crate::drivers::console;

const DATA_PORT: u16 = 0x60;

static SHIFT_LEFT: AtomicBool = AtomicBool::new(false);
static SHIFT_RIGHT: AtomicBool = AtomicBool::new(false);
static CTRL: AtomicBool = AtomicBool::new(false);
static CAPS_LOCK: AtomicBool = AtomicBool::new(false);
static EXTENDED: AtomicBool = AtomicBool::new(false);

const SCANCODE_UNSHIFTED: [u8; 128] = [
    0, 27, b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', b'0', b'-', b'=', 0x08, b'\t',
    b'q', b'w', b'e', b'r', b't', b'y', b'u', b'i', b'o', b'p', b'[', b']', b'\n', 0, b'a', b's',
    b'd', b'f', b'g', b'h', b'j', b'k', b'l', b';', b'\'', b'`', 0, b'\\', b'z', b'x', b'c', b'v',
    b'b', b'n', b'm', b',', b'.', b'/', 0, b'*', 0, b' ', 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, b'7', b'8', b'9', b'-', b'4', b'5', b'6', b'+', b'1',
    b'2', b'3', b'0', b'.', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

const SCANCODE_SHIFTED: [u8; 128] = [
    0, 27, b'!', b'@', b'#', b'$', b'%', b'^', b'&', b'*', b'(', b')', b'_', b'+', 0x08, b'\t',
    b'Q', b'W', b'E', b'R', b'T', b'Y', b'U', b'I', b'O', b'P', b'{', b'}', b'\n', 0, b'A', b'S',
    b'D', b'F', b'G', b'H', b'J', b'K', b'L', b':', b'"', b'~', 0, b'|', b'Z', b'X', b'C', b'V',
    b'B', b'N', b'M', b'<', b'>', b'?', 0, b'*', 0, b' ', 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, b'7', b'8', b'9', b'-', b'4', b'5', b'6', b'+', b'1',
    b'2', b'3', b'0', b'.', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

pub fn handle_irq() {
    let status = unsafe { inb(0x64) };
    if (status & 0x01) == 0 || (status & 0x20) != 0 {
        return;
    }
    let sc = unsafe { inb(DATA_PORT) };

    if sc == 0xE0 {
        EXTENDED.store(true, Ordering::Relaxed);
        return;
    }

    let is_ext = EXTENDED.swap(false, Ordering::Relaxed);
    let released = (sc & 0x80) != 0;
    let code = sc & 0x7F;

    if is_ext {
        if !released {
            match code {
                0x48 => console::push_input(console::KEY_UP),
                0x50 => console::push_input(console::KEY_DOWN),
                0x4B => console::push_input(console::KEY_LEFT),
                0x4D => console::push_input(console::KEY_RIGHT),
                0x53 => console::push_input(0x08),
                _ => {}
            }
        }
        return;
    }

    match code {
        0x2A => {
            SHIFT_LEFT.store(!released, Ordering::Relaxed);
            return;
        }
        0x36 => {
            SHIFT_RIGHT.store(!released, Ordering::Relaxed);
            return;
        }
        0x1D => {
            CTRL.store(!released, Ordering::Relaxed);
            return;
        }
        0x3A if !released => {
            let prev = CAPS_LOCK.load(Ordering::Relaxed);
            CAPS_LOCK.store(!prev, Ordering::Relaxed);
            return;
        }
        0x3B if !released => {
            console::push_input(console::KEY_F1);
            return;
        }
        0x3C if !released => {
            console::push_input(console::KEY_F2);
            return;
        }
        0x3D if !released => {
            console::push_input(console::KEY_F3);
            return;
        }
        0x3E if !released => {
            console::push_input(console::KEY_F4);
            return;
        }
        _ => {}
    }

    if released {
        return;
    }

    let shifted = SHIFT_LEFT.load(Ordering::Relaxed) || SHIFT_RIGHT.load(Ordering::Relaxed);
    let caps = CAPS_LOCK.load(Ordering::Relaxed);
    let ctrl = CTRL.load(Ordering::Relaxed);

    let mut ch = if shifted {
        SCANCODE_SHIFTED[code as usize]
    } else {
        SCANCODE_UNSHIFTED[code as usize]
    };

    if ch == 0 {
        return;
    }

    if caps && ch.is_ascii_alphabetic() {
        ch = if ch.is_ascii_lowercase() {
            ch.to_ascii_uppercase()
        } else {
            ch.to_ascii_lowercase()
        };
    }

    if ctrl {
        ch = match ch.to_ascii_lowercase() {
            b'c' => 0x03,
            b'd' => 0x04,
            b'l' => 0x0C,
            _ => return,
        };
    }

    console::push_input(ch);
}
