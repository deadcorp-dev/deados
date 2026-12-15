ENTRY(_start)
/* The image runs in the top 2 GiB (-Ccode-model=kernel). The DeadBoot
 * entry and legacy Multiboot bootstrap run under identity mappings. */
KERNEL_VMA = 0xFFFFFFFF80000000;
SECTIONS {
    . = 1M;
    __kernel_physical_start = .;
    .deadboot : { KEEP(*(.deadboot)) }
    .multiboot ALIGN(8) : { KEEP(*(.multiboot)) }
    .boot ALIGN(16) : { *(.text.boot) *(.rodata.boot) }
    . = ALIGN(4K) + KERNEL_VMA;
    .text : AT(ADDR(.text) - KERNEL_VMA) { *(.text .text.*) }
    .rodata ALIGN(4K) : AT(ADDR(.rodata) - KERNEL_VMA) { *(.rodata .rodata.*) }
    .data ALIGN(4K) : AT(ADDR(.data) - KERNEL_VMA) { *(.data .data.*) *(.got .got.*) }
    .bss ALIGN(4K) (NOLOAD) : AT(ADDR(.bss) - KERNEL_VMA) {
        __bss_start = .; *(.bss .bss.*) *(COMMON) __bss_end = .;
    }
    __kernel_end = .;
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
/* High alias of the first loaded byte; the image mapping covers both parts. */
__kernel_start = __kernel_physical_start + KERNEL_VMA;
ASSERT(__kernel_end - KERNEL_VMA <= 0x40000000, "kernel exceeds the image mapping")
