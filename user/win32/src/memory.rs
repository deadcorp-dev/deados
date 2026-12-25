//! SSE2-accelerated freestanding memory and string primitives for x86/x86-64.
//!
//! Uses explicit SSE2 vector loops inside `asm!` for bulk transfers so LLVM
//! cannot rewrite these definitions into recursive self-calls. All tiny-size
//! paths load before storing so overlapping `memmove` inputs remain exact,
//! and only use volatile XMM registers (`xmm0..xmm4`) to avoid Win64 XMM spills.
use core::ffi::{c_char, c_void};

#[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
mod x86_sse2 {
    use core::arch::asm;
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;
    use core::ffi::{c_char, c_void};

    /// Copies `0..=64` bytes safely even when `d` and `s` overlap in either
    /// direction, by loading all source lanes before writing any destination lane.
    #[inline(always)]
    unsafe fn copy_small_overlap(d: *mut u8, s: *const u8, n: usize) {
        unsafe {
            if n <= 16 {
                if n >= 8 {
                    let lo = s.cast::<u64>().read_unaligned();
                    let hi = s.add(n - 8).cast::<u64>().read_unaligned();
                    d.cast::<u64>().write_unaligned(lo);
                    d.add(n - 8).cast::<u64>().write_unaligned(hi);
                } else if n >= 4 {
                    let lo = s.cast::<u32>().read_unaligned();
                    let hi = s.add(n - 4).cast::<u32>().read_unaligned();
                    d.cast::<u32>().write_unaligned(lo);
                    d.add(n - 4).cast::<u32>().write_unaligned(hi);
                } else if n != 0 {
                    let b0 = s.read();
                    let bm = s.add(n >> 1).read();
                    let b1 = s.add(n - 1).read();
                    d.write(b0);
                    d.add(n >> 1).write(bm);
                    d.add(n - 1).write(b1);
                }
            } else if n <= 32 {
                let v0 = _mm_loadu_si128(s.cast());
                let v1 = _mm_loadu_si128(s.add(n - 16).cast());
                _mm_storeu_si128(d.cast(), v0);
                _mm_storeu_si128(d.add(n - 16).cast(), v1);
            } else {
                let v0 = _mm_loadu_si128(s.cast());
                let v1 = _mm_loadu_si128(s.add(16).cast());
                let v2 = _mm_loadu_si128(s.add(n - 32).cast());
                let v3 = _mm_loadu_si128(s.add(n - 16).cast());
                _mm_storeu_si128(d.cast(), v0);
                _mm_storeu_si128(d.add(16).cast(), v1);
                _mm_storeu_si128(d.add(n - 32).cast(), v2);
                _mm_storeu_si128(d.add(n - 16).cast(), v3);
            }
        }
    }

    #[inline(always)]
    pub(super) unsafe fn memcpy_impl(
        dst: *mut c_void,
        src: *const c_void,
        len: usize,
    ) -> *mut c_void {
        unsafe {
            let d = dst.cast::<u8>();
            let s = src.cast::<u8>();
            if len <= 64 {
                copy_small_overlap(d, s, len);
                return dst;
            }
            let head = _mm_loadu_si128(s.cast());
            _mm_storeu_si128(d.cast(), head);

            let adv = 16 - (d.addr() & 15);
            let dp = d.add(adv);
            let sp = s.add(adv);
            let rem = len - adv;
            if rem >= 64 {
                let count = rem >> 6;
                asm!(
                    "2:",
                    "movdqu xmm0, [{s}]",
                    "movdqu xmm1, [{s} + 16]",
                    "movdqu xmm2, [{s} + 32]",
                    "movdqu xmm3, [{s} + 48]",
                    "movdqa [{d}], xmm0",
                    "movdqa [{d} + 16], xmm1",
                    "movdqa [{d} + 32], xmm2",
                    "movdqa [{d} + 48], xmm3",
                    "add {s}, 64",
                    "add {d}, 64",
                    "dec {c}",
                    "jnz 2b",
                    s = inout(reg) sp => _,
                    d = inout(reg) dp => _,
                    c = inout(reg) count => _,
                    out("xmm0") _,
                    out("xmm1") _,
                    out("xmm2") _,
                    out("xmm3") _,
                    options(nostack),
                );
            }
            let tail0 = _mm_loadu_si128(s.add(len - 64).cast());
            let tail1 = _mm_loadu_si128(s.add(len - 48).cast());
            let tail2 = _mm_loadu_si128(s.add(len - 32).cast());
            let tail3 = _mm_loadu_si128(s.add(len - 16).cast());
            _mm_storeu_si128(d.add(len - 64).cast(), tail0);
            _mm_storeu_si128(d.add(len - 48).cast(), tail1);
            _mm_storeu_si128(d.add(len - 32).cast(), tail2);
            _mm_storeu_si128(d.add(len - 16).cast(), tail3);
            dst
        }
    }

