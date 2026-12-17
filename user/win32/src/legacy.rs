//! Legacy KERNEL32 exports for statically linked Win32 runtimes.
use crate::*;
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicI32, Ordering},
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InterlockedIncrement(value: *mut i32) -> i32 {
    unsafe { AtomicI32::from_ptr(value) }
        .fetch_add(1, Ordering::SeqCst)
        .wrapping_add(1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InterlockedDecrement(value: *mut i32) -> i32 {
    unsafe { AtomicI32::from_ptr(value) }
        .fetch_sub(1, Ordering::SeqCst)
        .wrapping_sub(1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InterlockedExchange(value: *mut i32, replacement: i32) -> i32 {
    unsafe { AtomicI32::from_ptr(value) }.swap(replacement, Ordering::SeqCst)
}
// As with the obsolete Win32 probes, a successful query does not pin memory.
fn bad_range(mut address: usize, bytes: usize, write: bool) -> i32 {
    let Some(end) = address.checked_add(bytes) else {
        return 1;
    };
    while address < end {
        let mut info = core::mem::MaybeUninit::<deados_bindings::MemoryBasicInformation>::uninit();
        let got = unsafe { VirtualQuery(address as _, info.as_mut_ptr(), size_of_val(&info)) };
        if got != size_of_val(&info) {
            return 1;
        }
        let info = unsafe { info.assume_init() };
        let readable = matches!(info.protect & 0xff, 2 | 4 | 8 | 0x20 | 0x40 | 0x80);
        let writable = matches!(info.protect & 0xff, 4 | 8 | 0x40 | 0x80);
        if info.state != 0x1000 || info.protect & 0x100 != 0 || !readable || write && !writable {
            return 1;
        }
        let Some(next) = info.base_address.addr().checked_add(info.region_size) else {
            return 1;
        };
        if next <= address {
            return 1;
        }
        address = next;
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsBadReadPtr(p: *const c_void, len: usize) -> i32 {
    bad_range(p.addr(), len, false)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsBadWritePtr(p: *mut c_void, len: usize) -> i32 {
    bad_range(p.addr(), len, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsBadCodePtr(p: *const c_void) -> i32 {
    bad_range(p.addr(), 1, false)
}
// The Windows NT implementation retains no DOS handle table limit.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetHandleCount(count: u32) -> u32 {
    count
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadModule(_name: *const u8, _parameters: *const c_void) -> u32 {
    unsafe { SetLastError(50) };
    11
}
#[repr(C)]
pub struct OpenFileInfo {
    size: u8,
    fixed: u8,
    error: u16,
    reserved: [u16; 2],
    name: [u8; 128],
}
const _: () =
    assert!(size_of::<OpenFileInfo>() == 136 && core::mem::offset_of!(OpenFileInfo, name) == 8);
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenFile(name: *const u8, out: *mut OpenFileInfo, style: u32) -> i32 {
    if out.is_null() {
        unsafe { SetLastError(87) };
        return -1;
    }
    let mut info = OpenFileInfo {
        size: 136,
        fixed: 1,
        error: 0,
        reserved: [0; 2],
        name: [0; 128],
    };
    let result = (|| -> Result<i32, u32> {
        unsafe {
            let source = if style & 0x8000 != 0 {
                if !(*out).name.contains(&0) {
                    return Err(87);
                }
                (*out).name.as_ptr()
            } else {
                name
            };
            if source.is_null() {
                return Err(87);
            }
            let n =
                crate::ansi::GetFullPathNameA(source, 128, info.name.as_mut_ptr(), ptr::null_mut());
            if n == 0 {
                return Err(GetLastError());
            }
            if n >= 128 {
                return Err(206);
            }
            if style & !(0x8000 | 0x4000 | 0x1000 | 0x100 | 0x70 | 3) != 0 {
                return Err(50);
            }
            if style & 0x100 != 0 {
                return Ok(0);
            }
            let access = match style & 3 {
                0 if style & 0x1000 == 0 => 0x80000000,
                1 => 0x40000000,
                0 | 2 => 0xc0000000,
                _ => return Err(87),
            };
            let share = match style & 0x70 {
                0 | 0x40 => 3,
                0x10 => 0,
                0x20 => 1,
                0x30 => 2,
                _ => return Err(87),
            };
            let file = CreateFileA(
                info.name.as_ptr(),
                access,
                share,
                ptr::null(),
                if style & 0x1000 != 0 { 2 } else { 3 },
                0,
                0,
            );
            if file == usize::MAX {
                return Err(GetLastError());
            }
            if file > i32::MAX as usize {
                CloseHandle(file);
                return Err(4);
            }
            if style & 0x4000 != 0 {
                CloseHandle(file);
            }
            Ok(file as i32)
        }
    })();
    if let Err(e) = result {
        info.error = e as u16;
        unsafe { SetLastError(e) }
    }
    unsafe { out.write(info) };
    result.unwrap_or(-1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn _lread(file: i32, dst: *mut c_void, bytes: u32) -> u32 {
    let mut count = 0;
    if unsafe { ReadFile(file as Handle, dst, bytes, &mut count, ptr::null_mut()) } == 0 {
        u32::MAX
    } else {
        count
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn _llseek(file: i32, offset: i32, origin: i32) -> i32 {
    unsafe { SetFilePointer(file as Handle, offset, ptr::null_mut(), origin as u32) as i32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn _lclose(file: i32) -> i32 {
    if unsafe { CloseHandle(file as Handle) } != 0 {
        0
    } else {
        -1
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsBadStringPtrA(text: *const u8, max: usize) -> i32 {
    let mut i = 0;
    while i < max {
        let ptr = text.wrapping_add(i);
        let n = (4096 - (ptr.addr() & 4095)).min(max - i);
        if bad_range(ptr.addr(), n, false) != 0 {
            return 1;
        }
        for j in 0..n {
            if unsafe { ptr.add(j).read() } == 0 {
                return 0;
            }
        }
        i += n;
    }
    0
}
