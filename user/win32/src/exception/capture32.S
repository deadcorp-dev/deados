// i386 CONTEXT offsets are asserted in deados-bindings. Preserve the flags
// before any arithmetic, and use an aligned scratch area for FXSAVE.
pushfd
pushad
mov ebp, esp
mov edi, [ebp + 40]
mov dword ptr [edi], 0x1002f
mov eax, [ebp + 0]
mov [edi + 156], eax // EDI
mov eax, [ebp + 4]
mov [edi + 160], eax // ESI
mov eax, [ebp + 16]
mov [edi + 164], eax // EBX
mov eax, [ebp + 20]
mov [edi + 168], eax // EDX
mov eax, [ebp + 24]
mov [edi + 172], eax // ECX
mov eax, [ebp + 28]
mov [edi + 176], eax // EAX
mov eax, [ebp + 8]
mov [edi + 180], eax // EBP
mov eax, [ebp + 36]
mov [edi + 184], eax // EIP
mov eax, [ebp + 32]
mov [edi + 192], eax // EFLAGS
lea eax, [ebp + 44]
mov [edi + 196], eax // ESP after the stdcall returns
xor eax, eax
mov ax, gs
mov [edi + 140], eax
mov ax, fs
mov [edi + 144], eax
mov ax, es
mov [edi + 148], eax
mov ax, ds
mov [edi + 152], eax
mov ax, cs
mov [edi + 188], eax
mov ax, ss
mov [edi + 200], eax
sub esp, 512
and esp, -16
fxsave [esp]
fnsave [edi + 28] // The legacy floating-point area precedes Cr0NpxState.
mov dword ptr [edi + 136], 0
fxrstor [esp]
cld
mov esi, esp
add edi, 204
mov ecx, 128
rep movsd
mov esp, ebp
popad
popfd
ret 4
