/* AMD64 AP trampoline. Inspired by LiberNT's GPL-2.0-or-later AP
 * startup at hal/halx86/smp/amd64/{apentry.S,lowstub.c}, revision
 * 8987d721ced02111ca356d3199dc5979a975d9db (Justin Miller, Ahmed ARIF).
 * DeadOS uses its existing identity-mapped bootstrap tables and Rust
 * worker entry instead of restoring an NT processor-state record. */
.section .rodata.ap,"a"
.balign 8
.code16
.global ap_start, ap_end, ap_jump32, ap_jump64, ap_pm32, ap_lm64
.global ap_gdtr, ap_gdt, ap_root, ap_stack, ap_slot, ap_entry
ap_start:
    cli
    cld
    xor ebp, ebp
    mov bp, cs
    shl ebp, 4
    mov ax, cs
    mov ds, ax
    xor ax, ax
    mov es, ax
    mov ss, ax
    /* The SIPI page is below 1 MiB; a 16-bit LGDT loads its low base. */
    lgdt [ap_gdtr_offset]
    mov eax, cr0
    and eax, ~((1<<31)|(1<<30)|(1<<29)|(1<<3)|(1<<2))
    or eax, (1<<16)|(1<<1)|1
    mov cr0, eax
    .byte 0x66, 0xea
ap_jump32:
    .long 0
    .short 24
.code32
ap_pm32:
    mov ax, 16
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov eax, cr4
    and eax, ~((1<<12)|(1<<16)|(1<<17))
    or eax, (1<<5)|(1<<9)|(1<<10)
    mov cr4, eax
    mov eax, [ebp+ap_root_offset]
    mov cr3, eax
    mov ecx, 0xc0000080
    rdmsr
    or eax, (1<<8)|(1<<11)
    wrmsr
    mov eax, cr0
    or eax, (1<<31)
    mov cr0, eax
    .byte 0xea
ap_jump64:
    .long 0
    .short 8
.code64
ap_lm64:
    mov ax, 16
    mov ds, ax
    mov es, ax
    mov ss, ax
    xor eax, eax
    mov fs, ax
    mov gs, ax
    mov rsp, [rbp+ap_stack_offset]
    mov edi, [rbp+ap_slot_offset]
    mov rax, [rbp+ap_entry_offset]
    xor ebp, ebp
    fninit
    call rax
    ud2
.balign 8
ap_root: .long 0
ap_slot: .long 0
ap_stack: .quad 0
ap_entry: .quad 0
ap_gdtr:
    .short 31
    .long 0
.balign 8
ap_gdt:
    .quad 0, 0x00af9b000000ffff, 0x00cf93000000ffff, 0x00cf9b000000ffff
ap_end:
.set ap_gdtr_offset, ap_gdtr-ap_start
.set ap_root_offset, ap_root-ap_start
.set ap_stack_offset, ap_stack-ap_start
.set ap_slot_offset, ap_slot-ap_start
.set ap_entry_offset, ap_entry-ap_start