    #[inline(never)]
    unsafe extern "C" fn memmove_large(
        dst: *mut c_void,
        src: *const c_void,
        len: usize,
    ) -> *mut c_void {
        unsafe {
            let d = dst.cast::<u8>();
            let s = src.cast::<u8>();
            let forward_dist = d.addr().wrapping_sub(s.addr());
            if forward_dist == 0 {
                return dst;
            }
            if forward_dist >= len {
                if s.addr().wrapping_sub(d.addr()) >= len {
                    return memcpy_impl(dst, src, len);
                }
                let mut dp = d;
                let mut sp = s;
                let mut rem = len;
                let last16 = _mm_loadu_si128(s.add(len - 16).cast());
                let count64 = rem >> 6;
                if count64 != 0 {
                    asm!(
                        "2:",
                        "movdqu xmm0, [{s}]",
                        "movdqu xmm1, [{s} + 16]",
                        "movdqu xmm2, [{s} + 32]",
                        "movdqu xmm3, [{s} + 48]",
                        "movdqu [{d}], xmm0",
                        "movdqu [{d} + 16], xmm1",
                        "movdqu [{d} + 32], xmm2",
                        "movdqu [{d} + 48], xmm3",
                        "add {s}, 64",
                        "add {d}, 64",
                        "dec {c}",
                        "jnz 2b",
                        s = inout(reg) sp,
                        d = inout(reg) dp,
                        c = inout(reg) count64 => _,
                        out("xmm0") _,
                        out("xmm1") _,
                        out("xmm2") _,
                        out("xmm3") _,
                        options(nostack),
                    );
                    rem &= 63;
                }
                while rem >= 16 {
                    let v = _mm_loadu_si128(sp.cast());
                    _mm_storeu_si128(dp.cast(), v);
                    sp = sp.add(16);
                    dp = dp.add(16);
                    rem -= 16;
                }
                _mm_storeu_si128(d.add(len - 16).cast(), last16);
                return dst;
            }
            let first16 = _mm_loadu_si128(s.cast());
            let mut de = d.add(len);
            let mut se = s.add(len);
            let mut rem = len;
            if forward_dist >= 16 {
                let tail = _mm_loadu_si128(se.sub(16).cast());
                _mm_storeu_si128(de.sub(16).cast(), tail);
                let trim = de.addr() & 15;
                let back = if trim == 0 { 16 } else { trim };
                de = de.sub(back);
                se = se.sub(back);
                rem -= back;
                let count64 = rem >> 6;
                if count64 != 0 {
                    asm!(
                        "2:",
                        "sub {s}, 64",
                        "sub {d}, 64",
                        "movdqu xmm0, [{s} + 48]",
                        "movdqu xmm1, [{s} + 32]",
                        "movdqu xmm2, [{s} + 16]",
                        "movdqu xmm3, [{s}]",
                        "movdqa [{d} + 48], xmm0",
                        "movdqa [{d} + 32], xmm1",
                        "movdqa [{d} + 16], xmm2",
                        "movdqa [{d}], xmm3",
                        "dec {c}",
                        "jnz 2b",
                        s = inout(reg) se,
                        d = inout(reg) de,
                        c = inout(reg) count64 => _,
                        out("xmm0") _,
                        out("xmm1") _,
                        out("xmm2") _,
                        out("xmm3") _,
                        options(nostack),
                    );
                    rem &= 63;
                }
            } else {
                let count64 = rem >> 6;
                if count64 != 0 {
                    asm!(
                        "2:",
                        "sub {s}, 64",
                        "sub {d}, 64",
                        "movdqu xmm0, [{s} + 48]",
                        "movdqu xmm1, [{s} + 32]",
                        "movdqu xmm2, [{s} + 16]",
                        "movdqu xmm3, [{s}]",
                        "movdqu [{d} + 48], xmm0",
                        "movdqu [{d} + 32], xmm1",
                        "movdqu [{d} + 16], xmm2",
                        "movdqu [{d}], xmm3",
                        "dec {c}",
                        "jnz 2b",
                        s = inout(reg) se,
                        d = inout(reg) de,
                        c = inout(reg) count64 => _,
                        out("xmm0") _,
                        out("xmm1") _,
                        out("xmm2") _,
                        out("xmm3") _,
                        options(nostack),
                    );
                    rem &= 63;
                }
            }
            while rem >= 16 {
                se = se.sub(16);
                de = de.sub(16);
                let v = _mm_loadu_si128(se.cast());
                _mm_storeu_si128(de.cast(), v);
                rem -= 16;
            }
            _mm_storeu_si128(d.cast(), first16);
            dst
        }
    }

