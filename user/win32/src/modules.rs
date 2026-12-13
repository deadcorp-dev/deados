//! Public module APIs over the process owner's real catalogue and mappings.
use crate::{Handle, SetLastError, process::units};
use core::ffi::c_void;
use deados_abi::{LOADER_BUSY, MODULE_SERVICE, ModuleRequest};
/// A loader operation while another thread owns the process loader waits
/// for that transaction to end and retries, like the NT loader lock.
pub(crate) fn request(packet: ModuleRequest) -> Result<usize, u32> {
    request_wide(packet).map(|value| value as usize)
}

// A lookup or retained startup module must not finish its caller's
// transaction and recursively run the remaining initialization callbacks.
fn in_callback() -> Result<bool, u32> {
    request(ModuleRequest {
        operation: 10,
        ..ModuleRequest::default()
    })
    .map(|phase| phase != 0)
}

/// The kernel's whole 64-bit output. Some operations pack two 32-bit values,
/// which a 32-bit `usize` would truncate.
fn request_wide(mut packet: ModuleRequest) -> Result<u64, u32> {
    let mut output = 0u64;
    packet.output = (&raw mut output) as u64;
    let mut status: u64;
    loop {
        status = unsafe { crate::arch::service(MODULE_SERVICE, &[(&raw const packet) as u64]) } as u32 as u64;
        if status != u64::from(LOADER_BUSY) {
            break;
        }
        unsafe { crate::ntdll::invoke(deados_abi::THREAD_SERVICE, 13, 0, 0, 0, 0, 0) };
    }
    if status == 0 {
        Ok(output)
    } else {
        Err(status as u32)
    }
}

