//! Mount points on the current drive-only namespace. The UUIDv8 payload
//! is private to DeadOS and identifies a volume in this mount profile.
use super::{query, root, space_error};
use crate::{GetFullPathNameW, GetLogicalDrives, Handle};
use core::{
    ptr,
    sync::atomic::{AtomicUsize, Ordering},
};

pub(super) fn guid(info: &deados_abi::VolumeQuery) -> [u16; 49] {
    let mut name =
        deados_abi::ascii_wide::<49>(r"\\?\Volume{00000000-0000-8000-8000-000000000000}\");
    let payload = (u128::from(info.serial) << 80)
        | (u128::from(info.sectors) << 16)
        | (u128::from(info.format) << 8)
        | u128::from(info.letter);
    let mut remaining = payload;
    for i in (11..47).rev() {
        if matches!(i, 19 | 24 | 25 | 29 | 30 | 34) {
            continue;
        }
        name[i] = u16::from(b"0123456789abcdef"[(remaining & 15) as usize]);
        remaining >>= 4;
    }
    name
}
fn mounted() -> u32 {
    let mut mask = unsafe { GetLogicalDrives() };
    for i in 0..26 {
        if mask & (1 << i) != 0 && !query(65 + i).is_some_and(|v| v.mounted != 0) {
            mask &= !(1 << i)
        }
    }
    mask
}
fn identify(path: &[u16]) -> Option<u16> {
    if path.len() != 49 {
        return None;
    }
    let mut mask = mounted();
    while mask != 0 {
        let drive = 65 + mask.trailing_zeros() as u16;
        mask &= mask - 1;
        if let Some(info) = query(drive)
            && path
                .iter()
                .zip(guid(&info))
                .all(|(&c, v)| c < 128 && (c as u8).eq_ignore_ascii_case(&(v as u8)))
        {
            return Some(drive);
        }
    }
    None
}
unsafe fn put(text: &[u16], out: *mut u16, count: u32) -> i32 {
    if count as usize <= text.len() {
        return space_error(206);
    }
    if out.is_null() {
        return space_error(87);
    }
    unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
        out.add(text.len()).write(0)
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetVolumeNameForVolumeMountPointW(
    path: *const u16,
    out: *mut u16,
    count: u32,
) -> i32 {
    if path.is_null() {
        return space_error(87);
    }
    let Some(text) = (unsafe { crate::process::units(path, 512) }) else {
        return space_error(206);
    };
    if text.last() != Some(&92) {
        return space_error(123);
    }
    let drive = if let Some(drive) = identify(text) {
        Some(drive)
    } else {
        unsafe { root(path) }
    };
    let Some(info) = drive.and_then(query).filter(|v| v.mounted != 0) else {
        return space_error(3);
    };
    unsafe { put(&guid(&info), out, count) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetVolumePathNamesForVolumeNameW(
    path: *const u16,
    out: *mut u16,
    count: u32,
    needed: *mut u32,
) -> i32 {
    let Some(drive) = (unsafe { crate::process::units(path, 512) }).and_then(identify) else {
        return space_error(123);
    };
    if !needed.is_null() {
        unsafe { needed.write(5) }
    }
    if count < 5 {
        return space_error(234);
    }
    unsafe { put(&[drive, 58, 92, 0], out, count) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetVolumePathNameW(
    path: *const u16,
    out: *mut u16,
    count: u32,
) -> i32 {
    let Some(text) = (unsafe { crate::process::units(path, 32767) }) else {
        return space_error(87);
    };
    if text.len() >= 49 && identify(&text[..49]).is_some() {
        return unsafe { put(&text[..49], out, count) };
    }
    let mut full = [0u16; 512];
    let len = unsafe { GetFullPathNameW(path, 512, full.as_mut_ptr(), ptr::null_mut()) };
    if len == 0 {
        return 0;
    }
    if len >= 512 {
        return space_error(206);
    }
    let drive = if full.starts_with(&[92, 92, 63, 92]) {
        4
    } else {
        0
    };
    if full[drive + 1..drive + 3] != [58, 92] || !query(full[drive]).is_some_and(|v| v.mounted != 0)
    {
        return space_error(3);
    }
    unsafe { put(&full[..drive + 3], out, count) }
}

struct Cursor {
    token: AtomicUsize,
    mask: AtomicUsize,
}
static CURSORS: [Cursor; 32] = [const {
    Cursor {
        token: AtomicUsize::new(0),
        mask: AtomicUsize::new(0),
    }
}; 32];
static NEXT: AtomicUsize = AtomicUsize::new(1);
// Reserve a cursor while advancing it so Close and reuse cannot move an
// unrelated enumeration. Exhaustion leaves the handle open until close.
const BUSY: usize = usize::MAX;
fn acquire(h: Handle) -> Option<&'static Cursor> {
    if h == 0 || h == BUSY {
        return None;
    }
    CURSORS.iter().find(|c| {
        c.token
            .compare_exchange(h, BUSY, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    })
}
unsafe fn advance(c: &Cursor, out: *mut u16, count: u32) -> i32 {
    let mask = c.mask.load(Ordering::Relaxed);
    if mask == 0 {
        return space_error(18);
    }
    let drive = 65 + mask.trailing_zeros() as u16;
    let Some(info) = query(drive) else {
        return space_error(3);
    };
    let ok = unsafe { put(&guid(&info), out, count) };
    if ok != 0 {
        c.mask.store(mask & (mask - 1), Ordering::Relaxed)
    }
    ok
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindFirstVolumeW(out: *mut u16, count: u32) -> Handle {
    let Some(c) = CURSORS.iter().find(|c| {
        c.token
            .compare_exchange(0, BUSY, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }) else {
        space_error(8);
        return BUSY;
    };
    c.mask.store(mounted() as usize, Ordering::Relaxed);
    if unsafe { advance(c, out, count) } == 0 {
        c.token.store(0, Ordering::Release);
        return BUSY;
    }
    let h = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        if id != 0 && id != BUSY {
            break id;
        }
    };
    c.token.store(h, Ordering::Release);
    h
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindNextVolumeW(h: Handle, out: *mut u16, count: u32) -> i32 {
    let Some(c) = acquire(h) else {
        return space_error(6);
    };
    let result = unsafe { advance(c, out, count) };
    c.token.store(h, Ordering::Release);
    result
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn FindVolumeClose(h: Handle) -> i32 {
    let Some(c) = acquire(h) else {
        return space_error(6);
    };
    c.token.store(0, Ordering::Release);
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryDosDeviceW(device: *const u16, out: *mut u16, cap: u32) -> u32 {
    let mut list = [0u16; 80];
    let mut n = 0;
    if device.is_null() {
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26 {
            if mask & (1 << i) != 0 {
                list[n] = 65 + i;
                list[n + 1] = 58;
                n += 3;
            }
        }
    } else {
        let Some([letter, 58]) = (unsafe { crate::process::units(device, 512) }) else {
            return space_error(2) as u32;
        };
        if *letter > 127 {
            return space_error(2) as u32;
        }
        let letter = u16::from((*letter as u8).to_ascii_uppercase());
        if query(letter).is_none() {
            return space_error(2) as u32;
        }
        for c in r"\Device\BootVolume".encode_utf16() {
            list[n] = c;
            n += 1
        }
        if letter != 67 {
            for c in r"\Volumes\".encode_utf16() {
                list[n] = c;
                n += 1
            }
            list[n] = letter;
            n += 1;
        }
        n += 1;
    }
    n += 1;
    if n > cap as usize {
        return space_error(122) as u32;
    }
    if out.is_null() {
        return space_error(87) as u32;
    }
    unsafe { ptr::copy_nonoverlapping(list.as_ptr(), out, n) }
    n as u32
}
