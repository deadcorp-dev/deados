// i386 __chkstk (alias _alloca_probe): EAX holds the requested size. Probe
// each page from the caller's stack top downward, then allocate the size
// and return with ESP lowered, as the MSVC x86 contract requires.
.text
.global __chkstk
.global __alloca_probe
__chkstk:
__alloca_probe:
    push ecx
    lea ecx, [esp + 8]
    cmp eax, 4096
    jb 2f
1:
    sub ecx, 4096
    test dword ptr [ecx], eax
    sub eax, 4096
    cmp eax, 4096
    jae 1b
2:
    sub ecx, eax
    test dword ptr [ecx], eax
    mov eax, esp
    mov esp, ecx
    mov ecx, [eax]
    mov eax, [eax + 4]
    push eax
    ret
