//! Public module APIs over the process owner's real catalogue and mappings.
use crate::{Handle, SetLastError, process::units};
use core::{arch::asm, ffi::c_void};
use deados_abi::{MODULE_SERVICE, ModuleRequest};
pub(crate) fn request(mut packet: ModuleRequest) -> Result<usize, u32> {
    let mut output = 0u64;
    packet.output = (&raw mut output) as u64;
    let status: u64;
    unsafe {
        asm!("syscall",inlateout("rax")MODULE_SERVICE=>status,in("r10")(&raw const packet) as u64,
        lateout("rcx")_,lateout("r11")_,options(nostack));
    }
    if status == 0 {
        Ok(output as usize)
    } else {
        Err(status as u32)
    }
}

/// A checked module data-directory descriptor. No image-wide Rust slice is
/// formed: PE section gaps need not be mapped or readable.
pub(crate) fn directory(module: Handle, index: u32) -> Result<Option<deados_pe::Directory>, u32> {
    let value = request(ModuleRequest {
        operation: 5,
        module: module as u64,
        ordinal: index,
        ..ModuleRequest::default()
    })? as u64;
    Ok((value != 0).then_some(deados_pe::Directory {
        rva: value as u32,
        bytes: (value >> 32) as u32,
    }))
}

/// # Safety
/// Retain the module and do not mutate the returned bytes for the borrow.
pub(crate) unsafe fn mapped_bytes<'a>(module: Handle, rva: u32, bytes: usize) -> Option<&'a [u8]> {
    let units = u32::try_from(bytes).ok()?;
    let pointer = request(ModuleRequest {
        operation: 4,
        module: module as u64,
        name: u64::from(rva),
        units,
        ..ModuleRequest::default()
    })
    .ok()?;
    Some(unsafe { core::slice::from_raw_parts(pointer as *const u8, bytes) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleHandleW(name: *const u16) -> Handle {
    let count = if name.is_null() {
        0
    } else {
        let Some(text) = (unsafe { units(name, 512) }) else {
            unsafe { SetLastError(206) };
            return 0;
        };
        text.len()
    };
    match request(ModuleRequest {
        operation: 0,
        name: name as u64,
        units: count as u32,
        ..ModuleRequest::default()
    }) {
        Ok(handle) => handle,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle {
    if file != 0 || name.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let Some(text) = (unsafe { units(name, 512) }) else {
        unsafe { SetLastError(206) };
        return 0;
    };
    match request(ModuleRequest {
        operation: 1,
        flags,
        name: name as u64,
        units: text.len() as u32,
        ..ModuleRequest::default()
    }) {
        Ok(handle) => match crate::loader::finish_loading() {
            Ok(()) => handle,
            Err(error) => {
                unsafe { SetLastError(error) };
                0
            }
        },
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcAddress(module: Handle, symbol: *const u8) -> *const c_void {
    let nested = match request(ModuleRequest {
        operation: 10,
        ..ModuleRequest::default()
    }) {
        Ok(phase) => phase != 0,
        Err(error) => {
            unsafe { SetLastError(error) };
            return core::ptr::null();
        }
    };
    let mut packet = ModuleRequest {
        operation: 2,
        module: module as u64,
        ..ModuleRequest::default()
    };
    if symbol as usize <= 65535 {
        packet.ordinal = symbol as u32;
    } else {
        let mut length = 0;
        while length < 512 && unsafe { symbol.add(length).read() } != 0 {
            length += 1;
        }
        if length == 512 {
            unsafe { SetLastError(127) };
            return core::ptr::null();
        }
        packet.name = symbol as u64;
        packet.units = length as u32;
    }
    match request(packet) {
        Ok(address) => {
            if !nested {
                if let Err(error) = crate::loader::finish_loading() {
                    unsafe { SetLastError(error) };
                    return core::ptr::null();
                }
            }
            address as *const c_void
        }
        Err(error) => {
            unsafe { SetLastError(error) };
            core::ptr::null()
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeLibrary(module: Handle) -> i32 {
    match request(ModuleRequest {
        operation: 3,
        module: module as u64,
        ..ModuleRequest::default()
    }) {
        Ok(_) if module & 3 != 0 => 1,
        Ok(_) => match crate::loader::finish_unloading() {
            Ok(()) => 1,
            Err(error) => {
                unsafe { SetLastError(error) };
                0
            }
        },
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleFileNameW(
    module: Handle,
    buffer: *mut u16,
    size: u32,
) -> u32 {
    if size == 0 {
        unsafe { SetLastError(122) };
        return 0;
    }
    if buffer.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    match request(ModuleRequest {
        operation: 12,
        module: module as u64,
        name: buffer as u64,
        units: size.min(512),
        ..ModuleRequest::default()
    }) {
        Ok(length) if length >= size as usize => {
            unsafe { SetLastError(122) };
            size
        }
        Ok(length) => length as u32,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
