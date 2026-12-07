//! Bounded Unicode file helpers, adapted from the source runtime's save path.
use crate::*;
use core::{
    fmt::{self, Write},
    ptr,
};
pub fn terminated(path: &[u16]) -> Result<[u16; 512], u32> {
    if path.len() >= 512 || path.contains(&0) {
        return Err(206);
    }
    let mut out = [0; 512];
    out[..path.len()].copy_from_slice(path);
    Ok(out)
}
pub fn contents(path: &[u16], output: &mut [u8]) -> Result<usize, u32> {
    let path = terminated(path)?;
    let file = unsafe { CreateFileW(path.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0) };
    if file == usize::MAX {
        return Err(unsafe { GetLastError() });
    }
    let result = (|| {
        let mut size = 0;
        if unsafe { GetFileSizeEx(file, &mut size) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        let size = usize::try_from(size)
            .ok()
            .filter(|n| *n <= output.len())
            .ok_or(223u32)?;
        let mut offset = 0;
        while offset < size {
            let mut count = 0;
            if unsafe {
                ReadFile(
                    file,
                    output[offset..size].as_mut_ptr().cast(),
                    (size - offset) as u32,
                    &mut count,
                    ptr::null_mut(),
                )
            } == 0
            {
                return Err(unsafe { GetLastError() });
            }
            if count == 0 {
                break;
            }
            offset += count as usize;
        }
        Ok(offset)
    })();
    unsafe {
        CloseHandle(file);
    }
    result
}
struct Name {
    units: [u16; 512],
    length: usize,
}
impl Write for Name {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for unit in text.encode_utf16() {
            if self.length >= 511 {
                return Err(fmt::Error);
            }
            self.units[self.length] = unit;
            self.length += 1;
        }
        Ok(())
    }
}
pub fn replace(path: &[u16], data: &[u8]) -> Result<(), u32> {
    let destination = terminated(path)?;
    let parent = path
        .iter()
        .rposition(|u| matches!(*u, 47 | 92 | 58))
        .map_or(0, |i| i + 1);
    let mut temporary = Name {
        units: [0; 512],
        length: parent,
    };
    temporary.units[..parent].copy_from_slice(&path[..parent]);
    write!(
        temporary,
        ".deados-{}-{}.tmp",
        unsafe { GetCurrentProcessId() },
        unsafe { GetTickCount64() }
    )
    .map_err(|_| 206u32)?;
    let file = unsafe {
        CreateFileW(
            temporary.units.as_ptr(),
            0x40000000,
            0,
            ptr::null(),
            1,
            0x80,
            0,
        )
    };
    if file == usize::MAX {
        return Err(unsafe { GetLastError() });
    }
    let result = (|| {
        let mut at = 0;
        while at < data.len() {
            let length = (data.len() - at).min(u32::MAX as usize);
            let mut count = 0;
            if unsafe {
                WriteFile(
                    file,
                    data[at..].as_ptr().cast(),
                    length as u32,
                    &mut count,
                    ptr::null_mut(),
                )
            } == 0
            {
                return Err(unsafe { GetLastError() });
            }
            if count == 0 {
                return Err(29);
            }
            at += count as usize;
        }
        if unsafe { FlushFileBuffers(file) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        Ok(())
    })();
    let closed = unsafe { CloseHandle(file) };
    let result = result.and_then(|()| {
        if closed == 0 {
            Err(unsafe { GetLastError() })
        } else {
            Ok(())
        }
    });
    let mut backup = Name {
        units: temporary.units,
        length: temporary.length,
    };
    if backup.write_str(".bak").is_err() {
        unsafe {
            DeleteFileW(temporary.units.as_ptr());
        }
        return Err(206);
    }
    let result = result.and_then(|()| {
        if unsafe { GetFileAttributesW(backup.units.as_ptr()) } != u32::MAX {
            return Err(80);
        }
        if unsafe {
            ReplaceFileW(
                destination.as_ptr(),
                temporary.units.as_ptr(),
                backup.units.as_ptr(),
                0,
                ptr::null(),
                ptr::null(),
            )
        } != 0
        {
            unsafe {
                DeleteFileW(backup.units.as_ptr());
            }
            return Ok(());
        }
        let error = unsafe { GetLastError() };
        if error == 1177 {
            unsafe {
                MoveFileExW(backup.units.as_ptr(), destination.as_ptr(), 8);
            }
            return Err(error);
        }
        if error != 2 {
            return Err(error);
        }
        if unsafe { MoveFileExW(temporary.units.as_ptr(), destination.as_ptr(), 8) } == 0 {
            Err(unsafe { GetLastError() })
        } else {
            Ok(())
        }
    });
    if result.is_err() {
        unsafe {
            DeleteFileW(temporary.units.as_ptr());
        }
    }
    result
}
