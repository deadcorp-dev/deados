//! SHCreateMemStream owns its initial bytes. Clones have distinct seek
//! positions and share the backing buffer and its serialization lock.
use alloc::{
    alloc::{Layout, alloc, dealloc},
    vec::Vec,
};
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::SrwLock;
type This = *mut Stream;
type Guid = [u8; 16];
const POINTER: i32 = 0x80004003u32 as i32;
const INVALID: i32 = 0x80030001u32 as i32;
const MEMORY: i32 = 0x8007000eu32 as i32;
const FULL: i32 = 0x80030070u32 as i32;
#[repr(C)]
struct Stat {
    name: *mut u16,
    kind: u32,
    size: u64,
    times: [u32; 6],
    mode: u32,
    locks: u32,
    class: Guid,
    state: u32,
    reserved: u32,
}
#[repr(C)]
struct Vtable {
    query: unsafe extern "system" fn(This, *const Guid, *mut This) -> i32,
    add: unsafe extern "system" fn(This) -> u32,
    release: unsafe extern "system" fn(This) -> u32,
    read: unsafe extern "system" fn(This, *mut c_void, u32, *mut u32) -> i32,
    write: unsafe extern "system" fn(This, *const c_void, u32, *mut u32) -> i32,
    seek: unsafe extern "system" fn(This, i64, u32, *mut u64) -> i32,
    resize: unsafe extern "system" fn(This, u64) -> i32,
    copy: unsafe extern "system" fn(This, *mut c_void, u64, *mut u64, *mut u64) -> i32,
    commit: unsafe extern "system" fn(This, u32) -> i32,
    revert: unsafe extern "system" fn(This) -> i32,
    lock: unsafe extern "system" fn(This, u64, u64, u32) -> i32,
    unlock: unsafe extern "system" fn(This, u64, u64, u32) -> i32,
    stat: unsafe extern "system" fn(This, *mut Stat, u32) -> i32,
    duplicate: unsafe extern "system" fn(This, *mut This) -> i32,
}
static TABLE: Vtable = Vtable {
    query,
    add,
    release,
    read,
    write,
    seek,
    resize,
    copy,
    commit,
    revert,
    lock: region,
    unlock: region,
    stat,
    duplicate,
};
#[repr(C)]
struct Stream {
    table: &'static Vtable,
    refs: AtomicU32,
    storage: *mut Storage,
    position: u64,
}
struct Storage {
    refs: AtomicU32,
    lock: SrwLock,
    bytes: Vec<u8>,
}
const _: () = {
    assert!(size_of::<Vtable>() == 14 * size_of::<This>());
    assert!(core::mem::offset_of!(Stream, table) == 0);
    assert!(core::mem::offset_of!(Stat, size) == 2 * size_of::<This>());
    assert!(size_of::<Stat>() == 64 + 2 * size_of::<This>());
};
fn allocate<T>(value: T) -> *mut T {
    let p = unsafe { alloc(Layout::new::<T>()) }.cast::<T>();
    if !p.is_null() {
        unsafe { p.write(value) };
    }
    p
}
unsafe fn free<T>(p: *mut T) {
    unsafe {
        ptr::drop_in_place(p);
        dealloc(p.cast(), Layout::new::<T>());
    }
}
fn stream(storage: *mut Storage, position: u64) -> This {
    allocate(Stream {
        table: &TABLE,
        refs: AtomicU32::new(1),
        storage,
        position,
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHCreateMemStream(input: *const u8, len: u32) -> *mut c_void {
    let mut bytes = Vec::new();
    if len != 0 {
        if input.is_null() || bytes.try_reserve_exact(len as usize).is_err() {
            return ptr::null_mut();
        }
        unsafe {
            bytes.extend_from_slice(core::slice::from_raw_parts(input, len as usize));
        }
    }
    let storage = allocate(Storage {
        refs: AtomicU32::new(1),
        lock: SrwLock { ptr: 0 },
        bytes,
    });
    if storage.is_null() {
        return ptr::null_mut();
    }
    let p = stream(storage, 0);
    if p.is_null() {
        unsafe { free(storage) };
    }
    p.cast()
}
unsafe extern "system" fn query(p: This, iid: *const Guid, out: *mut This) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(ptr::null_mut());
    }
    if iid.is_null() {
        return POINTER;
    }
    let id = unsafe { iid.read() };
    if ![
        crate::guid(0x00000000_0000_0000_c000_000000000046),
        crate::guid(0x0000000c_0000_0000_c000_000000000046),
        crate::guid(0x0c733a30_2a1c_11ce_ade5_00aa0044773d),
    ]
    .contains(&id)
    {
        return 0x80004002u32 as i32;
    }
    unsafe {
        add(p);
        out.write(p);
    }
    0
}
unsafe extern "system" fn add(p: This) -> u32 {
    unsafe { (*p).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn release(p: This) -> u32 {
    unsafe {
        let n = (*p).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if n == 0 {
            let storage = (*p).storage;
            free(p);
            if (*storage).refs.fetch_sub(1, Ordering::AcqRel) == 1 {
                free(storage);
            }
        }
        n
    }
}
// No caller callbacks under this lock. The calling COM reference keeps
// both allocations alive until the call returns.
unsafe fn locked<R>(p: This, f: impl FnOnce(&mut Vec<u8>, &mut u64) -> R) -> R {
    unsafe {
        let s = (*p).storage;
        crate::AcquireSRWLockExclusive(&raw mut (*s).lock);
        let value = f(&mut (*s).bytes, &mut (*p).position);
        crate::ReleaseSRWLockExclusive(&raw mut (*s).lock);
        value
    }
}
unsafe extern "system" fn read(p: This, data: *mut c_void, len: u32, out: *mut u32) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(0);
        }
        if len != 0 && data.is_null() {
            return POINTER;
        }
        locked(p, |bytes, pos| {
            let n = (bytes.len() as u64).saturating_sub(*pos).min(len.into()) as u32;
            if n > 0 {
                ptr::copy_nonoverlapping(
                    bytes.as_ptr().add(*pos as usize),
                    data.cast(),
                    n as usize,
                );
                *pos += u64::from(n);
            }
            if !out.is_null() {
                out.write(n);
            }
            i32::from(n != len)
        })
    }
}
fn set_len(bytes: &mut Vec<u8>, size: u64) -> Result<(), i32> {
    if size > u32::MAX as u64 {
        return Err(FULL);
    }
    let n = size as usize;
    bytes
        .try_reserve(n.saturating_sub(bytes.len()))
        .map_err(|_| MEMORY)?;
    bytes.resize(n, 0);
    Ok(())
}
unsafe extern "system" fn write(p: This, data: *const c_void, len: u32, out: *mut u32) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(0);
        }
        if len == 0 {
            return 0;
        }
        if data.is_null() {
            return POINTER;
        }
        locked(p, |bytes, pos| {
            let Some(end) = pos.checked_add(len.into()) else {
                return FULL;
            };
            if end > bytes.len() as u64 {
                if let Err(hr) = set_len(bytes, end) {
                    return hr;
                }
            }
            ptr::copy_nonoverlapping(
                data.cast(),
                bytes.as_mut_ptr().add(*pos as usize),
                len as usize,
            );
            *pos = end;
            if !out.is_null() {
                out.write(len);
            }
            0
        })
    }
}
unsafe extern "system" fn seek(p: This, offset: i64, origin: u32, out: *mut u64) -> i32 {
    unsafe {
        locked(p, |bytes, pos| {
            let base = match origin {
                0 => 0,
                1 => *pos,
                2 => bytes.len() as u64,
                _ => return INVALID,
            };
            let Some(n) = base.checked_add_signed(offset) else {
                return INVALID;
            };
            if n > u32::MAX as u64 {
                return INVALID;
            }
            *pos = n;
            if !out.is_null() {
                out.write(n);
            }
            0
        })
    }
}
unsafe extern "system" fn resize(p: This, size: u64) -> i32 {
    unsafe { locked(p, |bytes, _| set_len(bytes, size).err().unwrap_or(0)) }
}
unsafe extern "system" fn copy(
    p: This,
    dest: *mut c_void,
    count: u64,
    nread: *mut u64,
    nwritten: *mut u64,
) -> i32 {
    if dest.is_null() {
        return POINTER;
    }
    let (mut r, mut w) = (0u64, 0u64);
    let mut chunk = [0u8; 4096];
    let mut status = 0;
    while r < count {
        let mut got = 0;
        let size = (count - r).min(chunk.len() as u64) as u32;
        let hr = unsafe { read(p, chunk.as_mut_ptr().cast(), size, &mut got) };
        if hr < 0 || got == 0 {
            status = hr;
            break;
        }
        r += u64::from(got);
        let mut sent = 0;
        // IStream::Write is slot four, including the three IUnknown slots.
        let table = unsafe { dest.cast::<*const Vtable>().read() };
        status = unsafe { ((*table).write)(dest.cast(), chunk.as_ptr().cast(), got, &mut sent) };
        w += u64::from(sent);
        if status < 0 {
            break;
        }
        if sent != got {
            status = FULL;
            break;
        }
        if hr != 0 {
            status = hr;
            break;
        }
    }
    unsafe {
        if !nread.is_null() {
            nread.write(r);
        }
        if !nwritten.is_null() {
            nwritten.write(w);
        }
    }
    status
}
unsafe extern "system" fn commit(_: This, _flags: u32) -> i32 {
    0
} // direct mode
unsafe extern "system" fn revert(_: This) -> i32 {
    INVALID
}
unsafe extern "system" fn region(_: This, _offset: u64, _len: u64, _mode: u32) -> i32 {
    INVALID
}
unsafe extern "system" fn stat(p: This, out: *mut Stat, _flags: u32) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write_bytes(0, 1);
        (*out).kind = 2;
        (*out).size = locked(p, |bytes, _| bytes.len() as u64);
        (*out).mode = 2;
    }
    0
}
unsafe extern "system" fn duplicate(p: This, out: *mut This) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        let s = (*p).storage;
        let other = stream(s, locked(p, |_, pos| *pos));
        if !other.is_null() {
            (*s).refs.fetch_add(1, Ordering::Relaxed);
        }
        out.write(other);
        if other.is_null() { MEMORY } else { 0 }
    }
}
