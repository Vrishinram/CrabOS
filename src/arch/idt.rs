use core::arch::{asm, global_asm};
use core::mem::size_of;

use super::gdt::KERNEL_CODE_SEL;

#[repr(C, packed)]
struct IdtDescriptor {
    limit: u16,
    base: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct IdtEntry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    type_attr: u8,
    offset_mid: u16,
    offset_high: u32,
    reserved: u32,
}

impl IdtEntry {
    const fn missing() -> Self {
        Self {
            offset_low: 0,
            selector: 0,
            ist: 0,
            type_attr: 0,
            offset_mid: 0,
            offset_high: 0,
            reserved: 0,
        }
    }

    fn set_handler(&mut self, addr: u64, ist: u8, type_attr: u8) {
        self.offset_low = addr as u16;
        self.selector = KERNEL_CODE_SEL;
        self.ist = ist & 0x7;
        self.type_attr = type_attr;
        self.offset_mid = (addr >> 16) as u16;
        self.offset_high = (addr >> 32) as u32;
        self.reserved = 0;
    }
}

#[repr(C)]
pub struct InterruptFrame {
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub vector: u64,
    pub error_code: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

static mut IDT: [IdtEntry; 256] = [IdtEntry::missing(); 256];

extern "C" {
    static isr_stub_table: [u64; 48];
    fn isr_stub_128();
}

global_asm!(
    r#"
.section .text
.align 16
common_isr_stub:
    push r15
    push r14
    push r13
    push r12
    push r11
    push r10
    push r9
    push r8
    push rbp
    push rdi
    push rsi
    push rdx
    push rcx
    push rbx
    push rax

    mov rdi, rsp
    cld
    call rust_interrupt_dispatch

    pop rax
    pop rbx
    pop rcx
    pop rdx
    pop rsi
    pop rdi
    pop rbp
    pop r8
    pop r9
    pop r10
    pop r11
    pop r12
    pop r13
    pop r14
    pop r15

    add rsp, 16
    iretq

isr_stub_0:  push 0;  push 0;  jmp common_isr_stub
isr_stub_1:  push 0;  push 1;  jmp common_isr_stub
isr_stub_2:  push 0;  push 2;  jmp common_isr_stub
isr_stub_3:  push 0;  push 3;  jmp common_isr_stub
isr_stub_4:  push 0;  push 4;  jmp common_isr_stub
isr_stub_5:  push 0;  push 5;  jmp common_isr_stub
isr_stub_6:  push 0;  push 6;  jmp common_isr_stub
isr_stub_7:  push 0;  push 7;  jmp common_isr_stub
isr_stub_8:           push 8;  jmp common_isr_stub
isr_stub_9:  push 0;  push 9;  jmp common_isr_stub
isr_stub_10:          push 10; jmp common_isr_stub
isr_stub_11:          push 11; jmp common_isr_stub
isr_stub_12:          push 12; jmp common_isr_stub
isr_stub_13:          push 13; jmp common_isr_stub
isr_stub_14:          push 14; jmp common_isr_stub
isr_stub_15: push 0;  push 15; jmp common_isr_stub
isr_stub_16: push 0;  push 16; jmp common_isr_stub
isr_stub_17:          push 17; jmp common_isr_stub
isr_stub_18: push 0;  push 18; jmp common_isr_stub
isr_stub_19: push 0;  push 19; jmp common_isr_stub
isr_stub_20: push 0;  push 20; jmp common_isr_stub
isr_stub_21:          push 21; jmp common_isr_stub
isr_stub_22: push 0;  push 22; jmp common_isr_stub
isr_stub_23: push 0;  push 23; jmp common_isr_stub
isr_stub_24: push 0;  push 24; jmp common_isr_stub
isr_stub_25: push 0;  push 25; jmp common_isr_stub
isr_stub_26: push 0;  push 26; jmp common_isr_stub
isr_stub_27: push 0;  push 27; jmp common_isr_stub
isr_stub_28: push 0;  push 28; jmp common_isr_stub
isr_stub_29:          push 29; jmp common_isr_stub
isr_stub_30:          push 30; jmp common_isr_stub
isr_stub_31: push 0;  push 31; jmp common_isr_stub
isr_stub_32: push 0;  push 32; jmp common_isr_stub
isr_stub_33: push 0;  push 33; jmp common_isr_stub
isr_stub_34: push 0;  push 34; jmp common_isr_stub
isr_stub_35: push 0;  push 35; jmp common_isr_stub
isr_stub_36: push 0;  push 36; jmp common_isr_stub
isr_stub_37: push 0;  push 37; jmp common_isr_stub
isr_stub_38: push 0;  push 38; jmp common_isr_stub
isr_stub_39: push 0;  push 39; jmp common_isr_stub
isr_stub_40: push 0;  push 40; jmp common_isr_stub
isr_stub_41: push 0;  push 41; jmp common_isr_stub
isr_stub_42: push 0;  push 42; jmp common_isr_stub
isr_stub_43: push 0;  push 43; jmp common_isr_stub
isr_stub_44: push 0;  push 44; jmp common_isr_stub
isr_stub_45: push 0;  push 45; jmp common_isr_stub
isr_stub_46: push 0;  push 46; jmp common_isr_stub
isr_stub_47: push 0;  push 47; jmp common_isr_stub
.global isr_stub_128
isr_stub_128: push 0; push 128; jmp common_isr_stub

.section .rodata
.align 8
.global isr_stub_table
isr_stub_table:
    .quad isr_stub_0,  isr_stub_1,  isr_stub_2,  isr_stub_3
    .quad isr_stub_4,  isr_stub_5,  isr_stub_6,  isr_stub_7
    .quad isr_stub_8,  isr_stub_9,  isr_stub_10, isr_stub_11
    .quad isr_stub_12, isr_stub_13, isr_stub_14, isr_stub_15
    .quad isr_stub_16, isr_stub_17, isr_stub_18, isr_stub_19
    .quad isr_stub_20, isr_stub_21, isr_stub_22, isr_stub_23
    .quad isr_stub_24, isr_stub_25, isr_stub_26, isr_stub_27
    .quad isr_stub_28, isr_stub_29, isr_stub_30, isr_stub_31
    .quad isr_stub_32, isr_stub_33, isr_stub_34, isr_stub_35
    .quad isr_stub_36, isr_stub_37, isr_stub_38, isr_stub_39
    .quad isr_stub_40, isr_stub_41, isr_stub_42, isr_stub_43
    .quad isr_stub_44, isr_stub_45, isr_stub_46, isr_stub_47
"#
);

pub fn init() {
    unsafe {
        for i in 0..48 {
            let ist = if i == 8 { 1 } else { 0 };
            IDT[i].set_handler(isr_stub_table[i], ist, 0x8E);
        }
        // int 0x80 syscall gate (DPL=3 so Ring 3 user programs can invoke it)
        IDT[128].set_handler(isr_stub_128 as *const () as usize as u64, 0, 0xEE);

        let idtr = IdtDescriptor {
            limit: (size_of::<[IdtEntry; 256]>() - 1) as u16,
            base: core::ptr::addr_of!(IDT) as u64,
        };

        asm!("lidt [{0}]", in(reg) &idtr, options(readonly, nostack, preserves_flags));
    }
}
