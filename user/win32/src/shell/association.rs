//! Read-only IApplicationAssociationRegistration over the ShellExecute classes.
use super::{text, value};
use crate::ole::{CoTaskMemAlloc, CoTaskMemFree};
use core::{
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};

type Id = [u32; 4];
type Object = *mut Registration;
const UNKNOWN: Id = [0, 0, 0xc0, 0x46000000];
const REGISTRATION: Id = [0x4e530b0a, 0x4c77e611, 0x3190aca3, 0x1b2822d0];
const INVALID: u32 = 0x80070057;
const POINTER: u32 = 0x80004003;
const MEMORY: u32 = 0x8007000e;
const UNSUPPORTED: u32 = 0x80004001;
const MISSING: u32 = 0x80070483;

#[repr(C)]
pub struct Registration {
    table: &'static Vtable,
    refs: AtomicU32,
}

#[repr(C)]
struct Vtable {
    query: unsafe extern "system" fn(Object, *const Id, *mut Object) -> u32,
    add: unsafe extern "system" fn(Object) -> u32,
    release: unsafe extern "system" fn(Object) -> u32,
    current: unsafe extern "system" fn(Object, *const u16, u32, u32, *mut *mut u16) -> u32,
    is_default: extern "system" fn(Object, *const u16, u32, u32, *const u16, *mut i32) -> u32,
    all: extern "system" fn(Object, u32, *const u16, *mut i32) -> u32,
    set: extern "system" fn(Object, *const u16, *const u16, u32) -> u32,
    set_all: extern "system" fn(Object, *const u16) -> u32,
    clear: extern "system" fn(Object) -> u32,
}
const _: () = {
    assert!(size_of::<Vtable>() == 9 * size_of::<usize>());
    assert!(core::mem::offset_of!(Vtable, current) == 3 * size_of::<usize>());
    assert!(core::mem::offset_of!(Registration, table) == 0);
};
static TABLE: Vtable = Vtable {
    query,
    add,
    release,
    current,
    is_default,
    all,
    set,
    set_all,
    clear,
};

unsafe extern "system" fn add(obj: Object) -> u32 {
    unsafe { (*obj).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn release(obj: Object) -> u32 {
    let count = unsafe { (*obj).refs.fetch_sub(1, Ordering::AcqRel) - 1 };
    if count == 0 {
        unsafe { CoTaskMemFree(obj.cast()) }
    }
    count
}
unsafe extern "system" fn query(obj: Object, id: *const Id, out: *mut Object) -> u32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        *out = ptr::null_mut();
    }
    if id.is_null() {
        return INVALID;
    }
    if !matches!(unsafe { *id }, UNKNOWN | REGISTRATION) {
        return 0x80004002;
    }
    unsafe {
        add(obj);
        *out = obj;
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHCreateAssociationRegistration(
    id: *const Id,
    out: *mut Object,
) -> u32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        *out = ptr::null_mut();
    }
    let obj = unsafe { CoTaskMemAlloc(size_of::<Registration>()).cast::<Registration>() };
    if obj.is_null() {
        return MEMORY;
    }
    unsafe {
        obj.write(Registration {
            table: &TABLE,
            refs: AtomicU32::new(1),
        });
        let hr = query(obj, id, out);
        release(obj);
        hr
    }
}

fn lookup_error(error: u32) -> u32 {
    match error {
        2 | 3 => MISSING,
        _ => 0x80070000 | (error & 0xffff),
    }
}

unsafe fn lookup(name: &[u16], kind: u32, level: u32, result: &mut [u16]) -> Result<usize, u32> {
    if name.is_empty() || name.contains(&92) || level > 2 || kind > 3 {
        return Err(INVALID);
    }
    if kind > 1 {
        return Err(UNSUPPORTED);
    }
    // No per-user overrides are registered by this shell.
    if level == 2 {
        return Err(MISSING);
    }
    let mut packet = [0u64; 514];
    let suffix = if kind == 1 {
        if !name.iter().enumerate().all(|(i, &u)| {
            matches!(u,65..=90|97..=122) || i > 0 && matches!(u, 48..=57 | 43 | 45 | 46)
        }) {
            return Err(INVALID);
        }
        let marker = crate::wide::<12>("URL Protocol");
        unsafe { value(name, "", &marker, result, &mut packet) }.map_err(lookup_error)?;
        r"shell\open\command"
    } else {
        if name[0] != 46 || name.contains(&47) {
            return Err(INVALID);
        }
        ""
    };
    unsafe { value(name, suffix, &[], result, &mut packet) }.map_err(lookup_error)
}

