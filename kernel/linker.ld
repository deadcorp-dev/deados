ENTRY(_start)
SECTIONS {
    . = 1M;
    __kernel_start = .;
    .multiboot ALIGN(8) : { KEEP(*(.multiboot)) }
    .text ALIGN(4K) : { *(.text.boot) *(.text .text.*) }
    .rodata ALIGN(4K) : { *(.rodata .rodata.*) }
    .data ALIGN(4K) : { *(.data .data.*) *(.got .got.*) }
    .bss ALIGN(4K) (NOLOAD) : {
        __bss_start = .; *(.bss .bss.*) *(COMMON) __bss_end = .;
    }
    __kernel_end = .;
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
ASSERT(__kernel_end < 0x40000000, "kernel exceeds bootstrap RAM mapping")
