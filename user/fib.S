.section .text
.global _start
_start:
    # Compute Fibonacci F(20) = 6765 in Ring 3
    xor %rax, %rax
    mov $1, %rbx
    mov $20, %rcx
.Lloop:
    test %rcx, %rcx
    jz .Ldone
    mov %rbx, %rdx
    add %rax, %rbx
    mov %rdx, %rax
    dec %rcx
    jmp .Lloop

.Ldone:
    # Format %rax as decimal string into buffer
    lea num_buf + 20(%rip), %rsi
    mov %rsi, %r8
    movb $'\n', (%rsi)
    dec %rsi
    mov $10, %r9
    test %rax, %rax
    jnz .Lfmt
    movb $'0', (%rsi)
    dec %rsi
    jmp .Lprint
.Lfmt:
    xor %rdx, %rdx
    div %r9
    add $'0', %dl
    mov %dl, (%rsi)
    dec %rsi
    test %rax, %rax
    jnz .Lfmt
.Lprint:
    # Print prefix
    mov %rsi, %r12
    mov $1, %rax
    mov $1, %rdi
    lea prefix(%rip), %rsi
    mov $prefix_len, %rdx
    int $0x80

    # Print formatted number + newline
    inc %r12
    mov %r8, %rdx
    sub %r12, %rdx
    inc %rdx
    mov $1, %rax
    mov $1, %rdi
    mov %r12, %rsi
    int $0x80

    # Exit 0
    mov $2, %rax
    xor %rdi, %rdi
    int $0x80

.section .rodata
prefix:
    .ascii "Ring3 fib(20) = "
.set prefix_len, . - prefix

.section .bss
num_buf:
    .skip 24
