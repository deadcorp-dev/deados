//! Legacy _finddata64_t and _stat64 over the public filesystem APIs.
use crate::{
    args::{narrow, wide},
    calendar::seconds,
    stdlib::{errno, malloc},
};
use core::ptr;
use deados_bindings::*;

pub(super) fn os_error() -> i32 {
    let e = match unsafe { GetLastError() } {
        2 | 3 | 18 | 53 => 2,
        4 => 24,
        5 | 32 | 33 => 13,
        6 => 9,
        8 | 14 => 12,
        17 => 18,
        80 | 183 => 17,
        112 => 28,
        145 => 41,
        206 => 38,
        _ => 22,
    };
    errno(e);
    -1
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn remove(path: *const u8) -> i32 {
    match unsafe { wide(path) } {
        Ok(s) => {
            if unsafe { DeleteFileW(s.as_ptr()) } != 0 {
                0
            } else {
                os_error()
            }
        }
        Err(e) => {
            errno(e);
            -1
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rename(from: *const u8, to: *const u8) -> i32 {
    unsafe {
        match wide(from).and_then(|a| Ok((a, wide(to)?))) {
            Ok((a, b)) => {
                if MoveFileW(a.as_ptr(), b.as_ptr()) != 0 {
                    0
                } else {
                    os_error()
                }
            }
            Err(e) => {
                errno(e);
                -1
            }
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _getcwd(dst: *mut u8, size: i32) -> *mut u8 {
    let bad = |e| {
        errno(e);
        ptr::null_mut()
    };
    if size < 0 || (!dst.is_null() && size == 0) {
        return bad(22);
    }
    unsafe {
        let n = GetCurrentDirectoryW(0, ptr::null_mut());
        if n == 0 {
            os_error();
            return ptr::null_mut();
        }
        let mut path = alloc::vec::Vec::new();
        if path.try_reserve_exact(n as usize).is_err() {
            return bad(12);
        }
        let len = GetCurrentDirectoryW(n, path.as_mut_ptr());
        if len == 0 || len >= n {
            return bad(34);
        }
        path.set_len(len as usize + 1);
        let Ok(s) = narrow(&path) else { return bad(12) };
        let dst = if dst.is_null() {
            malloc(s.len().max(size as usize)).cast()
        } else if (size as usize) < s.len() {
            return bad(34);
        } else {
            dst
        };
        if !dst.is_null() {
            ptr::copy_nonoverlapping(s.as_ptr(), dst, s.len())
        }
        dst
    }
}
#[repr(C)]
pub struct Find {
    attr: u32,
    create: i64,
    access: i64,
    write: i64,
    size: i64,
    name: [u8; 260],
}
#[repr(C)]
pub struct Stat {
    dev: u32,
    ino: u16,
    mode: u16,
    links: i16,
    uid: i16,
    gid: i16,
    rdev: u32,
    size: i64,
    access: i64,
    modified: i64,
    created: i64,
}
const _: () = assert!(
    size_of::<Find>() == 304
        && core::mem::offset_of!(Find, name) == 40
        && size_of::<Stat>() == 56
        && core::mem::offset_of!(Stat, size) == 24
);
fn length(d: &FindData) -> i64 {
    ((d.size_high as i64) << 32) | d.size_low as i64
}
unsafe fn entry(d: &FindData, out: *mut Find) -> Result<(), i32> {
    let n = d.file_name.iter().position(|&v| v == 0).ok_or(22)?;
    let bytes = unsafe { narrow(&d.file_name[..=n]) }?;
    let mut name = [0u8; 260];
    name[..bytes.len()].copy_from_slice(&bytes);
    unsafe {
        out.write(Find {
            attr: if d.attributes == 128 { 0 } else { d.attributes },
            create: seconds(d.created),
            access: seconds(d.accessed),
            write: seconds(d.written),
            size: length(d),
            name,
        })
    }
    Ok(())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _findfirst64(path: *const u8, out: *mut Find) -> isize {
    if out.is_null() {
        errno(22);
        return -1;
    }
    unsafe {
        let path = match wide(path) {
            Ok(v) => v,
            Err(e) => {
                errno(e);
                return -1;
            }
        };
        let mut data: FindData = core::mem::zeroed();
        let h = FindFirstFileW(path.as_ptr(), &mut data);
        if h as isize == -1 {
            os_error();
            return -1;
        }
        if let Err(e) = entry(&data, out) {
            FindClose(h);
            errno(e);
            return -1;
        }
        h as isize
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _findnext64(h: isize, out: *mut Find) -> i32 {
    if out.is_null() {
        errno(22);
        return -1;
    }
    unsafe {
        let mut data = core::mem::zeroed();
        if FindNextFileW(h as Handle, &mut data) == 0 {
            return os_error();
        }
        if let Err(e) = entry(&data, out) {
            errno(e);
            return -1;
        }
        0
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _findclose(h: isize) -> i32 {
    if unsafe { FindClose(h as Handle) } == 0 {
        os_error()
    } else {
        0
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _stat64(path: *const u8, out: *mut Stat) -> i32 {
    if out.is_null() {
        errno(22);
        return -1;
    }
    unsafe {
        let path = match wide(path) {
            Ok(v) => v,
            Err(e) => {
                errno(e);
                return -1;
            }
        };
        if path.iter().any(|&v| matches!(v, 42 | 63)) {
            errno(2);
            return -1;
        }
        let mut data: FindData = core::mem::zeroed();
        let h = FindFirstFileW(path.as_ptr(), &mut data);
        if h as isize == -1 {
            return os_error();
        }
        FindClose(h);
        let mut full = [0u16; 260];
        let n = GetFullPathNameW(path.as_ptr(), 260, full.as_mut_ptr(), ptr::null_mut());
        if n == 0 || n >= 260 || full[1] != 58 {
            errno(22);
            return -1;
        }
        let dev = (full[0] as u8).to_ascii_uppercase().saturating_sub(b'A') as u32;
        let dir = data.attributes & 16 != 0;
        let ext = full[..n as usize]
            .rsplit(|&c| c == 46)
            .next()
            .unwrap_or(&[]);
        let executable = [b"exe", b"com", b"bat", b"cmd"].iter().any(|s| {
            ext.len() == 3
                && ext
                    .iter()
                    .zip(s.iter())
                    .all(|(&x, y)| x < 128 && (x as u8).eq_ignore_ascii_case(y))
        });
        let mut mode = if dir { 0x4000 } else { 0x8000 } | 0o444;
        if data.attributes & 1 == 0 {
            mode |= 0o222
        }
        if dir || executable {
            mode |= 0o111
        }
        let modified = seconds(data.written);
        let fallback = |v| if v == [0, 0] { modified } else { seconds(v) };
        out.write(Stat {
            dev,
            ino: 0,
            mode,
            links: 1,
            uid: 0,
            gid: 0,
            rdev: dev,
            size: if dir { 0 } else { length(&data) },
            access: fallback(data.accessed),
            modified,
            created: fallback(data.created),
        });
        0
    }
}
