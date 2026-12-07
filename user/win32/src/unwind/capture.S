mov [rcx + 120], rax
mov [rcx + 128], rcx
mov [rcx + 136], rdx
mov [rcx + 144], rbx
mov [rcx + 160], rbp
mov [rcx + 168], rsi
mov [rcx + 176], rdi
mov [rcx + 184], r8
mov [rcx + 192], r9
mov [rcx + 200], r10
mov [rcx + 208], r11
mov [rcx + 216], r12
mov [rcx + 224], r13
mov [rcx + 232], r14
mov [rcx + 240], r15
lea rax, [rsp + 8]
mov [rcx + 152], rax
mov rax, [rsp]
mov [rcx + 248], rax
pushfq
pop rax
mov [rcx + 68], eax
mov ax, cs
mov [rcx + 56], ax
mov ax, ds
mov [rcx + 58], ax
mov ax, es
mov [rcx + 60], ax
mov ax, fs
mov [rcx + 62], ax
mov ax, gs
mov [rcx + 64], ax
mov ax, ss
mov [rcx + 66], ax
mov dword ptr [rcx + 48], 0x10000b
stmxcsr [rcx + 52]
fxsave64 [rcx + 256]
ret
