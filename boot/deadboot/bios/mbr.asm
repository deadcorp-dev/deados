; USB/disk entry. Relocate before reading the ISO boot image at 0000:7c00.
bits 16
org 0x600
    cli
    xor ax,ax
    mov ds,ax
    mov es,ax
    mov ss,ax
    mov sp,0x7c00
    cld
    mov si,sp
    mov di,0x600
    mov cx,256
    rep movsw
    jmp 0:relocated
relocated:
    sti
    mov si,packet
    mov ah,0x42
    push dx
    int 0x13
    pop dx
    jc failure
    mov byte [0x7c00+84],4
    jmp 0:0x7c00
failure:
    int 0x18
    jmp failure
times 416-($-$$) db 0
packet:
    db 16,0
    dw 4,0x7c00,0
    dq 0
times 510-($-$$) db 0
    dw 0xaa55
