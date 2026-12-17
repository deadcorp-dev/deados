//! Shared USER menu objects, resource loading and interaction.
pub(crate) mod bar;
mod popup;
mod items;
mod info;
pub use items::{
    GetMenuItemInfoW, GetMenuItemRect, GetMenuStringW, InsertMenuA, InsertMenuItemW, InsertMenuW,
    LoadMenuA, ModifyMenuW, SetMenuItemInfoW,
};
pub use bar::{DrawMenuBar, GetMenu, SetMenu};
mod template;
use crate::*;
use alloc::vec::Vec;
use core::ffi::c_void;
pub use popup::{EndMenu, TrackParameters, TrackPopupMenu, TrackPopupMenuEx};

/// HMENU encoding: tag, slot generation above the index and slot index. A slot
/// retires (generation 0) once its generation is exhausted.
#[cfg(target_pointer_width = "64")]
const TAG: usize = 0x4d4e_0000_0000_0000;
#[cfg(target_pointer_width = "64")]
const GENERATIONS: u32 = u32::MAX;
#[cfg(target_pointer_width = "32")]
const TAG: usize = 0x4d00_0000;
#[cfg(target_pointer_width = "32")]
const GENERATIONS: u32 = (1 << (24 - INDEX_BITS)) - 1;
const INDEX_BITS: u32 = 8;
const CAPACITY: usize = 1 << INDEX_BITS;
pub(super) const RADIO: u32 = 0x200;
pub(super) const SEPARATOR: u32 = 0x800;
pub(super) const DISABLED: u32 = 3;
pub(super) const OWNERDRAW: u32 = 0x100;
pub(super) const RIGHT_JUSTIFY: u32 = 0x4000;

