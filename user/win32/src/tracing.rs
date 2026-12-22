//! Per-process ETW provider registrations. There is no session controller
//! in this profile. Providers stay disabled and no callback is invoked.
use crate::{AcquireSRWLockExclusive, ReleaseSRWLockExclusive};
use core::{mem::offset_of, ptr};
use deados_bindings::SrwLock;

type Guid = [u8; 16];
#[repr(C)]
pub struct TraceGuidRegistration {
    guid: *const Guid,
    handle: usize,
}
const _: () = {
    assert!(size_of::<TraceGuidRegistration>() == 2 * size_of::<usize>());
    assert!(offset_of!(TraceGuidRegistration, handle) == size_of::<usize>());
};
#[derive(Clone, Copy)]
struct Provider {
    id: u64,
    classic: bool,
    _guid: Guid,
    _callback: usize,
    _context: usize,
    events: [Guid; 16],
    traits: [u8; 512],
    typed: bool,
}
static mut LOCK: SrwLock = SrwLock { ptr: 0 };
struct Registrations {
    next: u64,
    providers: [Option<Provider>; 64],
}
static mut PROVIDERS: Registrations = Registrations {
    next: 1,
    providers: [None; 64],
};
fn with_table<T>(f: impl FnOnce(&mut Registrations) -> T) -> T {
    unsafe {
        AcquireSRWLockExclusive(&raw mut LOCK);
        let value = f(&mut *(&raw mut PROVIDERS));
        ReleaseSRWLockExclusive(&raw mut LOCK);
        value
    }
}
unsafe fn register(
    guid: *const Guid,
    callback: usize,
    context: usize,
    classic: bool,
    count: u32,
    events: *mut TraceGuidRegistration,
    out: *mut u64,
) -> u32 {
    if guid.is_null() || out.is_null() || classic && callback == 0 || count != 0 && events.is_null()
    {
        return 87;
    }
    if count > 16 {
        return 8;
    }
    let mut value = Provider {
        id: 0,
        classic,
        _guid: unsafe { guid.read_unaligned() },
        _callback: callback,
        _context: context,
        events: [[0; 16]; 16],
        traits: [0; 512],
        typed: false,
    };
    for i in 0..count as usize {
        let p = unsafe { (*events.add(i)).guid };
        if p.is_null() {
            return 87;
        }
        value.events[i] = unsafe { p.read_unaligned() };
    }
    let id = with_table(|table| {
        let slot = table.providers.iter_mut().find(|p| p.is_none())?;
        let id = table.next;
        table.next = id
            .checked_add(1)
            .filter(|n| *n <= (usize::MAX >> 5) as u64)?;
        value.id = id;
        *slot = Some(value);
        Some(id)
    });
    let Some(id) = id else {
        return 8;
    };
    unsafe {
        for i in 0..count as usize {
            (*events.add(i)).handle = ((id as usize) << 5) | (i + 1);
        }
        out.write_unaligned(id);
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterTraceGuidsW(
    callback: usize,
    context: usize,
    guid: *const Guid,
    count: u32,
    events: *mut TraceGuidRegistration,
    _image: *const u16,
    _resource: *const u16,
    out: *mut u64,
) -> u32 {
    unsafe { register(guid, callback, context, true, count, events, out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EventRegister(
    guid: *const Guid,
    callback: usize,
    context: usize,
    out: *mut u64,
) -> u32 {
    unsafe { register(guid, callback, context, false, 0, ptr::null_mut(), out) }
}

fn remove(id: u64, classic: bool) -> u32 {
    with_table(|table| {
        let Some(p) = table
            .providers
            .iter_mut()
            .find(|p| p.is_some_and(|p| p.id == id && p.classic == classic))
        else {
            return 6;
        };
        *p = None;
        0
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterTraceGuids(id: u64) -> u32 {
    remove(id, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EventUnregister(id: u64) -> u32 {
    remove(id, false)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EventSetInformation(
    id: u64,
    class: u32,
    data: *const u8,
    len: u32,
) -> u32 {
    if class != 2 && class != 3 {
        return 50;
    }
    if data.is_null() || (class == 2 && !(3..=512).contains(&len)) || (class == 3 && len != 1) {
        return 87;
    }
    let mut bytes = [0u8; 512];
    unsafe {
        ptr::copy_nonoverlapping(data, bytes.as_mut_ptr(), len as usize);
    }
    if class == 2
        && (u16::from_le_bytes([bytes[0], bytes[1]]) as u32 != len
            || !bytes[2..len as usize].contains(&0))
    {
        return 87;
    }
    with_table(|table| {
        let Some(p) = table
            .providers
            .iter_mut()
            .flatten()
            .find(|p| p.id == id && !p.classic)
        else {
            return 87;
        };
        if class == 2 {
            p.traits = bytes;
        }
        p.typed = class == 2 || bytes[0] != 0;
        0
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EventWriteTransfer(
    id: u64,
    descriptor: *const u8,
    _activity: *const Guid,
    _related: *const Guid,
    count: u32,
    data: *const u8,
) -> u32 {
    if !with_table(|t| {
        t.providers
            .iter()
            .flatten()
            .any(|p| p.id == id && !p.classic)
    }) {
        return 6;
    }
    if descriptor.is_null() || count > 128 || count != 0 && data.is_null() {
        return 87;
    }
    // No enabled recipient. Disabled writes do not access payload bytes.
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EventWrite(
    id: u64,
    descriptor: *const u8,
    count: u32,
    data: *const u8,
) -> u32 {
    unsafe { EventWriteTransfer(id, descriptor, ptr::null(), ptr::null(), count, data) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTraceLoggerHandle(_: *const core::ffi::c_void) -> u64 {
    unsafe { crate::SetLastError(6) };
    usize::MAX as u64
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TraceEvent(_: u64, _: *const core::ffi::c_void) -> u32 {
    6 // No active logger handles.
}
