// Trap entry for the supervisor. The frame matches trap::Frame.
.equ FRAME, 272
.equ STATUS, 32 * 8
.equ SPP, 1 << 8                // The trap came from the kernel.
.equ SUM, 1 << 18               // The kernel may access user pages.
// The start of hart::Hart
.equ SCRATCH, 0
.equ LOWEST, 16
.equ ROOM, 24
.equ EMERGENCY, 32
.equ RESUME, 40

.section .text.trap, "ax"
.balign 4
.global trap_entry
trap_entry:
    // sscratch holds the hart's record while user code runs, else zero.
    csrrw tp, sscratch, tp
    bnez tp, 2f

    // From the kernel, on its current stack
    csrrw tp, sscratch, zero
    sd t0, SCRATCH(tp)
    sd t1, SCRATCH + 8(tp)
    // This is out of range if sp is outside the stack or leaves too little
    // room. That means an overflow or a damaged sp.
    ld t0, LOWEST(tp)
    ld t1, ROOM(tp)
    sub t0, sp, t0
    bgtu t0, t1, 1f
    mv t0, sp
    addi sp, sp, -FRAME
    sd tp, 4 * 8(sp)
    j 3f
1:
    mv t0, sp
    ld sp, EMERGENCY(tp)
    addi sp, sp, -FRAME
    sd tp, 4 * 8(sp)
    j 3f
2:
    // From user code, on the stack that user_run left
    sd t0, SCRATCH(tp)
    sd t1, SCRATCH + 8(tp)
    mv t0, sp
    ld sp, RESUME(tp)
    addi sp, sp, -FRAME
    csrrw t1, sscratch, zero
    sd t1, 4 * 8(sp)
3:
    sd t0, 2 * 8(sp)            // The interrupted sp
    ld t0, SCRATCH(tp)
    ld t1, SCRATCH + 8(tp)
    .irp n, 1, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    sd x\n, \n * 8(sp)
    .endr
    csrr t0, sepc
    sd t0, 0(sp)
    csrr t0, sstatus
    sd t0, STATUS(sp)
    li t0, SUM
    csrc sstatus, t0
    mv a0, sp
    csrr a1, scause
    csrr a2, stval
    call riscv64_trap

// Continue what the frame at sp describes.
restore:
    ld t0, 0(sp)
    csrw sepc, t0
    // Another thread may have changed the memory that this one reserved with
    // LR, so make its SC fail. This store changes nothing.
    .option push
    .option arch, +a
    sc.d zero, t0, 0(sp)
    .option pop
    ld t0, STATUS(sp)
    csrw sstatus, t0
    andi t0, t0, SPP
    bnez t0, 4f
    csrw sscratch, tp
4:
    .irp n, 1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    ld x\n, \n * 8(sp)
    .endr
    ld sp, 2 * 8(sp)
    sret

// user_run(frame a0): run user code until user_leave. Traps start below the
// registers saved here.
.global user_run
user_run:
    addi sp, sp, -112
    sd ra, 0(sp)
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11
    sd s\n, 8 + \n * 8(sp)
    .endr
    sd sp, RESUME(tp)
    addi sp, sp, -FRAME
    mv t0, sp
    addi t1, sp, FRAME
5:
    ld t2, 0(a0)
    sd t2, 0(t0)
    addi a0, a0, 8
    addi t0, t0, 8
    bltu t0, t1, 5b
    j restore

// Return from user_run instead of from the current trap.
.global user_leave
user_leave:
    ld sp, RESUME(tp)
    j 6f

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
6:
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
probe_overflow:                 // Bottom of the stack in a0
    mv t1, sp
    mv sp, a0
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
.global emergency_top
emergency_top:
