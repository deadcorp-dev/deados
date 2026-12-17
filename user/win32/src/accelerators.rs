//! Keyboard accelerators from checked PE RT_ACCELERATOR resources.
use crate::*;
use alloc::vec::Vec;

// Resource tables live for the process lifetime. Retaining a copy keeps
// translation independent of subsequent FreeLibrary or image base reuse.
const TABLES: usize = 32;
const BASE: Handle = 0x5a000001;
static mut CACHE: [Option<Vec<u8>>; TABLES] = [const { None }; TABLES];

fn word(row: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([row[at], row[at + 1]])
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadAcceleratorsW(instance: Handle, name: *const u16) -> Handle {
    let r = unsafe { FindResourceW(instance, name, 9usize as _) };
    if r == 0 {
        return 0;
    }
    let bytes = unsafe { SizeofResource(instance, r) } as usize;
    let data = unsafe { LoadResource(instance, r) };
    if data == 0 {
        return 0;
    }
    if bytes == 0 || bytes > 65536 || bytes % 8 != 0 {
        unsafe { SetLastError(1812) };
        return 0;
    }
    let raw = unsafe { core::slice::from_raw_parts(data as *const u8, bytes) };
    for (i, row) in raw.chunks_exact(8).enumerate() {
        let flags = word(row, 0);
        if flags & !0x9f != 0 || (flags & 0x80 != 0) != (i + 1 == bytes / 8) {
            unsafe { SetLastError(1812) };
            return 0;
        }
    }
    let _guard=guard();
    for i in 0..TABLES {
        let p = unsafe { (&raw mut CACHE).cast::<Option<Vec<u8>>>().add(i) };
        if let Some(table) = unsafe { &*p } {
            if table.as_slice() == raw {
                return BASE + i;
            }
            continue;
        }
        let mut copy = Vec::new();
        if copy.try_reserve_exact(bytes).is_err() {
            break;
        }
        copy.extend_from_slice(raw);
        unsafe { p.write(Some(copy)) };
        return BASE + i;
    }
    unsafe { SetLastError(8) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadAcceleratorsA(instance: Handle, name: *const u8) -> Handle {
    if name.addr() <= 65535 {
        return unsafe { LoadAcceleratorsW(instance, name.cast()) };
    }
    match unsafe { files::WideName::from_ansi(name) } {
        Ok(text) => unsafe { LoadAcceleratorsW(instance, text.as_ptr()) },
        Err(e) => {
            unsafe { SetLastError(e) };
            0
        }
    }
}
unsafe fn command(table: Handle, msg: &Message) -> Option<u16> {

    let virtual_key = match msg.message {
        0x100 | 0x104 => true,
        0x102 | 0x106 => false,
        _ => return None,
    };
    let mut modifiers = 0u16;
    for (key, mask) in [(16, 4), (17, 8), (18, 16)] {
        if unsafe { GetKeyState(key) } < 0 {
            modifiers |= mask
        }
    }
    let lock=guard();
    let entries=lock.lookup(table)?;
    for row in entries.chunks_exact(8) {
        let flags = word(row, 0);
        if (flags & 1 != 0) != virtual_key || word(row, 2) as usize != msg.wparam {
            continue;
        }
        let mask = if virtual_key { 0x1c } else { 0x10 };
        if (flags ^ modifiers) & mask == 0 {
            return Some(word(row, 4));
        }
    }
    None
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TranslateAcceleratorW(
    window: Handle,
    table: Handle,
    message: *mut Message,
) -> i32 {
    let Some(msg) = (unsafe { message.as_ref() }) else {
        return 0;
    };
    let Some(id) = (unsafe { command(table, msg) }) else {
        return 0;
    };
    if unsafe { window_record(window) }.is_none() {
        unsafe { SetLastError(1400) };
        return 0;
    }
    unsafe {
        let menu = GetMenu(window);
        if menu != 0 {
            let state = GetMenuState(menu, u32::from(id), 0);
            if state != u32::MAX
                && (state & 3 != 0 || IsIconic(window) != 0 || IsWindowEnabled(window) == 0)
            {
                return 1;
            }
        }
        SendMessageW(window, 0x111, 0x10000 | usize::from(id), 0);
    }
    1
}

use crate::nls::codepage::{decode_byte, encode_scalar};
use core::sync::atomic::{AtomicBool, Ordering};

#[repr(C)]
pub struct Accel {
    flags: u8,
    key: u16,
    id: u16,
}
const _: () = assert!(size_of::<Accel>() == 6 && core::mem::offset_of!(Accel, key) == 2);

static mut OWNED: [Option<Vec<u8>>; TABLES] = [const { None }; TABLES];
static LOCK: AtomicBool = AtomicBool::new(false);
struct Guard;
fn guard() -> Guard {
    while LOCK
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop()
    }
    Guard
}
impl Drop for Guard {
    fn drop(&mut self) {
        LOCK.store(false, Ordering::Release)
    }
}
impl Guard {
    fn lookup(&self, table: Handle) -> Option<&[u8]> {
        let i = table.checked_sub(BASE)?;
        unsafe {
            if i < TABLES {
                (&*(&raw const CACHE))[i].as_deref()
            } else {
                (&*(&raw const OWNED)).get(i - TABLES)?.as_deref()
            }
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateAcceleratorTableA(items: *const Accel, count: i32) -> Handle {
    unsafe { create_table(items, count, true) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateAcceleratorTableW(items: *const Accel, count: i32) -> Handle {
    unsafe { create_table(items, count, false) }
}

unsafe fn create_table(items: *const Accel, count: i32, ansi: bool) -> Handle {
    if items.is_null() || !(1..=32767).contains(&count) {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(count as usize * 8).is_err() {
        unsafe { SetLastError(8) };
        return 0;
    }
    for item in unsafe { core::slice::from_raw_parts(items, count as usize) } {
        let key = if !ansi || item.flags & 1 != 0 {
            item.key
        } else {
            decode_byte(item.key as u8)
        };
        for value in [u16::from(item.flags & 31), key, item.id, 0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    let _guard = guard();
    for (i, slot) in unsafe { &mut *(&raw mut OWNED) }.iter_mut().enumerate() {
        if slot.is_none() {
            *slot = Some(bytes);
            return BASE + TABLES + i;
        }
    }
    unsafe { SetLastError(8) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CopyAcceleratorTableA(
    table: Handle,
    out: *mut Accel,
    count: i32,
) -> i32 {
    let lock = guard();
    let Some(entries) = lock.lookup(table) else {
        unsafe { SetLastError(6) };
        return 0;
    };
    if out.is_null() {
        return (entries.len() / 8) as i32;
    }
    let n = (entries.len() / 8).min(count.max(0) as usize);
    for (i, row) in entries.chunks_exact(8).take(n).enumerate() {
        let flags = row[0] & 31;
        let key = word(row, 2);
        let key = if flags & 1 != 0 {
            key
        } else {
            u16::from(char::from_u32(u32::from(key)).map_or(b'?', encode_scalar))
        };
        unsafe {
            out.add(i).write(Accel {
                flags,
                key,
                id: word(row, 4),
            })
        }
    }
    n as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DestroyAcceleratorTable(table: Handle) -> i32 {
    let owned = {
        let _guard = guard();
        unsafe { &mut *(&raw mut OWNED) }
            .get_mut(table.wrapping_sub(BASE + TABLES))
            .and_then(Option::take)
    };
    if owned.is_some() {
        1
    } else {
        unsafe { SetLastError(6) };
        0
    }
}
