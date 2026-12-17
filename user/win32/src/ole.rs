//! Thread-local COM apartments and same-apartment class and drop registrations.
use crate::{
    GetCurrentThreadId, GetProcessHeap, GetWindowThreadProcessId, Handle, HeapAlloc, HeapFree,
    TlsAlloc, TlsFree, TlsGetValue, TlsSetValue, rpc,
};
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};
use deados_bindings::{
    ole32::{ClassFactoryVtable, UnknownVtable},
    rpcrt4::Uuid,
};

const INVALID: i32 = 0x80070057u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const POINTER: i32 = 0x80004003u32 as i32;
const NOT_INITIALIZED: i32 = 0x800401f0u32 as i32;
const NOT_REGISTERED: i32 = 0x80040154u32 as i32;
const UNSUPPORTED: i32 = 0x80004001u32 as i32;
const NO_DROP: i32 = 0x80040100u32 as i32;
const DUPLICATE: i32 = 0x80040101u32 as i32;
const INVALID_WINDOW: i32 = 0x80040102u32 as i32;
const FACTORY: Uuid = Uuid {
    data1: 1,
    data2: 0,
    data3: 0,
    data4: [0xc0, 0, 0, 0, 0, 0, 0, 0x46],
};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoTaskMemAlloc(size: usize) -> *mut c_void {
    unsafe { HeapAlloc(GetProcessHeap(), 0, size.max(1)) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoTaskMemFree(memory: *mut c_void) {
    if !memory.is_null() {
        unsafe {
            HeapFree(GetProcessHeap(), 0, memory);
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoCreateGuid(id: *mut Uuid) -> i32 {
    let status = unsafe { rpc::UuidCreate(id) };
    if status == 0 {
        0
    } else {
        (0x80070000u32 | status as u32 & 0xffff) as i32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StringFromGUID2(
    id: *const Uuid,
    buffer: *mut u16,
    count: i32,
) -> i32 {
    if count < 39 || id.is_null() || buffer.is_null() {
        return 0;
    }
    let mut result = [0u16; 39];
    result[0] = 123;
    rpc::format_uuid(
        unsafe { id.read() },
        &mut result[1..37],
        b"0123456789ABCDEF",
    );
    result[37] = 125;
    unsafe { ptr::copy_nonoverlapping(result.as_ptr(), buffer, 39) }
    39
}

#[derive(Clone, Copy)]
struct Class {
    id: Uuid,
    cookie: u32,
    object: *mut c_void,
}
#[derive(Clone, Copy)]
struct DropTarget {
    window: Handle,
    object: *mut c_void,
}
mod context;
struct Apartment {
    context: *mut context::Context,
    sta: bool,
    main: bool,
    filter: *mut c_void,
    error: *mut c_void,
    count: u32,
    ole: u32,
    classes: [Option<Class>; 16],
    drops: [Option<DropTarget>; 32],
    external: alloc::vec::Vec<*mut c_void>,
}
static MAIN_STA: AtomicBool = AtomicBool::new(false);
static MTA_THREADS: AtomicU32 = AtomicU32::new(0);
static TLS: AtomicU32 = AtomicU32::new(u32::MAX);
static COOKIE: AtomicU32 = AtomicU32::new(1);

fn tls() -> Option<u32> {
    let index = TLS.load(Ordering::Acquire);
    if index != u32::MAX {
        return Some(index);
    }
    let fresh = unsafe { TlsAlloc() };
    if fresh == u32::MAX {
        return None;
    }
    match TLS.compare_exchange(u32::MAX, fresh, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Some(fresh),
        Err(existing) => {
            unsafe { TlsFree(fresh) };
            Some(existing)
        }
    }
}
// The pointer is private to the calling thread. Never lend apartment storage
// across an application callback, which may revoke or uninitialize.
fn current() -> *mut Apartment {
    let index = TLS.load(Ordering::Acquire);
    if index == u32::MAX {
        ptr::null_mut()
    } else {
        unsafe {
            let error = crate::GetLastError();
            let state = TlsGetValue(index).cast();
            crate::SetLastError(error);
            state
        }
    }
}
pub(crate) fn initialized() -> bool {
    !current().is_null()
}
unsafe fn unknown(object: *mut c_void) -> *const UnknownVtable {
    unsafe { object.cast::<*const UnknownVtable>().read() }
}
pub(crate) unsafe fn add_ref(object: *mut c_void) {
    unsafe {
        ((*unknown(object)).add_ref)(object);
    }
}
pub(crate) unsafe fn release(object: *mut c_void) {
    unsafe {
        ((*unknown(object)).release)(object);
    }
}
fn initialize(flags: u32, ole: bool) -> i32 {
    if flags & !14 != 0 {
        return INVALID;
    }
    let sta = flags & 2 != 0;
    let Some(index) = tls() else { return MEMORY };
    unsafe {
        if let Some(state) = current().as_mut() {
            if sta != state.sta {
                return 0x80010106u32 as i32;
            }
            if state.count == u32::MAX {
                return MEMORY;
            }
            state.count += 1;
            state.ole += u32::from(ole);
            return if ole && state.ole == 1 { 0 } else { 1 };
        }
        let state = CoTaskMemAlloc(size_of::<Apartment>()).cast::<Apartment>();
        if state.is_null() {
            return MEMORY;
        }
        state.write(Apartment {
            context: ptr::null_mut(),
            sta,
            main: false,
            filter: ptr::null_mut(),
            error: ptr::null_mut(),
            count: 1,
            ole: u32::from(ole),
            classes: [None; 16],
            drops: [None; 32],
            external: alloc::vec::Vec::new(),
        });
        if TlsSetValue(index, state.cast()) == 0 {
            CoTaskMemFree(state.cast());
            return MEMORY;
        }
        // Count only the first successful initialization on this thread.
        if sta {
            (*state).main = !MAIN_STA.swap(true, Ordering::AcqRel);
        } else {
            MTA_THREADS.fetch_add(1, Ordering::AcqRel);
        }
    }
    0
}
pub(crate) fn detach() {
    unsafe {
        let state = current();
        if state.is_null() || TlsSetValue(TLS.load(Ordering::Acquire), ptr::null_mut()) == 0 {
            return;
        }
        let apartment = state.read();
        if apartment.main {
            MAIN_STA.store(false, Ordering::Release);
        } else if !apartment.sta {
            MTA_THREADS.fetch_sub(1, Ordering::AcqRel);
        }
        CoTaskMemFree(state.cast());
        if !apartment.context.is_null() {
            release(apartment.context.cast());
        }
        if !apartment.error.is_null() {
            release(apartment.error);
        }
        if !apartment.filter.is_null() {
            release(apartment.filter);
        }
        for object in apartment.external {
            release(object);
        }
        for drop in apartment.drops.into_iter().flatten() {
            release(drop.object)
        }
        for class in apartment.classes.into_iter().flatten() {
            release(class.object)
        }
    }
}
fn uninitialize(ole: bool) {
    unsafe {
        let Some(state) = current().as_mut() else {
            return;
        };
        if ole {
            if state.ole == 0 {
                return;
            }
            state.ole -= 1;
        } else if state.count == state.ole {
            return;
        }
        state.count -= 1;
        if state.count == 0 {
            detach()
        } else if ole && state.ole == 0 {
            let old = core::mem::replace(&mut state.drops, [None; 32]);
            for drop in old.into_iter().flatten() {
                release(drop.object)
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoRegisterMessageFilter(
    filter: *mut c_void,
    previous: *mut *mut c_void,
) -> i32 {
    // Windows 26100 returns CO_E_NOT_SUPPORTED outside an STA and
    // leaves the optional previous-filter output unchanged.
    const NOT_SUPPORTED: i32 = 0x80004021u32 as i32;
    unsafe {
        if !current().as_ref().is_some_and(|state| state.sta) {
            return NOT_SUPPORTED;
        }
        if !filter.is_null() {
            add_ref(filter);
        }
        // AddRef may call back into COM. Reacquire the thread state.
        let Some(state) = current().as_mut().filter(|state| state.sta) else {
            if !filter.is_null() {
                release(filter);
            }
            return NOT_SUPPORTED;
        };
        let old = core::mem::replace(&mut state.filter, filter);
        if !previous.is_null() {
            previous.write(old);
        } else if !old.is_null() {
            release(old);
        }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoGetApartmentType(kind: *mut i32, qualifier: *mut i32) -> i32 {
    if kind.is_null() || qualifier.is_null() {
        return INVALID;
    }
    let (apartment, detail) = match unsafe { current().as_ref() } {
        Some(state) if state.main => (3, 0),
        Some(state) if state.sta => (0, 0),
        Some(_) => (1, 0),
        None if MTA_THREADS.load(Ordering::Acquire) != 0 => (1, 1),
        None => (-1, 0),
    };
    unsafe {
        kind.write(apartment);
        qualifier.write(detail);
    }
    if apartment == -1 { NOT_INITIALIZED } else { 0 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoInitialize(reserved: *mut c_void) -> i32 {
    unsafe { CoInitializeEx(reserved, 2) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32 {
    if !reserved.is_null() {
        return INVALID;
    }
    initialize(flags, false)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoUninitialize() {
    uninitialize(false)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OleInitialize(reserved: *mut c_void) -> i32 {
    if !reserved.is_null() {
        return INVALID;
    }
    initialize(2, true)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OleUninitialize() {
    uninitialize(true)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoRegisterClassObject(
    class: *const Uuid,
    object: *mut c_void,
    context: u32,
    flags: u32,
    cookie: *mut u32,
) -> i32 {
    if class.is_null() || object.is_null() || cookie.is_null() {
        return INVALID;
    }
    if current().is_null() {
        return NOT_INITIALIZED;
    }
    if context != 1 || flags != 1 {
        return UNSUPPORTED;
    }
    let Ok(serial) = COOKIE.try_update(Ordering::Relaxed, Ordering::Relaxed, |x| x.checked_add(1))
    else {
        return MEMORY;
    };
    unsafe {
        let id = class.read();
        add_ref(object);
        let Some(state) = current().as_mut() else {
            release(object);
            return NOT_INITIALIZED;
        };
        let Some(slot) = state.classes.iter_mut().find(|e| e.is_none()) else {
            release(object);
            return MEMORY;
        };
        *slot = Some(Class {
            id,
            cookie: serial,
            object,
        });
        cookie.write(serial);
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoRevokeClassObject(cookie: u32) -> i32 {
    unsafe {
        let Some(state) = current().as_mut() else {
            return NOT_INITIALIZED;
        };
        let Some(slot) = state
            .classes
            .iter_mut()
            .find(|e| e.is_some_and(|c| c.cookie == cookie))
        else {
            return INVALID;
        };
        let class = slot.take().unwrap();
        release(class.object);
    }
    0
}
unsafe fn bind(id: Uuid, iid: *const Uuid, output: *mut *mut c_void) -> i32 {
    unsafe {
        let Some(state) = current().as_ref() else {
            return NOT_INITIALIZED;
        };
        let Some(class) = state
            .classes
            .iter()
            .flatten()
            .filter(|c| c.id == id)
            .max_by_key(|c| c.cookie)
            .copied()
        else {
            return NOT_REGISTERED;
        };
        ((*unknown(class.object)).query)(class.object, iid, output)
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoCreateInstance(
    class: *const Uuid,
    outer: *mut c_void,
    context: u32,
    iid: *const Uuid,
    output: *mut *mut c_void,
) -> i32 {
    if output.is_null() {
        return POINTER;
    }
    unsafe { output.write(ptr::null_mut()) }
    if class.is_null() || iid.is_null() || context == 0 {
        return INVALID;
    }
    if current().is_null() {
        return NOT_INITIALIZED;
    }
    if context & 1 == 0 {
        return NOT_REGISTERED;
    }
    unsafe {
        let mut factory = ptr::null_mut();
        let hr = bind(class.read(), &FACTORY, &mut factory);
        if hr == NOT_REGISTERED && class.read() == deados_bindings::audio::CLSID_ENUMERATOR {
            return crate::audio::enumerator(outer, iid.read(), output);
        }
        if hr < 0 {
            return hr;
        }
        if factory.is_null() {
            return POINTER;
        }
        let table = unknown(factory).cast::<ClassFactoryVtable>();
        let result = ((*table).create)(factory, outer, iid, output);
        release(factory);
        result
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoGetObject(
    name: *const u16,
    options: *mut c_void,
    iid: *const Uuid,
    output: *mut *mut c_void,
) -> i32 {
    if output.is_null() {
        return POINTER;
    }
    unsafe { output.write(ptr::null_mut()) }
    if name.is_null() || iid.is_null() {
        return INVALID;
    }
    if current().is_null() {
        return NOT_INITIALIZED;
    }
    if !options.is_null() {
        return UNSUPPORTED;
    }
    let Some(text) = (unsafe { crate::process::units(name, 512) }) else {
        return INVALID;
    };
    // A class moniker binds the class object itself.
    if text.len() != 43
        || text[42] != 58
        || !text[..6]
            .iter()
            .zip(b"clsid:")
            .all(|(&c, b)| c < 128 && (c as u8).eq_ignore_ascii_case(b))
    {
        return 0x800401e4u32 as i32;
    }
    let Some(id) = rpc::parse(&text[6..42]) else {
        return 0x800401e4u32 as i32;
    };
    unsafe { bind(id, iid, output) }
}
fn drop_slot(window: Handle) -> Result<usize, i32> {
    let Some(state) = (unsafe { current().as_ref() }) else {
        return Err(MEMORY);
    };
    if state.ole == 0 {
        return Err(MEMORY);
    }
    if state.drops.iter().flatten().any(|d| d.window == window) {
        return Err(DUPLICATE);
    }
    state.drops.iter().position(|d| d.is_none()).ok_or(MEMORY)
}
fn local(window: Handle) -> bool {
    unsafe {
        window != 0 && GetWindowThreadProcessId(window, ptr::null_mut()) == GetCurrentThreadId()
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterDragDrop(window: Handle, target: *mut c_void) -> i32 {
    if target.is_null() {
        return INVALID;
    }
    if !local(window) {
        return INVALID_WINDOW;
    }
    if let Err(e) = drop_slot(window) {
        return e;
    }
    unsafe {
        add_ref(target);
        if !local(window) {
            release(target);
            return INVALID_WINDOW;
        }
        match drop_slot(window) {
            Ok(i) => {
                (*current()).drops[i] = Some(DropTarget {
                    window,
                    object: target,
                })
            }
            Err(e) => {
                release(target);
                return e;
            }
        }
    }
    0
}
pub(crate) fn remove_drop(window: Handle) -> i32 {
    unsafe {
        let Some(state) = current().as_mut() else {
            return NO_DROP;
        };
        let Some(slot) = state
            .drops
            .iter_mut()
            .find(|d| d.is_some_and(|v| v.window == window))
        else {
            return NO_DROP;
        };
        let record = slot.take().unwrap();
        release(record.object);
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RevokeDragDrop(window: Handle) -> i32 {
    if !local(window) {
        return INVALID_WINDOW;
    }
    remove_drop(window)
}

// Usage leases keep the implicit MTA active independently of explicit
// apartments. Cookies may be returned on a different thread.
static LEASES: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
static NEXT_LEASE: AtomicU32 = AtomicU32::new(1);
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoIncrementMTAUsage(out: *mut usize) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(0) }
    let Ok(cookie) =
        NEXT_LEASE.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
    else {
        return MEMORY;
    };
    for lease in &LEASES {
        if lease
            .compare_exchange(0, cookie, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            MTA_THREADS.fetch_add(1, Ordering::AcqRel);
            unsafe { out.write(cookie as usize) }
            return 0;
        }
    }
    MEMORY
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoDecrementMTAUsage(cookie: usize) -> i32 {
    let Ok(id) = u32::try_from(cookie) else {
        return INVALID;
    };
    if id == 0 {
        return INVALID;
    }
    for lease in &LEASES {
        if lease
            .compare_exchange(id, 0, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
        {
            MTA_THREADS.fetch_sub(1, Ordering::AcqRel);
            return 0;
        }
    }
    INVALID
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoCreateFreeThreadedMarshaler(_: Handle, out: *mut Handle) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(0) };
    UNSUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetErrorInfo(reserved: u32, object: Handle) -> i32 {
    if reserved != 0 {
        return INVALID;
    }
    let object = object as *mut c_void;
    unsafe {
        // AddRef and Release can re-enter COM. Hold no apartment reference
        // over either callback. GetErrorInfo transfers this reference.
        if !object.is_null() {
            add_ref(object);
        }
        let Some(state) = current().as_mut() else {
            if object.is_null() {
                return 0;
            }
            release(object);
            return NOT_INITIALIZED;
        };
        let old = core::mem::replace(&mut state.error, object);
        if !old.is_null() {
            release(old);
        }
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RoOriginateErrorW(
    error: i32,
    _length: u32,
    _message: *const u16,
) -> i32 {
    // An uninitialized thread has no COM channel on which to publish
    // error information. Restricted error objects are not supported yet.
    i32::from(error < 0 && !initialized())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetErrorInfo(reserved: u32, out: *mut Handle) -> i32 {
    if out.is_null() || reserved != 0 {
        return INVALID;
    }
    let object = unsafe { current().as_mut() }.map_or(ptr::null_mut(), |state| {
        core::mem::replace(&mut state.error, ptr::null_mut())
    });
    unsafe { out.write(object as Handle) };
    i32::from(object.is_null())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CLSIDFromString(text: *const u16, out: *mut Uuid) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(core::mem::zeroed()) }
    if text.is_null() {
        return 0;
    }
    if let Some(s) = unsafe { crate::process::units(text, 39) } {
        if s.len() == 38 && s[0] == 123 && s[37] == 125 {
            if let Some(id) = rpc::parse(&s[1..37]) {
                unsafe { out.write(id) };
                return 0;
            }
        }
    }
    0x800401f3u32 as i32
}

#[repr(C)]
pub struct StorageMedium {
    kind: u32,
    data: usize,
    owner: *mut c_void,
}
const _: () = {
    assert!(size_of::<StorageMedium>() == 3 * size_of::<usize>());
    assert!(core::mem::offset_of!(StorageMedium, data) == size_of::<usize>());
    assert!(core::mem::offset_of!(StorageMedium, owner) == 2 * size_of::<usize>());
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReleaseStgMedium(medium: *mut StorageMedium) {
    let Some(m) = (unsafe { medium.as_ref() }) else {
        return;
    };
    let (kind, data, owner) = (m.kind, m.data, m.owner);
    unsafe {
        if data != 0 {
            match kind {
                1 if owner.is_null() => {
                    crate::GlobalFree(data);
                }
                2 => {
                    if owner.is_null() {
                        crate::DeleteFileW(data as *const u16);
                    }
                    CoTaskMemFree(data as *mut c_void);
                }
                4 | 8 => release(data as *mut c_void),
                16 if owner.is_null() => {
                    crate::DeleteObject(data);
                }
                32 | 64 if owner.is_null() => crate::SetLastError(50),
                _ => {}
            }
        }
        if !owner.is_null() {
            release(owner)
        }
    }
}
// The existing in-memory IStream can own a fresh buffer. There is no
// HGLOBAL-backed storage object whose handle can be returned to the caller.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateStreamOnHGlobal(
    global: Handle,
    delete: i32,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) }
    if global != 0 || delete == 0 {
        return UNSUPPORTED;
    }
    let stream = unsafe { crate::shlwapi::stream::SHCreateMemStream(ptr::null(), 0) };
    if stream.is_null() {
        return MEMORY;
    }
    unsafe { out.write(stream) }
    0
}
// No COM proxy security or IDataObject clipboard transport is installed.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoSetProxyBlanket(
    proxy: *mut c_void,
    _auth: u32,
    _authz: u32,
    _name: *const u16,
    _level: u32,
    _impersonation: u32,
    _identity: *mut c_void,
    _capabilities: u32,
) -> i32 {
    if proxy.is_null() {
        INVALID
    } else {
        UNSUPPORTED
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OleGetClipboard(out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    UNSUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OleSetClipboard(_data: *mut c_void) -> i32 {
    UNSUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DoDragDrop(
    data: *mut c_void,
    source: *mut c_void,
    _allowed: u32,
    effect: *mut u32,
) -> i32 {
    if effect.is_null() {
        return POINTER;
    }
    unsafe { effect.write(0) }
    if source.is_null() || data.is_null() {
        INVALID
    } else {
        UNSUPPORTED
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoTaskMemRealloc(p: *mut c_void, size: usize) -> *mut c_void {
    unsafe {
        if p.is_null() {
            CoTaskMemAlloc(size)
        } else if size == 0 {
            CoTaskMemFree(p);
            ptr::null_mut()
        } else {
            crate::HeapReAlloc(GetProcessHeap(), 0, p, size)
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsEqualGUID(a: *const Uuid, b: *const Uuid) -> i32 {
    if a.is_null() || b.is_null() {
        return 0;
    }
    i32::from(unsafe { a.cast::<[u8; 16]>().read() == b.cast::<[u8; 16]>().read() })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StringFromCLSID(id: *const Uuid, out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
        if id.is_null() {
            return INVALID;
        }
        let s = CoTaskMemAlloc(78).cast::<u16>();
        if s.is_null() {
            return MEMORY;
        }
        if StringFromGUID2(id, s, 39) != 39 {
            CoTaskMemFree(s.cast());
            return INVALID;
        }
        out.write(s)
    }
    0
}
// No COM proxy/stub transport or compound file provider is installed.
// Don't return apartment-local pointers as marshaled interfaces.
unsafe fn unavailable_object(out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe { out.write(ptr::null_mut()) };
    UNSUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoMarshalInterThreadInterfaceInStream(
    iid: *const Uuid,
    obj: *mut c_void,
    out: *mut *mut c_void,
) -> i32 {
    let status = unsafe { unavailable_object(out) };
    if iid.is_null() || obj.is_null() {
        return INVALID;
    }
    if !initialized() {
        return NOT_INITIALIZED;
    }
    status
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoGetInterfaceAndReleaseStream(
    stream: *mut c_void,
    iid: *const Uuid,
    out: *mut *mut c_void,
) -> i32 {
    let status = unsafe { unavailable_object(out) };
    if stream.is_null() {
        return INVALID;
    }
    unsafe { release(stream) };
    if iid.is_null() {
        return INVALID;
    }
    status
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateItemMoniker(
    _delimiter: *const u16,
    item: *const u16,
    out: *mut *mut c_void,
) -> i32 {
    let status = unsafe { unavailable_object(out) };
    if item.is_null() { INVALID } else { status }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StgCreateDocfile(
    _name: *const u16,
    _mode: u32,
    reserved: u32,
    out: *mut *mut c_void,
) -> i32 {
    let status = unsafe { unavailable_object(out) };
    if reserved != 0 { INVALID } else { status }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StgOpenStorage(
    name: *const u16,
    _priority: *mut c_void,
    _mode: u32,
    _exclude: *const *const u16,
    reserved: u32,
    out: *mut *mut c_void,
) -> i32 {
    let status = unsafe { unavailable_object(out) };
    if name.is_null() || reserved != 0 {
        return INVALID;
    }
    if unsafe { crate::files::GetFileAttributesW(name) } == u32::MAX {
        return 0x80030002u32 as i32;
    }
    status
}

// In-process COM does not configure RPC authentication or impersonation.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoInitializeSecurity(
    _descriptor: usize,
    _count: i32,
    _services: usize,
    reserved: usize,
    _auth: u32,
    _level: u32,
    _auth_list: usize,
    _capabilities: u32,
    reserved2: usize,
) -> i32 {
    if reserved != 0 || reserved2 != 0 {
        0x80070057u32 as i32
    } else {
        0x80004001u32 as i32
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoGetMalloc(context: u32, out: *mut *mut c_void) -> i32 {
    if context != 1 {
        return INVALID;
    }
    unsafe { crate::namespace::SHGetMalloc(out) }
}
// In-process objects only. Keep one strong reference per lock, and remove
// the registration before calling back into the object on unlock.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CoLockObjectExternal(
    object: *mut c_void,
    lock: i32,
    _last_unlock_releases: i32,
) -> i32 {
    if object.is_null() {
        return INVALID;
    }
    if !initialized() {
        return NOT_INITIALIZED;
    }
    unsafe {
        if lock != 0 {
            add_ref(object);
            let Some(state) = current().as_mut() else {
                release(object);
                return NOT_INITIALIZED;
            };
            if state.external.try_reserve(1).is_err() {
                release(object);
                return MEMORY;
            }
            state.external.push(object);
        } else {
            let external = &mut (*current()).external;
            let Some(i) = external.iter().rposition(|&p| p == object) else {
                return INVALID;
            };
            external.swap_remove(i);
            release(object)
        }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OleFlushClipboard() -> i32 {
    UNSUPPORTED
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OleIsCurrentClipboard(data: *mut c_void) -> i32 {
    if data.is_null() { INVALID } else { 1 }
}
