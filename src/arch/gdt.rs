use core::arch::asm;
use core::mem::size_of;

#[repr(C, packed)]
struct GdtDescriptor {
    limit: u16,
    base: u64,
}

#[repr(C, packed)]
struct Tss {
    reserved1: u32,
    rsp: [u64; 3],
    reserved2: u64,
    ist: [u64; 7],
    reserved3: u64,
    reserved4: u16,
    iomap_base: u16,
}

const DF_STACK_SIZE: usize = 16384;
const SYSCALL_STACK_SIZE: usize = 16384;

#[repr(C, align(16))]
struct AlignedStack([u8; DF_STACK_SIZE]);

#[repr(C, align(16))]
struct SyscallStack([u8; SYSCALL_STACK_SIZE]);

static mut DOUBLE_FAULT_STACK: AlignedStack = AlignedStack([0; DF_STACK_SIZE]);
static mut KERNEL_SYSCALL_STACK: SyscallStack = SyscallStack([0; SYSCALL_STACK_SIZE]);

static mut TSS: Tss = Tss {
    reserved1: 0,
    rsp: [0; 3],
    reserved2: 0,
    ist: [0; 7],
    reserved3: 0,
    reserved4: 0,
    iomap_base: size_of::<Tss>() as u16,
};

static mut GDT: [u64; 7] = [
    0x0000_0000_0000_0000, // 0x00: Null
    0x00AF_9A00_0000_FFFF, // 0x08: Kernel Code (64-bit, DPL=0)
    0x00AF_9200_0000_FFFF, // 0x10: Kernel Data (DPL=0)
    0,                     // 0x18: TSS Low
    0,                     // 0x20: TSS High
    0x00AF_F200_0000_FFFF, // 0x28: User Data (DPL=3)
    0x00AF_FA00_0000_FFFF, // 0x30: User Code (64-bit, DPL=3)
];

pub const KERNEL_CODE_SEL: u16 = 0x08;
pub const KERNEL_DATA_SEL: u16 = 0x10;
pub const TSS_SEL: u16 = 0x18;
#[allow(dead_code)]
pub const USER_DATA_SEL: u16 = 0x28 | 3; // 0x2B
#[allow(dead_code)]
pub const USER_CODE_SEL: u16 = 0x30 | 3; // 0x33

pub fn init() {
    unsafe {
        let df_stack_top = core::ptr::addr_of!(DOUBLE_FAULT_STACK.0) as u64
            + DF_STACK_SIZE as u64;
        let syscall_stack_top = core::ptr::addr_of!(KERNEL_SYSCALL_STACK.0) as u64
            + SYSCALL_STACK_SIZE as u64;
        TSS.rsp[0] = syscall_stack_top & !0xF;
        TSS.ist[0] = df_stack_top & !0xF;
        TSS.iomap_base = size_of::<Tss>() as u16;

        let tss_base = core::ptr::addr_of!(TSS) as u64;
        let tss_limit = (size_of::<Tss>() - 1) as u64;

        let tss_low = (tss_limit & 0xFFFF)
            | ((tss_base & 0x00FF_FFFF) << 16)
            | (0x89u64 << 40) // Present, Type = 64-bit TSS (available)
            | (((tss_limit >> 16) & 0xF) << 48)
            | (((tss_base >> 24) & 0xFF) << 56);
        let tss_high = tss_base >> 32;

        GDT[3] = tss_low;
        GDT[4] = tss_high;

        let gdtr = GdtDescriptor {
            limit: (size_of::<[u64; 7]>() - 1) as u16,
            base: core::ptr::addr_of!(GDT) as u64,
        };

        asm!(
            "lgdt [{gdtr}]",
            "push {cs}",
            "lea rax, [rip + 2f]",
            "push rax",
            "retfq",
            "2:",
            "mov ax, {ds:x}",
            "mov ds, ax",
            "mov es, ax",
            "mov fs, ax",
            "mov gs, ax",
            "mov ss, ax",
            "ltr {tss:x}",
            gdtr = in(reg) &gdtr,
            cs = const KERNEL_CODE_SEL as u64,
            ds = in(reg) KERNEL_DATA_SEL,
            tss = in(reg) TSS_SEL,
            out("rax") _,
            options(preserves_flags)
        );
    }
}
