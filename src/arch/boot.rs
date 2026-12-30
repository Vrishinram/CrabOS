use core::arch::global_asm;

global_asm!(
    r#"
.section .multiboot, "a"
.align 4
.long 0x1BADB002
.long 0x00000007
.long -(0x1BADB002 + 0x00000007)
.long 0, 0, 0, 0, 0
.long 0
.long 1024
.long 768
.long 32

.section .boot, "ax"
.code32
.global _start
_start:
    cli
    mov esi, eax
    mov ebp, ebx

    mov edi, OFFSET __bss_start
    mov ecx, OFFSET __bss_end
    sub ecx, edi
    shr ecx, 2
    xor eax, eax
    cld
    rep stosd

    mov esp, OFFSET boot_stack_top

    mov eax, OFFSET p3_table
    or eax, 0x03
    mov DWORD PTR [p4_table], eax
    mov DWORD PTR [p4_table + 4], 0

    mov eax, OFFSET p2_table
    or eax, 0x03
    mov DWORD PTR [p3_table], eax
    mov DWORD PTR [p3_table + 4], 0

    xor ecx, ecx
2:
    mov eax, ecx
    shl eax, 21
    or eax, 0x83
    mov DWORD PTR [p2_table + ecx * 8], eax
    mov DWORD PTR [p2_table + ecx * 8 + 4], 0
    inc ecx
    cmp ecx, 512
    jne 2b

    mov eax, OFFSET p4_table
    mov cr3, eax

    mov eax, cr4
    or eax, (1 << 5)
    mov cr4, eax

    mov ecx, 0xC0000080
    rdmsr
    or eax, (1 << 8) | (1 << 11)
    wrmsr

    mov eax, cr0
    or eax, (1 << 31) | (1 << 16)
    mov cr0, eax

    lgdt [boot_gdt64_ptr]
    .byte 0xEA
    .long long_mode_start
    .word 0x08

.code64
long_mode_start:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax

    mov rsp, OFFSET boot_stack_top
    and rsp, -16

    mov edi, esi
    mov esi, ebp
    cld
    call kernel_main

    cli
3:
    hlt
    jmp 3b

.section .boot.data, "a"
.align 8
boot_gdt64:
    .quad 0x0000000000000000
    .quad 0x00AF9A000000FFFF
    .quad 0x00AF92000000FFFF
boot_gdt64_end:
boot_gdt64_ptr:
    .word boot_gdt64_end - boot_gdt64 - 1
    .long boot_gdt64

.section .bss.boot, "aw", @nobits
.align 4096
p4_table:
    .skip 4096
p3_table:
    .skip 4096
p2_table:
    .skip 4096
.align 16
boot_stack_bottom:
    .skip 65536
boot_stack_top:
"#
);
