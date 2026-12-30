.section .text
.global _start
_start:
    mov $1, %rax
    mov $1, %rdi
    lea msg(%rip), %rsi
    mov $msg_len, %rdx
    int $0x80

    mov $2, %rax
    xor %rdi, %rdi
    int $0x80

.section .rodata
msg:
    .ascii "Hello from Ring 3 User Space! (CPL=3, ELF64)\n"
.set msg_len, . - msg
