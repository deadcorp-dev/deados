/* Single stopped BSP. Save the SysV nonvolatile registers and kernel root
 * on the retained stack. The low real-mode trampoline enters s3_return in
 * long mode using the startup root and a temporary stack. */
.section .bss,"aw",@nobits
.balign 8
s3_stack: .quad 0
.section .text,"ax"
.code64
.global s3_enter, s3_return
s3_enter:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov rax, cr0
    push rax
    mov rax, cr4
    push rax
    mov rax, cr3
    push rax
    sub rsp, 512
    fxsave64 [rsp]
    mov [rip+s3_stack], rsp
    mov edx, edi
    mov eax, esi
    wbinvd
    out dx, ax
    /* Reaching here is not a wake. Bound the wait for a rejected request. */
    mov ecx, 1000000
1:
    pause
    dec ecx
    jnz 1b
    xor eax, eax
    jmp 2f
s3_return:
    cli
    cld
    mov rsp, [rip+s3_stack]
    mov rax, [rsp+512]
    mov cr3, rax
    mov rax, [rsp+520]
    mov cr4, rax
    mov rax, [rsp+528]
    mov cr0, rax
    mov eax, 1
2:
    mov qword ptr [rip+s3_stack], 0
    fxrstor64 [rsp]
    add rsp, 536
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret
