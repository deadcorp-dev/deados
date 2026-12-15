/* Copyright (c) 2026 Patrik Nilsson. AMD64 CPU entry and bootstrap
 * translation belong here; device and startup policy are Rust subsystem code. */
/* First loadable bytes describe the native 64-bit entry and permanent
 * bootstrap tables. Addresses are link-time physical offsets. */
.section .deadboot,"ax"
.code64
.ascii "DEADK001"
.quad native_entry
.quad boot_root - 0xffffffff80000000
.quad deados_mmio_tables - 0xffffffff80000000
native_entry:
    /* DeadBoot enters on an identity mapping with RDI=info, RSI=root,
     * R8=physical slide. Do not touch the previous stack after CR3. */
    cli
    cld
    mov rax, cr4
    and rax, ~((1<<7)|(1<<16)|(1<<17))
    or rax, (1<<5)|(1<<9)|(1<<10)
    mov cr4, rax
    mov ecx, 0xc0000080
    rdmsr
    or eax, 1<<11
    wrmsr
    mov rax, cr0
    and rax, ~((1<<2)|(1<<3))
    or rax, (1<<16)|(1<<1)
    mov cr0, rax
    mov cr3, rsi
    movabs rax, offset native_high
    jmp rax

.section .multiboot,"a"
.balign 8
header:
.long 0xe85250d6, 0, header_end-header
.long -(0xe85250d6 + (header_end-header))
.short 1, 1
.long 28
.long 1, 6, 8, 14, 15
.long 0
.short 5, 0
.long 20
.long 1024, 768, 32
.long 0
.short 0, 0
.long 8
header_end:

/* The image is linked at KERNEL_VMA (see linker.ld). Until paging enables
 * the image mapping, 32-bit code reaches every high symbol physically. */
.set KERNEL_VMA, 0xffffffff80000000
.section .text.boot,"ax"
.code32
.global _start
_start:
    cli
    cld
    mov ebp, eax
    mov esi, ebx
    lea edi, [__bss_start - KERNEL_VMA]
    lea ecx, [__bss_end - KERNEL_VMA]
    sub ecx, edi
    xor eax, eax
    rep stosb
    lea esp, [stack_top - KERNEL_VMA]
    mov eax, 0x80000000
    cpuid
    cmp eax, 0x80000001
    jb failed
    mov eax, 0x80000001
    cpuid
    mov eax, edx
    and eax, (1<<29)|(1<<20)
    cmp eax, (1<<29)|(1<<20)
    jne failed
    lea eax, [pdpt - KERNEL_VMA]
    or eax, 3
    /* PML4[0] is temporary, until the BSP loads its high GDT. */
    mov [pml4 - KERNEL_VMA], eax
    /* Supervisor slots shared by every user root, with the exact flags of
     * deados_paging::KERNEL_SLOT_FLAGS: the NX physical-memory window
     * (256), the NX high MMIO aperture (509) and the kernel image (511,
     * whose PDPT slot 510 maps the first physical GiB at KERNEL_VMA). */
    mov [pml4 - KERNEL_VMA + 256*8], eax
    mov dword ptr [pml4 - KERNEL_VMA + 256*8 + 4], 0x80000000
    lea eax, [deados_mmio_tables - KERNEL_VMA]
    or eax, 3
    mov [pml4 - KERNEL_VMA + 509*8], eax
    mov dword ptr [pml4 - KERNEL_VMA + 509*8 + 4], 0x80000000
    lea eax, [image_pdpt - KERNEL_VMA]
    or eax, 3
    mov [pml4 - KERNEL_VMA + 511*8], eax
    lea eax, [directories - KERNEL_VMA]
    or eax, 3
    mov [image_pdpt - KERNEL_VMA + 510*8], eax
    xor ecx, ecx
1:
    mov eax, ecx
    shl eax, 12
    add eax, offset directories - KERNEL_VMA
    or eax, 3
    mov [pdpt - KERNEL_VMA + ecx*8], eax
    inc ecx
    cmp ecx, 4
    jne 1b
    xor ecx, ecx
2:
    mov eax, ecx
    shl eax, 21
    or eax, 0x83
    mov [directories - KERNEL_VMA + ecx*8], eax
    inc ecx
    cmp ecx, 2048
    jne 2b
    lea eax, [pml4 - KERNEL_VMA]
    mov cr3, eax
    mov eax, cr4
    and eax, ~((1<<12)|(1<<16)|(1<<17))
    or eax, (1<<5)|(1<<9)|(1<<10)
    mov cr4, eax
    mov ecx, 0xc0000080
    rdmsr
    or eax, (1<<8)|(1<<11)
    wrmsr
    lgdt [gdt_pointer]
    mov eax, cr0
    and eax, ~((1<<2)|(1<<3))
    or eax, (1<<31)|(1<<16)|(1<<1)
    mov cr0, eax
    .byte 0xea
    .long start64
    .short 8
failed:
    mov dx, 0xf4
    mov eax, 0x12
    out dx, eax
3:  hlt
    jmp 3b
.code64
start64:
    movabs rax, offset start_high
    xor r8d, r8d
    jmp rax
.section .rodata.boot,"a"
.balign 8
gdt:
.quad 0, 0x00af9a000000ffff, 0x00cf92000000ffff
gdt_end:
gdt_pointer:
.short gdt_end-gdt-1
.long gdt
.section .text,"ax"
native_high:
    lea rsp, [rip + stack_top]
    lgdt [rip + native_gdt_pointer]
    push 8
    lea rax, [rip + native_cs]
    push rax
    retfq
native_gdt_pointer:
    .short gdt_end-gdt-1
    .quad gdt + KERNEL_VMA
native_cs:
    mov esi, edi
    mov ebp, 0x44414544
start_high:
    mov ax, 16
    mov ds, ax
    mov es, ax
    mov ss, ax
    xor eax, eax
    mov fs, ax
    mov gs, ax
    lea rsp, [rip + stack_top]
    mov edi, ebp
    mov esi, esi
    xor ebp, ebp
    mov rdx, r8
    fninit
    call kernel_main
    ud2
.section .bss,"aw",@nobits
.balign 4096
.global boot_root
boot_root:
pml4: .skip 4096
pdpt: .skip 4096
image_pdpt: .skip 4096
.global boot_directories
boot_directories:
directories: .skip 16384
image_directory: .skip 4096
.balign 4096
/* Allow space for the desktop owner and the first sparse address space
   to coexist while the initial process is constructed. */
stack_bottom: .skip 10485760
stack_top:
