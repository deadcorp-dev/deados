ENTRY(bios_main)
PHDRS { stage PT_LOAD; }
SECTIONS {
    . = 0x10000;
    .text : { KEEP(*(.text.start)) *(.text .text.*) } :stage
    .rodata : { *(.rodata .rodata.*) } :stage
    .data : { *(.data .data.*) *(.got .got.*) } :stage
    .bss (NOLOAD) : { *(.bss .bss.*) } :stage
    /DISCARD/ : { *(.eh_frame*) *(.comment) *(.note*) }
}
ASSERT(. <= 0x1f000, "BIOS loader exceeds 60 KiB")
