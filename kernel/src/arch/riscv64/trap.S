// Trap entry for the supervisor. The frame matches trap::Frame.
.equ FRAME, 272
.equ STATUS, 32 * 8
// Handlers get at least this much of the kernel stack.
.equ RESERVE, 8192

.section .text.trap, "ax"
.balign 4
.global trap_entry
trap_entry:
    csrw sscratch, t0
    // The stack is 16 MiB, so this is not zero if sp is below it or leaves
    // too little room. That means an overflow or a damaged sp.
    lla t0, __stack_bottom + RESERVE
    sub t0, sp, t0
    srli t0, t0, 24
    bnez t0, 1f
    addi sp, sp, -FRAME
    sd ra, 1 * 8(sp)
    addi ra, sp, FRAME
    j 2f
1:
    lla t0, emergency_top - FRAME
    sd ra, 1 * 8(t0)
    mv ra, sp
    mv sp, t0
2:
    sd ra, 2 * 8(sp)            // The interrupted sp
    csrr t0, sscratch
    .irp n, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    sd x\n, \n * 8(sp)
    .endr
    csrr t0, sepc
    sd t0, 0(sp)
    csrr t0, sstatus
    sd t0, STATUS(sp)
    li t0, 1 << 18              // SUM: handlers get no user access
    csrc sstatus, t0
    mv a0, sp
    csrr a1, scause
    csrr a2, stval
    call riscv64_trap
    ld t0, 0(sp)
    csrw sepc, t0
    ld t0, STATUS(sp)
    csrw sstatus, t0
    .irp n, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    ld x\n, \n * 8(sp)
    .endr
    ld sp, 2 * 8(sp)
    sret

// Outcome probe(action a0, argument a1, saved stack a2): call an action that
// may fault. The handler then resumes at probe_recover with this sp.
.global probe
probe:
    addi sp, sp, -112
    sd ra, 0(sp)
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11
    sd s\n, 8 + \n * 8(sp)
    .endr
    sd sp, 0(a2)
    mv t0, a0
    mv a0, a1
    jalr t0
    li a1, 0
.global probe_recover
probe_recover:
    ld ra, 0(sp)
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11
    ld s\n, 8 + \n * 8(sp)
    .endr
    addi sp, sp, 112
    ret

// The actions. Each may fault only at its label, so that the reported address
// can be checked.
.global probe_load
probe_load:
    ld a0, 0(a0)
    ret
.global probe_store
probe_store:
    sd a0, 0(a0)
    ret
.global probe_execute
probe_execute:
    jr a0
.global probe_illegal
probe_illegal:
    unimp
    ret
.global probe_breakpoint
probe_breakpoint:
    ebreak
    ret
.global probe_overflow
probe_overflow:
    mv t1, sp
    lla sp, __stack_bottom
    j probe_push
.global probe_push
probe_push:
    sd zero, -8(sp)
    mv sp, t1
    ret
.global probe_deadline
probe_deadline:
    csrw 0x14d, a0              // stimecmp
    ret

.section .bss.emergency, "aw", @nobits
.balign 16
    .skip 16384
emergency_top:
