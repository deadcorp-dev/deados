//! Shell property stores for windows on the local USER queue.
//! Values belong to the HWND and survive the last interface release.
use crate::{
    CoTaskMemAlloc, CoTaskMemFree, GetCurrentThreadId, Handle, guid, queue, window_record,
};
use alloc::vec::Vec;
use core::{
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::oleaut32::{Variant, VariantValue};

mod memory;
const STORE: [u8; 16] = guid(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);
const UNKNOWN: [u8; 16] = guid(0x00000000_0000_0000_c000_000000000046);
const POINTER: i32 = 0x80004003u32 as i32;
const INTERFACE: i32 = 0x80004002u32 as i32;
const INVALID: i32 = 0x80070057u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const WINDOW: i32 = 0x80070578u32 as i32;
const UNSUPPORTED: i32 = 0x80004001u32 as i32;
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    format: [u32; 4],
    id: u32,
}
type This = *mut Store;
#[repr(C)]
pub struct Store {
    vtable: &'static Methods,
    refs: AtomicU32,
    hwnd: Handle,
    memory: memory::Memory,
}
#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(This, *const [u8; 16], *mut This) -> i32,
    add: unsafe extern "system" fn(This) -> u32,
    release: unsafe extern "system" fn(This) -> u32,
    count: unsafe extern "system" fn(This, *mut u32) -> i32,
    at: unsafe extern "system" fn(This, u32, *mut Key) -> i32,
    get: unsafe extern "system" fn(This, *const Key, *mut Variant) -> i32,
    set: unsafe extern "system" fn(This, *const Key, *const Variant) -> i32,
    commit: unsafe extern "system" fn(This) -> i32,
}
const _: () = {
    assert!(size_of::<Key>() == 20 && core::mem::offset_of!(Key, id) == 16);
    assert!(size_of::<Methods>() == 8 * size_of::<Handle>());
    assert!(core::mem::offset_of!(Methods, set) == 6 * size_of::<Handle>());
};
static METHODS: Methods = Methods {
    query,
    add,
    release,
    count,
    at,
    get,
    set,
    commit,
};
enum Value {
    Guid([u8; 16]),
    Scalar(u16, u32),
    Text(Vec<u16>),
}
struct Entry {
    window: Handle,
    key: Key,
    value: Value,
}
static mut ENTRIES: Vec<Entry> = Vec::new();

