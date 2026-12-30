pub mod elf;

use alloc::vec::Vec;
use core::arch::global_asm;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::arch::gdt::{KERNEL_CODE_SEL, KERNEL_DATA_SEL};
use crate::arch::idt::InterruptFrame;
use crate::arch::{io, pit};
use crate::drivers::console;
use crate::mm::frame::{self, align_down, align_up, PAGE_SIZE};
use crate::mm::paging::{self, NO_EXECUTE, PRESENT, USER, WRITABLE};

const USER_STACK_BASE: u64 = 0x0000_0080_0100_0000;
const USER_STACK_PAGES: u64 = 4; // 16 KiB Ring 3 stack
const USER_STACK_TOP: u64 = USER_STACK_BASE + USER_STACK_PAGES * PAGE_SIZE;

pub const SYS_WRITE: u64 = 1;
pub const SYS_EXIT: u64 = 2;
pub const SYS_UPTIME: u64 = 3;
pub const SYS_GETPID: u64 = 4;
pub const SYS_YIELD: u64 = 5;

#[repr(C)]
struct SavedKernelCtx {
    rbx: u64,
    rbp: u64,
    r12: u64,
    r13: u64,
    r14: u64,
    r15: u64,
    rsp: u64,
    return_rip: u64,
}

static mut SAVED_CTX: SavedKernelCtx = SavedKernelCtx {
    rbx: 0,
    rbp: 0,
    r12: 0,
    r13: 0,
    r14: 0,
    r15: 0,
    rsp: 0,
    return_rip: 0,
};

static IN_USER: AtomicBool = AtomicBool::new(false);
static NEXT_PID: AtomicU64 = AtomicU64::new(100);
static CURRENT_PID: AtomicU64 = AtomicU64::new(0);
static EXEC_COUNT: AtomicU64 = AtomicU64::new(0);

extern "C" {
    fn crabos_enter_ring3(entry: u64, user_rsp: u64, ctx: *mut SavedKernelCtx) -> u64;
}

global_asm!(
    r#"
.section .text
.global crabos_enter_ring3
crabos_enter_ring3:
    mov [rdx + 0],  rbx
    mov [rdx + 8],  rbp
    mov [rdx + 16], r12
    mov [rdx + 24], r13
    mov [rdx + 32], r14
    mov [rdx + 40], r15
    mov [rdx + 48], rsp
    lea rax, [rip + .Lring3_ret]
    mov [rdx + 56], rax

    push 0x2B
    push rsi
    push 0x202
    push 0x33
    push rdi

    xor rax, rax
    xor rbx, rbx
    xor rcx, rcx
    xor rdx, rdx
    xor rsi, rsi
    xor rdi, rdi
    xor rbp, rbp
    xor r8, r8
    xor r9, r9
    xor r10, r10
    xor r11, r11
    xor r12, r12
    xor r13, r13
    xor r14, r14
    xor r15, r15

    iretq

.Lring3_ret:
    ret
"#
);

pub fn exec_count() -> u64 {
    EXEC_COUNT.load(Ordering::Relaxed)
}

fn validate_user_range(ptr: u64, len: u64) -> bool {
    if len == 0 {
        return true;
    }
    if ptr < elf::USER_SPACE_BASE {
        return false;
    }
    let Some(end) = ptr.checked_add(len) else {
        return false;
    };
    if end > elf::USER_SPACE_END {
        return false;
    }
    let mut addr = align_down(ptr, PAGE_SIZE);
    let last = align_down(end - 1, PAGE_SIZE);
    while addr <= last {
        match paging::translate(addr) {
            Some((_, flags)) if (flags & (PRESENT | USER)) == (PRESENT | USER) => {}
            _ => return false,
        }
        addr += PAGE_SIZE;
    }
    true
}

fn unwind_to_kernel(frame: &mut InterruptFrame, exit_code: u64) {
    unsafe {
        frame.rbx = SAVED_CTX.rbx;
        frame.rbp = SAVED_CTX.rbp;
        frame.r12 = SAVED_CTX.r12;
        frame.r13 = SAVED_CTX.r13;
        frame.r14 = SAVED_CTX.r14;
        frame.r15 = SAVED_CTX.r15;
        frame.rax = exit_code;
        frame.rip = SAVED_CTX.return_rip;
        frame.cs = KERNEL_CODE_SEL as u64;
        frame.rsp = SAVED_CTX.rsp;
        frame.ss = KERNEL_DATA_SEL as u64;
        frame.rflags = 0x202;
    }
}

