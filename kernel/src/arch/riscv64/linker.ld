ENTRY(_start)
/* QEMU virt starts an ELF kernel here. Boot loaders may place the image at
 * any other 2 MiB boundary, and entry.S then relocates it. */
__link_base = 0x80200000;
SECTIONS {
    . = __link_base;
    __kernel_start = .;
    .text ALIGN(4K) : { KEEP(*(.text.boot)) *(.text .text.*) }
    .rodata ALIGN(4K) : { *(.rodata .rodata.*) *(.srodata .srodata.*) }
    .rela.dyn ALIGN(8) : { __rela_start = .; *(.rela .rela.*) __rela_end = .; }
    .data ALIGN(4K) : { *(.data .data.*) *(.sdata .sdata.*) *(.got .got.*) }
    .bss ALIGN(4K) (NOLOAD) : {
        __bss_start = .;
        *(.sbss .sbss.*) *(.bss .bss.*) *(COMMON)
        . = ALIGN(16);
        /* The physical allocator is built by value, as on AMD64. */
        . += 10M;
        __stack_top = .;
        __bss_end = .;
    }
    __kernel_end = .;
    __image_size = __kernel_end - __kernel_start;
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
