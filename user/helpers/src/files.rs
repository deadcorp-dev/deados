//! Small Unicode file helpers, independent of the C runtime.
use alloc::{format, vec, vec::Vec};
use core::ptr::{null, null_mut};

use crate::{
    command::terminated,
    runtime::{OwnedHandle, wide},
    *,
};

pub const READ: u32 = 0x8000_0000;
pub const WRITE: u32 = 0x4000_0000;
pub const SHARE_READ: u32 = 1;
pub const SHARE_WRITE: u32 = 2;
pub const SHARE_DELETE: u32 = 4;
pub const CREATE_NEW: u32 = 1;
pub const CREATE_ALWAYS: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;
pub const OPEN_ALWAYS: u32 = 4;
pub const ATTR_DIRECTORY: u32 = 0x10;
pub const INVALID_ATTRIBUTES: u32 = u32::MAX;

pub fn attributes(path: &[u16]) -> u32 {
    unsafe { GetFileAttributesW(terminated(path).as_ptr()) }
}

pub fn open(path: &[u16], access: u32, sharing: u32, disposition: u32) -> Result<OwnedHandle, u32> {
    let path = terminated(path);
    let handle = unsafe {
        CreateFileW(
            path.as_ptr(),
            access,
            sharing,
            null(),
            disposition,
            0x80,
            null_mut(),
        )
    };
    unsafe { OwnedHandle::new(handle).ok_or_else(|| GetLastError()) }
}

pub fn read(file: Handle, data: &mut [u8]) -> Result<usize, u32> {
    let mut count = 0;
    let length = data.len().min(u32::MAX as usize) as u32;
    if unsafe {
        ReadFile(
            file,
            data.as_mut_ptr().cast(),
            length,
            &mut count,
            null_mut(),
        )
    } == 0
    {
        return Err(unsafe { GetLastError() });
    }
    Ok(count as usize)
}

pub fn contents(path: &[u16], limit: usize) -> Result<Vec<u8>, u32> {
    let file = open(
        path,
        READ,
        SHARE_READ | SHARE_WRITE | SHARE_DELETE,
        OPEN_EXISTING,
    )?;
    let mut size = 0i64;
    if unsafe { GetFileSizeEx(file.raw(), &mut size) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    let size = usize::try_from(size).map_err(|_| 223u32)?;
    if size > limit {
        return Err(223); // ERROR_FILE_TOO_LARGE
    }
    let mut data = vec![0; size];
    let mut offset = 0;
    while offset < data.len() {
        let count = read(file.raw(), &mut data[offset..])?;
        if count == 0 {
            data.truncate(offset);
            break;
        }
        offset += count;
    }
    Ok(data)
}

pub fn write_all(file: Handle, mut data: &[u8]) -> Result<(), u32> {
    while !data.is_empty() {
        let mut count = 0;
        let length = data.len().min(u32::MAX as usize) as u32;
        if unsafe { WriteFile(file, data.as_ptr().cast(), length, &mut count, null_mut()) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        if count == 0 {
            return Err(29); // ERROR_WRITE_FAULT
        }
        data = &data[count as usize..];
    }
    Ok(())
}

/// Replace the destination only after all bytes are written to a sibling file.
pub fn replace(path: &[u16], data: &[u8]) -> Result<(), u32> {
    let name_start = path
        .iter()
        .rposition(|&unit| matches!(unit, 47 | 92 | 58))
        .map_or(0, |position| position + 1);
    let mut temporary = path[..name_start].to_vec();
    let suffix = format!(
        ".deados-{}-{}.tmp",
        unsafe { GetCurrentProcessId() },
        unsafe { GetTickCount64() }
    );
    temporary.extend(suffix.encode_utf16());
    let file = open(&temporary, WRITE, 0, CREATE_NEW)?;
    let result = write_all(file.raw(), data).and_then(|()| {
        if unsafe { FlushFileBuffers(file.raw()) } == 0 {
            Err(unsafe { GetLastError() })
        } else {
            Ok(())
        }
    });
    drop(file);
    let from = terminated(&temporary);
    let to = terminated(path);
    temporary.extend(".bak".encode_utf16());
    if attributes(&temporary) != INVALID_ATTRIBUTES {
        unsafe { DeleteFileW(from.as_ptr()) };
        return Err(80); // ERROR_FILE_EXISTS
    }
    let backup = terminated(&temporary);
    let result = result.and_then(|()| unsafe {
        // An existing destination retains its ACL and other file metadata.
        if ReplaceFileW(
            to.as_ptr(),
            from.as_ptr(),
            backup.as_ptr(),
            0,
            null_mut(),
            null_mut(),
        ) != 0
        {
            DeleteFileW(backup.as_ptr());
            return Ok(());
        }
        let error = GetLastError();
        if error == 1177 {
            // The original was moved to the backup before the new file
            // could be installed. Keep the backup if restoration fails.
            MoveFileExW(backup.as_ptr(), to.as_ptr(), 8);
            return Err(error);
        }
        if error != 2 {
            return Err(error);
        }
        // A new destination must not replace a file that has appeared since
        // ReplaceFileW checked the path.
        if MoveFileExW(from.as_ptr(), to.as_ptr(), 8) == 0 {
            Err(GetLastError())
        } else {
            Ok(())
        }
    });
    if result.is_err() {
        unsafe { DeleteFileW(from.as_ptr()) };
    }
    result
}

pub fn environment(name: &str) -> Option<Vec<u16>> {
    let name = wide(name);
    let needed = unsafe { GetEnvironmentVariableW(name.as_ptr(), null_mut(), 0) };
    if needed == 0 || needed > 32_768 {
        return None;
    }
    let mut value = vec![0; needed as usize];
    let length = unsafe { GetEnvironmentVariableW(name.as_ptr(), value.as_mut_ptr(), needed) };
    if length == 0 || length >= needed {
        return None;
    }
    value.truncate(length as usize);
    Some(value)
}
