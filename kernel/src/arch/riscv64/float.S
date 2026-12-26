// Floating-point and vector registers of user threads, for float.rs.
.option push
.option arch, +d, +v

.global float_probe
float_probe:
    fmv.d.x f0, zero
    li a0, 1
    ret
.global vector_probe
vector_probe:
    csrr a0, vlenb
    ret

// a0: a Registers record
.global float_save
float_save:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    fsd f\n, \n * 8(a0)
    .endr
    frcsr t0
    sd t0, {fcsr}(a0)
    ret
.global float_load
float_load:
    .irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31
    fld f\n, \n * 8(a0)
    .endr
    ld t0, {fcsr}(a0)
    fscsr t0
    ret

// Stores and loads of whole registers do not depend on vl and vtype, but they
// start at vstart.
.global vector_save
vector_save:
    csrr t0, vstart
    csrr t1, vcsr
    csrr t2, vl
    csrr t3, vtype
    sd t0, {vstart}(a0)
    sd t1, {vcsr}(a0)
    sd t2, {vl}(a0)
    sd t3, {vtype}(a0)
    csrw vstart, zero
    csrr t0, vlenb
    slli t0, t0, 3
    addi a0, a0, {vectors}
    .irp n, 0, 8, 16, 24
    vs8r.v v\n, (a0)
    add a0, a0, t0
    .endr
    ret
.global vector_load
vector_load:
    csrw vstart, zero
    csrr t0, vlenb
    slli t0, t0, 3
    addi t1, a0, {vectors}
    .irp n, 0, 8, 16, 24
    vl8re64.v v\n, (t1)
    add t1, t1, t0
    .endr
    // vl was valid for vtype, so this restores the same. It clears vstart.
    ld t0, {vl}(a0)
    ld t1, {vtype}(a0)
    vsetvl zero, t0, t1
    ld t0, {vcsr}(a0)
    csrw vcsr, t0
    ld t0, {vstart}(a0)
    csrw vstart, t0
    ret
.option pop
