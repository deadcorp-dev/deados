//! Menu item transactions and queries. The legacy MENUITEMINFO prefix ends
//! before hbmpItem. Access only fields covered by the caller's size and mask.
use super::{
    DISABLED, Item, OWNERDRAW, SEPARATOR, bar, fail, locate, popup, slot, snapshot, store_item,
};
use crate::{Handle, Rect, files::WideName, process};
use alloc::vec::Vec;
use core::{mem::offset_of, ptr};
use deados_bindings::MenuItemInfo as Info;

const POSITION: u32 = 0x400;
const POPUP: u32 = 0x10;
const STATE: u32 = 1;
const ID: u32 = 2;
const SUBMENU: u32 = 4;
const CHECKMARKS: u32 = 8;
const TYPE: u32 = 0x10;
const DATA: u32 = 0x20;
const STRING: u32 = 0x40;
const BITMAP: u32 = 0x80;
const FTYPE: u32 = 0x100;
const STATE_BITS: u32 = DISABLED | 8 | 0x1000;
const TYPE_BITS: u32 = SEPARATOR | OWNERDRAW | super::RADIO | super::RIGHT_JUSTIFY;

fn result(status: Result<(), u32>) -> i32 {
    match status {
        Ok(()) => 1,
        Err(e) => fail(e),
    }
}

fn target(
    menu: Handle,
    item: u32,
    position: bool,
    replace: bool,
) -> Result<(Handle, Option<usize>), u32> {
    if !replace && position && item == u32::MAX {
        slot(menu)?;
        return Ok((menu, None));
    }
    match locate(menu, item, position, 0) {
        Ok((menu, index)) => Ok((menu, Some(index))),
        Err(1456) if !replace => Ok((menu, None)),
        Err(error) => Err(error),
    }
}

unsafe fn label(text: *const u16) -> Result<Vec<u16>, u32> {
    let source = unsafe { process::units(text, 32767) }.ok_or(87u32)?;
    let mut owned = Vec::new();
    owned.try_reserve_exact(source.len()).map_err(|_| 8u32)?;
    owned.extend_from_slice(source);
    Ok(owned)
}

