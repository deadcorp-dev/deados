//! Single-byte C strings and Windows UTF-16 strings. The caller supplies
//! readable NUL-terminated inputs (or the explicit bound) and writable output.
use super::stdlib::errno;
use core::ptr;

#[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
#[cold]
#[inline(never)]
unsafe fn memchr_hit64(p: *const u8, target: u8) -> *mut u8 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    unsafe {
        let needle = _mm_set1_epi8(target as i8);
        for off in [0usize, 16, 32, 48] {
            let k = _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_loadu_si128(p.add(off).cast()), needle));
            if k != 0 {
                return p.add(off + k.trailing_zeros() as usize).cast_mut();
            }
        }
    }
    ptr::null_mut()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn memchr(s: *const u8, c: i32, n: usize) -> *mut u8 {
    let target = c as u8;
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        #[cfg(target_arch = "x86")]
        use core::arch::x86::*;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64::*;

        let mut p = s;
        let mut rem = n;
        if rem >= 16 {
            unsafe {
                let needle = _mm_set1_epi8(target as i8);
                while rem >= 64 {
                    let m0 = _mm_cmpeq_epi8(_mm_loadu_si128(p.cast()), needle);
                    let m1 = _mm_cmpeq_epi8(_mm_loadu_si128(p.add(16).cast()), needle);
                    let m2 = _mm_cmpeq_epi8(_mm_loadu_si128(p.add(32).cast()), needle);
                    let m3 = _mm_cmpeq_epi8(_mm_loadu_si128(p.add(48).cast()), needle);
                    let any = _mm_or_si128(_mm_or_si128(m0, m1), _mm_or_si128(m2, m3));
                    if _mm_movemask_epi8(any) != 0 {
                        return memchr_hit64(p, target);
                    }
                    p = p.add(64);
                    rem -= 64;
                }
                while rem >= 16 {
                    let k = _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_loadu_si128(p.cast()), needle));
                    if k != 0 {
                        return p.add(k.trailing_zeros() as usize).cast_mut();
                    }
                    p = p.add(16);
                    rem -= 16;
                }
                if rem != 0 {
                    let tail = s.add(n - 16);
                    let k =
                        _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_loadu_si128(tail.cast()), needle));
                    if k != 0 {
                        return tail.add(k.trailing_zeros() as usize).cast_mut();
                    }
                }
            }
            return ptr::null_mut();
        }
        for i in 0..rem {
            unsafe {
                let q = p.add(i);
                if *q == target {
                    return q.cast_mut();
                }
            }
        }
        return ptr::null_mut();
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        for i in 0..n {
            unsafe {
                let p = s.add(i);
                if *p == target {
                    return p.cast_mut();
                }
            }
        }
        ptr::null_mut()
    }
}

/// Page-safe bounded length scan: stops at the first NUL byte or `limit`
/// without reading across a 4 KiB page boundary past NUL.
#[inline(always)]
unsafe fn strnlen_bounded(s: *const u8, limit: usize) -> usize {
    if limit == 0 {
        return 0;
    }
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        #[cfg(target_arch = "x86")]
        use core::arch::x86::*;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64::*;

        unsafe {
            let zero = _mm_setzero_si128();
            let mis = (s as usize) & 15;
            let aligned = (s as usize & !15) as *const u8;
            let v = _mm_load_si128(aligned.cast());
            let mask = (_mm_movemask_epi8(_mm_cmpeq_epi8(v, zero)) as u32) >> mis;
            let first_chunk = 16 - mis;
            if mask != 0 {
                return (mask.trailing_zeros() as usize).min(limit);
            }
            if limit <= first_chunk {
                return limit;
            }
            let mut p = aligned.add(16);
            let mut done = first_chunk;
            while done < limit {
                let v = _mm_load_si128(p.cast());
                let mask = _mm_movemask_epi8(_mm_cmpeq_epi8(v, zero)) as u32;
                if mask != 0 {
                    return (done + mask.trailing_zeros() as usize).min(limit);
                }
                p = p.add(16);
                done += 16;
            }
            limit
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        let mut i = 0;
        while i < limit && unsafe { *s.add(i) } != 0 {
            i += 1;
        }
        i
    }
}

