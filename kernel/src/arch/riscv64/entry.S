// RISC-V boot image: one hart in S-mode, paging off, hart number in a0 and
// device tree in a1. The image starts wherever the boot loader placed it and
// continues at its link address.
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
1:
    // Until paging is on, addresses must be relative to the program counter.
    csrw sie, zero
    csrci sstatus, 2            // SIE
    lla t0, park                // Stop on a trap until there is a handler.
    csrw stvec, t0
    mv s0, a0
    mv s1, a1
    lla s2, _start              // Load address
    lla s3, paging_on
    csrr t0, satp
    bnez t0, refuse
    lla s3, misaligned
    slli t0, s2, 43             // Bits below 2 MiB
    bnez t0, refuse

    lla t0, __bss_start
    lla t1, __bss_end
2:
    sd zero, 0(t0)
    addi t0, t0, 8
    bltu t0, t1, 2b

    // Temporary tables, which paging.rs replaces with ones that restrict
    // access. Entries hold the physical address shifted right by two.
    lla t0, boot_root
    li t1, 256 * 8              // Slot 256: physical memory from address 0
    add t0, t0, t1
    li t1, 0xc7                 // Valid, read, write, accessed, dirty
    li t2, 0x40000000 >> 2
    li t3, 64                   // Gigabytes
3:
    sd t1, 0(t0)
    add t1, t1, t2
    addi t0, t0, 8
    addi t3, t3, -1
    bnez t3, 3b

    lla t0, boot_image
    srli t1, t0, 2
    ori t1, t1, 1
    lla t2, boot_root + 510 * 8 // Slot 510: the image
    sd t1, 0(t2)
    mv t1, s2
    li t2, 0x200000
    lla t3, __kernel_end
4:
    srli t4, t1, 2
    ori t4, t4, 0xcf            // Also executable
    sd t4, 0(t0)
    add t1, t1, t2
    addi t0, t0, 8
    bltu t1, t3, 4b

    // The current address has no mapping. The fetch after the switch
    // therefore traps, and execution continues at the link address.
    ld t0, enabled_address
    csrw stvec, t0
    lla t0, boot_root
    srli t0, t0, 12
    li t1, 8 << 60              // Sv39
    or t0, t0, t1
    sfence.vma
    csrw satp, t0
    // An unsupported mode leaves the register unchanged.
    lla s3, unsupported

refuse:                         // Reason in s3
    lla a2, refused
    jal print
    mv a2, s3
    jal print
    j park

// Print the string at a2 through the firmware, which keeps every register
// except a0 and a1.
print:
    lbu a3, 0(a2)
    beqz a3, 6f
    mv a0, a3
    li a7, 0x4442434e           // Debug console, write a byte
    li a6, 2
    ecall
    beqz a0, 5f
    mv a0, a3
    li a7, 1                    // The console call of older firmware
    ecall
5:
    addi a2, a2, 1
    j print
6:
    ret

.balign 4                       // stvec needs a 4-byte aligned address.
park:
    wfi
    j park

.balign 4
enabled:
    sfence.vma
    // The kernel handles traps once this hart has a record for them.
    lla t0, park
    csrw stvec, t0
    lla sp, __stack_top
    mv a0, s0
    mv a1, s1
    mv a2, s2
    call riscv64_main
    j park

// Other harts start here in the same state, with their hart::Hart in a1.
.global hart_entry
hart_entry:
    csrw sie, zero
    csrci sstatus, 2            // SIE
    mv tp, a1
    ld t0, hart_enabled_address
    csrw stvec, t0
    lla t0, KERNEL_SATP
    ld t0, 0(t0)
    sfence.vma
    csrw satp, t0
    // The fetch traps, as above. A hart without Sv39 continues here, and the
    // others go on without it.
    lla t0, park
    csrw stvec, t0
    j park

.balign 4
hart_enabled:
    sfence.vma
    ld sp, 16(tp)               // hart::Hart's lowest and room
    ld t0, 24(tp)
    add sp, sp, t0
    csrw sscratch, zero
    lla t0, trap_entry
    csrw stvec, t0
    call riscv64_hart
    j park

.balign 8
enabled_address:                // Absolute, unlike lla
    .dword enabled
hart_enabled_address:
    .dword hart_enabled
refused:
    .asciz "deados: riscv64 boot refused: "
paging_on:
    .asciz "paging is already on\r\n"
misaligned:
    .asciz "the image is not at a 2 MiB boundary\r\n"
unsupported:
    .asciz "the processor has no Sv39 paging\r\n"

.section .bss.boot_tables, "aw", @nobits
.balign 4096
boot_root:
    .skip 4096
boot_image:
    .skip 4096
