// User threads for the services check, at {code} in each process. They start
// at one of the global labels, and end with status zero if all went well.
.section .rodata.services, "a"
.option push
.option arch, +m, +a, +d, +v
.balign 4

.macro service number
    li a7, \number
    ecall
.endm

.global services_start
services_start:
done:
    li t0, {shared}
    li t1, 1
    amoadd.d zero, t1, (t0)
    li a0, 0
    service {exit}
fail:
    li a0, 1
    service {exit}

// a0: rounds. The addition is safe only under the mutex.
.global counter
counter:
    mv s0, a0
    li s1, {data}
1:  li a0, {mutex}
    li a1, -1
    service {wait}
    bnez a0, fail
    ld s2, {count}(s1)
    addi s2, s2, 1
    .rept 32
    nop
    .endr
    sd s2, {count}(s1)
    li a0, {mutex}
    service {signal}
    bnez a0, fail
    addi s0, s0, -1
    bnez s0, 1b
    j done

// a0: rounds. The two threads take turns to raise the number.
.global ping
ping:
    mv s0, a0
    li s1, {data}
    li s2, 0
1:  ld t0, {turn}(s1)
    bne t0, s2, fail
    addi t0, t0, 1
    sd t0, {turn}(s1)
    li a0, {pong_event}
    service {signal}
    bnez a0, fail
    li a0, {ping_event}
    li a1, -1
    service {wait}
    bnez a0, fail
    addi s2, s2, 2
    addi s0, s0, -1
    bnez s0, 1b
    j done
.global pong
pong:
    mv s0, a0
    li s1, {data}
    li s2, 1
1:  li a0, {pong_event}
    li a1, -1
    service {wait}
    bnez a0, fail
    ld t0, {turn}(s1)
    bne t0, s2, fail
    addi t0, t0, 1
    sd t0, {turn}(s1)
    li a0, {ping_event}
    service {signal}
    bnez a0, fail
    addi s2, s2, 2
    addi s0, s0, -1
    bnez s0, 1b
    j done

// a0: a number of this thread's own. Without any service, wait for the
// reader. Interruptions must not change a register, so each has its own value.
.global spinner
spinner:
    li x5, {data}
    sd a0, {seed}(x5)
    mv x6, a0
    .irp n, 1, 2, 3, 4, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    li x\n, 0x0123456789abcd00 + \n
    add x\n, x\n, x6
    .endr
1:  ld x6, {finished}(x5)
    beqz x6, 1b
    ld x6, {seed}(x5)
    .irp n, 1, 2, 3, 4, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    li x7, 0x0123456789abcd00 + \n
    add x7, x7, x6
    bne x\n, x7, 2f
    .endr
    j done
2:  j fail

// a0: length of the file. Each part goes to memory that has not been used.
.global reader
reader:
    mv s0, a0
    li s1, 0
    li s2, {buffer}
    li s3, 0
1:  bgeu s1, s0, 3f
    mv a0, s1
    mv a1, s2
    li a2, 4096
    service {read}
    blez a0, 4f
    add s1, s1, a0
    mv t0, s2
    add s2, s2, a0
    li t2, 31
2:  lbu t1, 0(t0)
    mul s3, s3, t2
    add s3, s3, t1
    addi t0, t0, 1
    bltu t0, s2, 2b
    j 1b
3:  bne s1, s0, 4f
    li t0, {data}
    sd s3, {digest}(t0)
    fence rw, w
    li t1, 1
    sd t1, {finished}(t0)
    j done
4:  j fail

// a0: rounds. When the page is read-only, nobody may still write to it.
.global changer
changer:
    mv s0, a0
    li s1, {protected}
1:  mv a0, s1
    li a1, 0
    service {protect}
    bnez a0, 4b
    ld s2, 0(s1)
    ld s3, 64(s1)
    li t0, 300
2:  ld t1, 0(s1)
    bne t1, s2, 5f
    ld t1, 64(s1)
    bne t1, s3, 5f
    addi t0, t0, -1
    bnez t0, 2b
    mv a0, s1
    li a1, 1
    service {protect}
    bnez a0, 5f
    // Both writers must get on before the next round.
