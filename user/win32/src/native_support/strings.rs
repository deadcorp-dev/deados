//! Counted ANSI and Unicode strings use byte lengths, excluding any terminator.
use super::{GetProcessHeap, HeapAlloc, UnicodeString, string};
use core::{mem::offset_of, ptr};

const INVALID: i32 = 0xc000000du32 as i32;
const NO_MEMORY: i32 = 0xc0000017u32 as i32;

#[repr(C)]
pub struct AnsiString {
    length: u16,
    maximum: u16,
    buffer: *const u8,
}

const _: () = {
    assert!(size_of::<AnsiString>() == 2 * size_of::<usize>());
    assert!(offset_of!(AnsiString, buffer) == size_of::<usize>());
    assert!(size_of::<UnicodeString>() == size_of::<AnsiString>());
    assert!(offset_of!(UnicodeString, buffer) == size_of::<usize>());
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlCompareMemory(a: *const u8, b: *const u8, length: usize) -> usize {
    for i in 0..length {
        if unsafe { a.add(i).read() != b.add(i).read() } {
            return i;
        }
    }
    length
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlInitAnsiString(dest: *mut AnsiString, source: *const u8) {
    let mut length = 0u16;
    if !source.is_null() {
        while length < u16::MAX - 1 && unsafe { source.add(length as usize).read() } != 0 {
            length += 1;
        }
    }
    unsafe {
        dest.write(AnsiString {
            length,
            maximum: if source.is_null() { 0 } else { length + 1 },
            buffer: source,
        });
    }
}

unsafe fn allocate(bytes: u16) -> *mut u16 {
    unsafe { HeapAlloc(GetProcessHeap(), 0, bytes as usize).cast() }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlAnsiStringToUnicodeString(
    dest: *mut UnicodeString,
    source: *const AnsiString,
    owned: u8,
) -> i32 {
    if dest.is_null() || source.is_null() {
        return INVALID;
    }
    unsafe {
        let n = usize::from((*source).length);
        if n > 32766 || (n != 0 && (*source).buffer.is_null()) {
            return INVALID;
        }
        let required = (2 * n + 2) as u16;
        let (buffer, capacity) = if owned != 0 {
            let buffer = allocate(required);
            if buffer.is_null() {
                return NO_MEMORY;
            }
            (buffer, required)
        } else {
            if (*dest).maximum < required {
                return 0x80000005u32 as i32;
            }
            if (*dest).buffer.is_null() {
                return INVALID;
            }
            ((*dest).buffer.cast_mut(), (*dest).maximum)
        };
        for i in 0..n {
            let byte = (*source).buffer.add(i).read();
            buffer.add(i).write(crate::nls::codepage::decode_byte(byte));
        }
        buffer.add(n).write(0);
        dest.write(UnicodeString {
            maximum: capacity,
            ..string(buffer, n)
        });
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlDuplicateUnicodeString(
    flags: u32,
    source: *const UnicodeString,
    dest: *mut UnicodeString,
) -> i32 {
    if !matches!(flags, 0 | 1 | 3) || source.is_null() || dest.is_null() {
        return INVALID;
    }
    unsafe {
        let bytes = (*source).length;
        if bytes % 2 != 0 || bytes > (*source).maximum || bytes != 0 && (*source).buffer.is_null() {
            return INVALID;
        }
        if bytes == 0 && flags != 3 {
            dest.write(string(ptr::null(), 0));
            return 0;
        }
        let Some(capacity) = bytes.checked_add(if flags & 1 != 0 { 2 } else { 0 }) else {
            return INVALID;
        };
        let buffer = allocate(capacity);
        if buffer.is_null() {
            return NO_MEMORY;
        }
        let n = usize::from(bytes / 2);
        if n != 0 {
            ptr::copy_nonoverlapping((*source).buffer, buffer, n);
        }
        if capacity > bytes {
            buffer.add(n).write(0);
        }
        dest.write(UnicodeString {
            length: bytes,
            maximum: capacity,
            buffer,
            #[cfg(target_pointer_width = "64")]
            padding: 0,
        });
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlCompareUnicodeString(
    a: *const UnicodeString,
    b: *const UnicodeString,
    insensitive: u8,
) -> i32 {
    let unit = |s: *const UnicodeString, i: usize| {
        let c = unsafe { (*s).buffer.add(i).read() };
        if insensitive != 0 {
            crate::nls::case(c, true)
        } else {
            c
        }
    };
    let (left, right) = unsafe { ((*a).length, (*b).length) };
    for i in 0..usize::from(left.min(right) / 2) {
        let diff = i32::from(unit(a, i)) - i32::from(unit(b, i));
        if diff != 0 {
            return diff;
        }
    }
    i32::from(left) - i32::from(right)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlEqualUnicodeString(
    a: *const UnicodeString,
    b: *const UnicodeString,
    insensitive: u8,
) -> u8 {
    u8::from(unsafe { RtlCompareUnicodeString(a, b, insensitive) } == 0)
}

// Relative-name references require a directory handle and its own lifetime.
// Support the absolute result and optional file part only.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlDosPathNameToNtPathName_U_WithStatus(
    name: *const u16,
    out: *mut UnicodeString,
    part: *mut *mut u16,
    relative: *mut core::ffi::c_void,
) -> i32 {
    if name.is_null() || out.is_null() {
        return INVALID;
    }
    if !relative.is_null() {
        return 0xc00000bbu32 as i32;
    }
    let mut full = [0u16; crate::full_path::PATH_LIMIT];
    let mut leaf = ptr::null_mut();
    let n =
        unsafe { crate::GetFullPathNameW(name, full.len() as u32, full.as_mut_ptr(), &mut leaf) }
            as usize;
    if n == 0 || n >= full.len() {
        return 0xc000003bu32 as i32;
    }
    let path = &full[..n];
    let (prefix, skip): (&[u16], usize) = match path {
        [92, 92, 46 | 63, 92, ..] => (&[92, 63, 63, 92], 4),
        [92, 92, ..] => (&[92, 63, 63, 92, 85, 78, 67, 92], 2),
        _ => (&[92, 63, 63, 92], 0),
    };
    let length = prefix.len() + n - skip;
    let buffer = unsafe { allocate(((length + 1) * 2) as u16) };
    if buffer.is_null() {
        return NO_MEMORY;
    }
    unsafe {
        ptr::copy_nonoverlapping(prefix.as_ptr(), buffer, prefix.len());
        ptr::copy_nonoverlapping(
            full.as_ptr().add(skip),
            buffer.add(prefix.len()),
            n - skip + 1,
        );
        out.write(string(buffer, length));
        if !part.is_null() {
            let at = (leaf as usize).wrapping_sub(full.as_ptr() as usize) / 2;
            part.write(if (skip..n).contains(&at) {
                buffer.add(prefix.len() + at - skip)
            } else {
                ptr::null_mut()
            });
        }
    }
    0
}
