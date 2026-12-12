/* Early IA-32e compatibility-mode verification, stopped BSP only.
 * The 64-bit trap gate always supplies the SS:RSP and CS:RIP frame.
 * Reference: Intel SDM vol. 3A, exception handling in 64-bit mode. */
.section .text,"ax"
.code64
.global compat_enter
compat_enter:
    push rbx
    push rbp
    push r12
    push r13
    push r14
    push r15
    pushfq
    cli
    mov [rip + compat_saved_rsp], rsp
    mov rax, cr3
    mov [rip + compat_saved_cr3], rax
    mov [rip + compat_result], rcx
    /* RDMSR clobbers RDX/RAX; retain the requested ESP. Save the
       exact original FS selector and base, not only the visible selector. */
    mov r12, rdx
    mov ax, fs
    mov [rip + compat_saved_fs], ax
    mov ecx, 0xc0000100
    rdmsr
    mov [rip + compat_saved_fs_base], eax
    mov [rip + compat_saved_fs_base + 4], edx
    mov rdx, r12
    sidt [rip + compat_saved_idt]
    fxsave64 [rip + compat_fx]
    fninit
    ldmxcsr [rip + compat_mxcsr]
    pxor xmm0, xmm0
    pxor xmm1, xmm1
    pxor xmm2, xmm2
    pxor xmm3, xmm3
    pxor xmm4, xmm4
    pxor xmm5, xmm5
    pxor xmm6, xmm6
    pxor xmm7, xmm7
    mov ax, 0x2b
    mov ds, ax
    mov es, ax
    lidt [r8]
    mov ax, 0x53
    mov fs, ax
    mov cr3, rdi
    mov esi, esi
    mov edx, edx
    push 0x2b
    push rdx
    push 2
    push 0x23
    push rsi
    xor eax, eax
    xor ebx, ebx
    xor ecx, ecx
    xor edx, edx
    xor esi, esi
    xor edi, edi
    xor ebp, ebp
    xor r8d, r8d
    xor r9d, r9d
    xor r10d, r10d
    xor r11d, r11d
    xor r12d, r12d
    xor r13d, r13d
    xor r14d, r14d
    xor r15d, r15d
    iretq

.macro COMPAT_EXCEPTION n, error=0
compat_exception_\n:
    .if !\error
    push 0
    .endif
    push \n
    jmp compat_common
.endm
COMPAT_EXCEPTION 0
COMPAT_EXCEPTION 1
COMPAT_EXCEPTION 2
COMPAT_EXCEPTION 3
COMPAT_EXCEPTION 4
COMPAT_EXCEPTION 5
COMPAT_EXCEPTION 6
COMPAT_EXCEPTION 7
COMPAT_EXCEPTION 8, 1
COMPAT_EXCEPTION 9
COMPAT_EXCEPTION 10, 1
COMPAT_EXCEPTION 11, 1
COMPAT_EXCEPTION 12, 1
COMPAT_EXCEPTION 13, 1
COMPAT_EXCEPTION 14, 1
COMPAT_EXCEPTION 15
COMPAT_EXCEPTION 16
COMPAT_EXCEPTION 17, 1
COMPAT_EXCEPTION 18
COMPAT_EXCEPTION 19
COMPAT_EXCEPTION 20
COMPAT_EXCEPTION 21, 1
COMPAT_EXCEPTION 22
COMPAT_EXCEPTION 23
COMPAT_EXCEPTION 24
COMPAT_EXCEPTION 25
COMPAT_EXCEPTION 26
COMPAT_EXCEPTION 27
COMPAT_EXCEPTION 28
COMPAT_EXCEPTION 29, 1
COMPAT_EXCEPTION 30, 1
COMPAT_EXCEPTION 31
.global compat_return
compat_return:
    push 0
    push 0x81
    jmp compat_common
.global compat_unexpected
compat_unexpected:
    push 0
    push 255
compat_common:
    cli
    cld
    mov r11d, eax
    mov r10, cr3
    mov rax, [rip + compat_saved_cr3]
    mov cr3, rax
    lidt [rip + compat_saved_idt]
    /* Ordinary physical aliases are valid only after restoring boot CR3. */
    mov rdi, [rip + compat_result]
    mov rax, [rsp]
    mov [rdi], rax
    mov rax, [rsp + 8]
    mov [rdi + 8], rax
    mov rax, [rsp + 16]
    mov [rdi + 16], rax
    mov rax, [rsp + 24]
    mov [rdi + 24], rax
    mov rax, [rsp + 32]
    mov [rdi + 32], rax
    mov rax, [rsp + 40]
    mov [rdi + 40], rax
    mov rax, [rsp + 48]
    mov [rdi + 48], rax
    mov [rdi + 56], r11
    mov rax, cr2
    mov [rdi + 64], rax
    mov [rdi + 72], r10
    mov ax, fs
    movzx eax, ax
    mov [rdi + 80], rax
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov ax, [rip + compat_saved_fs]
    mov fs, ax
    mov ecx, 0xc0000100
    mov eax, [rip + compat_saved_fs_base]
    mov edx, [rip + compat_saved_fs_base + 4]
    wrmsr
    xor eax, eax
    mov gs, ax
    fxrstor64 [rip + compat_fx]
    mov rsp, [rip + compat_saved_rsp]
    popfq
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbp
    pop rbx
    ret
.section .rodata,"a"
.balign 8
.global compat_exception_table
compat_exception_table:
    .quad compat_exception_0, compat_exception_1, compat_exception_2, compat_exception_3
    .quad compat_exception_4, compat_exception_5, compat_exception_6, compat_exception_7
    .quad compat_exception_8, compat_exception_9, compat_exception_10, compat_exception_11
    .quad compat_exception_12, compat_exception_13, compat_exception_14, compat_exception_15
    .quad compat_exception_16, compat_exception_17, compat_exception_18, compat_exception_19
    .quad compat_exception_20, compat_exception_21, compat_exception_22, compat_exception_23
    .quad compat_exception_24, compat_exception_25, compat_exception_26, compat_exception_27
    .quad compat_exception_28, compat_exception_29, compat_exception_30, compat_exception_31
compat_mxcsr: .long 0x1f80
.section .bss,"aw",@nobits
.balign 16
compat_fx: .skip 512
compat_saved_rsp: .skip 8
compat_saved_cr3: .skip 8
compat_result: .skip 8
compat_saved_idt: .skip 10

.balign 8
compat_saved_fs_base: .skip 8
compat_saved_fs: .skip 2
