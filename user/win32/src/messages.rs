//! FormatMessage for the installed English error profile and direct strings.
use crate::{
    LocalAlloc, SetLastError,
    nls::codepage::{decode_byte, encode_scalar},
};
use alloc::vec::Vec;
use core::{ffi::c_void, ptr};

fn system_text(id: u32) -> Result<&'static str, u32> {
    // en-US text verified through FormatMessageW on build 26100.
    Ok(match id {
        0 => "The operation completed successfully.",
        1 => "Incorrect function.",
        2 => "The system cannot find the file specified.",
        3 => "The system cannot find the path specified.",
        4 => "The system cannot open the file.",
        5 => "Access is denied.",
        6 => "The handle is invalid.",
        8 => "Not enough memory resources are available to process this command.",
        13 => "The data is invalid.",
        14 => "Not enough memory resources are available to complete this operation.",
        15 => "The system cannot find the drive specified.",
        17 => "The system cannot move the file to a different disk drive.",
        18 => "There are no more files.",
        19 => "The media is write protected.",
        21 => "The device is not ready.",
        23 => "Data error (cyclic redundancy check).",
        29 => "The system cannot write to the specified device.",
        30 => "The system cannot read from the specified device.",
        31 => "A device attached to the system is not functioning.",
        32 => "The process cannot access the file because it is being used by another process.",
        38 => "Reached the end of the file.",
        39 => "The disk is full.",
        50 => "The request is not supported.",
        53 => "The network path was not found.",
        64 => "The specified network name is no longer available.",
        67 => "The network name cannot be found.",
        80 => "The file exists.",
        87 => "The parameter is incorrect.",
        109 => "The pipe has been ended.",
        111 => "The file name is too long.",
        112 => "There is not enough space on the disk.",
        120 => "This function is not supported on this system.",
        122 => "The data area passed to a system call is too small.",
        123 => "The filename, directory name, or volume label syntax is incorrect.",
        126 => "The specified module could not be found.",
        127 => "The specified procedure could not be found.",
        145 => "The directory is not empty.",
        183 => "Cannot create a file when that file already exists.",
        203 => "The system could not find the environment option that was entered.",
        206 => "The filename or extension is too long.",
        234 => "More data is available.",
        258 => "The wait operation timed out.",
        267 => "The directory name is invalid.",
        487 => "Attempt to access invalid address.",
        534 => "Arithmetic result exceeded 32 bits.",
        996 => "Overlapped I/O event is not in a signaled state.",
        997 => "Overlapped I/O operation is in progress.",
        998 => "Invalid access to memory location.",
        1114 => "A dynamic link library (DLL) initialization routine failed.",
        1168 => "Element not found.",
        1223 => "The operation was canceled by the user.",
        1314 => "A required privilege is not held by the client.",
        1400 => "Invalid window handle.",
        1407 => "Cannot find window class.",
        1410 => "Class already exists.",
        1813 => "The specified resource type cannot be found in the image file.",
        1815 => "The specified resource language ID cannot be found in the image file.",
        10022 => "An invalid argument was supplied.",
        10043 => {
            "The requested protocol has not been configured into the system, or no implementation for it exists."
        }
        10044 => "The support for the specified socket type does not exist in this address family.",
        10047 => "An address incompatible with the requested protocol was used.",
        10109 => "The specified class was not found.",
        11001 => "No such host is known.",
        11002 => {
            "This is usually a temporary error during hostname resolution and means that the local server did not receive a response from an authoritative server."
        }
        11003 => "A non-recoverable error occurred during a database lookup.",
        11004 => "The requested name is valid, but no data of the requested type was found.",
        _ => return Err(317),
    })
}

const LIMIT: usize = 32767;
fn add(out: &mut Vec<u16>, value: u16) -> Result<(), u32> {
    if out.len() == LIMIT {
        return Err(234);
    }
    out.try_reserve(1).map_err(|_| 8u32)?;
    out.push(value);
    Ok(())
}
unsafe fn string(out: &mut Vec<u16>, p: *const u8, wide: bool) -> Result<(), u32> {
    if p.is_null() {
        return Err(87);
    }
    for i in 0..=LIMIT {
        let value = unsafe {
            if wide {
                p.cast::<u16>().add(i).read_unaligned()
            } else {
                decode_byte(p.add(i).read())
            }
        };
        if value == 0 {
            return Ok(());
        }
        add(out, value)?;
    }
    Err(234)
}

