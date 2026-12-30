use super::io::{io_wait, outb};

const PIC1_CMD: u16 = 0x20;
const PIC1_DATA: u16 = 0x21;
const PIC2_CMD: u16 = 0xA0;
const PIC2_DATA: u16 = 0xA1;

pub const PIC1_OFFSET: u8 = 0x20;
pub const PIC2_OFFSET: u8 = 0x28;

const ICW1_INIT: u8 = 0x10;
const ICW1_ICW4: u8 = 0x01;
const ICW4_8086: u8 = 0x01;
const PIC_EOI: u8 = 0x20;

pub fn init() {
    unsafe {
        // ICW1: start initialization sequence in cascade mode
        outb(PIC1_CMD, ICW1_INIT | ICW1_ICW4);
        io_wait();
        outb(PIC2_CMD, ICW1_INIT | ICW1_ICW4);
        io_wait();

        // ICW2: vector offsets (0x20..0x27, 0x28..0x2F)
        outb(PIC1_DATA, PIC1_OFFSET);
        io_wait();
        outb(PIC2_DATA, PIC2_OFFSET);
        io_wait();

        // ICW3: tell Master PIC there is a slave at IRQ2, tell Slave its cascade identity
        outb(PIC1_DATA, 4);
        io_wait();
        outb(PIC2_DATA, 2);
        io_wait();

        // ICW4: 8086 mode
        outb(PIC1_DATA, ICW4_8086);
        io_wait();
        outb(PIC2_DATA, ICW4_8086);
        io_wait();

        // Unmask IRQ0 (PIT), IRQ1 (PS/2 KB), IRQ2 (cascade), IRQ4 (COM1 RX)
        let master_mask = !((1u8 << 0) | (1u8 << 1) | (1u8 << 2) | (1u8 << 4));
        outb(PIC1_DATA, master_mask);
        // Unmask IRQ12 (PS/2 Mouse = Slave IRQ4)
        outb(PIC2_DATA, !(1u8 << 4));
    }
}

#[inline]
pub fn send_eoi(irq: u8) {
    unsafe {
        if irq >= 8 {
            outb(PIC2_CMD, PIC_EOI);
        }
        outb(PIC1_CMD, PIC_EOI);
    }
}
