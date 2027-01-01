//! File provider: documented Win32 calls over captured NT File operations.
#![allow(non_snake_case)]
use crate::{
    Handle,
    nls::codepage::decode_byte,
    ntdll::{self, ObjectAttributes, UnicodeString},
};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr};
#[repr(C)]
#[derive(Default)]
pub struct IoStatusBlock {
    pub status: u32,
    #[cfg(target_pointer_width = "64")]
    pub padding: u32,
    pub information: usize,
}
const _: () = {
    let word = size_of::<usize>();
    assert!(size_of::<IoStatusBlock>() == 2 * word);
    assert!(core::mem::offset_of!(IoStatusBlock, information) == word);
};
pub type IoApcRoutine = unsafe extern "system" fn(*mut c_void, *mut IoStatusBlock, u32);
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryDirectoryFileEx(
    handle: Handle,
    event: Handle,
    apc: Option<IoApcRoutine>,
    context: *mut c_void,
    io: *mut IoStatusBlock,
    output: *mut c_void,
    length: u32,
    class: u32,
    flags: u32,
    expression: *const UnicodeString,
) -> i32 {
    unsafe {
        ntdll::invoke11(
            0x14d,
            handle as u64,
            event as u64,
            apc.map_or(0, |p| p as *const () as u64),
            context as u64,
            [
                io as u64,
                output as u64,
                length as u64,
                class as u64,
                flags as u64,
                expression as u64,
                0,
            ],
        )
    }
}
ntdll::native! { 0x55;
pub unsafe extern "system" fn NtCreateFile(
    output: *mut Handle,
    access: u32,
    attributes: *const ObjectAttributes,
    io: *mut IoStatusBlock,
    allocation: *const i64,
    file_attributes: u32,
    share: u32,
    disposition: u32,
    options: u32,
    ea: *const c_void,
    ea_bytes: u32,
) -> i32 {
    unsafe {
        ntdll::invoke11(
            SERVICE,
            output as u64,
            access as u64,
            attributes as u64,
            io as u64,
            [
                allocation as u64,
                file_attributes as u64,
                share as u64,
                disposition as u64,
                options as u64,
                ea as u64,
                ea_bytes as u64,
            ],
        )
    }
}
}
ntdll::native! { 0x33;
pub unsafe extern "system" fn NtOpenFile(
    output: *mut Handle,
    access: u32,
    attributes: *const ObjectAttributes,
    io: *mut IoStatusBlock,
    share: u32,
    options: u32,
) -> i32 {
    unsafe {
        ntdll::invoke(
            SERVICE,
            output as u64,
            access as u64,
            attributes as u64,
            io as u64,
            share as u64,
            options as u64,
        )
    }
}
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtReadFile(
    handle: Handle,
    event: Handle,
    apc: Option<IoApcRoutine>,
    context: *mut c_void,
    io: *mut IoStatusBlock,
    output: *mut c_void,
    length: u32,
    offset: *const i64,
    key: *const u32,
) -> i32 {
    if event == 0 && apc.is_none() && context.is_null() && offset.is_null() && key.is_null()
        && let kind @ (1 | 2 | 4) = crate::channels::kind(handle)
    {
        return unsafe { crate::streams::native_pipe(kind, handle, io, output, length, false) };
    }
    unsafe {
        ntdll::invoke9(
            6,
            handle as u64,
            event as u64,
            apc.map_or(0, |p| p as *const () as u64),
            context as u64,
            [
                io as u64,
                output as u64,
                length as u64,
                offset as u64,
                key as u64,
            ],
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtWriteFile(
    handle: Handle,
    event: Handle,
    apc: Option<IoApcRoutine>,
    context: *mut c_void,
    io: *mut IoStatusBlock,
    input: *const c_void,
    length: u32,
    offset: *const i64,
    key: *const u32,
) -> i32 {
    if event == 0 && apc.is_none() && context.is_null() && offset.is_null() && key.is_null()
        && let kind @ (1 | 2 | 4) = crate::channels::kind(handle)
    {
        return unsafe { crate::streams::native_pipe(kind, handle, io, input.cast_mut(), length, true) };
    }
    unsafe {
        ntdll::invoke9(
            8,
            handle as u64,
            event as u64,
            apc.map_or(0, |p| p as *const () as u64),
            context as u64,
            [
                io as u64,
                input as u64,
                length as u64,
                offset as u64,
                key as u64,
            ],
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtFlushBuffersFile(handle: Handle, io: *mut IoStatusBlock) -> i32 {
    unsafe { ntdll::invoke(0x4b, handle as u64, io as u64, 0, 0, 0, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtQueryInformationFile(
    handle: Handle,
    io: *mut IoStatusBlock,
    output: *mut c_void,
    length: u32,
    class: u32,
) -> i32 {
    unsafe {
        ntdll::invoke(
            0x11,
            handle as u64,
            io as u64,
            output as u64,
            length as u64,
            class as u64,
            0,
        )
    }
}
ntdll::native! { 0x27;
pub unsafe extern "system" fn NtSetInformationFile(
    handle: Handle,
    io: *mut IoStatusBlock,
    input: *const c_void,
    length: u32,
    class: u32,
) -> i32 {
    unsafe {
        ntdll::invoke(
            SERVICE,
            handle as u64,
            io as u64,
            input as u64,
            length as u64,
            class as u64,
            0,
        )
    }
}
}
ntdll::native! { 0x3d;
pub unsafe extern "system" fn NtQueryAttributesFile(
    attributes: *const deados_bindings::ntdll::ObjectAttributes,
    output: *mut c_void,
) -> i32 {
    unsafe { ntdll::invoke(SERVICE, attributes as u64, output as u64, 0, 0, 0, 0) }
}
}
ntdll::native! { 0x151;
pub unsafe extern "system" fn NtQueryFullAttributesFile(
    attributes: *const deados_bindings::ntdll::ObjectAttributes,
    output: *mut c_void,
) -> i32 {
    unsafe { ntdll::invoke(SERVICE, attributes as u64, output as u64, 0, 0, 0, 0) }
}
}

type AttributeQuery =
    unsafe extern "system" fn(*const deados_bindings::ntdll::ObjectAttributes, *mut c_void) -> i32;
pub fn status_error(status: i32) -> u32 {
    match status as u32 {
        0 => 0,
        0x8000000d => 299,
        0xc0000054 | 0xc0000055 => 33,
        0xc0000077 => 1336,
        0xc000007e => 158,
        0xc0000604 => 1655,
        0xc0000005 => 998,
        0xc0000008 | 0xc0000024 => 6,
        0xc000000d | 0xc0000045 => 87,
        0xc0000004 => 24,
        0xc000002d => 487,
        0xc000010a => 5,
        0xc0000017 | 0xc0000040 => 8,
        0xc0000020 | 0xc000007b | 0xc000012f => 193,
        0xc0000087 => 14,
        0xc0000018 | 0xc0000019 => 487,
        0xc000001f | 0xc000004e => 5,
        0xc0000220 => 1132,
        0xc0000243 => 1224,
        0xc000011e => 1006,
        0xc000001a => 87,
        0xc000000f => 2,
        0x80000006 => 18,
        0xc00000ab | 0xc00000ac | 0xc00000ae => 231,
        0xc00000b0 => 233,
        0xc00000b1 | 0xc00000d9 => 232,
        0xc00000b2 => 535,
        0xc00000b3 => 536,
        0xc000014b => 109,
        0xc0000002 | 0xc0000010 => 1,
        0xc0000003 | 0xc000000b | 0xc0000030 => 87,
        0xc000007c => 1008,
        0xc00000a5 => 1346,
        0xc00000a8 => 1349,
        0xc0000059 => 1306,
        0xc000010b => 1367,
        0x80000002 => 998,
        0xc0000428 => 577,
        0xc0000011 => 38,
        0xc0000120 => 995,
        0xc0000241 => 1236,
        0xc0000225 => 1168,
        0xc0000022 => 5,
        0xc0000023 => 122,
        0xc0000033 => 123,
        0xc0000034 => 2,
        0xc0000035 => 80,
        0xc000003a => 3,
        0xc0000043 => 32,
        0xc0000046 => 288,
        0xc0000047 => 298,
        0xc000004a => 156,
        0xc000004b => 5,
        0xc0000191 => 587,
        0xc0000121 => 5,
        0xc0000056 => 303,
        0xc0000101 => 145,
        0xc000007f => 112,
        0xc0000185 => 1117,
        0xc000009a => 8,
        0xc00000ba => 5,
        0xc00000d4 => 17,
        0xc0000103 => 267,
        0xc000014f => 1005,
        0xc00000bb => 50,
        0x80000005 => 234,
        _ => 317,
    }
}
fn failure(status: i32) -> i32 {
    unsafe {
        crate::SetLastError(status_error(status));
    }
    0
}
/// Converts a Win32 name to an NT path. Windows reports a NULL or empty name
/// as a missing path.
pub(crate) unsafe fn path(name: *const u16, output: &mut [u16; 512]) -> Result<usize, i32> {
    if name.is_null() || unsafe { name.read() } == 0 {
        return Err(0xc000003au32 as i32);
    }
    let mut length = 0;
    while length < 508 && unsafe { *name.add(length) } != 0 {
        length += 1;
    }
    if length == 508 {
        return Err(0xc0000033u32 as i32);
    }
    let input = unsafe { core::slice::from_raw_parts(name, length) };
    if input.starts_with(&[92, 63, 63, 92])
        || input.starts_with(&[92, 68, 101, 118, 105, 99, 101, 92])
    {
        output[..length].copy_from_slice(input);
        return Ok(length);
    }
    let mut directory = [0; 512];
    let count = unsafe { crate::GetCurrentDirectoryW(512, directory.as_mut_ptr()) };
    if count == 0 || count >= 512 {
        return Err(0xc000003au32 as i32);
    }
    output[..4].copy_from_slice(&[92, 63, 63, 92]);
    deados_filename::path::full_name(input, &directory[..count as usize], &mut output[4..])
        .map(|n| n + 4)
        .map_err(|error| match error {
            206 => 0xc0000106u32 as i32,
            123 => 0xc0000033u32 as i32,
            _ => 0xc000003au32 as i32,
        })
}

/// A file name from an ANSI entry point, decoded through the ANSI code page.
pub(crate) struct WideName(Option<Vec<u16>>);

impl WideName {
    /// A NULL name stays NULL. Windows converts names of up to 32,766 bytes;
    /// longer names fail with ERROR_INVALID_PARAMETER, and names of 65,535
    /// bytes or more with ERROR_FILENAME_EXCED_RANGE.
    pub(crate) unsafe fn from_ansi(name: *const u8) -> Result<Self, u32> {
        if name.is_null() {
            return Ok(Self(None));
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
        let mut wide = Vec::new();
        wide.try_reserve_exact(length + 1).map_err(|_| 8u32)?;
        wide.extend((0..length).map(|index| decode_byte(unsafe { name.add(index).read() })));
        wide.push(0);
        Ok(Self(Some(wide)))
    }

    pub(crate) fn as_ptr(&self) -> *const u16 {
        self.0.as_ref().map_or(ptr::null(), |wide| wide.as_ptr())
    }
}

/// `CreateFileW` for provider callers: the last error changes only on
/// failure, or to report whether CREATE_ALWAYS and OPEN_ALWAYS found a file.
/// Like Windows, every handle also receives SYNCHRONIZE and
/// FILE_READ_ATTRIBUTES, so access 0 opens a handle for synchronous queries.
pub(crate) unsafe fn open(
    name: *const u16,
    access: u32,
    share: u32,
    security: *const c_void,
    creation: u32,
    flags: u32,
    template: Handle,
) -> Handle {
    if !(1..=5).contains(&creation) || creation == 5 && access & 0x40000000 == 0 {
        failure(0xc000000du32 as i32);
        return usize::MAX;
    }
    let inherit = if security.is_null() {
        false
    } else {
        let security = unsafe {
            security
                .cast::<deados_bindings::SecurityAttributes>()
                .read_unaligned()
        };
        // OPEN_EXISTING never applies a new object's security descriptor.
        if !security.descriptor.is_null() && creation != 3 {
            failure(0xc00000bbu32 as i32);
            return usize::MAX;
        }
        security.inherit != 0
    };
    if template == 0 {
        if let Some(h) = unsafe { crate::streams::open_null(name, access, creation, flags, inherit) } {
            return h;
        }
        if let Some(h) = unsafe { crate::serial::open(name,access,share,creation,flags,inherit) } {
            return h;
        }
        if let Some(h) = unsafe { crate::channels::client(name,access,creation,flags,inherit) } {
            return h;
        }
    }
    // The supported file systems expose no reparse points. Opening the
    // entry itself therefore uses the normal lookup and sharing checks.
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    if template != 0
        || flags & !(0x4e00_ffff | FILE_FLAG_OPEN_REPARSE_POINT) != 0
        || (creation == 2 && flags & FILE_FLAG_OPEN_REPARSE_POINT != 0)
    {
        failure(0xc00000bbu32 as i32);
        return usize::MAX;
    }
    let mut buffer = [0; 512];
    let length = match unsafe { path(name, &mut buffer) } {
        Ok(n) => n,
        Err(status) => {
            failure(status);
            return usize::MAX;
        }
    };
    let unicode = UnicodeString::from_slice(&buffer[..length]);
    let mut attributes = ObjectAttributes::new(0, &unicode);
    if inherit {
        attributes.attributes |= 2; // OBJ_INHERIT
    }
    let mut output = 0;
    let mut io = IoStatusBlock::default();
    let cleanup = flags & 0x04000000 != 0;
    let options = 0x20
        | if cleanup { 0x1000 } else { 0 }
        | if flags & 0x02000000 != 0 {
            0x4000
        } else {
            0x40
        };
    let status = unsafe {
        NtCreateFile(
            &mut output,
            access | 0x100080 | if cleanup { 0x10000 } else { 0 },
            &attributes,
            &mut io,
            ptr::null(),
            flags & 0xffff,
            share,
            match creation {
                1 => 2,
                2 => 5,
                3 => 1,
                4 => 3,
                // TRUNCATE_EXISTING preserves hidden/system attributes.
                // Open first and set EOF, independent of the creation flags.
                5 => 1,
                _ => unreachable!(),
            },
            options,
            ptr::null(),
            0,
        )
    };
    if status < 0 {
        if status as u32 == 0xc0000056 {
            unsafe { crate::SetLastError(5) };
        } else {
            failure(status);
        }
        usize::MAX
    } else {
        if flags & 0x40000000 != 0 {
            if let Err(e) = crate::completion::call(4, output, 0, 0) {
                unsafe { ntdll::NtClose(output) };
                crate::completion::fail(e);
                return usize::MAX;
            }
        }
        if creation == 5 && unsafe { SetEndOfFile(output) } == 0 {
            unsafe { ntdll::NtClose(output) };
            return usize::MAX;
        }
        if creation == 4 || creation == 2 {
            unsafe {
                crate::SetLastError(if matches!(io.information, 1 | 3) {
                    183
                } else {
                    0
                });
            }
        }
        output
    }
}
/// A successful call sets the last error to ERROR_ALREADY_EXISTS when
/// CREATE_ALWAYS or OPEN_ALWAYS found the file, and to zero otherwise.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFileW(
    name: *const u16,
    access: u32,
    share: u32,
    security: *const c_void,
    creation: u32,
    flags: u32,
    template: Handle,
) -> Handle {
    let handle = unsafe { open(name, access, share, security, creation, flags, template) };
    if handle != usize::MAX && !matches!(creation, 2 | 4) {
        unsafe { crate::SetLastError(0) };
    }
    handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFileA(
    name: *const u8,
    access: u32,
    share: u32,
    security: *const c_void,
    creation: u32,
    flags: u32,
    template: Handle,
) -> Handle {
    match unsafe { WideName::from_ansi(name) } {
        Ok(wide) => unsafe {
            CreateFileW(
                wide.as_ptr(),
                access,
                share,
                security,
                creation,
                flags,
                template,
            )
        },
        Err(error) => {
            unsafe { crate::SetLastError(error) };
            usize::MAX
        }
    }
}
mod metadata;
pub use metadata::{
    CompareFileTime, GetFileTime, GetFileInformationByHandle, GetFileInformationByHandleEx,
    GetFileType, SetFileInformationByHandle, SetFileTime,
};
mod transfer;
pub use transfer::{CopyFileW, MoveFileExW, MoveFileW, SetFileAttributesW};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteFileW(name: *const u16) -> i32 {
    let handle = unsafe { open(name, 0x110000, 7, ptr::null(), 3, 0x80, 0) };
    if handle == usize::MAX {
        return 0;
    }
    let mut io = IoStatusBlock::default();
    let deleting = 1u8;
    let status =
        unsafe { NtSetInformationFile(handle, &mut io, (&deleting as *const u8).cast(), 1, 13) };
    let closed = unsafe { ntdll::NtClose(handle) };
    if status < 0 {
        failure(status)
    } else if closed < 0 {
        failure(closed)
    } else {
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReplaceFileW(
    destination: *const u16,
    source: *const u16,
    backup: *const u16,
    flags: u32,
    exclude: *const c_void,
    reserved: *const c_void,
) -> i32 {
    if flags & !6 != 0 || !exclude.is_null() || !reserved.is_null() {
        return failure(0xc00000bbu32 as i32);
    }
    if destination.is_null() || source.is_null() {
        return failure(0xc000000du32 as i32);
    }
    let mut dest_name = [0; 512];
    let mut src_name = [0; 512];
    let mut backup_name = [0; 512];
    let capture =
        |input: *const u16, output: &mut [u16; 512]| -> Result<deados_abi::FilePath, i32> {
            let length = unsafe { path(input, output) }?;
            Ok(deados_abi::FilePath {
                address: output.as_ptr() as u64,
                units: length as u32,
                reserved: 0,
            })
        };
    let destination = match capture(destination, &mut dest_name) {
        Ok(n) => n,
        Err(s) => return failure(s),
    };
    let source = match capture(source, &mut src_name) {
        Ok(n) => n,
        Err(s) => return failure(s),
    };
    let backup = if backup.is_null() {
        deados_abi::FilePath::default()
    } else {
        match capture(backup, &mut backup_name) {
            Ok(n) => n,
            Err(s) => return failure(s),
        }
    };
    let request = deados_abi::FileReplace {
        version: 1,
        destination,
        source,
        backup,
        ..deados_abi::FileReplace::default()
    };
    let status = unsafe {
        ntdll::invoke(
            deados_abi::FILE_REPLACE_SERVICE,
            &request as *const _ as u64,
            0,
            0,
            0,
            0,
            0,
        )
    };
    if status < 0 { failure(status) } else { 1 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateDirectoryW(name: *const u16, security: *const c_void) -> i32 {
    if !security.is_null() {
        return failure(0xc00000bbu32 as i32);
    }
    let mut buffer = [0; 512];
    let length = match unsafe { path(name, &mut buffer) } {
        Ok(n) => n,
        Err(status) => return failure(status),
    };
    let unicode = UnicodeString::from_slice(&buffer[..length]);
    let attributes = ObjectAttributes::new(0, &unicode);
    let mut handle = 0;
    let mut io = IoStatusBlock::default();
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            0x100001,
            &attributes,
            &mut io,
            ptr::null(),
            16,
            7,
            2,
            0x21,
            ptr::null(),
            0,
        )
    };
    if status < 0 {
        if status as u32 == 0xc0000035 {
            unsafe {
                crate::SetLastError(183);
            }
            return 0;
        }
        return failure(status);
    }
    unsafe {
        ntdll::NtClose(handle);
    }
    1
}
/// Opens a directory for deletion and removes it when the handle closes.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemoveDirectoryW(name: *const u16) -> i32 {
    let mut buffer = [0; 512];
    let length = match unsafe { path(name, &mut buffer) } {
        Ok(length) => length,
        Err(status) => return failure(status),
    };
    let directory = match open_directory(&buffer[..length], 0x110000) {
        Ok(handle) => handle,
        Err(status) => return failure(status),
    };
    // Windows holds each process's current directory open without delete
    // sharing, so removing it fails with ERROR_SHARING_VIOLATION.
    let status = if is_current_directory(directory) {
        0xc0000043u32 as i32
    } else {
        let mut io = IoStatusBlock::default();
        let deleting = 1u8;
        unsafe { NtSetInformationFile(directory, &mut io, (&raw const deleting).cast(), 1, 13) }
    };
    let closed = unsafe { ntdll::NtClose(directory) };
    if status < 0 {
        failure(status)
    } else if closed < 0 {
        failure(closed)
    } else {
        1
    }
}

/// Opens an NT directory path with backup intent.
fn open_directory(name: &[u16], access: u32) -> Result<Handle, i32> {
    open_native(name, access, 0x4021)
}

fn open_native(name: &[u16], access: u32, options: u32) -> Result<Handle, i32> {
    let unicode = UnicodeString::from_slice(name);
    let attributes = ObjectAttributes::new(0, &unicode);
    let mut handle = 0;
    let mut io = IoStatusBlock::default();
    let status = unsafe { NtOpenFile(&mut handle, access, &attributes, &mut io, 7, options) };
    if status < 0 { Err(status) } else { Ok(handle) }
}

/// Compares the volume and file identity of `directory` with the process's
/// current directory.
fn is_current_directory(directory: Handle) -> bool {
    let Some(handle) = current_directory_handle() else {
        return false;
    };
    let same = file_identity(handle).is_ok_and(|current| file_identity(directory) == Ok(current));
    unsafe { ntdll::NtClose(handle) };
    same
}

fn file_identity(handle: Handle) -> Result<[u64; 3], i32> {
    let mut output = [0u64; 3];
    let mut io = IoStatusBlock::default();
    let status =
        unsafe { NtQueryInformationFile(handle, &mut io, output.as_mut_ptr().cast(), 24, 59) };
    if status < 0 { Err(status) } else { Ok(output) }
}

fn current_directory_handle() -> Option<Handle> {
    let mut current = [0u16; 512];
    let count = unsafe { crate::GetCurrentDirectoryW(512, current.as_mut_ptr()) } as usize;
    let mut native = [0u16; 512];
    if count == 0 || count >= current.len() {
        return None;
    }
    let length = unsafe { path(current.as_ptr(), &mut native) }.ok()?;
    open_directory(&native[..length], 0x100080).ok()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadFile(
    handle: Handle,
    output: *mut c_void,
    length: u32,
    returned: *mut u32,
    overlapped: *mut c_void,
) -> i32 {
    if !returned.is_null() {
        unsafe {
            returned.write(0);
        }
    }
    if overlapped.is_null() && crate::console::owns_handle(handle) {
        return unsafe { crate::console::ReadConsoleA(handle, output.cast(), length, returned, ptr::null()) };
    }
    let kind = crate::channels::kind(handle);
    if matches!(kind, 1 | 3) {
        return unsafe {
            crate::channels::transfer(9, handle, output as *mut c_void, length, returned, overlapped, ptr::null_mut(), 0)
        };
    }
    if !overlapped.is_null() {
        return unsafe {
            crate::completion::transfer(handle, output as *mut c_void, length, returned, overlapped.cast(), false)
        };
    }
    if matches!(kind, 2 | 4) {
        return unsafe { crate::streams::transfer(handle, output as *mut c_void, length, returned, false) };
    }
    let mut io = IoStatusBlock::default();
    let status = unsafe {
        NtReadFile(
            handle,
            0,
            None,
            ptr::null_mut(),
            &mut io,
            output,
            length,
            ptr::null(),
            ptr::null(),
        )
    };
    if status < 0 && status as u32 != 0xc0000011 {
        return failure(status);
    }
    if !returned.is_null() {
        unsafe {
            returned.write(io.information as u32);
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WriteFile(
    handle: Handle,
    input: *const c_void,
    length: u32,
    returned: *mut u32,
    overlapped: *mut c_void,
) -> i32 {
    if !returned.is_null() {
        unsafe {
            returned.write(0);
        }
    }
    if overlapped.is_null() && crate::console::owns_handle(handle) {
        return unsafe { crate::console::WriteConsoleA(handle, input.cast(), length, returned, ptr::null_mut()) };
    }
    let kind = crate::channels::kind(handle);
    if matches!(kind, 1 | 3) {
        return unsafe {
            crate::channels::transfer(10, handle, input as *mut c_void, length, returned, overlapped, ptr::null_mut(), 0)
        };
    }
    if !overlapped.is_null() {
        return unsafe {
            crate::completion::transfer(handle, input as *mut c_void, length, returned, overlapped.cast(), true)
        };
    }
    if matches!(kind, 2 | 4) {
        return unsafe { crate::streams::transfer(handle, input as *mut c_void, length, returned, true) };
    }
    let mut io = IoStatusBlock::default();
    let status = unsafe {
        NtWriteFile(
            handle,
            0,
            None,
            ptr::null_mut(),
            &mut io,
            input,
            length,
            ptr::null(),
            ptr::null(),
        )
    };
    if status < 0 {
        return failure(status);
    }
    if !returned.is_null() {
        unsafe {
            returned.write(io.information as u32);
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlushFileBuffers(handle: Handle) -> i32 {
    let mut io = IoStatusBlock::default();
    let status = unsafe { NtFlushBuffersFile(handle, &mut io) };
    if status < 0 { failure(status) } else { 1 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetEndOfFile(handle: Handle) -> i32 {
    let mut io = IoStatusBlock::default();
    let mut position = 0i64;
    let status = unsafe {
        NtQueryInformationFile(handle, &mut io, (&mut position as *mut i64).cast(), 8, 14)
    };
    if status < 0 {
        return failure(status);
    }
    let status =
        unsafe { NtSetInformationFile(handle, &mut io, (&position as *const i64).cast(), 8, 20) };
    if status < 0 { failure(status) } else { 1 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileSizeEx(handle: Handle, output: *mut i64) -> i32 {
    if output.is_null() {
        return failure(0xc000000du32 as i32);
    }
    let mut packet = [0u64; 3];
    let mut io = IoStatusBlock::default();
    let status =
        unsafe { NtQueryInformationFile(handle, &mut io, packet.as_mut_ptr().cast(), 24, 5) };
    if status < 0 {
        return failure(status);
    }
    unsafe {
        output.write(packet[1] as i64);
    }
    1
}
/// Returns the low word of the size and stores the high word. A low word of
/// INVALID_FILE_SIZE sets the last error to zero so callers can tell it from
/// a failure.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileSize(handle: Handle, high: *mut u32) -> u32 {
    let mut packet = [0u64; 3];
    let mut io = IoStatusBlock::default();
    let status =
        unsafe { NtQueryInformationFile(handle, &mut io, packet.as_mut_ptr().cast(), 24, 5) };
    if status < 0 {
        failure(status);
        return u32::MAX;
    }
    let size = packet[1];
    if !high.is_null() {
        unsafe { high.write_unaligned((size >> 32) as u32) };
    }
    if size as u32 == u32::MAX {
        unsafe { crate::SetLastError(0) };
    }
    size as u32
}
fn seek(
    handle: Handle,
    distance: i64,
    method: u32,
    maximum: u64,
) -> Result<u64, u32> {
    let mut io = IoStatusBlock::default();
    let mut packet = [0u64; 3];
    let origin = match method {
        0 => 0,
        1 | 2 => {
            let status = unsafe {
                NtQueryInformationFile(
                    handle,
                    &mut io,
                    packet.as_mut_ptr().cast(),
                    if method == 1 { 8 } else { 24 },
                    if method == 1 { 14 } else { 5 },
                )
            };
            if status < 0 {
                return Err(status_error(status));
            }
            packet[if method == 1 { 0 } else { 1 }]
        }
        _ => return Err(87),
    };
    let next = origin.checked_add_signed(distance).ok_or(if distance < 0 { 131u32 } else { 87 })?;
    if next > maximum {
        return Err(87);
    }
    let status = unsafe { NtSetInformationFile(handle, &mut io, (&raw const next).cast(), 8, 14) };
    if status < 0 {
        return Err(status_error(status));
    }
    Ok(next)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFilePointerEx(
    handle: Handle,
    distance: i64,
    position: *mut i64,
    method: u32,
) -> i32 {
    let next = match seek(handle, distance, method, i64::MAX as u64) {
        Ok(next) => next,
        Err(error) => {
            unsafe { crate::SetLastError(error) };
            return 0;
        }
    };
    if !position.is_null() {
        unsafe { position.write_unaligned(next as i64) };
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFilePointer(
    handle: Handle,
    low: i32,
    high: *mut i32,
    method: u32,
) -> u32 {
    let (distance, maximum) = if high.is_null() {
        (i64::from(low), u64::from(u32::MAX))
    } else {
        let upper = unsafe { high.read_unaligned() };
        ((i64::from(upper) << 32) | i64::from(low as u32), i64::MAX as u64)
    };
    let next = match seek(handle, distance, method, maximum) {
        Ok(next) => next,
        Err(error) => {
            unsafe { crate::SetLastError(error) };
            return u32::MAX;
        }
    };
    if !high.is_null() {
        unsafe { high.write_unaligned((next >> 32) as i32) };
    }
    let low = next as u32;
    if low == u32::MAX {
        unsafe { crate::SetLastError(0) };
    }
    low
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileAttributesW(name: *const u16) -> u32 {
    let mut output = [0u64; 5];
    let status =
        unsafe { query_path_attributes(NtQueryAttributesFile, name, output.as_mut_ptr().cast()) };
    if status < 0 {
        failure(status);
        u32::MAX
    } else {
        output[4] as u32
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileAttributesA(name: *const u8) -> u32 {
    match unsafe { WideName::from_ansi(name) } {
        Ok(wide) => unsafe { GetFileAttributesW(wide.as_ptr()) },
        Err(error) => {
            unsafe { crate::SetLastError(error) };
            u32::MAX
        }
    }
}

unsafe fn query_path_attributes(
    query: AttributeQuery,
    name: *const u16,
    output: *mut c_void,
) -> i32 {
    let mut buffer = [0; 512];
    let length = match unsafe { path(name, &mut buffer) } {
        Ok(length) => length,
        Err(status) => return status,
    };
    unsafe { query_native_path_attributes(query, &buffer[..length], output) }
}

unsafe fn query_native_path_attributes(
    query: AttributeQuery,
    name: &[u16],
    output: *mut c_void,
) -> i32 {
    use deados_bindings::ntdll::{ObjectAttributes, UnicodeString};
    let length = (name.len() * 2) as u16;
    let unicode = UnicodeString { length, maximum_length: length, buffer: name.as_ptr() };
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: ptr::null_mut(),
        object_name: &unicode,
        attributes: 0x40,
        security_descriptor: ptr::null(),
        security_quality_of_service: ptr::null(),
    };
    unsafe { query(&attributes, output) }
}

pub(crate) fn native_path_attributes(name: &[u16]) -> Result<u32, u32> {
    let mut output = [0u64; 5];
    let status = unsafe {
        query_native_path_attributes(NtQueryAttributesFile, name, output.as_mut_ptr().cast())
    };
    if status < 0 {
        Err(status_error(status))
    } else {
        Ok(output[4] as u32)
    }
}
#[repr(C)]
pub struct FileAttributeData {
    pub attributes: u32,
    pub creation: [u32; 2],
    pub access: [u32; 2],
    pub write: [u32; 2],
    pub size_high: u32,
    pub size_low: u32,
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileAttributesExW(
    name: *const u16,
    class: i32,
    output: *mut FileAttributeData,
) -> i32 {
    if class != 0 || output.is_null() {
        return failure(0xc000000du32 as i32);
    }
    let mut packet = [0u64; 7];
    let status = unsafe {
        query_path_attributes(NtQueryFullAttributesFile, name, packet.as_mut_ptr().cast())
    };
    if status < 0 {
        return failure(status);
    }
    let time = |value: u64| [value as u32, (value >> 32) as u32];
    unsafe {
        output.write(FileAttributeData {
            attributes: packet[6] as u32,
            creation: time(packet[0]),
            access: time(packet[1]),
            write: time(packet[2]),
            size_high: (packet[5] >> 32) as u32,
            size_low: packet[5] as u32,
        });
    }
    1
}

fn alertable_pipe(handle: Handle, data: usize, count: u32, ov: usize, callback: usize, write: bool) -> i32 {
    if ov == 0 || callback == 0 {
        return failure(0xc000000du32 as i32);
    }
    if crate::channels::kind(handle) != 1 {
        return failure(0xc00000bbu32 as i32);
    }
    let args = [data as u64, count.into(), ov as u64, 0, 0, 0, 0, callback as u64];
    match crate::channels::call(if write { 10 } else { 9 }, handle, &args, &mut 0) {
        Ok(_) => 1,
        Err(error) => crate::completion::fail(error),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadFileEx(
    handle: Handle, buffer: *mut u8, count: u32, ov: usize, callback: usize,
) -> i32 {
    alertable_pipe(handle, buffer as usize, count, ov, callback, false)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WriteFileEx(
    handle: Handle, buffer: *const u8, count: u32, ov: usize, callback: usize,
) -> i32 {
    alertable_pipe(handle, buffer as usize, count, ov, callback, true)
}

#[repr(C)]
pub struct CreateFileParameters {
    size: u32,
    attributes: u32,
    flags: u32,
    qos: u32,
    security: *const c_void,
    template: Handle,
}
const _: () = {
    assert!(size_of::<CreateFileParameters>() == 16 + 2 * size_of::<Handle>());
    assert!(core::mem::offset_of!(CreateFileParameters, security) == 16);
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFile2(
    name: *const u16,
    access: u32,
    share: u32,
    creation: u32,
    options: *const CreateFileParameters,
) -> Handle {
    if options.is_null() {
        return unsafe { CreateFileW(name, access, share, ptr::null(), creation, 0, 0) };
    }
    if unsafe { options.cast::<u32>().read() } != size_of::<CreateFileParameters>() as u32 {
        unsafe { crate::SetLastError(87) };
        return Handle::MAX;
    }
    let v = unsafe { &*options };
    unsafe {
        CreateFileW(
            name,
            access,
            share,
            v.security,
            creation,
            v.attributes | v.flags | v.qos,
            v.template,
        )
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReOpenFile(
    handle: Handle,
    access: u32,
    share: u32,
    flags: u32,
) -> Handle {
    // A name lookup cannot safely request delete-on-close before checking
    // identity. Refuse it until the file service supports a relative reopen.
    if flags & 0xffff != 0 || flags & 0x04000000 != 0 {
        unsafe { crate::SetLastError(if flags & 0xffff != 0 { 87 } else { 50 }) };
        return Handle::MAX;
    }
    let original = match file_identity(handle) {
        Ok(id) => id,
        Err(status) => {
            failure(status);
            return Handle::MAX;
        }
    };
    let mut path = [0u16; 564];
    let n = unsafe {
        crate::volumes::GetFinalPathNameByHandleW(handle, path.as_mut_ptr(), path.len() as u32, 0)
    } as usize;
    if n < 6 || n >= path.len() {
        return Handle::MAX;
    }
    let reopened = unsafe {
        CreateFileW(path.as_ptr().add(4), access, share, ptr::null(), 3, flags, 0)
    };
    if reopened != Handle::MAX && file_identity(reopened) != Ok(original) {
        unsafe {
            ntdll::NtClose(reopened);
            crate::SetLastError(2);
        }
        return Handle::MAX;
    }
    reopened
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCompressedFileSizeW(path: *const u16, high: *mut u32) -> u32 {
    let mut info = core::mem::MaybeUninit::uninit();
    if unsafe { GetFileAttributesExW(path, 0, info.as_mut_ptr()) } == 0 {
        return u32::MAX;
    }
    let info = unsafe { info.assume_init() };
    // EOF matches stored length only for ordinary, nonsparse files.
    if info.attributes & (0x200 | 0x800) != 0 {
        unsafe { crate::SetLastError(50) };
        return u32::MAX;
    }
    if !high.is_null() {
        unsafe { high.write(info.size_high) };
    }
    if info.size_low == u32::MAX {
        unsafe { crate::SetLastError(0) }
    }
    info.size_low
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFileValidData(file: Handle, length: i64) -> i32 {
    // No session token carries SeManageVolumePrivilege. Never replace
    // this operation with an EOF extension or expose uninitialized data.
    let mut size = 0;
    if unsafe { GetFileSizeEx(file, &mut size) } == 0 {
        return 0;
    }
    unsafe {
        crate::SetLastError(if length <= 0 || length > size {
            87
        } else {
            1314
        })
    };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFileAttributesExA(
    name: *const u8,
    class: i32,
    output: *mut FileAttributeData,
) -> i32 {
    match unsafe { WideName::from_ansi(name) } {
        Ok(wide) => unsafe { GetFileAttributesExW(wide.as_ptr(), class, output) },
        Err(e) => {
            unsafe { crate::SetLastError(e) };
            0
        }
    }
}
