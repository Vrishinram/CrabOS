use super::idt::InterruptFrame;
use super::io::{cli, hlt, read_cr2};
use super::{pic, pit};
use crate::drivers::{console, keyboard, mouse, serial};

fn exception_name(vector: u64) -> &'static str {
    match vector {
        0 => "Divide Error (#DE)",
        1 => "Debug (#DB)",
        2 => "Non-Maskable Interrupt",
        3 => "Breakpoint (#BP)",
        4 => "Overflow (#OF)",
        5 => "BOUND Range Exceeded (#BR)",
        6 => "Invalid Opcode (#UD)",
        7 => "Device Not Available (#NM)",
        8 => "Double Fault (#DF)",
        10 => "Invalid TSS (#TS)",
        11 => "Segment Not Present (#NP)",
        12 => "Stack-Segment Fault (#SS)",
        13 => "General Protection Fault (#GP)",
        14 => "Page Fault (#PF)",
        16 => "x87 Floating-Point (#MF)",
        17 => "Alignment Check (#AC)",
        18 => "Machine Check (#MC)",
        19 => "SIMD Floating-Point (#XM)",
        20 => "Virtualization (#VE)",
        21 => "Control Protection (#CP)",
        _ => "CPU Exception",
    }
}

#[no_mangle]
pub extern "C" fn rust_interrupt_dispatch(frame: &mut InterruptFrame) {
    let vec = frame.vector;
    match vec {
        3 => {
            console::emergency_println(format_args!(
                "\n[TRAP] Breakpoint (#BP) at RIP={:#018x}",
                frame.rip
            ));
        }
        0..=31 => {
            if (frame.cs & 3) == 3 {
                let cr2 = if vec == 14 { read_cr2() } else { 0 };
                if vec == 14 {
                    console::emergency_println(format_args!(
                        "[exec] Ring 3 fault #{} ({}) at RIP={:#x} CR2={:#x} -- terminated safely",
                        vec,
                        exception_name(vec),
                        frame.rip,
                        cr2
                    ));
                } else {
                    console::emergency_println(format_args!(
                        "[exec] Ring 3 fault #{} ({}) at RIP={:#x} -- terminated safely",
                        vec,
                        exception_name(vec),
                        frame.rip
                    ));
                }
                crate::exec::abort_current_user(frame, 128 + vec);
                return;
            }
            cli();
            let cr2 = if vec == 14 { read_cr2() } else { 0 };
            console::emergency_println(format_args!(
                "\n==================================================\n\
                 FATAL EXCEPTION {}: {}\n\
                 err={:#x}  RIP={:#018x}  CS={:#x}\n\
                 RSP={:#018x}  RFLAGS={:#018x}  CR2={:#018x}\n\
                 RAX={:#018x}  RBX={:#018x}  RCX={:#018x}\n\
                 RDX={:#018x}  RSI={:#018x}  RDI={:#018x}\n\
                 RBP={:#018x}  R8 ={:#018x}  R9 ={:#018x}\n\
                 R10={:#018x}  R11={:#018x}  R12={:#018x}\n\
                 R13={:#018x}  R14={:#018x}  R15={:#018x}\n\
                 ==================================================",
                vec,
                exception_name(vec),
                frame.error_code,
                frame.rip,
                frame.cs,
                frame.rsp,
                frame.rflags,
                cr2,
                frame.rax,
                frame.rbx,
                frame.rcx,
                frame.rdx,
                frame.rsi,
                frame.rdi,
                frame.rbp,
                frame.r8,
                frame.r9,
                frame.r10,
                frame.r11,
                frame.r12,
                frame.r13,
                frame.r14,
                frame.r15,
            ));
            loop {
                hlt();
            }
        }
        32 => {
            pit::on_tick();
            pic::send_eoi(0);
        }
        33 => {
            keyboard::handle_irq();
            pic::send_eoi(1);
        }
        36 => {
            serial::handle_irq();
            pic::send_eoi(4);
        }
        44 => {
            mouse::handle_irq();
            pic::send_eoi(12);
        }
        128 => {
            crate::exec::handle_syscall(frame);
        }
        32..=47 => {
            pic::send_eoi((vec - 32) as u8);
        }
        _ => {}
    }
}
