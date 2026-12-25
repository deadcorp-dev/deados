//! Single-byte C strings and Windows UTF-16 strings. The caller supplies
//! readable NUL-terminated inputs (or the explicit bound) and writable output.
use super::stdlib::errno;
use core::ptr;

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
                        for off in [0usize, 16, 32, 48] {
                            let k = _mm_movemask_epi8(_mm_cmpeq_epi8(
                                _mm_loadu_si128(p.add(off).cast()),
                                needle,
                            ));
                            if k != 0 {
                                return p.add(off + k.trailing_zeros() as usize).cast_mut();
                            }
                        }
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
unsafe fn find<T: Copy + Eq + Default>(s: *const T, t: *const T) -> *mut T {
    let mut p = s;
    unsafe {
        if *t == T::default() {
            return p.cast_mut();
        }
        while *p != T::default() {
            let mut i = 0;
            while *t.add(i) != T::default() && *t.add(i) == *p.add(i) {
                i += 1
            }
            if *t.add(i) == T::default() {
                return p.cast_mut();
            }
            p = p.add(1);
        }
    }
    ptr::null_mut()
}
macro_rules! strings {
    ($unit:ty,$copy:ident,$cmp:ident,$ncmp:ident,$icmp:ident,$nicmp:ident,$search:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $copy(dst: *mut $unit, s: *const $unit) -> *mut $unit {
            let mut i = 0;
            loop {
                unsafe {
                    let v = s.add(i).read();
                    dst.add(i).write(v);
                    if v == 0 {
                        return dst;
                    }
                }
                i += 1
            }
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $cmp(a: *const $unit, b: *const $unit) -> i32 {
            unsafe { compare(a, b, usize::MAX, false) }
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $ncmp(a: *const $unit, b: *const $unit, n: usize) -> i32 {
            unsafe { compare(a, b, n, false) }
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $icmp(a: *const $unit, b: *const $unit) -> i32 {
            unsafe { compare(a, b, usize::MAX, true) }
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $nicmp(a: *const $unit, b: *const $unit, n: usize) -> i32 {
            unsafe { compare(a, b, n, true) }
        }
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $search(a: *const $unit, b: *const $unit) -> *mut $unit {
            unsafe { find(a, b) }
        }
    };
}
strings!(u8, strcpy, strcmp, strncmp, _stricmp, _strnicmp, strstr);
strings!(u16, wcscpy, wcscmp, wcsncmp, _wcsicmp, _wcsnicmp, wcsstr);
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strncpy(dst: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    unsafe {
        for i in 0..n {
            let v = *s.add(i);
            if v == 0 {
                dst.add(i).write_bytes(0, n - i);
                break;
            }
            *dst.add(i) = v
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
        let mut i = 0;
        while i < n && *s.add(i) != 0 {
            *end.add(i) = *s.add(i);
            i += 1
        }
        *end.add(i) = 0;
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strchr(mut s: *const u8, c: i32) -> *mut u8 {
    unsafe {
        loop {
            if *s == c as u8 {
                return s.cast_mut();
            }
            if *s == 0 {
                return ptr::null_mut();
            }
            s = s.add(1)
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strrchr(mut s: *const u8, c: i32) -> *mut u8 {
    let mut result = ptr::null_mut();
    unsafe {
        loop {
            if *s == c as u8 {
                result = s.cast_mut()
            }
            if *s == 0 {
                return result;
            }
            s = s.add(1)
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
