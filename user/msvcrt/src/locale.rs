//! Single-byte C locale. Windows path and process APIs use the ACP separately.
use super::stdlib::errno;
use core::ptr;
#[repr(C)]
pub struct Locale {
    fields: [*const u8; 10],
    flags: [u8; 8],
    wide: [*const u16; 8],
}
const _: () = assert!(size_of::<Locale>() == 152 && core::mem::offset_of!(Locale, flags) == 80);
const fn defaults() -> Locale {
    let mut fields = [b"\0".as_ptr(); 10];
    fields[0] = b".\0".as_ptr();
    let mut wide = [[0u16].as_ptr(); 8];
    wide[0] = [46u16, 0].as_ptr();
    Locale {
        fields,
        flags: [127; 8],
        wide,
    }
}
static mut LOCALE: Locale = defaults();
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __lconv_init() -> i32 {
    unsafe { LOCALE = defaults() };
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn localeconv() -> *mut Locale {
    &raw mut LOCALE
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setlocale(category: i32, name: *const u8) -> *mut u8 {
    if !(0..=5).contains(&category)
        || (!name.is_null() && unsafe { crate::strings::strcmp(name, b"C\0".as_ptr()) } != 0)
    {
        return ptr::null_mut();
    }
    b"C\0".as_ptr().cast_mut()
}
#[unsafe(no_mangle)]
pub extern "C" fn ___lc_codepage_func() -> i32 {
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn ___mb_cur_max_func() -> i32 {
    1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mbstowcs(dst: *mut u16, src: *const u8, n: usize) -> usize {
    if dst.is_null() {
        return unsafe { crate::strlen(src.cast()) };
    }
    for i in 0..n {
        unsafe {
            let c = *src.add(i);
            *dst.add(i) = c as u16;
            if c == 0 {
                return i;
            }
        }
    }
    n
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcstombs(dst: *mut u8, src: *const u16, n: usize) -> usize {
    let mut i = 0;
    unsafe {
        while dst.is_null() || i < n {
            let c = *src.add(i);
            if c > 255 {
                errno(42);
                return usize::MAX;
            }
            if !dst.is_null() {
                *dst.add(i) = c as u8
            }
            if c == 0 {
                break;
            }
            i += 1
        }
    }
    i
}
#[unsafe(no_mangle)]
pub static _sys_nerr: i32 = 43;
static mut ERROR: [u8; 96] = [0; 96];
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strerror(number: i32) -> *mut u8 {
    let message = match number {
        0 => "No error",
        1 => "Operation not permitted",
        2 => "No such file or directory",
        3 => "No such process",
        4 => "Interrupted function call",
        5 => "Input/output error",
        6 => "No such device or address",
        7 => "Arg list too long",
        8 => "Exec format error",
        9 => "Bad file descriptor",
        10 => "No child processes",
        11 => "Resource temporarily unavailable",
        12 => "Not enough space",
        13 => "Permission denied",
        14 => "Bad address",
        16 => "Resource device",
        17 => "File exists",
        18 => "Improper link",
        19 => "No such device",
        20 => "Not a directory",
        21 => "Is a directory",
        22 => "Invalid argument",
        23 => "Too many open files in system",
        24 => "Too many open files",
        25 => "Inappropriate I/O control operation",
        27 => "File too large",
        28 => "No space left on device",
        29 => "Invalid seek",
        30 => "Read-only file system",
        31 => "Too many links",
        32 => "Broken pipe",
        33 => "Domain error",
        34 => "Result too large",
        36 => "Resource deadlock avoided",
        38 => "Filename too long",
        39 => "No locks available",
        40 => "Function not implemented",
        41 => "Directory not empty",
        42 => "Illegal byte sequence",
        _ => "Unknown error",
    };
    let p = (&raw mut ERROR).cast::<u8>();
    unsafe {
        ptr::copy_nonoverlapping(message.as_ptr(), p, message.len());
        *p.add(message.len()) = 0
    }
    p
}
