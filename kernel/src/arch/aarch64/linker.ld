ENTRY(_start)
SECTIONS {
    /* QEMU virt ELF boot: first 2 MiB of RAM retained for the DTB. */
    . = 0x40200000;
    __kernel_start = .;
    .text ALIGN(4K) : { KEEP(*(.text.boot)) *(.text .text.*) }
    .rodata ALIGN(4K) : { *(.rodata .rodata.*) }
    .data ALIGN(4K) : { *(.data .data.*) *(.got .got.*) }
    .bss ALIGN(4K) (NOLOAD) : {
        __bss_start = .;
        *(.bss .bss.*) *(COMMON)
        . = ALIGN(16);
        /* The physical allocator is built by value, as on AMD64. */
        . += 10M;
        __stack_top = .;
        __bss_end = .;
    }
    __kernel_end = .;
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
ASSERT(__kernel_end <= 0x44000000, "ARM64 bootstrap exceeds the minimum RAM profile")
