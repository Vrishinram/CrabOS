use core::arch::asm;

#[inline(always)]
pub unsafe fn outb(port: u16, value: u8) {
    asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags));
}

#[inline(always)]
pub unsafe fn inb(port: u16) -> u8 {
    let value: u8;
    asm!("in al, dx", out("al") value, in("dx") port, options(nomem, nostack, preserves_flags));
    value
}

#[inline(always)]
pub unsafe fn outw(port: u16, value: u16) {
    asm!("out dx, ax", in("dx") port, in("ax") value, options(nomem, nostack, preserves_flags));
}

#[inline(always)]
pub unsafe fn inw(port: u16) -> u16 {
    let value: u16;
    asm!("in ax, dx", out("ax") value, in("dx") port, options(nomem, nostack, preserves_flags));
    value
}

#[inline(always)]
pub unsafe fn outl(port: u16, value: u32) {
    asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack, preserves_flags));
}

#[inline(always)]
pub unsafe fn inl(port: u16) -> u32 {
    let value: u32;
    asm!("in eax, dx", out("eax") value, in("dx") port, options(nomem, nostack, preserves_flags));
    value
}

#[inline(always)]
pub unsafe fn io_wait() {
    outb(0x80, 0);
}

#[inline(always)]
pub fn cli() {
    unsafe {
        asm!("cli", options(nomem, nostack));
    }
}

#[inline(always)]
pub fn sti() {
    unsafe {
        asm!("sti", options(nomem, nostack));
    }
}

#[inline(always)]
pub fn hlt() {
    unsafe {
        asm!("hlt", options(nomem, nostack));
    }
}

/// Atomically re-enable interrupts and halt until the next interrupt.
#[inline(always)]
pub fn sti_hlt() {
    unsafe {
        asm!("sti", "hlt", options(nomem, nostack));
    }
}

#[allow(dead_code)]
#[inline(always)]
pub fn are_interrupts_enabled() -> bool {
    let rflags: u64;
    unsafe {
        asm!("pushfq", "pop {0}", out(reg) rflags, options(nomem, preserves_flags));
    }
    (rflags & (1 << 9)) != 0
}

#[inline(always)]
pub fn rdtsc() -> u64 {
    let lo: u32;
    let hi: u32;
    unsafe {
        asm!(
            "rdtsc",
            out("eax") lo,
            out("edx") hi,
            options(nomem, nostack, preserves_flags)
        );
    }
    ((hi as u64) << 32) | (lo as u64)
}

#[inline(always)]
pub fn read_cr2() -> u64 {
    let val: u64;
    unsafe {
        asm!("mov {0}, cr2", out(reg) val, options(nomem, nostack, preserves_flags));
    }
    val
}

#[inline(always)]
pub fn read_cr3() -> u64 {
    let val: u64;
    unsafe {
        asm!("mov {0}, cr3", out(reg) val, options(nomem, nostack, preserves_flags));
    }
    val
}

#[allow(dead_code)]
#[inline(always)]
pub unsafe fn write_cr3(val: u64) {
    asm!("mov cr3, {0}", in(reg) val, options(nostack, preserves_flags));
}

#[inline(always)]
pub unsafe fn invlpg(addr: u64) {
    asm!("invlpg [{0}]", in(reg) addr, options(nostack, preserves_flags));
}

pub fn cpuid(leaf: u32, subleaf: u32) -> (u32, u32, u32, u32) {
    let eax: u32;
    let ebx: u32;
    let ecx: u32;
    let edx: u32;
    unsafe {
        asm!(
            "push rbx",
            "cpuid",
            "mov {0:e}, ebx",
            "pop rbx",
            out(reg) ebx,
            inout("eax") leaf => eax,
            inout("ecx") subleaf => ecx,
            out("edx") edx,
            options(nomem, preserves_flags)
        );
    }
    (eax, ebx, ecx, edx)
}

pub fn cpuid_vendor() -> [u8; 12] {
    let (_, ebx, ecx, edx) = cpuid(0, 0);
    let mut out = [0u8; 12];
    out[0..4].copy_from_slice(&ebx.to_le_bytes());
    out[4..8].copy_from_slice(&edx.to_le_bytes());
    out[8..12].copy_from_slice(&ecx.to_le_bytes());
    out
}

pub fn cpuid_brand() -> ([u8; 48], usize) {
    let (max_ext, _, _, _) = cpuid(0x8000_0000, 0);
    let mut buf = [0u8; 48];
    if max_ext < 0x8000_0004 {
        let fallback = b"x86_64 Generic CPU";
        buf[..fallback.len()].copy_from_slice(fallback);
        return (buf, fallback.len());
    }
    for i in 0..3 {
        let (a, b, c, d) = cpuid(0x8000_0002 + i as u32, 0);
        let base = i * 16;
        buf[base..base + 4].copy_from_slice(&a.to_le_bytes());
        buf[base + 4..base + 8].copy_from_slice(&b.to_le_bytes());
        buf[base + 8..base + 12].copy_from_slice(&c.to_le_bytes());
        buf[base + 12..base + 16].copy_from_slice(&d.to_le_bytes());
    }
    // Trim leading spaces and trailing NUL/spaces
    let mut len = buf.len();
    while len > 0 && (buf[len - 1] == 0 || buf[len - 1] == b' ') {
        len -= 1;
    }
    let mut start = 0;
    while start < len && buf[start] == b' ' {
        start += 1;
    }
    let trimmed_len = len - start;
    if start > 0 {
        buf.copy_within(start..len, 0);
    }
    (buf, trimmed_len)
}

pub fn qemu_shutdown() -> ! {
    cli();
    unsafe {
        // QEMU / Bochs ACPI shutdown
        outw(0x604, 0x2000);
        // Oracle VirtualBox ACPI shutdown
        outw(0x4004, 0x3400);
        // Older QEMU shutdown port
        outw(0xB004, 0x2000);
        // QEMU isa-debug-exit (exits with (0x00 << 1) | 1 = 1)
        outb(0xF4, 0x00);
    }
    loop {
        hlt();
    }
}

pub fn reboot() -> ! {
    cli();
    unsafe {
        // Pulse CPU reset line via 8042 keyboard controller
        let mut timeout = 100_000u32;
        while timeout > 0 && (inb(0x64) & 0x02) != 0 {
            timeout -= 1;
        }
        outb(0x64, 0xFE);
        // Fallback: load zero-length IDT and trigger interrupt to triple fault
        let null_idt: [u8; 10] = [0; 10];
        asm!(
            "lidt [{0}]",
            "int3",
            in(reg) null_idt.as_ptr(),
            options(noreturn)
        );
    }
}