unsafe fn compare<T: Copy + Into<u32>>(a: *const T, b: *const T, n: usize, fold: bool) -> i32 {
    let read = |p: *const T, i| {
        let v = unsafe { (*p.add(i)).into() };
        if fold && v <= 127 {
            (v as u8).to_ascii_lowercase() as i32
        } else {
            v as i32
        }
    };
    for i in 0..n {
        let (x, y) = (read(a, i), read(b, i));
        if x == 0 || x != y {
            return x - y;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strcpy(dst: *mut u8, s: *const u8) -> *mut u8 {
    unsafe {
        let len = crate::strlen(s.cast()) + 1;
        crate::memcpy(dst.cast(), s.cast(), len);
    }
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcscpy(dst: *mut u16, s: *const u16) -> *mut u16 {
    unsafe {
        let units = crate::wcslen(s) + 1;
        crate::memcpy(dst.cast(), s.cast(), units * 2);
    }
    dst
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strcmp(mut a: *const u8, mut b: *const u8) -> i32 {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        #[cfg(target_arch = "x86")]
        use core::arch::x86::*;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64::*;

        unsafe {
            let zero = _mm_setzero_si128();
            loop {
                if ((a as usize) & 0xfff) <= 0xff0 && ((b as usize) & 0xfff) <= 0xff0 {
                    let va = _mm_loadu_si128(a.cast());
                    let vb = _mm_loadu_si128(b.cast());
                    let eq = _mm_cmpeq_epi8(va, vb);
                    let nz = _mm_cmpeq_epi8(va, zero);
                    let stop = _mm_movemask_epi8(_mm_andnot_si128(nz, eq)) ^ 0xffff;
                    if stop != 0 {
                        let idx = stop.trailing_zeros() as usize;
                        return (*a.add(idx) as i32) - (*b.add(idx) as i32);
                    }
                    a = a.add(16);
                    b = b.add(16);
                } else {
                    let ca = *a;
                    let cb = *b;
                    if ca == 0 || ca != cb {
                        return (ca as i32) - (cb as i32);
                    }
                    a = a.add(1);
                    b = b.add(1);
                }
            }
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    unsafe {
        compare(a, b, usize::MAX, false)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strncmp(mut a: *const u8, mut b: *const u8, mut n: usize) -> i32 {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        #[cfg(target_arch = "x86")]
        use core::arch::x86::*;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64::*;

        unsafe {
            let zero = _mm_setzero_si128();
            while n > 0 {
                if n >= 16 && ((a as usize) & 0xfff) <= 0xff0 && ((b as usize) & 0xfff) <= 0xff0 {
                    let va = _mm_loadu_si128(a.cast());
                    let vb = _mm_loadu_si128(b.cast());
                    let eq = _mm_cmpeq_epi8(va, vb);
                    let nz = _mm_cmpeq_epi8(va, zero);
                    let stop = _mm_movemask_epi8(_mm_andnot_si128(nz, eq)) ^ 0xffff;
                    if stop != 0 {
                        let idx = stop.trailing_zeros() as usize;
                        return (*a.add(idx) as i32) - (*b.add(idx) as i32);
                    }
                    a = a.add(16);
                    b = b.add(16);
                    n -= 16;
                } else {
                    let ca = *a;
                    let cb = *b;
                    if ca == 0 || ca != cb {
                        return (ca as i32) - (cb as i32);
                    }
                    a = a.add(1);
                    b = b.add(1);
                    n -= 1;
                }
            }
            0
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    unsafe {
        compare(a, b, n, false)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcscmp(mut a: *const u16, mut b: *const u16) -> i32 {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        #[cfg(target_arch = "x86")]
        use core::arch::x86::*;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64::*;

        unsafe {
            let zero = _mm_setzero_si128();
            loop {
                if ((a as usize) & 0xfff) <= 0xff0 && ((b as usize) & 0xfff) <= 0xff0 {
                    let va = _mm_loadu_si128(a.cast());
                    let vb = _mm_loadu_si128(b.cast());
                    let eq = _mm_cmpeq_epi16(va, vb);
                    let nz = _mm_cmpeq_epi16(va, zero);
                    let stop = _mm_movemask_epi8(_mm_andnot_si128(nz, eq)) ^ 0xffff;
                    if stop != 0 {
                        let idx = (stop.trailing_zeros() >> 1) as usize;
                        return (*a.add(idx) as i32) - (*b.add(idx) as i32);
                    }
                    a = a.add(8);
                    b = b.add(8);
                } else {
                    let ca = *a;
                    let cb = *b;
                    if ca == 0 || ca != cb {
                        return (ca as i32) - (cb as i32);
                    }
                    a = a.add(1);
                    b = b.add(1);
                }
            }
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    unsafe {
        compare(a, b, usize::MAX, false)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcsncmp(mut a: *const u16, mut b: *const u16, mut n: usize) -> i32 {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        #[cfg(target_arch = "x86")]
        use core::arch::x86::*;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64::*;

        unsafe {
            let zero = _mm_setzero_si128();
            while n > 0 {
                if n >= 8 && ((a as usize) & 0xfff) <= 0xff0 && ((b as usize) & 0xfff) <= 0xff0 {
                    let va = _mm_loadu_si128(a.cast());
                    let vb = _mm_loadu_si128(b.cast());
                    let eq = _mm_cmpeq_epi16(va, vb);
                    let nz = _mm_cmpeq_epi16(va, zero);
                    let stop = _mm_movemask_epi8(_mm_andnot_si128(nz, eq)) ^ 0xffff;
                    if stop != 0 {
                        let idx = (stop.trailing_zeros() >> 1) as usize;
                        return (*a.add(idx) as i32) - (*b.add(idx) as i32);
                    }
                    a = a.add(8);
                    b = b.add(8);
                    n -= 8;
                } else {
                    let ca = *a;
                    let cb = *b;
                    if ca == 0 || ca != cb {
                        return (ca as i32) - (cb as i32);
                    }
                    a = a.add(1);
                    b = b.add(1);
                    n -= 1;
                }
            }
            0
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    unsafe {
        compare(a, b, n, false)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _stricmp(a: *const u8, b: *const u8) -> i32 {
    unsafe { compare(a, b, usize::MAX, true) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strnicmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    unsafe { compare(a, b, n, true) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcsicmp(a: *const u16, b: *const u16) -> i32 {
    unsafe { compare(a, b, usize::MAX, true) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcsnicmp(a: *const u16, b: *const u16, n: usize) -> i32 {
    unsafe { compare(a, b, n, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strstr(s: *const u8, t: *const u8) -> *mut u8 {
    unsafe {
        let first = *t;
        if first == 0 {
            return s.cast_mut();
        }
        let second = *t.add(1);
        if second == 0 {
            return strchr(s, first as i32);
        }
        let mut p = s;
        loop {
            let hit = strchr(p, first as i32);
            if hit.is_null() {
                return ptr::null_mut();
            }
            if *hit.add(1) == second {
                let mut i = 2;
                while *t.add(i) != 0 && *t.add(i) == *hit.add(i) {
                    i += 1;
                }
                if *t.add(i) == 0 {
                    return hit;
                }
            }
            p = hit.add(1);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcsstr(s: *const u16, t: *const u16) -> *mut u16 {
    let mut p = s;
    unsafe {
        let first = *t;
        if first == 0 {
            return p.cast_mut();
        }
        while *p != 0 {
            if *p == first {
                let mut i = 1;
                while *t.add(i) != 0 && *t.add(i) == *p.add(i) {
                    i += 1;
                }
                if *t.add(i) == 0 {
                    return p.cast_mut();
                }
            }
            p = p.add(1);
        }
    }
    ptr::null_mut()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn strncpy(dst: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    unsafe {
        let len = strnlen_bounded(s, n);
        if len != 0 {
            crate::memcpy(dst.cast(), s.cast(), len);
        }
        if len < n {
            crate::memset(dst.add(len).cast(), 0, n - len);
        }
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strcat(dst: *mut u8, s: *const u8) -> *mut u8 {
    unsafe {
        strcpy(dst.add(crate::strlen(dst.cast())), s);
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strncat(dst: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    unsafe {
        let end = dst.add(crate::strlen(dst.cast()));
        let len = strnlen_bounded(s, n);
        if len != 0 {
            crate::memcpy(end.cast(), s.cast(), len);
        }
        *end.add(len) = 0;
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strchr(s: *const u8, c: i32) -> *mut u8 {
    let target = c as u8;
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        #[cfg(target_arch = "x86")]
        use core::arch::x86::*;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64::*;

        unsafe {
            let zero = _mm_setzero_si128();
            let needle = _mm_set1_epi8(target as i8);
            let mis = (s as usize) & 15;
            let aligned = (s as usize & !15) as *const u8;
            let v = _mm_load_si128(aligned.cast());
            let eq = _mm_or_si128(_mm_cmpeq_epi8(v, needle), _mm_cmpeq_epi8(v, zero));
            let mask = (_mm_movemask_epi8(eq) as u32) >> mis;
            if mask != 0 {
                let hit = s.add(mask.trailing_zeros() as usize);
                return if *hit == target {
                    hit.cast_mut()
                } else {
                    ptr::null_mut()
                };
            }
            let mut p = aligned.add(16);
            loop {
                let v = _mm_load_si128(p.cast());
                let eq = _mm_or_si128(_mm_cmpeq_epi8(v, needle), _mm_cmpeq_epi8(v, zero));
                let mask = _mm_movemask_epi8(eq) as u32;
                if mask != 0 {
                    let hit = p.add(mask.trailing_zeros() as usize);
                    return if *hit == target {
                        hit.cast_mut()
                    } else {
                        ptr::null_mut()
                    };
                }
                p = p.add(16);
            }
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        let mut p = s;
        unsafe {
            loop {
                if *p == target {
                    return p.cast_mut();
                }
                if *p == 0 {
                    return ptr::null_mut();
                }
                p = p.add(1);
            }
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strrchr(s: *const u8, c: i32) -> *mut u8 {
    let target = c as u8;
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    {
        #[cfg(target_arch = "x86")]
        use core::arch::x86::*;
        #[cfg(target_arch = "x86_64")]
        use core::arch::x86_64::*;

        unsafe {
            let zero = _mm_setzero_si128();
            let needle = _mm_set1_epi8(target as i8);
            let mis = (s as usize) & 15;
            let aligned = (s as usize & !15) as *const u8;
            let v = _mm_load_si128(aligned.cast());
            let zmask = (_mm_movemask_epi8(_mm_cmpeq_epi8(v, zero)) as u32) >> mis;
            let cmask = (_mm_movemask_epi8(_mm_cmpeq_epi8(v, needle)) as u32) >> mis;
            if zmask != 0 {
                let nul_pos = zmask.trailing_zeros();
                let valid = cmask & ((2u32 << nul_pos).wrapping_sub(1));
                return if valid != 0 {
                    s.add((31 - valid.leading_zeros()) as usize).cast_mut()
                } else {
                    ptr::null_mut()
                };
            }
            let mut last = if cmask != 0 {
                s.add((31 - cmask.leading_zeros()) as usize).cast_mut()
            } else {
                ptr::null_mut()
            };
            let mut p = aligned.add(16);
            loop {
                let v = _mm_load_si128(p.cast());
                let zmask = _mm_movemask_epi8(_mm_cmpeq_epi8(v, zero)) as u32;
                let cmask = _mm_movemask_epi8(_mm_cmpeq_epi8(v, needle)) as u32;
                if zmask != 0 {
                    let nul_pos = zmask.trailing_zeros();
                    let valid = cmask & ((2u32 << nul_pos).wrapping_sub(1));
                    return if valid != 0 {
                        p.add((31 - valid.leading_zeros()) as usize).cast_mut()
                    } else {
                        last
                    };
                }
                if cmask != 0 {
                    last = p.add((31 - cmask.leading_zeros()) as usize).cast_mut();
                }
                p = p.add(16);
            }
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
    {
        let mut p = s;
        let mut result = ptr::null_mut();
        unsafe {
            loop {
                if *p == target {
                    result = p.cast_mut();
                }
                if *p == 0 {
                    return result;
                }
                p = p.add(1);
            }
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strspn(s: *const u8, set: *const u8) -> usize {
    let mut n = 0;
    unsafe {
        while *s.add(n) != 0 && !strchr(set, *s.add(n) as i32).is_null() {
            n += 1
        }
    }
    n
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strpbrk(mut s: *const u8, set: *const u8) -> *mut u8 {
    unsafe {
        while *s != 0 {
            if !strchr(set, *s as i32).is_null() {
                return s.cast_mut();
            }
            s = s.add(1)
        }
    }
    ptr::null_mut()
}
static mut NEXT: *mut u8 = ptr::null_mut();
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strtok(mut s: *mut u8, set: *const u8) -> *mut u8 {
    unsafe {
        if s.is_null() {
            s = NEXT
        }
        if s.is_null() {
            return s;
        }
        s = s.add(strspn(s, set));
        NEXT = ptr::null_mut();
        if *s == 0 {
            return ptr::null_mut();
        }
        let end = strpbrk(s, set);
        if !end.is_null() {
            *end = 0;
            NEXT = end.add(1)
        }
        s
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strrev(s: *mut u8) -> *mut u8 {
    unsafe { core::slice::from_raw_parts_mut(s, crate::strlen(s.cast())).reverse() }
    s
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strlwr(s: *mut u8) -> *mut u8 {
    unsafe { core::slice::from_raw_parts_mut(s, crate::strlen(s.cast())).make_ascii_lowercase() }
    s
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _strupr(s: *mut u8) -> *mut u8 {
    unsafe { core::slice::from_raw_parts_mut(s, crate::strlen(s.cast())).make_ascii_uppercase() }
    s
}

#[unsafe(no_mangle)]
pub extern "C" fn _isctype(c: i32, mask: i32) -> i32 {
    let Ok(c) = u8::try_from(c) else { return 0 };
    let mut bits = match c {
        b'A'..=b'Z' => 1,
        b'a'..=b'z' => 2,
        b'0'..=b'9' => 4,
        b' ' => 64,
        0..=31 | 127 => 32,
        33..=126 => 16,
        _ => 0,
    };
    if c.is_ascii_hexdigit() {
        bits |= 128
    }
    if matches!(c, 9..=13 | 32) {
        bits |= 8
    }
    bits & mask
}
macro_rules! classification{
    ($($name:ident: $mask:expr),* $(,)?) => {
        $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $name(c: i32) -> i32 {
                _isctype(c, $mask)
            }
        )*
    };
}
classification!(
    isalnum: 7, isalpha: 3, isgraph: 23, islower: 2, isprint: 87,
    isspace: 8, isupper: 1, isxdigit: 128, iscntrl: 32, ispunct: 16,
);
#[unsafe(no_mangle)]
pub extern "C" fn toupper(c: i32) -> i32 {
    if islower(c) != 0 { c - 32 } else { c }
}
#[unsafe(no_mangle)]
pub extern "C" fn tolower(c: i32) -> i32 {
    if isupper(c) != 0 { c + 32 } else { c }
}

unsafe fn digits(mut v: u64, negative: bool, dst: *mut u8, base: i32) -> *mut u8 {
    if !(2..=36).contains(&base) || dst.is_null() {
        errno(22);
        return ptr::null_mut();
    }
    unsafe {
        let mut n = 0;
        loop {
            let d = (v % base as u64) as u8;
            *dst.add(n) = if d < 10 { 48 + d } else { 87 + d };
            n += 1;
            v /= base as u64;
            if v == 0 {
                break;
            }
        }
        if negative {
            *dst.add(n) = 45;
            n += 1
        }
        *dst.add(n) = 0;
        core::slice::from_raw_parts_mut(dst, n).reverse();
        dst
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ui64toa(v: u64, d: *mut u8, b: i32) -> *mut u8 {
    unsafe { digits(v, false, d, b) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ultoa(v: u32, d: *mut u8, b: i32) -> *mut u8 {
    unsafe { digits(v as u64, false, d, b) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _i64toa(v: i64, d: *mut u8, b: i32) -> *mut u8 {
    let neg = b == 10 && v < 0;
    unsafe { digits(if neg { v.unsigned_abs() } else { v as u64 }, neg, d, b) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ltoa(v: i32, d: *mut u8, b: i32) -> *mut u8 {
    let neg = b == 10 && v < 0;
    unsafe {
        digits(
            if neg { v.unsigned_abs() } else { v as u32 } as u64,
            neg,
            d,
            b,
        )
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _itoa(v: i32, d: *mut u8, b: i32) -> *mut u8 {
    unsafe { _ltoa(v, d, b) }
}
