//! Shell file-drop queries over the caller's HDROP.
use crate::*;
use deados_bindings::shell32::DropFiles;

unsafe fn with_drop(drop: Handle, query: impl FnOnce(DropFiles, &[u8]) -> Option<u32>) -> u32 {
    let size = unsafe { GlobalSize(drop) };
    if size < size_of::<DropFiles>() || size > isize::MAX as usize {
        return 0;
    }
    let p = unsafe { GlobalLock(drop) }.cast::<u8>();
    if p.is_null() {
        return 0;
    }
    let header = unsafe { p.cast::<DropFiles>().read_unaligned() };
    let offset = header.offset as usize;
    let result = if (size_of::<DropFiles>()..size).contains(&offset) {
        query(header, unsafe {
            core::slice::from_raw_parts(p.add(offset), size - offset)
        })
    } else {
        None
    };
    unsafe {
        GlobalUnlock(drop);
    }
    result.unwrap_or(0)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DragFinish(drop: Handle) {
    unsafe {
        GlobalFree(drop);
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DragQueryPoint(drop: Handle, point: *mut Point) -> i32 {
    if point.is_null() {
        return 0;
    }
    unsafe {
        with_drop(drop, |header, _| {
            point.write(Point {
                x: header.point.x,
                y: header.point.y,
            });
            Some(u32::from(header.non_client == 0))
        }) as i32
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DragQueryFileW(
    drop: Handle,
    index: u32,
    output: *mut u16,
    capacity: u32,
) -> u32 {
    unsafe { query_file(drop, index, output.cast(), capacity, false) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DragQueryFileA(
    drop: Handle, index: u32, output: *mut u8, capacity: u32,
) -> u32 {
    unsafe { query_file(drop, index, output, capacity, true) }
}

unsafe fn query_file(drop: Handle, index: u32, output: *mut u8, capacity: u32, ansi: bool) -> u32 {
    unsafe {
        with_drop(drop, |header, list| {
            let wide = header.wide != 0;
            let unit = |i: usize| -> Option<u16> {
                if wide {
                    Some(u16::from_le_bytes([
                        *list.get(i * 2)?,
                        *list.get(i * 2 + 1)?,
                    ]))
                } else {
                    Some(nls::codepage::decode_byte(*list.get(i)?))
                }
            };
            let mut selected = None;
            let mut count = 0u32;
            let mut at = 0;
            while unit(at)? != 0 {
                let start = at;
                while unit(at)? != 0 {
                    at += 1;
                }
                if count == index {
                    selected = Some((start, at - start));
                }
                count += 1;
                at += 1;
            }
            if index == u32::MAX {
                return Some(count);
            }
            let (start, len) = selected?;
            if ansi {
                let mut n = 0usize;
                for ch in char::decode_utf16((0..len).map(|i| unit(start + i).unwrap())) {
                    if !output.is_null() {
                        if n >= capacity.checked_sub(1)? as usize {
                            break;
                        }
                        output.add(n).write(ch.map_or(b'?', nls::codepage::encode_scalar));
                    }
                    n += 1;
                }
                if !output.is_null() && capacity > 0 {
                    output.add(n).write(0);
                }
                return Some(n as u32);
            }
            let output = output.cast::<u16>();
            if output.is_null() {
                return u32::try_from(len).ok();
            }
            let written = len.min(capacity.checked_sub(1)? as usize);
            for i in 0..written {
                output.add(i).write(unit(start + i)?);
            }
            output.add(written).write(0);
            Some(written as u32)
        })
    }
}