unsafe fn legacy(
    menu: Handle,
    item: u32,
    flags: u32,
    id: usize,
    text: *const u16,
    replace: bool,
) -> Result<(), u32> {
    let (menu, index) = target(menu, item, flags & POSITION != 0, replace)?;
    let mut entry = Item {
        flags: flags & !(POSITION | POPUP),
        id: id as u32,
        text: Vec::new(),
        submenu: 0,
        data: 0,
        checks: [0; 2],
    };
    if entry.flags & !(TYPE_BITS | STATE_BITS) != 0 {
        return Err(50);
    }
    if replace {
        let root = snapshot(menu)?;
        let old = &root.items[index.unwrap()];
        entry.submenu = old.submenu;
        entry.data = old.data;
        entry.checks = old.checks;
    }
    if flags & POPUP != 0 {
        entry.submenu = id;
    }
    if flags & OWNERDRAW != 0 {
        entry.data = text as usize;
    } else if flags & SEPARATOR == 0 {
        if text.is_null() {
            entry.flags |= SEPARATOR;
        } else {
            entry.text = unsafe { label(text) }?;
        }
    }
    store_item(menu, index, replace, entry)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InsertMenuW(
    menu: Handle,
    item: u32,
    flags: u32,
    id: usize,
    text: *const u16,
) -> i32 {
    result(unsafe { legacy(menu, item, flags, id, text, false) })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ModifyMenuW(
    menu: Handle,
    item: u32,
    flags: u32,
    id: usize,
    text: *const u16,
) -> i32 {
    result(unsafe { legacy(menu, item, flags, id, text, true) })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InsertMenuA(
    menu: Handle,
    item: u32,
    flags: u32,
    id: usize,
    text: *const u8,
) -> i32 {
    // Owner-draw data and bitmap handles are opaque, never ANSI strings.
    if flags & (OWNERDRAW | SEPARATOR | 4) != 0 {
        return unsafe { InsertMenuW(menu, item, flags, id, text.cast()) };
    }
    match unsafe { WideName::from_ansi(text) } {
        Ok(wide) => unsafe { InsertMenuW(menu, item, flags, id, wide.as_ptr()) },
        Err(e) => fail(e),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadMenuA(instance: Handle, name: *const u8) -> Handle {
    if name as usize <= 65535 {
        return unsafe { super::LoadMenuW(instance, name.cast()) };
    }
    match unsafe { WideName::from_ansi(name) } {
        Ok(wide) => unsafe { super::LoadMenuW(instance, wide.as_ptr()) },
        Err(e) => fail(e) as Handle,
    }
}

unsafe fn header(info: *const Info) -> Result<(u32, bool), u32> {
    if info.is_null() {
        return Err(87);
    }
    let size = unsafe { (*info).size } as usize;
    let full = size == size_of::<Info>();
    if !full && size != offset_of!(Info, bitmap) {
        return Err(87);
    }
    let mask = unsafe { (*info).mask };
    if mask & !0x1ff != 0 || mask & TYPE != 0 && mask & (STRING | BITMAP | FTYPE) != 0 {
        return Err(87);
    }
    Ok((mask, full))
}

unsafe fn change(
    menu: Handle,
    item: u32,
    position: bool,
    info: *const Info,
    replace: bool,
    ansi: bool,
) -> Result<(), u32> {
    let (mask, full) = unsafe { header(info) }?;
    let (menu, index) = target(menu, item, position, replace)?;
    let mut entry = if replace {
        snapshot(menu)?.items.swap_remove(index.unwrap())
    } else {
        Item {
            flags: 0,
            id: 0,
            submenu: 0,
            text: Vec::new(),
            data: 0,
            checks: [0; 2],
        }
    };
    unsafe {
        if mask & CHECKMARKS != 0 {
            let checks = [(*info).unchecked as Handle, (*info).checked as Handle];
            if checks.iter().any(|&h| h != 0 && crate::bitmap::GetObjectType(h) != 7) {
                return Err(6);
            }
            entry.checks = checks;
        }
        if mask & BITMAP != 0 && full && !(*info).bitmap.is_null()
        {
            return Err(50);
        }
        if mask & (FTYPE | TYPE) != 0 {
            let kind = (*info).kind;
            if kind & !TYPE_BITS != 0 {
                return Err(50);
            }
            entry.flags = (entry.flags & !TYPE_BITS) | kind;
        }
        if mask & STATE != 0 {
            if (*info).state & !STATE_BITS != 0 {
                return Err(50);
            }
            entry.flags = (entry.flags & !STATE_BITS) | (*info).state;
        }
        if mask & ID != 0 {
            entry.id = (*info).id;
        }
        if mask & SUBMENU != 0 {
            entry.submenu = (*info).submenu as Handle;
        }
        if mask & DATA != 0 {
            entry.data = (*info).data;
        }
        let string = mask & STRING != 0 || mask & TYPE != 0 && entry.flags & (SEPARATOR | OWNERDRAW) == 0;
        if string && !(*info).text.is_null() {
            entry.text = if ansi {
                let wide = WideName::from_ansi((*info).text.cast())?;
                label(wide.as_ptr())?
            } else {
                label((*info).text)?
            };
        } else if string || !replace {
            entry.text.clear();
            if entry.flags & OWNERDRAW == 0 {
                entry.flags |= SEPARATOR;
            }
        }
    }
    store_item(menu, index, replace, entry)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InsertMenuItemW(
    menu: Handle,
    item: u32,
    position: i32,
    info: *const Info,
) -> i32 {
    result(unsafe { change(menu, item, position != 0, info, false, false) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetMenuItemInfoW(
    menu: Handle,
    item: u32,
    position: i32,
    info: *const Info,
) -> i32 {
    result(unsafe { change(menu, item, position != 0, info, true, false) })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InsertMenuItemA(
    menu: Handle,
    item: u32,
    position: i32,
    info: *const Info,
) -> i32 {
    result(unsafe { change(menu, item, position != 0, info, false, true) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetMenuItemInfoA(
    menu: Handle,
    item: u32,
    position: i32,
    info: *const Info,
) -> i32 {
    result(unsafe { change(menu, item, position != 0, info, true, true) })
}

fn lookup(menu: Handle, item: u32, position: bool) -> Result<Item, u32> {
    // Windows 26100 reports INVALID_PARAMETER for stale query handles.
    slot(menu).map_err(|_| 87u32)?;
    let (found, index) = locate(menu, item, position, 0)?;
    Ok(snapshot(found)?.items.swap_remove(index))
}

unsafe fn copy_label(text: &[u16], output: *mut u16, count: u32) -> u32 {
    if output.is_null() || count == 0 {
        return text.len() as u32;
    }
    let n = text.len().min(count as usize - 1);
    unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), output, n);
        output.add(n).write(0);
    }
    n as u32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuStringW(
    menu: Handle,
    item: u32,
    output: *mut u16,
    count: i32,
    flags: u32,
) -> i32 {
    if count != 0 && !output.is_null() {
        unsafe { output.write(0) };
    }
    match lookup(menu, item, flags & POSITION != 0) {
        Ok(entry) => unsafe { copy_label(&entry.text, output, count.max(0) as u32) as i32 },
        Err(e) => fail(e),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuStringA(
    menu: Handle,
    item: u32,
    output: *mut u8,
    count: i32,
    flags: u32,
) -> i32 {
    if count != 0 && !output.is_null() {
        unsafe { output.write(0) };
    }
    match lookup(menu, item, flags & POSITION != 0) {
        Ok(entry) => unsafe { copy_label_a(&entry.text, output, count.max(0) as u32) as i32 },
        Err(e) => fail(e),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuItemInfoW(
    menu: Handle,
    item: u32,
    position: i32,
    info: *mut Info,
) -> i32 {
    unsafe { get_menu_item(menu, item, position, info, false) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuItemInfoA(
    menu: Handle,
    item: u32,
    position: i32,
    info: *mut Info,
) -> i32 {
    unsafe { get_menu_item(menu, item, position, info, true) }
}

unsafe fn get_menu_item(
    menu: Handle,
    item: u32,
    position: i32,
    info: *mut Info,
    ansi: bool,
) -> i32 {
    let (mask, full) = match unsafe { header(info) } {
        Ok(fields) => fields,
        Err(e) => return fail(e),
    };
    let entry = match lookup(menu, item, position != 0) {
        Ok(entry) => entry,
        Err(e) => return fail(e),
    };
    unsafe {
        if mask & (FTYPE | TYPE) != 0 {
            (*info).kind = entry.flags & TYPE_BITS;
        }
        if mask & STATE != 0 {
            (*info).state = entry.flags & STATE_BITS;
        }
        if mask & ID != 0 {
            (*info).id = entry.id;
        }
        (*info).submenu = if mask & SUBMENU != 0 {
            entry.submenu as _
        } else {
            ptr::null_mut()
        };
        if mask & DATA != 0 {
            (*info).data = entry.data;
        }
        if mask & CHECKMARKS != 0 {
            (*info).checked = entry.checks[1] as _;
            (*info).unchecked = entry.checks[0] as _;
        }
        if full && mask & (TYPE | BITMAP) != 0 {
            (*info).bitmap = ptr::null_mut();
        }
        if mask & TYPE != 0 && entry.flags & (SEPARATOR | OWNERDRAW) != 0 {
            (*info).text = ptr::null_mut();
            (*info).count = 0;
        } else if mask & (STRING | TYPE) != 0 {
            let output = (*info).text;
            let count = if output.is_null() { 0 } else { (*info).count };
            (*info).count = if ansi {
                copy_label_a(&entry.text, output.cast(), count)
            } else {
                copy_label(&entry.text, output, count)
            };
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuItemRect(
    window: Handle,
    menu: Handle,
    index: u32,
    output: *mut Rect,
) -> i32 {
    if output.is_null() {
        return fail(998);
    }
    let value = match snapshot(menu) {
        Ok(value) => value,
        Err(e) => return fail(e),
    };
    let rect = if value.attached != 0 && (window == 0 || window == value.attached) {
        bar::screen_rect(value.attached, index as usize)
    } else if value.popup {
        popup::screen_rect(menu, &value, index as usize)
    } else {
        None
    };
    unsafe {
        output.write(rect.unwrap_or_default());
    }
    i32::from(rect.is_some())
}

unsafe fn copy_label_a(text: &[u16], output: *mut u8, count: u32) -> u32 {
    let chars = char::decode_utf16(text.iter().copied());
    if output.is_null() || count == 0 {
        return chars.count() as u32;
    }
    let mut n = 0;
    for ch in chars.take(count as usize - 1) {
        let byte = crate::nls::codepage::encode_scalar(ch.unwrap_or('?'));
        unsafe { output.add(n).write(byte) };
        n += 1;
    }
    unsafe { output.add(n).write(0) };
    n as u32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetMenuItemBitmaps(
    menu: Handle,
    item: u32,
    flags: u32,
    unchecked: Handle,
    checked: Handle,
) -> i32 {
    if flags & !POSITION != 0 {
        return fail(87);
    }
    let mut info: Info = unsafe { core::mem::zeroed() };
    info.size = size_of::<Info>() as u32;
    info.mask = CHECKMARKS;
    info.checked = checked as _;
    info.unchecked = unchecked as _;
    unsafe { SetMenuItemInfoW(menu, item, i32::from(flags & POSITION != 0), &info) }
}
