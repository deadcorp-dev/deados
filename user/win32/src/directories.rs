//! System directory names, derived from the Windows directory that the
//! kernel publishes in KUSER_SHARED_DATA.
#![allow(non_snake_case)]

use core::{ptr, slice};
use deados_abi::ascii_wide;

const SHARED_DATA: usize = 0x7ffe_0000;
/// `KUSER_SHARED_DATA.NtSystemRoot`, a NUL-terminated `WCHAR[260]`.
const NT_SYSTEM_ROOT: usize = 0x30;
const MAX_PATH: usize = 260;
const SYSTEM32: [u16; 9] = ascii_wide("\\system32");

pub(super) fn windows_directory() -> &'static [u16] {
    // SAFETY: the shared data page is mapped read-only for the process
    // lifetime and the kernel never changes the system root.
    unsafe {
        let root = (SHARED_DATA + NT_SYSTEM_ROOT) as *const u16;
        let length = (0..MAX_PATH)
            .position(|index| root.add(index).read() == 0)
            .unwrap_or(0);
        slice::from_raw_parts(root, length)
    }
}

/// Copies `parts` and a NUL when `capacity` holds them. Otherwise returns
/// the size needed, NUL included, and leaves the buffer and last error
/// unchanged.
unsafe fn copy_directory(parts: [&[u16]; 2], output: *mut u16, capacity: u32) -> u32 {
    let length = parts[0].len() + parts[1].len();
    if capacity as usize <= length {
        return length as u32 + 1;
    }
    unsafe {
        ptr::copy_nonoverlapping(parts[0].as_ptr(), output, parts[0].len());
        ptr::copy_nonoverlapping(
            parts[1].as_ptr(),
            output.add(parts[0].len()),
            parts[1].len(),
        );
        output.add(length).write(0);
    }
    length as u32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemDirectoryA(output: *mut u8, capacity: u32) -> u32 {
    let mut path = [0; MAX_PATH + SYSTEM32.len()];
    let length = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) };
    // A system directory in this profile uses one Windows-1252 byte per unit.
    if capacity <= length {
        return length + 1;
    }
    let bytes = unsafe {
        crate::WideCharToMultiByte(
            0,
            0,
            path.as_ptr(),
            -1,
            output,
            length as i32 + 1,
            ptr::null(),
            ptr::null_mut(),
        )
    };
    (bytes as u32).saturating_sub(1)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowsDirectoryW(output: *mut u16, capacity: u32) -> u32 {
    unsafe { copy_directory([windows_directory(), &[]], output, capacity) }
}

/// Windows returns `system32` under the Windows directory to 32-bit
/// processes as well.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemDirectoryW(output: *mut u16, capacity: u32) -> u32 {
    unsafe { copy_directory([windows_directory(), &SYSTEM32], output, capacity) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemWow64DirectoryW(output: *mut u16, capacity: u32) -> u32 {
    const WOW: [u16; 9] = ascii_wide("\\SysWOW64");
    unsafe { copy_directory([windows_directory(), &WOW], output, capacity) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemWindowsDirectoryW(output: *mut u16, capacity: u32) -> u32 {
    unsafe { GetWindowsDirectoryW(output, capacity) }
}

// Native AMD64 has no WOW64 file redirection state. The I386 profile
// does not support changing its redirector at runtime.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Wow64DisableWow64FsRedirection(_previous: *mut usize) -> i32 {
    unsafe { crate::SetLastError(if cfg!(target_arch = "x86_64") { 1 } else { 50 }) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn Wow64RevertWow64FsRedirection(_previous: usize) -> i32 {
    unsafe { crate::SetLastError(if cfg!(target_arch = "x86_64") { 1 } else { 50 }) };
    0
}
