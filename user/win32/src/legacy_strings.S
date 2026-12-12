// Scan or copy one width at a time. Read the unit at the last index before
// replacing it with NUL. A read or write fault preserves earlier stores and
// leaves the rest of the destination alone.
.macro access_string output, input, index, last, value, low, width, stride
.Lnext\@:
    movzx \value, \width ptr [\input + \index * \stride]
    cmp \index, \last
    jne .Lstore\@
    xor \value, \value
.Lstore\@:
    test \output, \output
    jz .Lcheck\@
    mov \width ptr [\output + \index * \stride], \low
.Lcheck\@:
    test \value, \value
    jz .Lreturn
    inc \index
    jmp .Lnext\@
.endm

.text
.global {transfer}
.global {begin}
.global {end}
.global {failure}

.if {bits} == 64
.seh_proc {transfer}
{transfer}:
    sub rsp, 8
    .seh_stackalloc 8
    .seh_handler {handler}, @except
    .seh_endprologue

    xor eax, eax
    cmp r9d, 1
{begin}:
    jne .Lwide
    access_string rcx, rdx, rax, r8, r10d, r10b, byte, 1
.Lwide:
    access_string rcx, rdx, rax, r8, r10d, r10w, word, 2
{end}:
{failure}:
    mov rax, -1
.Lreturn:
    add rsp, 8
    ret
.seh_endproc
.else
{transfer}:
    push ebp
    mov ebp, esp
    push esi
    push edi
    mov eax, offset {handler}
    push eax
    push fs:[0]
    mov fs:[0], esp

    mov edi, [ebp + 8]
    mov esi, [ebp + 12]
    mov ecx, [ebp + 16]
    xor eax, eax
    cmp dword ptr [ebp + 20], 1
{begin}:
    jne .Lwide
    access_string edi, esi, eax, ecx, edx, dl, byte, 1
.Lwide:
    access_string edi, esi, eax, ecx, edx, dx, word, 2
{end}:
{failure}:
    mov eax, -1
.Lreturn:
    pop ecx
    mov fs:[0], ecx
    add esp, 4
    pop edi
    pop esi
    pop ebp
    ret
.endif

.purgem access_string
