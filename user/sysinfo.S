.section .text
.global _start
_start:
    # Query PID via SYS_GETPID (4)
    mov $4, %rax
    int $0x80
    mov %rax, %r12

    # Query uptime ms via SYS_UPTIME (3)
    mov $3, %rax
    int $0x80
    mov %rax, %r13

    # Print header
    mov $1, %rax
    mov $1, %rdi
    lea p1(%rip), %rsi
    mov $p1_len, %rdx
    int $0x80

    # Print PID
    mov %r12, %rax
    call print_u64

    # Print middle
    mov $1, %rax
    mov $1, %rdi
    lea p2(%rip), %rsi
    mov $p2_len, %rdx
    int $0x80

    # Print uptime
    mov %r13, %rax
    call print_u64

    # Print suffix
    mov $1, %rax
    mov $1, %rdi
    lea p3(%rip), %rsi
    mov $p3_len, %rdx
    int $0x80

    # Exit 0
    mov $2, %rax
    xor %rdi, %rdi
    int $0x80

print_u64:
    lea num_buf + 20(%rip), %rsi
    mov %rsi, %r8
    mov $10, %r9
    test %rax, %rax
    jnz 1f
    movb $'0', (%rsi)
    dec %rsi
    jmp 2f
1:
    xor %rdx, %rdx
    div %r9
    add $'0', %dl
    mov %dl, (%rsi)
    dec %rsi
    test %rax, %rax
    jnz 1b
2:
    inc %rsi
    mov %r8, %rdx
    sub %rsi, %rdx
    inc %rdx
    mov $1, %rax
    mov $1, %rdi
    int $0x80
    ret

.section .rodata
p1: .ascii "Ring3 sysinfo: pid="
.set p1_len, . - p1
p2: .ascii " uptime="
.set p2_len, . - p2
p3: .ascii " ms (isolated CPL=3)\n"
.set p3_len, . - p3

.section .bss
num_buf:
    .skip 24