pub fn handle_syscall(frame: &mut InterruptFrame) {
    let nr = frame.rax;
    let a1 = frame.rdi;
    let a2 = frame.rsi;
    let a3 = frame.rdx;

    match nr {
        SYS_WRITE => {
            // fd in a1 (1 = stdout, 2 = stderr), buf in a2, len in a3
            let len = a3.min(4096);
            if validate_user_range(a2, len) {
                let slice = unsafe { core::slice::from_raw_parts(a2 as usize as *const u8, len as usize) };
                if let Ok(s) = core::str::from_utf8(slice) {
                    crate::kprint!("{}", s);
                } else {
                    for &b in slice {
                        console::write_byte(b);
                    }
                }
                frame.rax = len;
            } else {
                frame.rax = u64::MAX;
            }
        }
        SYS_EXIT => {
            IN_USER.store(false, Ordering::Release);
            unwind_to_kernel(frame, a1);
        }
        SYS_UPTIME => {
            frame.rax = pit::uptime_ms();
        }
        SYS_GETPID => {
            frame.rax = CURRENT_PID.load(Ordering::Relaxed);
        }
        SYS_YIELD => {
            io::sti();
            frame.rax = 0;
        }
        _ => {
            frame.rax = u64::MAX;
        }
    }
}

pub fn abort_current_user(frame: &mut InterruptFrame, code: u64) {
    if IN_USER.swap(false, Ordering::AcqRel) {
        unwind_to_kernel(frame, code);
    } else {
        loop {
            io::hlt();
        }
    }
}

pub fn run_elf(bytes: &[u8]) -> Result<i64, &'static str> {
    if IN_USER.load(Ordering::Acquire) {
        return Err("another user process is already running");
    }

    let parsed = elf::parse_elf64(bytes)?;
    let mut mapped_pages: Vec<(u64, u64)> = Vec::new();

    // Map PT_LOAD segments
    let map_res: Result<(), &'static str> = (|| {
        for seg in &parsed.segments {
            let page_start = align_down(seg.vaddr, PAGE_SIZE);
            let page_end = align_up(seg.vaddr + seg.memsz, PAGE_SIZE);
            let mut flags = PRESENT | USER;
            if seg.writable {
                flags |= WRITABLE;
            }
            if !seg.executable {
                flags |= NO_EXECUTE;
            }

            let mut va = page_start;
            while va < page_end {
                // Handle overlapping page if another segment already mapped it
                if let Some((existing_phys, _)) = paging::translate(va) {
                    let _ = paging::map_page(va, existing_phys, flags | WRITABLE);
                } else {
                    let phys = frame::alloc_zeroed_frame().ok_or("out of physical frames")?;
                    paging::map_page(va, phys, flags | WRITABLE)?;
                    mapped_pages.push((va, phys));
                }
                va += PAGE_SIZE;
            }

            // Copy segment data directly while mapped writable
            if seg.filesz > 0 {
                let src_start = seg.offset as usize;
                let src_end = src_start + seg.filesz as usize;
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        bytes[src_start..src_end].as_ptr(),
                        seg.vaddr as usize as *mut u8,
                        seg.filesz as usize,
                    );
                }
            }

            // Apply final read-only/NX protections
            let mut va2 = page_start;
            while va2 < page_end {
                if let Some((phys, _)) = paging::translate(va2) {
                    paging::map_page(va2, phys, flags)?;
                }
                va2 += PAGE_SIZE;
            }
        }

        // Map 16 KiB Ring 3 user stack (RW, NX)
        for i in 0..USER_STACK_PAGES {
            let va = USER_STACK_BASE + i * PAGE_SIZE;
            let phys = frame::alloc_zeroed_frame().ok_or("out of physical frames for user stack")?;
            paging::map_page(va, phys, PRESENT | USER | WRITABLE | NO_EXECUTE)?;
            mapped_pages.push((va, phys));
        }

        Ok(())
    })();

    if let Err(e) = map_res {
        cleanup_pages(&mapped_pages);
        return Err(e);
    }

    let pid = NEXT_PID.fetch_add(1, Ordering::Relaxed);
    CURRENT_PID.store(pid, Ordering::Relaxed);
    EXEC_COUNT.fetch_add(1, Ordering::Relaxed);
    IN_USER.store(true, Ordering::Release);

    let exit_code = unsafe {
        crabos_enter_ring3(
            parsed.entry,
            USER_STACK_TOP,
            core::ptr::addr_of_mut!(SAVED_CTX),
        )
    };

    IN_USER.store(false, Ordering::Release);
    cleanup_pages(&mapped_pages);
    Ok(exit_code as i64)
}

fn cleanup_pages(pages: &[(u64, u64)]) {
    for &(va, phys) in pages {
        let _ = paging::unmap_page(va);
        frame::dealloc_frame(phys);
    }
}
