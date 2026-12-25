// RISC-V boot image: one hart in S-mode, paging off, hart number in a0 and
// device tree in a1. The image runs wherever the boot loader placed it.
.section .text.boot, "ax"
.balign 4
.global _start
_start:
    // Boot image header, version 0.2, as U-Boot's booti expects it. The first
    // field is executable and must stay one uncompressed instruction.
    .option push
    .option norvc
    j 1f
    .option pop
    .balign 8
    .dword 0x200000             // Load offset from the start of RAM
    .dword __image_size         // Includes the BSS and the stack
    .dword 0                    // Little-endian
    .word 2                     // Header version
    .word 0
    .dword 0
    .ascii "RISCV\0\0\0"
    .ascii "RSC\x05"
    .word 0
    // The address the linker assumed for _start. It is an absolute symbol,
    // so it is not relocated itself.
link_base:
    .dword __link_base
1:
    csrw sie, zero
    csrci sstatus, 2            // SIE
    lla t0, park                // Stop on a trap until there is a handler.
    csrw stvec, t0
    csrr t0, satp
    bnez t0, park

    lla t0, __bss_start
    lla t1, __bss_end
2:
    bgeu t0, t1, 3f
    sd zero, 0(t0)
    addi t0, t0, 8
    j 2b
3:
    // Pointers stored in data hold link addresses. Code is PC-relative.
    lla t0, _start
    ld t1, link_base
    sub t1, t0, t1              // Distance moved
    lla t2, __rela_start
    lla t3, __rela_end
    li t4, 3                    // R_RISCV_RELATIVE
4:
    bgeu t2, t3, 5f
    ld t5, 8(t2)
    bne t5, t4, park
    ld t5, 0(t2)
    ld t6, 16(t2)
    add t5, t5, t1
    add t6, t6, t1
    sd t6, 0(t5)
    addi t2, t2, 24
    j 4b
5:
    lla sp, __stack_top
    call riscv64_main

.balign 4                       // stvec needs a 4-byte aligned address.
.global park
park:
    wfi
    j park