3:  service {yield}
    ld t1, 0(s1)
    beq t1, s2, 3b
    ld t1, 64(s1)
    beq t1, s3, 3b
    addi s0, s0, -1
    bnez s0, 1b
    li t0, {data}
    li t1, 1
    sd t1, {stop}(t0)
    j done
5:  j fail

// a0: offset of this thread's word in the page
.global writer
writer:
    li s1, {protected}
    add s1, s1, a0
    li s2, {data}
    li t0, 0
1:  addi t0, t0, 1
    sd t0, 0(s1)
    ld t1, {stop}(s2)
    beqz t1, 1b
    j done

// a0: pages, a1: number to add to each. Two threads use new pages together.
.global toucher
toucher:
    li s1, {demand}
    li t1, 4096
1:  ld t0, 0(s1)
    bnez t0, 5b
    addi t2, s1, 8
    amoadd.d zero, a1, (t2)
    add s1, s1, t1
    addi a0, a0, -1
    bnez a0, 1b
    j done

// a0: rounds. Nobody signals this event.
.global sleeper
sleeper:
    mv s0, a0
1:  li a0, {never}
    li a1, {pause}
    service {wait}
    li t0, 1
    bne a0, t0, 5b
    addi s0, s0, -1
    bnez s0, 1b
    j done

// a0: rounds. The kernel must notice each use of the shared page.
.global sampler
sampler:
    mv s0, a0
    li s1, {shared}
1:  ld t0, 0(s1)
    service {sample}
    li t0, 1
    bne a0, t0, 5b
    addi s0, s0, -1
    bnez s0, 1b
    j done

// a0: a small number of this thread's own, a1: zero, or rounds to go on after
// the file has been read. Such a thread sleeps in each round, and any hart can
// continue it.
.global floats
floats:
    mv s0, a0
    mv s1, a1
    li s2, {data}
    // Nothing that another thread has left may show.
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    fmv.x.d t0, f\n
    bnez t0, 3f
    .endr
    slli s3, s0, 32
    fscsr s0
    // New values each time, so that an old copy in another hart would show
1:  .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    addi t0, s3, \n
    fmv.d.x f\n, t0
    .endr
    beqz s1, 2f
    li a0, {never}
    li a1, {pause}
    service {wait}
    li t0, 1
    bne a0, t0, 3f
2:  ld s4, {finished}(s2)
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    addi t0, s3, \n
    fmv.x.d t1, f\n
    bne t0, t1, 3f
    .endr
    frcsr t0
    bne t0, s0, 3f
    addi s3, s3, 64
    beqz s4, 1b
    beqz s1, 4f
    addi s1, s1, -1
    bnez s1, 1b
4:  j done
3:  j fail

// a0: a small number of this thread's own. System calls may change vector
// registers, so there are none until the end.
.global vectors
vectors:
    mv s0, a0
    li s1, {data}
    slli s2, s0, 32
    vsetvli t0, zero, e64, m1, ta, ma
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    vredor.vs v0, v\n, v0
    .endr
    vmv.x.s t0, v0
    bnez t0, 3b
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    addi t0, s2, \n
    vmv.v.x v\n, t0
    .endr
    // An element size, length, fixed-point mode and start of its own
    andi s3, s0, 3
    slli s3, s3, 3
    andi s4, s0, 1
    addi s4, s4, 1
    vsetvl zero, s4, s3
    andi s5, s0, 7
    csrw vcsr, s5
    csrw vstart, s4
1:  ld t0, {finished}(s1)
    beqz t0, 1b
    csrr t0, vstart
    bne t0, s4, 3b
    csrr t0, vcsr
    bne t0, s5, 3b
    csrr t0, vl
    bne t0, s4, 3b
    csrr t0, vtype
    bne t0, s3, 3b
    vsetvli t0, zero, e64, m1, ta, ma
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    addi t0, s2, \n
    vmsne.vx v0, v\n, t0
    vfirst.m t0, v0
    bgez t0, 2f
    .endr
    j done
2:  j fail

.global services_end
services_end:
.option pop
