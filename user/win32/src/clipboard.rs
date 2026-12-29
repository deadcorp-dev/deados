//! Text exchange over the session clipboard. The kernel captures the text,
//! while movable handles stay local to the GUI thread until close or replacement.
use crate::nls::codepage::{decode_byte, encode_scalar};
use crate::*;
use alloc::vec::Vec;

const LIMIT: usize = 32768;
const TEXT: u32 = 1;
const UNICODE: u32 = 13;
static mut CACHE: [Handle; 2] = [0; 2];

fn control(op: u64, window: Handle) -> bool {
    let status = native(abi::CLIPBOARD_CONTROL, op, window as u64, 0);
    if status == 0 {
        return true;
    }
    unsafe {
        SetLastError(if status == u64::MAX {
            1400
        } else {
            status as u32
        })
    };
    false
}
unsafe fn discard(keep: Handle) {
    unsafe {
        for i in 0..2 {
            let h = CACHE[i];
            CACHE[i] = 0;
            if h != 0 && h != keep {
                GlobalFree(h);
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenClipboard(window: Handle) -> i32 {
    i32::from(control(abi::CLIP_OPEN, window))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseClipboard() -> i32 {
    if !control(abi::CLIP_CLOSE, 0) {
        return 0;
    }
    unsafe { discard(0) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EmptyClipboard() -> i32 {
    if !control(abi::CLIP_EMPTY, 0) {
        return 0;
    }
    unsafe { discard(0) };
    1
}

unsafe fn capture(format: u32, bytes: &[u8]) -> Result<(), u32> {
    let mut converted = Vec::new();
    let text = if format == TEXT {
        let count = bytes
            .iter()
            .take(LIMIT)
            .position(|b| *b == 0)
            .ok_or(13u32)?;
        converted.try_reserve_exact(count).map_err(|_| 8u32)?;
        converted.extend(bytes[..count].iter().copied().map(decode_byte));
        &converted[..]
    } else {
        // GlobalLock returns an aligned allocation. Do not read beyond its extent.
        let units = unsafe {
            core::slice::from_raw_parts(bytes.as_ptr().cast::<u16>(), (bytes.len() / 2).min(LIMIT))
        };
        let count = units.iter().position(|u| *u == 0).ok_or(13u32)?;
        &units[..count]
    };
    if native(
        abi::CLIPBOARD_WRITE,
        text.as_ptr() as u64,
        text.len() as u64,
        1,
    ) != 1
    {
        return Err(13);
    }
    Ok(())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetClipboardData(format: u32, data: Handle) -> Handle {
    if !control(abi::CLIP_PUBLISH, 0) {
        return 0;
    }
    if !matches!(format, TEXT | UNICODE) || data == 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe {
        let size = GlobalSize(data);
        if size == 0 || size > isize::MAX as usize {
            return 0;
        }
        let bytes = GlobalLock(data).cast::<u8>();
        if bytes.is_null() {
            return 0;
        }
        let result = capture(format, core::slice::from_raw_parts(bytes, size));
        GlobalUnlock(data);
        if let Err(e) = result {
            SetLastError(e);
            return 0;
        }
        discard(data);
        CACHE[usize::from(format == UNICODE)] = data;
    }
    data
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClipboardData(format: u32) -> Handle {
    if !control(abi::CLIP_ACCESS, 0) {
        return 0;
    }
    if !matches!(format, TEXT | UNICODE) {
        unsafe { SetLastError(50) };
        return 0;
    }
    let slot = usize::from(format == UNICODE);
    let cached = unsafe { CACHE[slot] };
    if cached != 0 {
        return cached;
    }
    let units = native(abi::CLIPBOARD_READ, 0, 0, 1) as usize;
    if !(1..=LIMIT).contains(&units) {
        return 0;
    }
    let mut text = Vec::<u16>::new();
    if text.try_reserve_exact(units).is_err() {
        unsafe { SetLastError(8) };
        return 0;
    }
    text.resize(units, 0);
    if native(
        abi::CLIPBOARD_READ,
        text.as_mut_ptr() as u64,
        units as u64,
        1,
    ) != units as u64
    {
        return 0;
    }
    unsafe {
        let handle = GlobalAlloc(0x42, units * (1 + slot));
        if handle == 0 {
            return 0;
        }
        let out = GlobalLock(handle);
        if out.is_null() {
            GlobalFree(handle);
            return 0;
        }
        if format == UNICODE {
            core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u16>(), units);
        } else {
            for (i, c) in char::decode_utf16(text).enumerate() {
                out.cast::<u8>().add(i).write(c.map_or(b'?', encode_scalar));
            }
        }
        GlobalUnlock(handle);
        CACHE[slot] = handle;
        handle
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClipboardOwner() -> Handle {
    native(abi::CLIPBOARD_CONTROL, abi::CLIP_OWNER, 0, 0) as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClipboardSequenceNumber() -> u32 {
    native(abi::CLIPBOARD_CONTROL, abi::CLIP_SEQUENCE, 0, 0) as u32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsClipboardFormatAvailable(format: u32) -> i32 {
    i32::from(
        matches!(format, TEXT | UNICODE)
            && native(abi::CLIPBOARD_CONTROL, abi::CLIP_HAS_TEXT, 0, 0) == 1,
    )
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CountClipboardFormats() -> i32 {
    unsafe { IsClipboardFormatAvailable(UNICODE) * 2 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumClipboardFormats(format: u32) -> u32 {
    if !control(abi::CLIP_ACCESS, 0) {
        return 0;
    }
    unsafe { SetLastError(0) };
    if unsafe { IsClipboardFormatAvailable(UNICODE) } == 0 {
        return 0;
    }
    match format {
        0 => UNICODE,
        UNICODE => TEXT,
        _ => 0,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetClipboardViewer(window: Handle) -> Handle {
    unsafe { SetLastError(if IsWindow(window) == 0 { 1400 } else { 50 }) }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChangeClipboardChain(window: Handle, _next: Handle) -> i32 {
    unsafe { SetLastError(if IsWindow(window) == 0 { 1400 } else { 50 }) }
    0
}
