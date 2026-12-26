/* RISC-V programs before riscv_pe.py turns them into PE files. */
SECTIONS
{
  /* Addresses are relative to the image, whose headers take the first page. */
  __ImageBase = 0;
  . = 0x1000;
  .text : { *(.text .text.*) }

  . = ALIGN(0x1000);
  .rdata : {
    *(.rodata .rodata.* .srodata .srodata.*)
    *(.data.rel.ro .data.rel.ro.* .got .got.plt)

    /* Sections from imports() in riscv_pe.py. A table's parts are in the order
       of their names, and an empty descriptor ends the list. */
    . = ALIGN(8);
    __import_start = .;
    *(SORT(.idata$2.*))
    . = __import_start == . ? . : . + 20;
    __import_end = .;
    . = ALIGN(8);
    *(SORT(.idata$4.*))
    *(SORT(.idata$5.*))
    *(.idata$6.*)

    . = ALIGN(4);
    __export_start = .;
    KEEP(*(.edata))
    __export_end = .;
  }

  . = ALIGN(0x1000);
  .data : { *(.data .data.* .sdata .sdata.*) }
  .bss : { *(.sbss .sbss.* .bss .bss.* COMMON) }

  /* The rest is for riscv_pe.py only. */
  . = ALIGN(0x1000);
  .rela.dyn : { *(.rela.*) }
  .dynsym : { *(.dynsym) }
  .gnu.hash : { *(.gnu.hash) }
  .hash : { *(.hash) }
  .dynstr : { *(.dynstr) }
  .dynamic : { *(.dynamic) }
  /DISCARD/ : { *(.eh_frame .eh_frame_hdr .comment .note.*) }
}
