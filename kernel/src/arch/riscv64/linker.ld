ENTRY(_start)
/* The kernel runs in the top 2 GiB. The load address is only a default: boot
 * loaders may place the image at any 2 MiB boundary, and entry.S maps it from
 * there. The same offset applies to every section. */
__virtual_base = 0xffffffff80000000;
__load_base = 0x80200000;
SECTIONS {
    . = __virtual_base;
    __kernel_start = .;
    .text ALIGN(4K) : AT(ADDR(.text) - __virtual_base + __load_base) {
        KEEP(*(.text.boot)) *(.text .text.*)
    }
    .rodata ALIGN(4K) : AT(ADDR(.rodata) - __virtual_base + __load_base) {
        __rodata_start = .;
        *(.rodata .rodata.*) *(.srodata .srodata.*)
    }
    .data ALIGN(4K) : AT(ADDR(.data) - __virtual_base + __load_base) {
        __data_start = .;
        *(.data .data.*) *(.sdata .sdata.*) *(.got .got.*)
    }
    .bss ALIGN(4K) (NOLOAD) : AT(ADDR(.bss) - __virtual_base + __load_base) {
        __bss_start = .;
        *(.sbss .sbss.*) *(.bss .bss.*) *(COMMON)
        . = ALIGN(4K);
        /* Left unmapped, so that a stack overflow faults. */
        __stack_guard = .;
        . += 4K;
        /* The physical allocator is built by value, as on AMD64. trap.S
         * needs this size to be 16 MiB. */
        __stack_bottom = .;
        . += 16M;
        __stack_top = .;
        __bss_end = .;
    }
    . = ALIGN(4K);
    __kernel_end = .;
    __image_size = __kernel_end - __kernel_start;
    ASSERT(__image_size <= 0x40000000, "entry.S maps one gigabyte")
    ASSERT(__stack_top - __stack_bottom == 0x1000000, "trap.S checks for 16 MiB")
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