    #[inline(always)]
    pub(super) unsafe fn memmove_impl(
        dst: *mut c_void,
        src: *const c_void,
        len: usize,
    ) -> *mut c_void {
        unsafe {
            if len <= 64 {
                copy_small_overlap(dst.cast::<u8>(), src.cast::<u8>(), len);
                return dst;
            }
            memmove_large(dst, src, len)
        }
    }

    #[inline(always)]
    pub(super) unsafe fn memset_impl(dst: *mut c_void, value: i32, len: usize) -> *mut c_void {
        unsafe {
            let d = dst.cast::<u8>();
            let byte = value as u8;
            let fill64 = (byte as u64).wrapping_mul(0x0101_0101_0101_0101);
            if len <= 16 {
                if len >= 8 {
                    d.cast::<u64>().write_unaligned(fill64);
                    d.add(len - 8).cast::<u64>().write_unaligned(fill64);
                } else if len >= 4 {
                    let fill32 = fill64 as u32;
                    d.cast::<u32>().write_unaligned(fill32);
                    d.add(len - 4).cast::<u32>().write_unaligned(fill32);
                } else if len != 0 {
                    d.write(byte);
                    d.add(len >> 1).write(byte);
                    d.add(len - 1).write(byte);
                }
                return dst;
            }
            let v = _mm_set1_epi8(byte as i8);
            if len <= 32 {
                _mm_storeu_si128(d.cast(), v);
                _mm_storeu_si128(d.add(len - 16).cast(), v);
                return dst;
            }
            if len <= 64 {
                _mm_storeu_si128(d.cast(), v);
                _mm_storeu_si128(d.add(16).cast(), v);
                _mm_storeu_si128(d.add(len - 32).cast(), v);
                _mm_storeu_si128(d.add(len - 16).cast(), v);
                return dst;
            }
            _mm_storeu_si128(d.cast(), v);
            let adv = 16 - (d.addr() & 15);
            let dp = d.add(adv);
            let rem = len - adv;
            if rem >= 64 {
                let count = rem >> 6;
                asm!(
                    "2:",
                    "movdqa [{d}], {v}",
                    "movdqa [{d} + 16], {v}",
                    "movdqa [{d} + 32], {v}",
                    "movdqa [{d} + 48], {v}",
                    "add {d}, 64",
                    "dec {c}",
                    "jnz 2b",
                    d = inout(reg) dp => _,
                    c = inout(reg) count => _,
                    v = in(xmm_reg) v,
                    options(nostack),
                );
            }
            _mm_storeu_si128(d.add(len - 64).cast(), v);
            _mm_storeu_si128(d.add(len - 48).cast(), v);
            _mm_storeu_si128(d.add(len - 32).cast(), v);
            _mm_storeu_si128(d.add(len - 16).cast(), v);
            dst
        }
    }