#[derive(Clone)]
pub(super) struct Item {
    pub flags: u32,
    pub id: u32,
    pub text: Vec<u16>,
    pub submenu: Handle,
    pub data: usize,
    pub checks: [Handle; 2],
}
#[derive(Clone)]
pub(super) struct Menu {
    pub items: Vec<Item>,
    pub parent: Handle,
    pub window: Handle,
    pub owner: Handle,
    pub popup: bool,
    pub attached: Handle,
    help: u32,
    data: usize,
}
struct Slot {
    generation: u32,
    value: Option<Menu>,
}
static mut MENUS: [Slot; CAPACITY] = [const {
    Slot {
        generation: 1,
        value: None,
    }
}; CAPACITY];
fn encode(index: usize, generation: u32) -> Handle {
    TAG | ((generation as usize) << INDEX_BITS) | index
}
fn slot(handle: Handle) -> Result<usize, u32> {
    let index = handle & (CAPACITY - 1);
    let generation = ((handle >> INDEX_BITS) as u32) & GENERATIONS;
    if generation == 0 || encode(index, generation) != handle {
        return Err(1401);
    }
    let current = unsafe { &*(&raw const MENUS).cast::<Slot>().add(index) };
    if current.generation != generation || current.value.is_none() {
        return Err(1401);
    }
    Ok(index)
}
pub(super) fn snapshot(handle: Handle) -> Result<Menu, u32> {
    let index = slot(handle)?;
    Ok(unsafe {
        (&*(&raw const MENUS).cast::<Slot>().add(index))
            .value
            .as_ref()
            .unwrap()
            .clone()
    })
}
pub(super) fn edit<T>(handle: Handle, change: impl FnOnce(&mut Menu) -> T) -> Result<T, u32> {
    let index = slot(handle)?;
    let (result, window, attached) = {
        let slot = unsafe { &mut *(&raw mut MENUS).cast::<Slot>().add(index) };
        let menu = slot.value.as_mut().unwrap();
        (change(menu), menu.window, menu.attached)
    };
    if window != 0 {
        unsafe { InvalidateRect(window, core::ptr::null(), 0) };
    }
    if attached != 0 {
        unsafe {
            DrawMenuBar(attached);
        }
    }
    Ok(result)
}
fn create(popup: bool) -> Result<Handle, u32> {
    for index in 0..CAPACITY {
        let slot = unsafe { &mut *(&raw mut MENUS).cast::<Slot>().add(index) };
        if slot.generation != 0 && slot.value.is_none() {
            slot.value = Some(Menu {
                items: Vec::new(),
                parent: 0,
                window: 0,
                owner: 0,
                popup,
                attached: 0,
                help: 0,
                data: 0,
            });
            crate::queue::LOCAL_USER.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            return Ok(encode(index, slot.generation));
        }
    }
    Err(8)
}
fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateMenu() -> Handle {
    match create(false) {
        Ok(m) => m,
        Err(e) => {
            fail(e);
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreatePopupMenu() -> Handle {
    match create(true) {
        Ok(m) => m,
        Err(e) => {
            fail(e);
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsMenu(menu: Handle) -> i32 {
    i32::from(slot(menu).is_ok())
}

fn locate(menu: Handle, item: u32, position: bool, depth: usize) -> Result<(Handle, usize), u32> {
    if depth >= 64 {
        return Err(87);
    }
    let value = snapshot(menu)?;
    if position {
        return ((item as usize) < value.items.len())
            .then_some((menu, item as usize))
            .ok_or(1456);
    }
    for (index, entry) in value.items.iter().enumerate() {
        if entry.id == item {
            return Ok((menu, index));
        }
        if entry.submenu != 0 {
            if let Ok(found) = locate(entry.submenu, item, false, depth + 1) {
                return Ok(found);
            }
        }
    }
    Err(1456)
}
fn append(menu: Handle, item: Item) -> Result<(), u32> {
    store_item(menu, None, false, item)
}

// Check capacity and ownership before publishing a change. Replacing a
// submenu destroys the previous tree, while RemoveMenu only detaches it.
fn store_item(menu: Handle, index: Option<usize>, replace: bool, mut item: Item) -> Result<(), u32> {
    let root = snapshot(menu)?;
    let index = index.unwrap_or(root.items.len());
    if !replace && root.items.len() >= 256 {
        return Err(8);
    }
    let old = if replace {
        root.items.get(index).ok_or(1456u32)?.submenu
    } else {
        0
    };
    if item.flags & !(SEPARATOR | RADIO | DISABLED | 8 | 0x1000 | OWNERDRAW | RIGHT_JUSTIFY) != 0
    {
        return Err(50);
    }
    if item.flags & SEPARATOR != 0 {
        item.flags |= DISABLED;
    }
    let child = item.submenu;
    if child != old && child != 0 {
        let value = snapshot(child)?;
        if value.parent != 0 || value.attached != 0 {
            return Err(87);
        }
        let mut parent = menu;
        while parent != 0 {
            if parent == child {
                return Err(87);
            }
            parent = snapshot(parent)?.parent;
        }
    }
    edit(menu, |m| -> Result<(), u32> {
        if replace {
            m.items[index] = item;
        } else {
            m.items.try_reserve(1).map_err(|_| 8u32)?;
            m.items.insert(index, item);
        }
        Ok(())
    })??;
    if child != old {
        if child != 0 {
            edit(child, |m| m.parent = menu)?;
        }
        if old != 0 {
            edit(old, |m| m.parent = 0)?;
            unsafe { DestroyMenu(old) };
        }
    }
    Ok(())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AppendMenuW(
    menu: Handle,
    flags: u32,
    id: usize,
    text: *const u16,
) -> i32 {
    unsafe { InsertMenuW(menu, u32::MAX, flags | 0x400, id, text) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuItemCount(menu: Handle) -> i32 {
    match snapshot(menu) {
        Ok(m) => m.items.len() as i32,
        Err(e) => {
            fail(e);
            -1
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSubMenu(menu: Handle, position: i32) -> Handle {
    match snapshot(menu).and_then(|m| {
        m.items
            .get(position as usize)
            .map(|i| i.submenu)
            .ok_or(1456u32)
    }) {
        Ok(m) => m,
        Err(e) => {
            fail(e);
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuItemID(menu: Handle, position: i32) -> u32 {
    match snapshot(menu).and_then(|m| {
        m.items
            .get(position as usize)
            .map(|i| if i.submenu != 0 { u32::MAX } else { i.id })
            .ok_or(1456u32)
    }) {
        Ok(id) => id,
        Err(e) => {
            fail(e);
            u32::MAX
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMenuState(menu: Handle, item: u32, flags: u32) -> u32 {
    let result = (|| -> Result<u32, u32> {
        let (menu, index) = locate(menu, item, flags & 0x400 != 0, 0)?;
        let value = snapshot(menu)?;
        let item = &value.items[index];
        Ok(item.flags
            | if item.submenu != 0 {
                0x10 | ((snapshot(item.submenu)?.items.len() as u32) << 8)
            } else {
                0
            })
    })();
    match result {
        Ok(value) => value,
        Err(e) => {
            fail(e);
            u32::MAX
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnableMenuItem(menu: Handle, item: u32, flags: u32) -> u32 {
    let result = (|| -> Result<u32, u32> {
        if flags & !(0x400 | 3) != 0 {
            return Err(87);
        }
        let (menu, index) = locate(menu, item, flags & 0x400 != 0, 0)?;
        edit(menu, |m| {
            let old = m.items[index].flags & 3;
            m.items[index].flags = (m.items[index].flags & !3) | (flags & 3);
            (old, m.items[index].id)
        })
        .map(|(old, command)| {
            if command == 0xf060 {
                unsafe { update::sync_close(menu, flags & 3 == 0) };
            }
            old
        })
    })();
    match result {
        Ok(value) => value,
        Err(e) => {
            fail(e);
            u32::MAX
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CheckMenuItem(menu: Handle, item: u32, flags: u32) -> u32 {
    let result = (|| -> Result<u32, u32> {
        if flags & !(0x400 | 8) != 0 {
            return Err(87);
        }
        let (menu, index) = locate(menu, item, flags & 0x400 != 0, 0)?;
        edit(menu, |m| {
            let old = m.items[index].flags & 8;
            m.items[index].flags = (m.items[index].flags & !8) | (flags & 8);
            old
        })
    })();
    match result {
        Ok(value) => value,
        Err(e) => {
            fail(e);
            u32::MAX
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RemoveMenu(menu: Handle, item: u32, flags: u32) -> i32 {
    let result = (|| -> Result<(), u32> {
        let (menu, index) = locate(menu, item, flags & 0x400 != 0, 0)?;
        let removed = edit(menu, |m| m.items.remove(index))?;
        if removed.submenu != 0 {
            edit(removed.submenu, |m| m.parent = 0)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => 1,
        Err(e) => fail(e),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteMenu(menu: Handle, item: u32, flags: u32) -> i32 {
    let result = (|| -> Result<(), u32> {
        let (menu, index) = locate(menu, item, flags & 0x400 != 0, 0)?;
        let removed = edit(menu, |m| m.items.remove(index))?;
        if removed.submenu != 0 {
            unsafe { DestroyMenu(removed.submenu) };
        }
        Ok(())
    })();
    match result {
        Ok(()) => 1,
        Err(e) => fail(e),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DestroyMenu(menu: Handle) -> i32 {
    let result = (|| -> Result<(), u32> {
        let attached = snapshot(menu)?.attached;
        if attached != 0 && unsafe { window_record(attached) }.is_some() {
            if unsafe { SetMenu(attached, 0) } == 0 {
                return Err(unsafe { GetLastError() });
            }
        }
        let index = slot(menu)?;
        let owned = {
            let slot = unsafe { &mut *(&raw mut MENUS).cast::<Slot>().add(index) };
            let owned = slot.value.take().unwrap();
            crate::queue::LOCAL_USER.fetch_sub(1, core::sync::atomic::Ordering::Relaxed);
            slot.generation = slot
                .generation
                .checked_add(1)
                .filter(|g| *g <= GENERATIONS)
                .unwrap_or(0);
            owned
        };
        if owned.parent != 0 {
            let _ = edit(owned.parent, |m| m.items.retain(|i| i.submenu != menu));
        }
        if owned.window != 0 && unsafe { window_record(owned.window) }.is_some() {
            unsafe { DestroyWindow(owned.window) };
        }
        for item in owned.items {
            if item.submenu != 0 {
                unsafe { DestroyMenu(item.submenu) };
            }
        }
        popup::release_unused_font();
        Ok(())
    })();
    match result {
        Ok(()) => 1,
        Err(e) => fail(e),
    }
}
pub(super) fn any_menus() -> bool {
    (0..CAPACITY).any(|i| unsafe { (&*(&raw const MENUS).cast::<Slot>().add(i)).value.is_some() })
}
fn from_items(items: Vec<template::Item>, popup: bool) -> Result<Handle, u32> {
    let menu = create(popup)?;
    let result = (|| {
        for item in items {
            let submenu = if let Some(children) = item.children {
                from_items(children, true)?
            } else {
                0
            };
            if let Err(error) = append(
                menu,
                Item {
                    flags: item.flags,
                    id: item.id,
                    text: item.text,
                    submenu,
                    data: 0,
                    checks: [0; 2],
                },
            ) {
                if submenu != 0 {
                    unsafe { DestroyMenu(submenu) };
                }
                return Err(error);
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        unsafe { DestroyMenu(menu) };
        Err(error)
    } else {
        Ok(menu)
    }
}
unsafe fn load(pointer: *const u8, length: usize) -> Result<Handle, u32> {
    let items = unsafe { template::parse(pointer, length) }.map_err(|e| match e {
        template::Error::Capacity => 8u32,
        template::Error::Format => 1812,
    })?;
    from_items(items, false)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadMenuW(instance: Handle, name: *const u16) -> Handle {
    let result = (|| -> Result<Handle, u32> {
        let resource = unsafe { FindResourceW(instance, name, 4usize as *const u16) };
        if resource == 0 {
            return Err(unsafe { GetLastError() });
        }
        let size = unsafe { SizeofResource(instance, resource) } as usize;
        let bytes = unsafe { LoadResource(instance, resource) };
        if bytes == 0 {
            return Err(unsafe { GetLastError() });
        }
        unsafe { load(bytes as *const u8, size) }
    })();
    match result {
        Ok(menu) => menu,
        Err(e) => {
            fail(e);
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadMenuIndirectW(template: *const c_void) -> Handle {
    match unsafe { load(template.cast(), 65536) } {
        Ok(menu) => menu,
        Err(e) => {
            fail(e);
            0
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CheckMenuRadioItem(
    menu: Handle,
    first: u32,
    last: u32,
    check: u32,
    flags: u32,
) -> i32 {
    if flags & !0x400 != 0 || !(first..=last).contains(&check) {
        return fail(87);
    }
    let by_position = flags & 0x400 != 0;
    let (owner, selected) = match locate(menu, check, by_position, 0) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    edit(owner, |m| {
        if m.items[selected].flags & SEPARATOR != 0 {
            return 0;
        }
        for (index, item) in m.items.iter_mut().enumerate() {
            let id = if by_position { index as u32 } else { item.id };
            if (first..=last).contains(&id) && item.flags & SEPARATOR == 0 {
                item.flags &= !(RADIO | 8);
                if index == selected {
                    item.flags |= RADIO | 8
                }
            }
        }
        1
    })
    .unwrap_or_else(fail)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetMenuDefaultItem(menu: Handle, item: u32, by_position: u32) -> i32 {
    let (owner, selected) = if item == u32::MAX {
        (menu, usize::MAX)
    } else {
        match locate(menu, item, by_position != 0, 0) {
            Ok(v) => v,
            Err(e) => return fail(e),
        }
    };
    edit(owner, |m| {
        for (index, item) in m.items.iter_mut().enumerate() {
            item.flags &= !0x1000;
            if index == selected {
                item.flags |= 0x1000
            }
        }
        1
    })
    .unwrap_or_else(fail)
}