unsafe extern "system" fn current(
    _: Object,
    name: *const u16,
    kind: u32,
    level: u32,
    out: *mut *mut u16,
) -> u32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        *out = ptr::null_mut();
    }
    let Ok(name) = (unsafe { text(name) }) else {
        return INVALID;
    };
    let mut result = [0u16; 2048];
    let len = match unsafe { lookup(name, kind, level, &mut result) } {
        Ok(0) => return MISSING,
        Ok(len) => len,
        Err(hr) => return hr,
    };
    let buffer = unsafe { CoTaskMemAlloc(2 * (len + 1)).cast::<u16>() };
    if buffer.is_null() {
        return MEMORY;
    }
    unsafe {
        ptr::copy_nonoverlapping(result.as_ptr(), buffer, len + 1);
        *out = buffer;
    }
    0
}

extern "system" fn is_default(
    _: Object,
    _: *const u16,
    _: u32,
    _: u32,
    _: *const u16,
    _: *mut i32,
) -> u32 {
    UNSUPPORTED
}
extern "system" fn all(_: Object, _: u32, _: *const u16, _: *mut i32) -> u32 {
    UNSUPPORTED
}
extern "system" fn set(_: Object, _: *const u16, _: *const u16, _: u32) -> u32 {
    UNSUPPORTED
}
extern "system" fn set_all(_: Object, _: *const u16) -> u32 {
    UNSUPPORTED
}
extern "system" fn clear(_: Object) -> u32 {
    UNSUPPORTED
}

// Resolve the same machine classes and open verbs as ShellExecute.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AssocQueryStringW(
    flags: u32,
    kind: u32,
    association: *const u16,
    extra: *const u16,
    out: *mut u16,
    len: *mut u32,
) -> u32 {
    if len.is_null() || association.is_null() {
        return INVALID;
    }
    if flags & !0x1020 != 0 || !matches!(kind, 1..=3 | 20) {
        return UNSUPPORTED;
    }
    let Ok(verb) = (unsafe { text(extra) }) else {
        return INVALID;
    };
    if !verb.is_empty() && !super::equal_ascii(verb, "open") {
        return UNSUPPORTED;
    }
    let Ok(name) = (unsafe { text(association) }) else {
        return INVALID;
    };
    let mut class = [0u16; 2048];
    let mut buffer = [0u16; 2048];
    let protocol = flags & 0x1000 != 0;
    let n = match unsafe { lookup(name, protocol as u32, 0, &mut class) } {
        Ok(n) => n,
        Err(e) => return e,
    };
    let mut result = if protocol {
        if !matches!(kind, 1 | 2) {
            return UNSUPPORTED;
        }
        &class[..n]
    } else if kind == 20 {
        &class[..n]
    } else {
        if class[..n].contains(&92) {
            return INVALID;
        }
        let suffix = if kind == 3 { "" } else { r"shell\open\command" };
        match unsafe { value(&class[..n], suffix, &[], &mut buffer, &mut [0u64; 514]) } {
            Ok(k) => &buffer[..k],
            Err(e) => return lookup_error(e),
        }
    };
    if kind == 2 {
        if let Some(rest) = result.strip_prefix(&[34]) {
            let Some(end) = rest.iter().position(|&x| x == 34) else {
                return INVALID;
            };
            result = &rest[..end]
        } else if let Some(end) = result.iter().position(|&x| x == 32 || x == 9) {
            result = &result[..end]
        }
    }
    let cap = if out.is_null() {
        0
    } else {
        (unsafe { len.read() }) as usize
    };
    unsafe { len.write(result.len() as u32 + 1) }
    if out.is_null() {
        return 1;
    }
    if cap <= result.len() && flags & 32 != 0 {
        return 0x80004003;
    }
    if cap != 0 {
        let n = result.len().min(cap - 1);
        unsafe {
            ptr::copy_nonoverlapping(result.as_ptr(), out, n);
            out.add(n).write(0)
        }
    }
    u32::from(cap <= result.len())
}