    #[inline(always)]
    pub(super) unsafe fn memcmp_impl(
        first: *const c_void,
        second: *const c_void,
        len: usize,
    ) -> i32 {
        unsafe {
            let mut a = first.cast::<u8>();
            let mut b = second.cast::<u8>();
            if len >= 16 {
                let mut rem = len;
                while rem >= 64 {
                    let c0 = _mm_cmpeq_epi8(_mm_loadu_si128(a.cast()), _mm_loadu_si128(b.cast()));
                    let c1 = _mm_cmpeq_epi8(
                        _mm_loadu_si128(a.add(16).cast()),
                        _mm_loadu_si128(b.add(16).cast()),
                    );
                    let c2 = _mm_cmpeq_epi8(
                        _mm_loadu_si128(a.add(32).cast()),
                        _mm_loadu_si128(b.add(32).cast()),
                    );
                    let c3 = _mm_cmpeq_epi8(
                        _mm_loadu_si128(a.add(48).cast()),
                        _mm_loadu_si128(b.add(48).cast()),
                    );
                    let all = _mm_and_si128(_mm_and_si128(c0, c1), _mm_and_si128(c2, c3));
                    if _mm_movemask_epi8(all) != 0xffff {
                        for off in [0usize, 16, 32, 48] {
                            let m = _mm_movemask_epi8(_mm_cmpeq_epi8(
                                _mm_loadu_si128(a.add(off).cast()),
                                _mm_loadu_si128(b.add(off).cast()),
                            ));
                            let diff = (!m) & 0xffff;
                            if diff != 0 {
                                let i = off + diff.trailing_zeros() as usize;
                                return i32::from(a.add(i).read()) - i32::from(b.add(i).read());
                            }
                        }
                    }
                    a = a.add(64);
                    b = b.add(64);
                    rem -= 64;
                }
                while rem >= 16 {
                    let m = _mm_movemask_epi8(_mm_cmpeq_epi8(
                        _mm_loadu_si128(a.cast()),
                        _mm_loadu_si128(b.cast()),
                    ));
                    let diff = (!m) & 0xffff;
                    if diff != 0 {
                        let i = diff.trailing_zeros() as usize;
                        return i32::from(a.add(i).read()) - i32::from(b.add(i).read());
                    }
                    a = a.add(16);
                    b = b.add(16);
                    rem -= 16;
                }
                if rem != 0 {
                    let a_tail = first.cast::<u8>().add(len - 16);
                    let b_tail = second.cast::<u8>().add(len - 16);
                    let m = _mm_movemask_epi8(_mm_cmpeq_epi8(
                        _mm_loadu_si128(a_tail.cast()),
                        _mm_loadu_si128(b_tail.cast()),
                    ));
                    let diff = (!m) & 0xffff;
                    if diff != 0 {
                        let i = diff.trailing_zeros() as usize;
                        return i32::from(a_tail.add(i).read()) - i32::from(b_tail.add(i).read());
                    }
                }
                return 0;
            }
            if len >= 8 {
                let va = a.cast::<u64>().read_unaligned();
                let vb = b.cast::<u64>().read_unaligned();
                if va != vb {
                    let i = ((va ^ vb).trailing_zeros() >> 3) as usize;
                    return i32::from(a.add(i).read()) - i32::from(b.add(i).read());
                }
                let va = a.add(len - 8).cast::<u64>().read_unaligned();
                let vb = b.add(len - 8).cast::<u64>().read_unaligned();
                if va != vb {
                    let i = len - 8 + ((va ^ vb).trailing_zeros() >> 3) as usize;
                    return i32::from(a.add(i).read()) - i32::from(b.add(i).read());
                }
                return 0;
            }
            if len >= 4 {
                let va = a.cast::<u32>().read_unaligned();
                let vb = b.cast::<u32>().read_unaligned();
                if va != vb {
                    let i = ((va ^ vb).trailing_zeros() >> 3) as usize;
                    return i32::from(a.add(i).read()) - i32::from(b.add(i).read());
                }
                let va = a.add(len - 4).cast::<u32>().read_unaligned();
                let vb = b.add(len - 4).cast::<u32>().read_unaligned();
                if va != vb {
                    let i = len - 4 + ((va ^ vb).trailing_zeros() >> 3) as usize;
                    return i32::from(a.add(i).read()) - i32::from(b.add(i).read());
                }
                return 0;
            }
            for i in 0..len {
                let x = a.add(i).read();
                let y = b.add(i).read();
                if x != y {
                    return i32::from(x) - i32::from(y);
                }
            }
            0
        }
    }

