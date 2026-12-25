// User threads for the services check, at {code} in each process. They start
// at one of the global labels, and end with status zero if all went well.
.section .rodata.services, "a"
.option push
.option arch, +m, +a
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

.global services_end
services_end:
.option pop
