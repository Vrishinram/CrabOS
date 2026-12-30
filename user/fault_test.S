.section .text
.global _start
_start:
    mov $1, %rax
    mov $1, %rdi
    lea msg(%rip), %rsi
    mov $msg_len, %rdx
    int $0x80

    # Deliberately attempt to read kernel memory 0x100000 from Ring 3!
    # Hardware paging (USER=0 on PML4[0]) must trap this with #PF (CPL=3).
    mov $0x100000, %rax
    mov (%rax), %rax

    # Should never reach here
    mov $2, %rax
    mov $1, %rdi
    int $0x80

.section .rodata
msg:
    .ascii "Ring3 fault_test: attempting unauthorized kernel read at 0x100000...\n"
.set msg_len, . - msg