    #[inline(always)]
    pub(super) unsafe fn strlen_impl(text: *const c_char) -> usize {
        unsafe {
            let start = text.addr();
            let offset = (start & 15) as u32;
            let aligned = start & !15;
            let result: usize;
            let _mask: usize;
            // Aligned 16B and 64B reads never cross a 4 KiB hardware page boundary.
            asm!(
                "pxor xmm0, xmm0",
                "movdqa xmm1, [{p}]",
                "pcmpeqb xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "shr {m:e}, cl",
                "test {m:e}, {m:e}",
                "jnz 5f",
                "2:",
                "add {p}, 16",
                "test {p:e}, 48",
                "jz 3f",
                "movdqa xmm1, [{p}]",
                "pcmpeqb xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jz 2b",
                "jmp 4f",
                "3:",
                "movdqa xmm1, [{p}]",
                "movdqa xmm2, [{p} + 16]",
                "movdqa xmm3, [{p} + 32]",
                "movdqa xmm4, [{p} + 48]",
                "pminub xmm1, xmm2",
                "pminub xmm3, xmm4",
                "pminub xmm1, xmm3",
                "pcmpeqb xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jnz 6f",
                "add {p}, 64",
                "jmp 3b",
                "6:",
                "movdqa xmm1, [{p}]",
                "pcmpeqb xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jnz 4f",
                "add {p}, 16",
                "movdqa xmm1, [{p}]",
                "pcmpeqb xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jnz 4f",
                "add {p}, 16",
                "movdqa xmm1, [{p}]",
                "pcmpeqb xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jnz 4f",
                "add {p}, 16",
                "movdqa xmm1, [{p}]",
                "pcmpeqb xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "4:",
                "bsf {m:e}, {m:e}",
                "sub {p}, {s}",
                "add {p}, {m}",
                "jmp 7f",
                "5:",
                "bsf {p:e}, {m:e}",
                "7:",
                p = inout(reg) aligned => result,
                s = in(reg) start,
                in("ecx") offset,
                m = out(reg) _mask,
                out("xmm0") _,
                out("xmm1") _,
                out("xmm2") _,
                out("xmm3") _,
                out("xmm4") _,
                options(pure, readonly, nostack),
            );
            result
        }
    }

