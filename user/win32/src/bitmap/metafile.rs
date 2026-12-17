//! In-memory enhanced metafiles. Keep an aligned copy and validate
//! every record boundary before publishing the GDI handle.
use super::*;
use core::ptr;
const LIMIT: usize = 16 * 1024 * 1024;
type Callback = unsafe extern "system" fn(Handle, *mut Handle, *const u32, i32, isize) -> i32;
fn validated(words: &[u32]) -> bool {
    if words.len() < 27
        || words[0] != 1
        || words[1] < 88
        || words[10] != 0x464d4520
        || words[12] as usize != words.len() * 4
        || words[14] & 65535 == 0
    {
        return false;
    }
    let mut rest = words;
    let mut count = 0;
    while rest.len() >= 2 {
        let n = rest[1] as usize;
        if n < 8 || n % 4 != 0 || n / 4 > rest.len() {
            return false;
        }
        count += 1;
        if rest[0] == 14 {
            return n >= 20 && n / 4 == rest.len() && count == words[13];
        }
        if rest[0] == 1 && count != 1 {
            return false;
        }
        rest = &rest[n / 4..];
    }
    false
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetEnhMetaFileBits(n: u32, data: *const u8) -> Handle {
    if data.is_null() || n % 4 != 0 || !(108..=LIMIT).contains(&(n as usize)) {
        return error(87);
    }
    let mut words = Vec::new();
    if words.try_reserve_exact(n as usize / 4).is_err() {
        return error(8);
    }
    words.resize(n as usize / 4, 0u32);
    unsafe { ptr::copy_nonoverlapping(data, words.as_mut_ptr().cast(), n as usize) }
    if !validated(&words) {
        return error(13);
    }
    access(|t| {
        if t.meta.len() >= 32 {
            return Err(8);
        }
        t.meta.try_reserve(1).map_err(|_| 8u32)?;
        let id = t.id()?;
        t.meta.push((id, words));
        Ok(id)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteEnhMetaFile(h: Handle) -> i32 {
    access(|t| {
        let idx = t.meta.iter().position(|(id, _)| *id == h).ok_or(6u32)?;
        t.meta.swap_remove(idx);
        Ok(1)
    })
}
unsafe fn copy(h: Handle, n: u32, out: *mut u8, header: bool) -> u32 {
    access(|t| {
        let (_, data) = t.meta.iter().find(|(id, _)| *id == h).ok_or(6u32)?;
        let size = if header { data[1].min(108) } else { data[12] };
        if out.is_null() {
            return Ok(size);
        }
        if n < size && !header {
            return Err(122);
        }
        let copied = size.min(n);
        unsafe { ptr::copy_nonoverlapping(data.as_ptr().cast(), out, copied as usize) }
        Ok(copied)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetEnhMetaFileHeader(h: Handle, n: u32, out: *mut u8) -> u32 {
    unsafe { copy(h, n, out, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetEnhMetaFileBits(h: Handle, n: u32, out: *mut u8) -> u32 {
    unsafe { copy(h, n, out, false) }
}

fn snapshot(h: Handle) -> Option<Vec<u32>> {
    access(|t| {
        let (_, src) = t.meta.iter().find(|(id, _)| *id == h).ok_or(6u32)?;
        let mut data = Vec::new();
        data.try_reserve_exact(src.len()).map_err(|_| 8u32)?;
        data.extend_from_slice(src);
        Ok(Some(data))
    })
}
fn supported(rec: &[u32]) -> bool {
    match rec[0] {
        1 | 14 => true,
        15 => rec.len() == 5,
        27 | 54 => rec.len() == 4,
        42 | 43 => rec.len() == 6,
        _ => false,
    }
}
fn play(dc: Handle, r: &[u32]) -> i32 {
    let i = |n: usize| r[n] as i32;
    unsafe {
        match r[0] {
            1 | 14 => 1,
            15 => i32::from(SetPixel(dc, i(2), i(3), r[4]) != u32::MAX),
            27 => MoveToEx(dc, i(2), i(3), ptr::null_mut()),
            54 => LineTo(dc, i(2), i(3)),
            42 => Ellipse(dc, i(2), i(3), i(4), i(5)),
            43 => Rectangle(dc, i(2), i(3), i(4), i(5)),
            _ => error(50),
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PlayEnhMetaFileRecord(
    dc: Handle,
    _handles: *mut Handle,
    record: *const u32,
    _n: u32,
) -> i32 {
    if !valid(dc) || record.is_null() {
        return error(87);
    }
    let n = unsafe { record.add(1).read() } as usize;
    if n < 8 || n > LIMIT || n % 4 != 0 {
        return error(13);
    }
    let record = unsafe { core::slice::from_raw_parts(record, n / 4) };
    if !supported(record) {
        return error(50);
    }
    play(dc, record)
}
fn records(mut data: &[u32]) -> impl Iterator<Item = &[u32]> {
    core::iter::from_fn(move || {
        if data.is_empty() {
            return None;
        }
        let (r, rest) = data.split_at(data[1] as usize / 4);
        data = rest;
        Some(r)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PlayEnhMetaFile(dc: Handle, h: Handle, bounds: *const Rect) -> i32 {
    if !local(dc) || bounds.is_null() {
        return error(50);
    }
    let Some(data) = snapshot(h) else { return 0 };
    // Only the original device coordinate system is supported.
    let r = unsafe { bounds.read() };
    if data[2..6] != [r.left as u32, r.top as u32, r.right as u32, r.bottom as u32]
        || !records(&data).all(supported)
    {
        return error(50);
    }
    let saved = unsafe { SaveDC(dc) };
    if saved == 0 {
        return 0;
    }
    let ok = records(&data).all(|r| play(dc, r) != 0);
    let restored = unsafe { RestoreDC(dc, saved) };
    i32::from(ok && restored != 0)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnumEnhMetaFile(
    dc: Handle,
    h: Handle,
    callback: Option<Callback>,
    arg: isize,
    _bounds: *const Rect,
) -> i32 {
    let Some(callback) = callback else {
        return error(87);
    };
    if dc != 0 {
        return error(50);
    }
    let Some(data) = snapshot(h) else { return 0 };
    let n = (data[14] & 65535) as usize;
    let mut handles = Vec::new();
    if handles.try_reserve_exact(n).is_err() {
        return error(8);
    }
    handles.resize(n, 0);
    handles[0] = h;
    // No table borrow survives a callback, even when it deletes the handle.
    for record in records(&data) {
        if unsafe { callback(dc, handles.as_mut_ptr(), record.as_ptr(), n as i32, arg) } == 0 {
            return 0;
        }
    }
    1
}
// There are no recording or printer DCs in this provider.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateEnhMetaFileW(
    _ref_dc: Handle,
    _file: *const u16,
    _rect: *const Rect,
    _description: *const u16,
) -> Handle {
    error(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseEnhMetaFile(_dc: Handle) -> Handle {
    error(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GdiComment(_dc: Handle, _len: u32, _data: *const u8) -> i32 {
    error(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CancelDC(_dc: Handle) -> i32 {
    error(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetAbortProc(_dc: Handle, _callback: usize) -> i32 {
    error(50)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExtEscape(
    _dc: Handle,
    _escape: i32,
    _bytes: i32,
    _in: *const u8,
    _size: i32,
    _out: *mut u8,
) -> i32 {
    error(50)
}
