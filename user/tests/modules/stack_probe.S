/* Authored register/state and 64 KiB frame probe, using the project's own
   __chkstk. No reference OS implementation code is used. */
.text
.global exercise_stack
exercise_stack:
    push rbx
    push rbp
    push rsi
    push rdi
    push r12
    push r13
    push r14
    push r15
    sub rsp, 552
    fxsave64 [rsp + 32]
    mov r12, rsp
    mov r15, gs:[16]
    fldcw [rip + probe_cw]
    fld1
    ldmxcsr [rip + probe_mxcsr]
    .irp num,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
    movdqa xmm\num, [rip + probe_pattern]
    .endr
    /* A first write to the adjacent page exercises PF error 6 as well as
       the read probes below (error 4). IRET must restore DF and carry. */
    mov rax, r15
    sub rax, 8
    std
    stc
    mov qword ptr [rax], 0x2468
    pushfq
    pop rcx
    cld
    and ecx, 0x401
    cmp ecx, 0x401
    jne probe_fail
    mov qword ptr [rax], 0
    mov rax, 65536
    mov rcx, 0x2222
    mov rdx, 0x3333
    mov rbx, 0x4444
    mov rbp, 0x5555
    mov rsi, 0x6666
    mov rdi, 0x7777
    mov r8, 0x8888
    mov r9, 0x9999
    mov r10, 0xaaaa
    mov r11, 0xbbbb
    mov r13, 0xdddd
    mov r14, 0xeeee
    call __chkstk
    cmp rsp, r12
    jne probe_fail
    cmp rax, 65536
    jne probe_fail
    cmp rcx, 0x2222
    jne probe_fail
    cmp rdx, 0x3333
    jne probe_fail
    cmp rbx, 0x4444
    jne probe_fail
    cmp rbp, 0x5555
    jne probe_fail
    cmp rsi, 0x6666
    jne probe_fail
    cmp rdi, 0x7777
    jne probe_fail
    cmp r8, 0x8888
    jne probe_fail
    cmp r9, 0x9999
    jne probe_fail
    cmp r10, 0xaaaa
    jne probe_fail
    cmp r11, 0xbbbb
    jne probe_fail
    cmp r13, 0xdddd
    jne probe_fail
    cmp r14, 0xeeee
    jne probe_fail
    .irp num,0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15
    pcmpeqb xmm\num, [rip + probe_pattern]
    pmovmskb eax, xmm\num
    cmp eax, 65535
    jne probe_fail
    .endr
    fnstcw [rsp]
    cmp word ptr [rsp], 0x077f
    jne probe_fail
    stmxcsr [rsp]
    cmp dword ptr [rsp], 0x3f80
    jne probe_fail
    fstp qword ptr [rsp]
    mov rax, 0x3ff0000000000000
    cmp qword ptr [rsp], rax
    jne probe_fail
    /* Newly probed pages must be zero; __chkstk only read them. */
    mov rdx, gs:[16]
    cmp rdx, r15
    jae probe_fail
    mov rax, r12
    sub rax, 65536
    cmp rdx, rax
    ja probe_fail
    mov rcx, rdx
probe_zero:
    cmp qword ptr [rcx], 0
    jne probe_fail
    add rcx, 8
    cmp rcx, r15
    jb probe_zero
    sub rsp, 65536
    mov rdi, rsp
    mov ecx, 65536
    mov al, 0x5a
    cld
    rep stosb
    mov rdi, rsp
    mov ecx, 65536
    repe scasb
    jne probe_fail
    xor eax, eax
    jmp probe_return
probe_fail:
    mov eax, 1500
probe_return:
    mov rsp, r12
    fxrstor64 [rsp + 32]
    add rsp, 552
    pop r15
    pop r14
    pop r13
    pop r12
    pop rdi
    pop rsi
    pop rbp
    pop rbx
    ret
.section .rdata,"dr"
.balign 16
probe_pattern:
    .quad 0x0123456789abcdef, 0xfedcba9876543210
probe_cw: .short 0x077f
.balign 4
probe_mxcsr: .long 0x3f80