    #[inline(always)]
    pub(super) unsafe fn wcslen_impl(text: *const u16) -> usize {
        unsafe {
            let start = text.addr();
            if start & 1 != 0 {
                let mut n = 0;
                while text.add(n).read_unaligned() != 0 {
                    n += 1;
                }
                return n;
            }
            let offset = (start & 15) as u32;
            let aligned = start & !15;
            let bytes: usize;
            let _mask: usize;
            asm!(
                "pxor xmm0, xmm0",
                "movdqa xmm1, [{p}]",
                "pcmpeqw xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "shr {m:e}, cl",
                "test {m:e}, {m:e}",
                "jnz 5f",
                "2:",
                "add {p}, 16",
                "test {p:e}, 48",
                "jz 3f",
                "movdqa xmm1, [{p}]",
                "pcmpeqw xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jz 2b",
                "jmp 4f",
                "3:",
                "movdqa xmm1, [{p}]",
                "movdqa xmm2, [{p} + 16]",
                "movdqa xmm3, [{p} + 32]",
                "movdqa xmm4, [{p} + 48]",
                "pcmpeqw xmm1, xmm0",
                "pcmpeqw xmm2, xmm0",
                "pcmpeqw xmm3, xmm0",
                "pcmpeqw xmm4, xmm0",
                "por xmm1, xmm2",
                "por xmm3, xmm4",
                "por xmm1, xmm3",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jnz 6f",
                "add {p}, 64",
                "jmp 3b",
                "6:",
                "movdqa xmm1, [{p}]",
                "pcmpeqw xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jnz 4f",
                "add {p}, 16",
                "movdqa xmm1, [{p}]",
                "pcmpeqw xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jnz 4f",
                "add {p}, 16",
                "movdqa xmm1, [{p}]",
                "pcmpeqw xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "test {m:e}, {m:e}",
                "jnz 4f",
                "add {p}, 16",
                "movdqa xmm1, [{p}]",
                "pcmpeqw xmm1, xmm0",
                "pmovmskb {m:e}, xmm1",
                "4:",
                "bsf {m:e}, {m:e}",
                "sub {p}, {s}",
                "add {p}, {m}",
                "jmp 7f",
                "5:",
                "bsf {p:e}, {m:e}",
                "7:",
                p = inout(reg) aligned => bytes,
                s = in(reg) start,
                in("ecx") offset,
                m = out(reg) _mask,
                out("xmm0") _,
                out("xmm1") _,
                out("xmm2") _,
                out("xmm3") _,
                out("xmm4") _,
                options(pure, readonly, nostack),
            );
            bytes >> 1
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(
    destination: *mut c_void,
    source: *const c_void,
    length: usize,
) -> *mut c_void {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    unsafe {
        x86_sse2::memcpy_impl(destination, source, length)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        for index in 0..length {
            unsafe {
                destination
                    .cast::<u8>()
                    .add(index)
                    .write_volatile(source.cast::<u8>().add(index).read_volatile());
            }
        }
        destination
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(
    destination: *mut c_void,
    source: *const c_void,
    length: usize,
) -> *mut c_void {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    unsafe {
        x86_sse2::memmove_impl(destination, source, length)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        if (destination as usize) > (source as usize) {
            for index in (0..length).rev() {
                unsafe {
                    destination
                        .cast::<u8>()
                        .add(index)
                        .write_volatile(source.cast::<u8>().add(index).read_volatile());
                }
            }
        } else {
            for index in 0..length {
                unsafe {
                    destination
                        .cast::<u8>()
                        .add(index)
                        .write_volatile(source.cast::<u8>().add(index).read_volatile());
                }
            }
        }
        destination
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcslen(text: *const u16) -> usize {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    unsafe {
        x86_sse2::wcslen_impl(text)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        let mut count = 0;
        while unsafe { text.add(count).read_volatile() } != 0 {
            count += 1;
        }
        count
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strlen(text: *const c_char) -> usize {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    unsafe {
        x86_sse2::strlen_impl(text)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        let mut count = 0;
        while unsafe { text.add(count).read_volatile() } != 0 {
            count += 1;
        }
        count
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(
    destination: *mut c_void,
    value: i32,
    length: usize,
) -> *mut c_void {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    unsafe {
        x86_sse2::memset_impl(destination, value, length)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        for index in 0..length {
            unsafe {
                destination
                    .cast::<u8>()
                    .add(index)
                    .write_volatile(value as u8);
            }
        }
        destination
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(
    first: *const c_void,
    second: *const c_void,
    length: usize,
) -> i32 {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    unsafe {
        x86_sse2::memcmp_impl(first, second, length)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        let first = first.cast::<u8>();
        let second = second.cast::<u8>();
        for index in 0..length {
            let a = unsafe { first.add(index).read_volatile() };
            let b = unsafe { second.add(index).read_volatile() };
            if a != b {
                return i32::from(a) - i32::from(b);
            }
        }
        0
    }
}
