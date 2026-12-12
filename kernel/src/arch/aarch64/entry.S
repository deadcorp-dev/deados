// QEMU virt bare-metal ELF entry. Single primary CPU, EL1, MMU off.
.section .text.boot, "ax"
.balign 4
.global _start
_start:
    msr daifset, #0xf
    mrs x0, CurrentEL
    cmp x0, #4
    b.ne 3f
    mrs x0, sctlr_el1
    tbnz x0, #0, 3f
    msr spsel, #1
    // Rust's AArch64 ABI requires FP/SIMD instructions to be permitted at EL1.
    mrs x0, cpacr_el1
    orr x0, x0, #(3 << 20)
    msr cpacr_el1, x0
    isb
    adrp x0, __bss_start
    add x0, x0, :lo12:__bss_start
    adrp x1, __bss_end
    add x1, x1, :lo12:__bss_end
1:
    cmp x0, x1
    b.hs 2f
    str xzr, [x0], #8
    b 1b
2:
    adrp x0, __stack_top
    add x0, x0, :lo12:__stack_top
    mov sp, x0
    bl arm64_main
3:
    wfe
    b 3b
