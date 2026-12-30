use crate::arch::io::{inb, outb};
use crate::sync::IrqSpinLock;

const CMD_PORT: u16 = 0x64;
const DATA_PORT: u16 = 0x60;

#[allow(dead_code)]
#[derive(Clone, Copy)]
pub struct MouseSnapshot {
    pub x: i32,
    pub y: i32,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
    pub dirty: bool,
}

struct MouseState {
    x: i32,
    y: i32,
    max_x: i32,
    max_y: i32,
    left: bool,
    right: bool,
    middle: bool,
    dirty: bool,
    cycle: u8,
    packet: [u8; 3],
}

static MOUSE: IrqSpinLock<MouseState> = IrqSpinLock::new(MouseState {
    x: 512,
    y: 384,
    max_x: 1023,
    max_y: 767,
    left: false,
    right: false,
    middle: false,
    dirty: false,
    cycle: 0,
    packet: [0; 3],
});

fn wait_write() -> bool {
    let mut timeout = 100_000u32;
    while timeout > 0 {
        if unsafe { inb(CMD_PORT) } & 0x02 == 0 {
            return true;
        }
        timeout -= 1;
    }
    false
}

fn wait_read() -> bool {
    let mut timeout = 100_000u32;
    while timeout > 0 {
        if unsafe { inb(CMD_PORT) } & 0x01 != 0 {
            return true;
        }
        timeout -= 1;
    }
    false
}

fn write_cmd(val: u8) {
    if wait_write() {
        unsafe {
            outb(DATA_PORT, val);
        }
    }
}

fn mouse_write(val: u8) {
    if wait_write() {
        unsafe {
            outb(CMD_PORT, 0xD4);
        }
        write_cmd(val);
    }
}

fn mouse_read_ack() {
    if wait_read() {
        let _ = unsafe { inb(DATA_PORT) };
    }
}

pub fn init(screen_w: i32, screen_h: i32) {
    {
        let mut st = MOUSE.lock();
        st.max_x = (screen_w - 1).max(0);
        st.max_y = (screen_h - 1).max(0);
        st.x = screen_w / 2;
        st.y = screen_h / 2;
        st.cycle = 0;
        st.dirty = true;
    }

    // Drain any stale controller bytes
    for _ in 0..16 {
        if unsafe { inb(CMD_PORT) } & 0x01 == 0 {
            break;
        }
        let _ = unsafe { inb(DATA_PORT) };
    }

    // Enable auxiliary PS/2 mouse device
    if wait_write() {
        unsafe {
            outb(CMD_PORT, 0xA8);
        }
    }

    // Enable IRQ12 and mouse clock in controller configuration byte
    if wait_write() {
        unsafe {
            outb(CMD_PORT, 0x20);
        }
    }
    let mut status = 0u8;
    if wait_read() {
        status = unsafe { inb(DATA_PORT) };
    }
    status |= 0x02; // Enable IRQ12
    status &= !0x20; // Enable mouse clock
    if wait_write() {
        unsafe {
            outb(CMD_PORT, 0x60);
        }
    }
    write_cmd(status);

    // Load defaults and enable packet streaming
    mouse_write(0xF6);
    mouse_read_ack();
    mouse_write(0xF4);
    mouse_read_ack();
}

pub fn handle_irq() {
    let status = unsafe { inb(CMD_PORT) };
    if (status & 0x21) != 0x21 {
        return;
    }
    let byte = unsafe { inb(DATA_PORT) };

    let mut st = MOUSE.lock();
    match st.cycle {
        0 => {
            if (byte & 0x08) != 0 {
                st.packet[0] = byte;
                st.cycle = 1;
            }
        }
        1 => {
            st.packet[1] = byte;
            st.cycle = 2;
        }
        _ => {
            st.packet[2] = byte;
            st.cycle = 0;

            let flags = st.packet[0];
            if (flags & 0xC0) != 0 {
                // Ignore overflow packets
                return;
            }

            let dx = st.packet[1] as i8 as i32;
            let dy = st.packet[2] as i8 as i32;

            st.x = (st.x + dx).clamp(0, st.max_x);
            st.y = (st.y - dy).clamp(0, st.max_y);
            st.left = (flags & 0x01) != 0;
            st.right = (flags & 0x02) != 0;
            st.middle = (flags & 0x04) != 0;
            st.dirty = true;
        }
    }
}

pub fn state() -> MouseSnapshot {
    let mut st = MOUSE.lock();
    let snap = MouseSnapshot {
        x: st.x,
        y: st.y,
        left: st.left,
        right: st.right,
        middle: st.middle,
        dirty: st.dirty,
    };
    st.dirty = false;
    snap
}
