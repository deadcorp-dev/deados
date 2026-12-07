.section .text,"ax"
.code64
.global syscall_entry
syscall_entry:
    swapgs
    mov gs:[8], rsp
    mov rsp, gs:[0]
    sub rsp, 640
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
    fxsave64 [rsp+128]
    cld
    mov rdi, rsp
    call syscall_dispatch
    mov rdi, rax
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
    fxrstor64 [rdx+128]
    mov rax, [rdx+120]
    mov gs:[8], rax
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
    mov rcx, [rdx+104]
    mov r11, [rdx+112]
    mov rsp, gs:[8]
    mov rdx, [rdx+88]
    swapgs
    sysretq
