.section .text,"ax"
.code64
/* Context layout (user.rs): GPRs 0..96, RIP 104, RFLAGS 112, RSP 120,
   RCX 128, R11 136, FXSAVE 144..656, CS 656, SS 664; 672 bytes. */
.global syscall_entry
syscall_entry:
    swapgs
    mov gs:[8], rsp
    mov rsp, gs:[0]
    sub rsp, 672
    mov [rsp+0], r15
    mov [rsp+8], r14
    mov [rsp+16], r13
    mov [rsp+24], r12
    mov [rsp+32], rbp
    mov [rsp+40], rbx
    mov [rsp+48], rdi
    mov [rsp+56], rsi
    mov [rsp+64], r9
    mov [rsp+72], r8
    mov [rsp+80], r10
    mov [rsp+88], rdx
    mov [rsp+96], rax
    mov [rsp+104], rcx
    mov [rsp+112], r11
    mov rax, gs:[8]
    mov [rsp+120], rax
    mov [rsp+128], rcx
    mov [rsp+136], r11
    /* SYSCALL is a 64-bit-mode instruction on every admitted entry. */
    mov qword ptr [rsp+656], 0x33
    mov qword ptr [rsp+664], 0x2b
    fxsave64 [rsp+144]
    cld
    mov rdi, rsp
    call syscall_dispatch
    mov rdi, rax
    jmp user_restore

/* INT 0x2e, the NT system-service vector (DPL3 interrupt gate, IF clear).
   It accepts both user modes; the captured CS tells the dispatcher how the
   caller placed its arguments. The CPU aligned RSP0 before its 5-word push. */
.global system_service_entry
system_service_entry:
    test byte ptr [rsp+8], 3
    jz system_service_kernel
    swapgs
    sub rsp, 680
    mov [rsp+0], r15
    mov [rsp+8], r14
    mov [rsp+16], r13
    mov [rsp+24], r12
    mov [rsp+32], rbp
    mov [rsp+40], rbx
    mov [rsp+48], rdi
    mov [rsp+56], rsi
    mov [rsp+64], r9
    mov [rsp+72], r8
    mov [rsp+80], r10
    mov [rsp+88], rdx
    mov [rsp+96], rax
    mov [rsp+128], rcx
    mov [rsp+136], r11
    mov rax, [rsp+680]
    mov [rsp+104], rax
    mov rax, [rsp+688]
    mov [rsp+656], rax
    mov rax, [rsp+696]
    mov [rsp+112], rax
    mov rax, [rsp+704]
    mov [rsp+120], rax
    mov rax, [rsp+712]
    mov [rsp+664], rax
    fxsave64 [rsp+144]
    cld
    mov rdi, rsp
    call syscall_dispatch
    mov rdi, rax
    jmp user_restore
system_service_kernel:
    /* No kernel code issues INT 0x2e; report it as a fatal kernel trap. */
    push 0
    push 0x2e
    jmp exception_common

.global user_restore
user_restore:
    /* GS belongs to the selected runtime's TEB mapping. Reload the user base
       before every return, including a process switch: a user MOV GS must not
       carry its changed base into the next process through SWAPGS. */
    mov rbx, rdi
    mov rax, gs:[16]
    mov rdx, rax
    shr rdx, 32
    mov ecx, 0xc0000102
    wrmsr
    mov rdx, rbx
    fxrstor64 [rdx+144]
    /* Only the two user code selectors are admissible; anything else in a
       saved context resumes as 64-bit user code, never at CPL0. */
    mov ecx, 0x33
    cmp qword ptr [rdx+656], 0x23
    jne 2f
    /* 32-bit thread: install this CPU's TEB descriptor for the selected
       thread, then load its data segments. Compatibility mode uses DS/ES/SS
       bases and limits, unlike 64-bit mode, so they must be valid user data. */
    mov rax, gs:[32]
    mov rcx, gs:[40]
    mov [rcx+0x50], rax
    mov ax, 0x53
    mov fs, ax
    mov ax, 0x2b
    mov ds, ax
    mov es, ax
    mov ecx, 0x23
2:
    /* IRET restores arbitrary interrupted RCX/R11 as well as RIP/RFLAGS.
       SYSCALL captures its architecturally clobbered RCX/R11 separately. */
    push 0x2b
    push qword ptr [rdx+120]
    push qword ptr [rdx+112]
    push rcx
    push qword ptr [rdx+104]
    cmp qword ptr gs:[24], 0
    jne 1f
    cmp byte ptr [rip + user_timer_enabled], 0
    je 1f
    cmp byte ptr [rip + timer_line_open], 0
    jne 1f
    in al, 0x21
    and al, 0xfe
    out 0x21, al
    mov byte ptr [rip + timer_line_open], 1
1:
    mov r15, [rdx+0]
    mov r14, [rdx+8]
    mov r13, [rdx+16]
    mov r12, [rdx+24]
    mov rbp, [rdx+32]
    mov rbx, [rdx+40]
    mov rdi, [rdx+48]
    mov rsi, [rdx+56]
    mov r9, [rdx+64]
    mov r8, [rdx+72]
    mov r10, [rdx+80]
    mov rax, [rdx+96]
    mov rcx, [rdx+128]
    mov r11, [rdx+136]
    mov rdx, [rdx+88]
    swapgs
    iretq
