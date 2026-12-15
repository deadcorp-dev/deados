; El Torito no-emulation initial load (four 512-byte units). The disk
; entry loads the same bytes and supplies the 512-byte block multiplier.
bits 16
org 0x7c00
    jmp 0:start
    times 64-($-$$) db 0
    db 'DBBIOS01'
boot_lba: dd 0
archive_lba: dd 0
archive_bytes: dd 0
factor: db 1
drive: db 0
start:
    cli
    xor ax,ax
    mov ss,ax
    mov sp,0x7900
    mov ds,ax
    mov es,ax
    cld
    sti
    mov [drive],dl
    int 0x12
    cmp ax,448
    jb fail
    call check_a20
    jne .ready
    mov ax,0x2401
    int 0x15
    call check_a20
    jne .ready
    in al,0x92
    and al,0xfe
    or al,2
    out 0x92,al
    call check_a20
    je fail
.ready:
    mov eax,0x80000000
    cpuid
    cmp eax,0x80000001
    jb fail
    mov eax,0x80000001
    cpuid
    and edx,0x20100000
    cmp edx,0x20100000
    jne fail
    movzx ecx,byte [factor]
    mov eax,[boot_lba]
    inc eax
    imul eax,ecx
    mov [packet+8],eax
    imul cx,cx,30
    mov [packet+2],cx
    mov dl,[drive]
    mov si,packet
    mov ah,0x42
    int 0x13
    jc fail
    ; A low, temporary 4 GiB identity map. The Rust loader constructs
    ; the permanent kernel tables and separately validates its E820 loans.
    cli
    mov ax,0x3000
    mov es,ax
    xor di,di
    xor eax,eax
    mov cx,6144
    rep stosd
    mov dword [es:0],0x31003
    mov di,0x1000
    mov eax,0x32003
    mov cx,4
.pdpt:
    stosd
    add di,4
    add eax,4096
    loop .pdpt
    mov di,0x2000
    mov eax,0x83
    mov cx,2048
.pages:
    stosd
    add di,4
    add eax,0x200000
    loop .pages
    xor ax,ax
    mov es,ax
    jmp enable
; Test aliasing with our own 0x5000 scratch byte. Only read the high alias.
check_a20:
    pushf
    cli
    push es
    mov ax,0xffff
    mov es,ax
    mov al,[es:0x5010]
    not al
    mov [0x5000],al
    mov ah,[es:0x5010]
    pop es
    popf
    cmp al,ah
    ret
fail:
    mov si,reason
.next:
    lodsb
    test al,al
    jz .stop
    mov ah,14
    mov bx,7
    int 0x10
    jmp .next
.stop:
    cli
    hlt
    jmp .stop
reason: db 'DeadBoot: BIOS read, memory or CPU error',0
align 4
packet: db 16,0
    dw 0,0,0x1000
    dq 0
align 8
gdt:
    dq 0,0x00af9a000000ffff,0x00cf92000000ffff
    dq 0x00009a000000ffff,0x000092000000ffff
gdtr:
    dw gdtr-gdt-1
    dd gdt
saved_rsp: dq 0
enable:
    cli
    lgdt [gdtr]
    mov eax,cr4
    or eax,0x620
    mov cr4,eax
    mov eax,0x30000
    mov cr3,eax
    mov ecx,0xc0000080
    rdmsr
    or eax,0x100
    wrmsr
    mov eax,cr0
    and eax,~12
    or eax,0x80000003
    mov cr0,eax
    jmp 8:long_mode
bits 64
default rel
long_mode:
    mov ax,16
    mov ds,ax
    mov es,ax
    mov ss,ax
    cld
    mov rsp,[saved_rsp]
    test rsp,rsp
    jnz .resume
    mov rsp,0x70000
    mov eax,0x10000
    call rax
    ud2
.resume:
    pop rbx
    pop rbp
    pop r12
    pop r13
    pop r14
    pop r15
    ret

; SysV64 firmware call gate. Spill the nonvolatile registers before
; entering a 16-bit compatibility segment. No user or AP contexts exist.
times 1024-($-$$) db 0
gate:
    push r15
    push r14
    push r13
    push r12
    push rbp
    push rbx
    mov [saved_rsp],rsp
    mov rsp,0x7900
    push 24
    push compat
    retfq
bits 16
compat:
    mov ax,32
    mov ss,ax
    mov ds,ax
    mov es,ax
    mov eax,cr0
    and eax,0x7fffffff
    mov cr0,eax
    mov ecx,0xc0000080
    rdmsr
    and eax,~0x100
    wrmsr
    mov eax,cr4
    and eax,~0x20
    mov cr4,eax
    mov eax,cr0
    and eax,~1
    mov cr0,eax
    jmp 0:real
real:
    xor ax,ax
    mov ss,ax
    mov ds,ax
    mov es,ax
    mov fs,ax
    mov gs,ax
    mov eax,[0x5000]
    mov ebx,[0x5004]
    mov ecx,[0x5008]
    mov edx,[0x500c]
    mov si,0x5100
    mov di,0x5200
    sti
    cmp byte [0x5010],0x13
    je .disk
    cmp byte [0x5010],0x15
    je .memory
    cmp byte [0x5010],0x16
    je .key
    int 0x10
    jmp .done
.disk:
    int 0x13
    jmp .done
.memory:
    int 0x15
    jmp .done
.key:
    int 0x16
.done:
    pushf
    cli
    push ax
    xor ax,ax
    mov ds,ax
    pop ax
    pop word [0x5010]
    mov [0x5000],eax
    mov [0x5004],ebx
    mov [0x5008],ecx
    mov [0x500c],edx
    jmp enable
times 2048-($-$$) db 0
