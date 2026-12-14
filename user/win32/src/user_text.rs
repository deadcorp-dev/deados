//! USER character traversal, class metadata and ANSI output conversion.
use crate::*;
use deados_nls::ctype::{self, Kind};
use nls::codepage::{decode_byte, encode_scalar};

fn nonspacing(unit: u16) -> bool {
    ctype::string_type(Kind::Ctype3, unit) & ctype::C3_NONSPACING != 0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharPrevA(start: *const u8, current: *const u8) -> *mut u8 {
    if current > start {
        current.wrapping_sub(1).cast_mut()
    } else {
        start.cast_mut()
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharNextA(current: *const u8) -> *mut u8 {
    if current.is_null() || unsafe { current.read() } == 0 {
        current.cast_mut()
    } else {
        current.wrapping_add(1).cast_mut()
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharPrevW(start: *const u16, current: *const u16) -> *mut u16 {
    if current <= start {
        return start.cast_mut();
    }
    let mut p = unsafe { current.sub(1) };
    while p > start && nonspacing(unsafe { p.read() }) {
        p = unsafe { p.sub(1) }
    }
    p.cast_mut()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharNextW(current: *const u16) -> *mut u16 {
    if current.is_null() || unsafe { current.read() } == 0 {
        return current.cast_mut();
    }
    let mut p = unsafe { current.add(1) };
    while nonspacing(unsafe { p.read() }) {
        p = unsafe { p.add(1) }
    }
    p.cast_mut()
}

use crate::nls::case;
unsafe fn change_case(text: *mut u16, count: u32, upper: bool) -> u32 {
    if text.is_null() {
        return 0;
    }
    for i in 0..count as usize {
        let p = unsafe { text.add(i) };
        unsafe { p.write(case(p.read(), upper)) }
    }
    count
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharUpperBuffW(text: *mut u16, count: u32) -> u32 {
    unsafe { change_case(text, count, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharLowerBuffW(text: *mut u16, count: u32) -> u32 {
    unsafe { change_case(text, count, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharUpperBuffA(text: *mut u8, count: u32) -> u32 {
    if text.is_null() {
        return 0;
    }
    for i in 0..count as usize {
        let p = unsafe { text.add(i) };
        let unit = case(decode_byte(unsafe { p.read() }), true);
        unsafe { p.write(encode_scalar(char::from_u32(unit as u32).unwrap_or('?'))) }
    }
    count
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CharUpperW(text: *mut u16) -> *mut u16 {
    if text.addr() <= 65535 {
        return case(text.addr() as u16, true) as usize as *mut u16;
    }
    let mut p = text;
    while unsafe { p.read() } != 0 {
        unsafe {
            p.write(case(p.read(), true));
            p = p.add(1)
        }
    }
    text
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterClassW(class: *const deados_bindings::WndClassW) -> u16 {
    unsafe { register_class(class, false) }
}

pub(super) unsafe fn register_class(class: *const deados_bindings::WndClassW, ansi: bool) -> u16 {
    let Some(c) = (unsafe { class.as_ref() }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    // The public callback takes HWND as a pointer. The internal provider
    // represents this same ABI slot as a pointer-width integer.
    let procedure = unsafe {
        core::mem::transmute::<Option<deados_bindings::WindowProc>, Option<WindowProc>>(c.procedure)
    };
    unsafe {
        register_class_ex(&WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: c.style,
            procedure,
            class_extra: c.class_extra,
            window_extra: c.window_extra,
            instance: c.instance as Handle,
            icon: c.icon as Handle,
            cursor: c.cursor as Handle,
            background: c.background as Handle,
            menu_name: c.menu_name,
            class_name: c.class_name,
            small_icon: 0,
        }, ansi)
    }
}
unsafe fn class_name(window: Handle) -> Option<Class> {
    let Some(w) = (unsafe { window_record(window) }) else {
        unsafe { SetLastError(1400) };
        return None;
    };
    Some(unsafe {
        (&raw const CLASSES)
            .cast::<Class>()
            .add(w.class_index)
            .read()
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassNameW(window: Handle, text: *mut u16, count: i32) -> i32 {
    if text.is_null() || count <= 0 {
        return 0;
    }
    let Some(c) = (unsafe { class_name(window) }) else {
        return 0;
    };
    let n = c
        .name
        .iter()
        .position(|u| *u == 0)
        .unwrap_or(c.name.len())
        .min(count as usize - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(c.name.as_ptr(), text, n);
        text.add(n).write(0)
    }
    n as i32
}
pub(super) unsafe fn ansi_output(text: &[u16], output: *mut u8, count: usize) -> i32 {
    if output.is_null() || count == 0 {
        return 0;
    }
    let mut copied = 0;
    for ch in char::decode_utf16(text.iter().copied()).take(count - 1) {
        unsafe { output.add(copied).write(encode_scalar(ch.unwrap_or('?'))) };
        copied += 1;
    }
    unsafe { output.add(copied).write(0) };
    copied as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClassNameA(window: Handle, text: *mut u8, count: i32) -> i32 {
    if count <= 0 {
        return 0;
    }
    let Some(c) = (unsafe { class_name(window) }) else {
        return 0;
    };
    let n = c.name.iter().position(|u| *u == 0).unwrap_or(c.name.len());
    unsafe { ansi_output(&c.name[..n], text, count as usize) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LoadStringA(
    instance: Handle,
    id: u32,
    buffer: *mut u8,
    count: i32,
) -> i32 {
    if count <= 0 || buffer.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut resource: *const u16 = core::ptr::null();
    let length = unsafe { LoadStringW(instance, id, (&raw mut resource).cast(), 0) };
    if length <= 0 {
        unsafe { buffer.write(0) };
        return 0;
    }
    unsafe {
        ansi_output(
            core::slice::from_raw_parts(resource, length as usize),
            buffer,
            count as usize,
        )
    }
}