/// A checked module data-directory descriptor. No image-wide Rust slice is
/// formed: PE section gaps need not be mapped or readable.
pub(crate) fn directory(module: Handle, index: u32) -> Result<Option<deados_pe::Directory>, u32> {
    let value = request_wide(ModuleRequest {
        operation: 5,
        module: module as u64,
        ordinal: index,
        ..ModuleRequest::default()
    })?;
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
    if text.is_empty() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let nested = match in_callback() {
        Ok(value) => value,
        Err(error) => {
            unsafe { SetLastError(error) };
            return 0;
        }
    };
    match request(ModuleRequest {
        operation: 1,
        flags,
        name: name as u64,
        units: text.len() as u32,
        ..ModuleRequest::default()
    }) {
        Ok(handle) if nested => {
            let _ = crate::loader_lists::refresh();
            handle
        }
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
pub unsafe extern "system" fn LoadLibraryW(name: *const u16) -> Handle {
    unsafe { LoadLibraryExW(name, 0, 0) }
}
/// TRUE leaves the last error unchanged. A module with static TLS keeps its
/// thread notifications; an unknown module fails with ERROR_MOD_NOT_FOUND.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DisableThreadLibraryCalls(module: Handle) -> i32 {
    match request(ModuleRequest {
        operation: 15,
        module: module as u64,
        ..ModuleRequest::default()
    }) {
        Ok(_) => 1,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetProcAddress(module: Handle, symbol: *const u8) -> *const c_void {
    let nested = match in_callback() {
        Ok(value) => value,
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
/// A module's full path, NUL-terminated, for provider callers; it does not
/// change the last error.
pub(crate) fn file_name(module: Handle, output: &mut [u16; 512]) -> Result<usize, u32> {
    request(ModuleRequest {
        operation: 12,
        module: module as u64,
        name: output.as_mut_ptr() as u64,
        units: output.len() as u32,
        ..ModuleRequest::default()
    })
}

/// The module's full path, NUL-terminated, into at most `size` units.
/// Truncation keeps a NUL-terminated prefix and reports `size` with
/// ERROR_INSUFFICIENT_BUFFER; success sets the last error to zero, as
/// Windows does. An unwritable buffer faults like the native copy.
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
        Ok(length) => {
            unsafe { SetLastError(0) };
            length as u32
        }
        Err(998) => {
            // The kernel could not write the result: store it here instead,
            // raising the caller's access violation.
            unsafe { buffer.write_volatile(0) };
            unsafe { SetLastError(998) };
            0
        }
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

/// GetModuleFileNameW converted to the ANSI code page, with the same size,
/// truncation and last-error rules counted in bytes.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetModuleFileNameA(
    module: Handle,
    buffer: *mut u8,
    size: u32,
) -> u32 {
    if size == 0 {
        unsafe { SetLastError(122) };
        return 0;
    }
    let mut wide = [0u16; 512];
    let length = match file_name(module, &mut wide) {
        Ok(length) => length,
        Err(error) => {
            unsafe { SetLastError(error) };
            return 0;
        }
    };
    let bytes = char::decode_utf16(wide[..length].iter().copied())
        .map(|value| value.map_or(b'?', crate::nls::codepage::encode_scalar));
    let count = bytes.clone().count();
    let copied = count.min(size as usize - 1);
    for (index, byte) in bytes.take(copied).enumerate() {
        unsafe { buffer.add(index).write(byte) };
    }
    unsafe { buffer.add(copied).write(0) };
    if count >= size as usize {
        unsafe { SetLastError(122) };
        size
    } else {
        unsafe { SetLastError(0) };
        count as u32
    }
}

/// An ANSI module name in the UTF-16 form LoadLibraryExW takes. Names the
/// ANSI_STRING conversion cannot hold fail as on Windows: 65535 bytes or
/// more with ERROR_FILENAME_EXCED_RANGE, 32767 or more with
/// ERROR_INVALID_PARAMETER. Longer names than LoadLibraryExW accepts fail
/// as it would.
unsafe fn wide_module_name(name: *const u8, output: &mut [u16; 513]) -> Result<*const u16, u32> {
    if name.is_null() {
        return Err(87);
    }
    let mut length = 0;
    while unsafe { name.add(length).read() } != 0 {
        length += 1;
        if length == 65535 {
            return Err(206);
        }
    }
    if length >= 32767 {
        return Err(87);
    }
    if length >= output.len() {
        return Err(206);
    }
    for index in 0..length {
        output[index] = crate::nls::codepage::decode_byte(unsafe { name.add(index).read() });
    }
    output[length] = 0;
    Ok(output.as_ptr())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadLibraryExA(name: *const u8, file: Handle, flags: u32) -> Handle {
    let mut wide = [0; 513];
    match unsafe { wide_module_name(name, &mut wide) } {
        Ok(name) => unsafe { LoadLibraryExW(name, file, flags) },
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadLibraryA(name: *const u8) -> Handle {
    unsafe { LoadLibraryExA(name, 0, 0) }
}

/// The registered DLL directory text, owned here until replaced.
static mut DLL_DIRECTORY: Option<alloc::boxed::Box<[u16]>> = None;
static mut DLL_DIRECTORY_LOCK: deados_bindings::SrwLock = deados_bindings::SrwLock { ptr: 0 };

/// SetDllDirectoryW: a path follows the application directory in the
/// search and replaces the current directory; an empty string only removes
/// the current directory; NULL restores the default. The path is kept as
/// given, so a relative one resolves against the current directory at each
/// load. A ';' or a length of 32767 units or more is ERROR_INVALID_PARAMETER.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDllDirectoryW(path: *const u16) -> i32 {
    let copy = if path.is_null() {
        None
    } else {
        let Some(text) = (unsafe { units(path, 32766) }) else {
            unsafe { SetLastError(87) };
            return 0;
        };
        if text.contains(&59) {
            unsafe { SetLastError(87) };
            return 0;
        }
        let mut copy = alloc::vec::Vec::new();
        if copy.try_reserve_exact(text.len().max(1)).is_err() {
            unsafe { SetLastError(8) };
            return 0;
        }
        copy.extend_from_slice(text);
        copy.resize(copy.capacity().max(1), 0);
        Some((copy.into_boxed_slice(), text.len()))
    };
    let lock = &raw mut DLL_DIRECTORY_LOCK;
    unsafe { crate::synchronization::AcquireSRWLockExclusive(lock) };
    let (address, count) = copy.as_ref().map_or((0, 0), |(text, length)| {
        (text.as_ptr() as u64, *length as u32)
    });
    let result = request(ModuleRequest {
        operation: 16,
        name: address,
        units: count,
        ..ModuleRequest::default()
    });
    // The kernel no longer reads the previous text once it has the new one.
    let previous = match result {
        Ok(_) => unsafe {
            core::mem::replace(&mut *(&raw mut DLL_DIRECTORY), copy.map(|(text, _)| text))
        },
        Err(_) => None,
    };
    unsafe { crate::synchronization::ReleaseSRWLockExclusive(lock) };
    drop(previous);
    match result {
        Ok(_) => 1,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDefaultDllDirectories(flags: u32) -> i32 {
    match request(ModuleRequest { operation: 18, flags, ..Default::default() }) {
        Ok(_) => 1,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}
