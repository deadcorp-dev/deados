use crate::{Handle, SetLastError, files::status_error, ntdll::invoke};
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicI32, AtomicUsize, Ordering},
};
use deados_abi as abi;

unsafe fn create(
    kind: u32,
    flags: u32,
    initial: i32,
    maximum: i32,
    name: *const u16,
    open: bool,
) -> Handle {
    let mut handle = 0u64;
    let request = abi::SyncCreate {
        kind,
        flags,
        initial,
        maximum,
        name: name as u64,
        output: (&raw mut handle) as u64,
    };
    let status = unsafe {
        invoke(
            abi::SYNC_SERVICE,
            if open {
                abi::SYNC_OPEN
            } else {
                abi::SYNC_CREATE
            },
            (&raw const request) as u64,
            0,
            0,
            0,
            0,
        )
    };
    unsafe {
        if status < 0 {
            SetLastError(status_error(status));
            0
        } else {
            if !open {
                SetLastError(if status == 0x40000000 { 183 } else { 0 });
            }
            handle as Handle
        }
    }
}
unsafe fn modify(operation: u64, handle: Handle, amount: i32, previous: *mut i32) -> i32 {
    let status = unsafe {
        invoke(
            abi::SYNC_SERVICE,
            operation,
            handle as u64,
            amount as u32 as u64,
            previous as u64,
            0,
            0,
        )
    };
    if status < 0 {
        unsafe {
            SetLastError(status_error(status));
        }
        0
    } else {
        1
    }
}
fn attributes_allowed(attributes: *const c_void) -> bool {
    if !attributes.is_null() {
        unsafe {
            SetLastError(50);
        }
        false
    } else {
        true
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateEventW(
    attributes: *const c_void,
    manual: i32,
    initial: i32,
    name: *const u16,
) -> Handle {
    if !attributes_allowed(attributes) {
        return 0;
    }
    unsafe { create(0, u32::from(manual != 0), initial, 0, name, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateMutexW(
    attributes: *const c_void,
    initial: i32,
    name: *const u16,
) -> Handle {
    if !attributes_allowed(attributes) {
        return 0;
    }
    unsafe { create(1, 0, initial, 0, name, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateSemaphoreW(
    attributes: *const c_void,
    initial: i32,
    maximum: i32,
    name: *const u16,
) -> Handle {
    if !attributes_allowed(attributes) {
        return 0;
    }
    if initial < 0 || maximum <= 0 || initial > maximum {
        unsafe {
            SetLastError(87);
        }
        return 0;
    }
    unsafe { create(2, 0, initial, maximum, name, false) }
}
unsafe fn ansi_name(name: *const u8, output: &mut [u16; 260]) -> Result<*const u16, ()> {
    if name.is_null() {
        return Ok(ptr::null());
    }
    for (index, unit) in output.iter_mut().enumerate() {
        let byte = unsafe { name.add(index).read() };
        if !byte.is_ascii() {
            unsafe {
                SetLastError(50);
            }
            return Err(());
        }
        *unit = u16::from(byte);
        if byte == 0 {
            return Ok(output.as_ptr());
        }
    }
    unsafe {
        SetLastError(123);
    }
    Err(())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateEventA(
    attributes: *const c_void,
    manual: i32,
    initial: i32,
    name: *const u8,
) -> Handle {
    let mut output = [0u16; 260];
    let Ok(name) = (unsafe { ansi_name(name, &mut output) }) else {
        return 0;
    };
    unsafe { CreateEventW(attributes, manual, initial, name) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateMutexA(
    attributes: *const c_void,
    initial: i32,
    name: *const u8,
) -> Handle {
    let mut output = [0u16; 260];
    let Ok(name) = (unsafe { ansi_name(name, &mut output) }) else {
        return 0;
    };
    unsafe { CreateMutexW(attributes, initial, name) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateSemaphoreA(
    attributes: *const c_void,
    initial: i32,
    maximum: i32,
    name: *const u8,
) -> Handle {
    let mut output = [0u16; 260];
    let Ok(name) = (unsafe { ansi_name(name, &mut output) }) else {
        return 0;
    };
    unsafe { CreateSemaphoreW(attributes, initial, maximum, name) }
}
unsafe fn open(kind: u32, access: u32, inherit: i32, name: *const u16) -> Handle {
    if inherit != 0 {
        unsafe {
            SetLastError(50);
        }
        return 0;
    }
    if name.is_null() {
        unsafe {
            SetLastError(87);
        }
        return 0;
    }
    unsafe { create(kind, access, 0, 0, name, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle {
    unsafe { open(0, access, inherit, name) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> Handle {
    unsafe { open(1, access, inherit, name) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenSemaphoreW(
    access: u32,
    inherit: i32,
    name: *const u16,
) -> Handle {
    unsafe { open(2, access, inherit, name) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetEvent(handle: Handle) -> i32 {
    unsafe { modify(abi::SYNC_SET_EVENT, handle, 0, ptr::null_mut()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ResetEvent(handle: Handle) -> i32 {
    unsafe { modify(abi::SYNC_RESET_EVENT, handle, 0, ptr::null_mut()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReleaseMutex(handle: Handle) -> i32 {
    unsafe { modify(abi::SYNC_RELEASE_MUTEX, handle, 0, ptr::null_mut()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReleaseSemaphore(
    handle: Handle,
    release: i32,
    previous: *mut i32,
) -> i32 {
    unsafe { modify(abi::SYNC_RELEASE_SEMAPHORE, handle, release, previous) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitForMultipleObjects(
    count: u32,
    handles: *const Handle,
    all: i32,
    timeout: u32,
) -> u32 {
    let status = unsafe {
        invoke(
            abi::WAIT_MANY_SERVICE,
            u64::from(count),
            handles as u64,
            u64::from(all != 0),
            u64::from(timeout),
            0,
            0,
        )
    };
    if status < 0 {
        unsafe {
            SetLastError(status_error(status));
        }
        u32::MAX
    } else {
        status as u32
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitOnAddress(
    address: *const c_void,
    compare: *const c_void,
    size: usize,
    timeout: u32,
) -> i32 {
    let status = unsafe {
        invoke(
            abi::ADDRESS_WAIT_SERVICE,
            address as u64,
            compare as u64,
            size as u64,
            u64::from(timeout),
            0,
            0,
        )
    };
    if status == 0 {
        1
    } else {
        unsafe {
            SetLastError(if status == 0x102 {
                1460
            } else {
                status_error(status)
            });
        }
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WakeByAddressSingle(address: *const c_void) {
    unsafe {
        invoke(abi::ADDRESS_WAKE_SERVICE, address as u64, 0, 0, 0, 0, 0);
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WakeByAddressAll(address: *const c_void) {
    unsafe {
        invoke(abi::ADDRESS_WAKE_SERVICE, address as u64, 1, 0, 0, 0, 0);
    }
}

// Win32's public lock layouts are declared only in the bindings crate. The
// lock word and recursion fields implement the opaque valid-use contracts;
// no Rust reference to the entire record spans another thread's access.
use deados_bindings::{CriticalSection, SrwLock};
unsafe fn owner<'a>(section: *mut CriticalSection) -> &'a AtomicUsize {
    unsafe { AtomicUsize::from_ptr(&raw mut (*section).owning_thread) }
}
unsafe fn recursion<'a>(section: *mut CriticalSection) -> &'a AtomicI32 {
    unsafe { AtomicI32::from_ptr(&raw mut (*section).recursion_count) }
}
unsafe fn lock_count<'a>(section: *mut CriticalSection) -> &'a AtomicI32 {
    unsafe { AtomicI32::from_ptr(&raw mut (*section).lock_count) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeCriticalSection(section: *mut CriticalSection) {
    unsafe {
        InitializeCriticalSectionAndSpinCount(section, 0);
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeCriticalSectionAndSpinCount(
    section: *mut CriticalSection,
    spin: u32,
) -> i32 {
    unsafe {
        section.write(CriticalSection {
            debug_info: 0,
            lock_count: -1,
            recursion_count: 0,
            owning_thread: 0,
            lock_semaphore: 0,
            spin_count: spin as usize,
        });
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeCriticalSectionEx(
    section: *mut CriticalSection,
    spin: u32,
    flags: u32,
) -> i32 {
    if flags & !0x01000000 != 0 {
        unsafe {
            SetLastError(87);
        }
        return 0;
    }
    unsafe { InitializeCriticalSectionAndSpinCount(section, spin) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TryEnterCriticalSection(section: *mut CriticalSection) -> i32 {
    unsafe {
        let thread = crate::GetCurrentThreadId() as usize;
        let word = owner(section);
        if word.load(Ordering::Acquire) == thread {
            recursion(section).fetch_add(1, Ordering::Relaxed);
            return 1;
        }
        if word
            .compare_exchange(0, thread, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            recursion(section).store(1, Ordering::Relaxed);
            lock_count(section).store(0, Ordering::Relaxed);
            1
        } else {
            0
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnterCriticalSection(section: *mut CriticalSection) {
    unsafe {
        let word = owner(section);
        loop {
            if TryEnterCriticalSection(section) != 0 {
                return;
            }
            let observed = word.load(Ordering::Relaxed);
            if observed != 0 {
                WaitOnAddress(
                    word.as_ptr().cast(),
                    (&raw const observed).cast(),
                    core::mem::size_of::<usize>(),
                    u32::MAX,
                );
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LeaveCriticalSection(section: *mut CriticalSection) {
    unsafe {
        let word = owner(section);
        if word.load(Ordering::Relaxed) != crate::GetCurrentThreadId() as usize {
            return;
        }
        if recursion(section).fetch_sub(1, Ordering::Relaxed) == 1 {
            lock_count(section).store(-1, Ordering::Relaxed);
            word.store(0, Ordering::Release);
            WakeByAddressSingle(word.as_ptr().cast());
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteCriticalSection(section: *mut CriticalSection) {
    // Valid callers have no owner/waiter. No hidden allocation or handle exists.
    unsafe {
        section.write(CriticalSection {
            debug_info: 0,
            lock_count: 0,
            recursion_count: 0,
            owning_thread: 0,
            lock_semaphore: 0,
            spin_count: 0,
        });
    }
}
const EXCLUSIVE: usize = usize::MAX;
unsafe fn srw<'a>(lock: *mut SrwLock) -> &'a AtomicUsize {
    unsafe { AtomicUsize::from_ptr(&raw mut (*lock).ptr) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeSRWLock(lock: *mut SrwLock) {
    unsafe {
        lock.write(SrwLock { ptr: 0 });
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TryAcquireSRWLockExclusive(lock: *mut SrwLock) -> u8 {
    u8::from(
        unsafe { srw(lock) }
            .compare_exchange(0, EXCLUSIVE, Ordering::Acquire, Ordering::Relaxed)
            .is_ok(),
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TryAcquireSRWLockShared(lock: *mut SrwLock) -> u8 {
    let word = unsafe { srw(lock) };
    let mut current = word.load(Ordering::Relaxed);
    while current < EXCLUSIVE - 1 {
        match word.compare_exchange_weak(current, current + 1, Ordering::Acquire, Ordering::Relaxed)
        {
            Ok(_) => return 1,
            Err(actual) => current = actual,
        }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AcquireSRWLockExclusive(lock: *mut SrwLock) {
    unsafe {
        loop {
            if TryAcquireSRWLockExclusive(lock) != 0 {
                return;
            }
            let word = srw(lock);
            let observed = word.load(Ordering::Relaxed);
            if observed != 0 {
                WaitOnAddress(
                    word.as_ptr().cast(),
                    (&raw const observed).cast(),
                    core::mem::size_of::<usize>(),
                    u32::MAX,
                );
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AcquireSRWLockShared(lock: *mut SrwLock) {
    unsafe {
        loop {
            if TryAcquireSRWLockShared(lock) != 0 {
                return;
            }
            let word = srw(lock);
            let observed = word.load(Ordering::Relaxed);
            if observed >= EXCLUSIVE - 1 {
                WaitOnAddress(
                    word.as_ptr().cast(),
                    (&raw const observed).cast(),
                    core::mem::size_of::<usize>(),
                    u32::MAX,
                );
            }
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReleaseSRWLockExclusive(lock: *mut SrwLock) {
    let word = unsafe { srw(lock) };
    word.store(0, Ordering::Release);
    unsafe {
        WakeByAddressAll(word.as_ptr().cast());
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReleaseSRWLockShared(lock: *mut SrwLock) {
    let word = unsafe { srw(lock) };
    if word.fetch_sub(1, Ordering::Release) == 1 {
        unsafe {
            WakeByAddressAll(word.as_ptr().cast());
        }
    }
}