pub(crate) fn remove(window: Handle) {
    unsafe {
        (&mut *(&raw mut ENTRIES)).retain(|e| e.window != window);
    }
}
fn local(hwnd: Handle) -> bool {
    unsafe { GetCurrentThreadId() == queue::thread() && window_record(hwnd).is_some() }
}
unsafe extern "system" fn query(this: This, iid: *const [u8; 16], out: *mut This) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    if iid.is_null() {
        return POINTER;
    }
    if !matches!(unsafe { *iid }, STORE | UNKNOWN) {
        return INTERFACE;
    }
    unsafe {
        add(this);
        out.write(this)
    };
    0
}
unsafe extern "system" fn add(this: This) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn release(this: This) -> u32 {
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::AcqRel) - 1 };
    if n == 0 {
        unsafe {
            ptr::drop_in_place(this);
            CoTaskMemFree(this.cast());
        }
    }
    n
}
unsafe extern "system" fn count(this: This, out: *mut u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let hwnd = unsafe { (*this).hwnd };
    if hwnd != 0 && !local(hwnd) {
        return WINDOW;
    }
    let (_guard, entries) = unsafe { memory::entries(this) };
    let all = unsafe { &*entries };
    unsafe { out.write(all.iter().filter(|e| e.window == hwnd).count() as u32) };
    0
}
unsafe extern "system" fn at(this: This, index: u32, out: *mut Key) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    let hwnd = unsafe { (*this).hwnd };
    if hwnd != 0 && !local(hwnd) {
        return WINDOW;
    }
    let (_guard, entries) = unsafe { memory::entries(this) };
    let all = unsafe { &*entries };
    let Some(entry) = all.iter().filter(|e| e.window == hwnd).nth(index as usize) else {
        return INVALID;
    };
    unsafe { out.write(entry.key) };
    0
}
// The scalar and LPWSTR fields of PROPVARIANT share the VARIANT layout.
// Never hand an LPWSTR to VariantClear, which uses Automation ownership.
unsafe extern "system" fn get(this: This, key: *const Key, out: *mut Variant) -> i32 {
    if out.is_null() || key.is_null() {
        return POINTER;
    }
    unsafe { out.write(core::mem::zeroed()) };
    let hwnd = unsafe { (*this).hwnd };
    if hwnd != 0 && !local(hwnd) {
        return WINDOW;
    }
    let (_guard, entries) = unsafe { memory::entries(this) };
    let all = unsafe { &*entries };
    let Some(entry) = all
        .iter()
        .find(|e| e.window == hwnd && e.key == unsafe { *key })
    else {
        return 0;
    };
    unsafe {
        match &entry.value {
            Value::Scalar(kind, bits) => {
                (*out).kind = *kind;
                (*out).value.int = *bits as i32;
            }
            Value::Guid(id) => return memory::InitPropVariantFromCLSID(id, out),
            Value::Text(text) => {
                let data = CoTaskMemAlloc(text.len() * 2);
                if data.is_null() {
                    return MEMORY;
                }
                data.cast::<u16>()
                    .copy_from_nonoverlapping(text.as_ptr(), text.len());
                (*out).kind = 31;
                (*out).value = VariantValue { pointer: data };
            }
        }
    }
    0
}
unsafe extern "system" fn set(this: This, key: *const Key, input: *const Variant) -> i32 {
    if input.is_null() || key.is_null() {
        return POINTER;
    }
    let hwnd = unsafe { (*this).hwnd };
    if hwnd != 0 && !local(hwnd) {
        return WINDOW;
    }
    let key = unsafe { *key };
    let kind = unsafe { (*input).kind };
    let (_guard, entries) = unsafe { memory::entries(this) };
    let all = unsafe { &mut *entries };
    let index = all.iter().position(|e| e.window == hwnd && e.key == key);
    let value = match kind {
        0 => {
            if let Some(i) = index {
                all.remove(i);
            }
            return 0;
        }
        3 | 19 => Value::Scalar(kind, unsafe { (*input).value.int } as u32),
        11 => Value::Scalar(
            kind,
            unsafe { (&raw const (*input).value).cast::<u16>().read() } as u32,
        ),
        72 => {
            let p = unsafe { (*input).value.pointer.cast::<[u8; 16]>() };
            if p.is_null() {
                return INVALID;
            }
            Value::Guid(unsafe { p.read_unaligned() })
        }
        31 => {
            let p = unsafe { (*input).value.pointer.cast::<u16>() };
            if p.is_null() {
                return INVALID;
            }
            let Some(n) = (0..32768).find(|&i| unsafe { p.add(i).read() == 0 }) else {
                return INVALID;
            };
            let mut text = Vec::new();
            if text.try_reserve_exact(n + 1).is_err() {
                return MEMORY;
            }
            text.extend_from_slice(unsafe { core::slice::from_raw_parts(p, n + 1) });
            Value::Text(text)
        }
        _ => return UNSUPPORTED,
    };
    if let Some(i) = index {
        all[i].value = value;
    } else {
        if all.len() >= 256 || all.try_reserve(1).is_err() {
            return MEMORY;
        }
        all.push(Entry {
            window: hwnd,
            key,
            value,
        });
    }
    0
}
unsafe extern "system" fn commit(this: This) -> i32 {
    if unsafe { (*this).hwnd } == 0 || local(unsafe { (*this).hwnd }) {
        0
    } else {
        WINDOW
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetPropertyStoreForWindow(
    hwnd: Handle,
    iid: *const [u8; 16],
    out: *mut This,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    if iid.is_null() {
        return POINTER;
    }
    if !local(hwnd) {
        return WINDOW;
    }
    if !matches!(unsafe { *iid }, STORE | UNKNOWN) {
        return INTERFACE;
    }
    unsafe {
        let this = CoTaskMemAlloc(size_of::<Store>()).cast::<Store>();
        if this.is_null() {
            return MEMORY;
        }
        this.write(Store {
            vtable: &METHODS,
            refs: AtomicU32::new(1),
            hwnd,
            memory: memory::Memory::default(),
        });
        out.write(this);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PropVariantClear(value: *mut Variant) -> i32 {
    if value.is_null() {
        return INVALID;
    }
    unsafe {
        match (*value).kind {
            0 | 1 | 2 | 3 | 4 | 5 | 11 | 16..=23 | 64 => {}
            30 | 31 | 72 => CoTaskMemFree((*value).value.pointer),
            65 => CoTaskMemFree((*value).value.record[1] as *mut _),
            _ => return UNSUPPORTED,
        }
        value.write(core::mem::zeroed());
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PropVariantToString(
    input: *const Variant,
    out: *mut u16,
    count: u32,
) -> i32 {
    if input.is_null() || out.is_null() || count == 0 {
        return INVALID;
    }
    unsafe {
        out.write(0);
        let mut converted = core::mem::zeroed::<Variant>();
        let text = match (*input).kind {
            0 | 1 => return 0,
            8 | 31 => (*input).value.pointer.cast::<u16>(),
            2 | 3 | 16..=23 => {
                let hr = crate::automation::VariantChangeType(&mut converted, input, 0, 8);
                if hr < 0 {
                    return hr;
                }
                converted.value.pointer.cast::<u16>()
            }
            _ => return UNSUPPORTED,
        };
        let mut n = 0;
        if !text.is_null() {
            while n + 1 < count as usize && text.add(n).read() != 0 {
                out.add(n).write(text.add(n).read());
                n += 1;
            }
        }
        out.add(n).write(0);
        let truncated = !text.is_null() && text.add(n).read() != 0;
        if converted.kind == 8 {
            crate::automation::SysFreeString(converted.value.pointer.cast());
        }
        if truncated { 0x8007007au32 as i32 } else { 0 }
    }
}