struct Message {
    flags: u32,
    source: *const c_void,
    id: u32,
    language: u32,
    args: *const *const u8,
    wide: bool,
}
impl Message {
    unsafe fn format(&self) -> Result<Vec<u16>, u32> {
        let mut input = Vec::new();
        let width = self.flags & 255;
        if self.flags & !0x3fff != 0 || !matches!(width, 0 | 255) {
            return Err(50);
        }
        match self.flags & 0x1c00 {
            0x400 => unsafe { string(&mut input, self.source.cast(), self.wide)? },
            0x1000 => {
                if !matches!(self.language, 0 | 0x400 | 0x800 | 0x409) {
                    return Err(1815);
                }
                for c in system_text(self.id)?.encode_utf16().chain([13, 10]) {
                    add(&mut input, c)?;
                }
            }
            0x800 | 0x1800 => return Err(50),
            _ => return Err(87),
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i < input.len() {
            let c = input[i];
            i += 1;
            if c != 37 {
                if width == 255 && matches!(c, 10 | 13) {
                    if c == 13 && input.get(i) == Some(&10) {
                        i += 1;
                    }
                    add(&mut out, 32)?;
                } else {
                    add(&mut out, c)?;
                }
                continue;
            }
            let code = *input.get(i).ok_or(87u32)?;
            i += 1;
            match code {
                48 => break,
                110 => {
                    add(&mut out, 13)?;
                    add(&mut out, 10)?;
                }
                114 => add(&mut out, 13)?,
                116 => add(&mut out, 9)?,
                49..=57 => {
                    let mut index = code - 48;
                    if let Some(&next @ 48..=57) = input.get(i) {
                        index = index * 10 + next - 48;
                        i += 1;
                    }
                    let spec = if input.get(i) == Some(&33) {
                        i += 1;
                        let len = input[i..].iter().position(|&x| x == 33).ok_or(87u32)?;
                        let spec = &input[i..i + len];
                        i += len + 1;
                        spec
                    } else {
                        &[][..]
                    };
                    if self.flags & 512 != 0 {
                        add(&mut out, 37)?;
                        if index >= 10 {
                            add(&mut out, 48 + index / 10)?;
                        }
                        add(&mut out, 48 + index % 10)?;
                        continue;
                    }
                    if self.args.is_null() {
                        return Err(87);
                    }
                    let wide = match spec {
                        [] | [115] => self.wide,
                        [83] => !self.wide,
                        [108, 115] | [119, 115] => true,
                        [104, 115] => false,
                        _ => return Err(50),
                    };
                    let args = if self.flags & 0x2000 != 0 {
                        self.args
                    } else {
                        unsafe { self.args.read_unaligned() }.cast::<*const u8>()
                    };
                    if args.is_null() {
                        return Err(87);
                    }
                    unsafe {
                        string(
                            &mut out,
                            args.add(index as usize - 1).read_unaligned(),
                            wide,
                        )?;
                    }
                }
                _ => {
                    if self.flags & 512 != 0 {
                        add(&mut out, 37)?;
                    }
                    add(&mut out, code)?;
                }
            }
        }
        Ok(out)
    }

    unsafe fn output(&self, buffer: *mut u8, size: u32) -> Result<u32, u32> {
        if buffer.is_null() {
            return Err(87);
        }
        let mut out = unsafe { self.format() }?;
        if !self.wide {
            let mut count = 0;
            let mut i = 0;
            while i < out.len() {
                let mut chars = char::decode_utf16(out[i..].iter().copied());
                let c = chars.next().unwrap().unwrap_or(char::REPLACEMENT_CHARACTER);
                i += c.len_utf16();
                out[count] = u16::from(encode_scalar(c));
                count += 1;
            }
            out.truncate(count);
        }
        let n = out.len();
        let dst = if self.flags & 256 != 0 {
            let bytes = (size as usize)
                .max(n + 1)
                .checked_mul(if self.wide { 2 } else { 1 })
                .ok_or(8u32)?;
            let p = unsafe { LocalAlloc(0, bytes) } as *mut u8;
            if p.is_null() {
                return Err(8);
            }
            unsafe { buffer.cast::<*mut u8>().write_unaligned(p) };
            p
        } else if n >= size as usize {
            return Err(122);
        } else {
            buffer
        };
        unsafe {
            if self.wide {
                ptr::copy_nonoverlapping(out.as_ptr().cast::<u8>(), dst, n * 2);
                dst.cast::<u16>().add(n).write_unaligned(0);
            } else {
                for (i, c) in out.into_iter().enumerate() {
                    dst.add(i).write(c as u8);
                }
                dst.add(n).write(0);
            }
        }
        Ok(n as u32)
    }
}

fn fail(error: u32) -> u32 {
    unsafe { SetLastError(error) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FormatMessageW(
    flags: u32,
    source: *const c_void,
    id: u32,
    language: u32,
    buffer: *mut u16,
    size: u32,
    args: *const *const u8,
) -> u32 {
    unsafe {
        Message {
            flags,
            source,
            id,
            language,
            args,
            wide: true,
        }
        .output(buffer.cast(), size)
    }
    .unwrap_or_else(fail)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FormatMessageA(
    flags: u32,
    source: *const c_void,
    id: u32,
    language: u32,
    buffer: *mut u8,
    size: u32,
    args: *const *const u8,
) -> u32 {
    unsafe {
        Message {
            flags,
            source,
            id,
            language,
            args,
            wide: false,
        }
        .output(buffer, size)
    }
    .unwrap_or_else(fail)
}
