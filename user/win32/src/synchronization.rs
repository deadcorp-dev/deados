use crate::{Handle, SetLastError, files::status_error, ntdll::invoke};
use core::{
    ffi::c_void,
    ptr,
    sync::atomic::{AtomicI32, AtomicUsize, Ordering},
};
use deados_abi as abi;
mod dispatch;
pub use dispatch::*;

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeSListHead(head: *mut deados_bindings::SListHeader) {
    // The caller supplies aligned, unshared header storage before first use.
    unsafe { head.write(deados_bindings::SListHeader { words: [0; 2] }) };
}

unsafe fn create(
    kind: u32,
    flags: u32,
    initial: i32,
    maximum: i32,
    name: *const u16,
    open: bool,
    desired: Option<u32>,
    descriptor: *const c_void,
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
            } else if desired.is_some() {
                abi::SYNC_CREATE_EX
            } else {
                abi::SYNC_CREATE
            },
            (&raw const request) as u64,
            u64::from(desired.unwrap_or(0)),
            descriptor as u64,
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
unsafe fn native_modify(operation: u64, handle: Handle, amount: i32, previous: *mut i32) -> i32 {
    unsafe {
        invoke(
            abi::SYNC_SERVICE,
            operation,
            handle as u64,
            amount as u32 as u64,
            previous as u64,
            0,
            0,
        )
    }
}
unsafe fn modify(operation: u64, handle: Handle, amount: i32, previous: *mut i32) -> i32 {
    let status = unsafe { native_modify(operation, handle, amount, previous) };
    if status < 0 {
        unsafe {
            SetLastError(status_error(status));
        }
        0
    } else {
        1
    }
}
unsafe fn creation_descriptor(attributes: *const c_void) -> Option<*const c_void> {
    use deados_bindings::SecurityAttributes;
    if attributes.is_null() {
        return Some(ptr::null());
    }
    let a = unsafe { &*attributes.cast::<SecurityAttributes>() };
    if a.length as usize != size_of::<SecurityAttributes>() {
        unsafe { SetLastError(87) };
        return None;
    }
    if a.inherit != 0 {
        unsafe { SetLastError(50) };
        return None;
    }
    Some(a.descriptor)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateEventW(
    attributes: *const c_void,
    manual: i32,
    initial: i32,
    name: *const u16,
) -> Handle {
    let Some(descriptor) = (unsafe { creation_descriptor(attributes) }) else {
        return 0;
    };
    unsafe { create(0, u32::from(manual != 0), initial, 0, name, false, None, descriptor) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateMutexW(
    attributes: *const c_void,
    initial: i32,
    name: *const u16,
) -> Handle {
    let Some(descriptor) = (unsafe { creation_descriptor(attributes) }) else {
        return 0;
    };
    unsafe { create(1, 0, initial, 0, name, false, None, descriptor) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateSemaphoreW(
    attributes: *const c_void,
    initial: i32,
    maximum: i32,
    name: *const u16,
) -> Handle {
    let Some(descriptor) = (unsafe { creation_descriptor(attributes) }) else {
        return 0;
    };
    if initial < 0 || maximum <= 0 || initial > maximum {
        unsafe {
            SetLastError(87);
        }
        return 0;
    }
    unsafe { create(2, 0, initial, maximum, name, false, None, descriptor) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateWaitableTimerW(
    attributes: *const c_void,
    manual: i32,
    name: *const u16,
) -> Handle {
    let Some(descriptor) = (unsafe { creation_descriptor(attributes) }) else {
        return 0;
    };
    unsafe { create(3, u32::from(manual != 0), 0, 0, name, false, None, descriptor) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenWaitableTimerW(
    access: u32,
    inherit: i32,
    name: *const u16,
) -> Handle {
    unsafe { open(3, access, inherit, name) }
}

type TimerRoutine = unsafe extern "system" fn(*mut c_void, u32, u32);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateWaitableTimerExA(
    attributes: *const c_void,
    name: *const u8,
    flags: u32,
    access: u32,
) -> Handle {
    let mut buffer = [0; 260];
    let Ok(name) = (unsafe { ansi_name(name, &mut buffer) }) else {
        return 0;
    };
    unsafe { CreateWaitableTimerExW(attributes, name, flags, access) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWaitableTimerEx(
    timer: Handle,
    due: *const i64,
    period: i32,
    callback: Option<TimerRoutine>,
    context: *mut c_void,
    wake: *const c_void,
    _tolerance: u32,
) -> i32 {
    if !wake.is_null() {
        unsafe { SetLastError(50) };
        return 0;
    }
    // A tolerance permits coalescing. Scheduling at the requested time
    // stays within that window even without a coalescing scheduler.
    unsafe { SetWaitableTimer(timer, due, period, callback, context, 0) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetWaitableTimer(
    timer: Handle,
    due: *const i64,
    period: i32,
    callback: Option<TimerRoutine>,
    _: *mut c_void,
    resume: i32,
) -> i32 {
    if callback.is_some() || resume != 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let status = unsafe {
        invoke(
            abi::SYNC_SERVICE,
            abi::SYNC_SET_TIMER,
            timer as u64,
            due as u64,
            period as u32 as u64,
            0,
            0,
        )
    };
    if status < 0 {
        unsafe { SetLastError(status_error(status)) };
        0
    } else {
        1
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CancelWaitableTimer(timer: Handle) -> i32 {
    unsafe { modify(abi::SYNC_CANCEL_TIMER, timer, 0, ptr::null_mut()) }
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
pub unsafe extern "system" fn CreateWaitableTimerA(
    attributes: *const c_void,
    manual: i32,
    name: *const u8,
) -> Handle {
    let mut output = [0u16; 260];
    let Ok(name) = (unsafe { ansi_name(name, &mut output) }) else {
        return 0;
    };
    unsafe { CreateWaitableTimerW(attributes, manual, name) }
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
    unsafe { create(kind, access, 0, 0, name, true, None, ptr::null()) }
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
    unsafe { WaitForMultipleObjectsEx(count, handles, all, timeout, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WaitForMultipleObjectsEx(
    count: u32,
    handles: *const Handle,
    all: i32,
    timeout: u32,
    alertable: i32,
) -> u32 {
    let flags = u64::from(all != 0) * abi::WAIT_ALL | u64::from(alertable != 0) * abi::WAIT_ALERTABLE;
    unsafe { wait_many(count, handles, timeout, flags) }
}

pub(super) unsafe fn wait_many(count: u32, handles: *const Handle, timeout: u32, flags: u64) -> u32 {
    // The service reads 64-bit handle slots. As on WoW64, this layer widens a
    // 32-bit caller's array; sign extension keeps pseudo handles negative so
    // the kernel rejects them as it does for a 64-bit caller. An invalid count
    // passes the caller's pointer unread for the kernel to reject.
    #[cfg(target_pointer_width = "32")]
    let mut slots = [0u64; abi::MAX_WAIT_OBJECTS];
    #[cfg(target_pointer_width = "32")]
    let handles = match usize::try_from(count) {
        Ok(count @ 1..=abi::MAX_WAIT_OBJECTS) if !handles.is_null() => {
            for (index, slot) in slots[..count].iter_mut().enumerate() {
                *slot = crate::arch::signed(unsafe { handles.add(index).read() });
            }
            slots.as_ptr().cast::<Handle>()
        }
        _ => handles,
    };
    let status = unsafe {
        invoke(
            abi::WAIT_MANY_SERVICE,
            u64::from(count),
            handles as u64,
            flags,
            u64::from(timeout),
            0,
            0,
        )
    };
    let status = finish_alertable_wait(status);
    if status < 0 {
        unsafe {
            SetLastError(status_error(status));
        }
        u32::MAX
    } else {
        status as u32
    }
}

type ApcRoutine = unsafe extern "system" fn(usize);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueueUserAPC(callback: Option<ApcRoutine>, thread: Handle, data: usize) -> u32 {
    let status = unsafe {
        invoke(abi::APC_SERVICE, 0, crate::arch::signed(thread),
            callback.map_or(0, |routine| routine as usize as u64), data as u64, 0, 0)
    };
    if status < 0 {
        let error = if status as u32 == 0xc000004b { 31 } else { status_error(status) };
        unsafe { SetLastError(error) };
        0
    } else {
        1
    }
}

pub(crate) fn finish_alertable_wait(status: i32) -> i32 {
    if status as u32 == abi::WAIT_IO_COMPLETION {
        let result = run_user_apcs();
        if result < 0 {
            return result;
        }
    }
    status
}

pub(crate) fn run_user_apcs() -> i32 {
    loop {
        let mut apc = abi::ApcDelivery::default();
        let status = unsafe { invoke(abi::APC_SERVICE, 2, (&raw mut apc) as u64, 0, 0, 0, 0) };
        if status != 1 {
            return status;
        }
        // The queuing application supplies a routine in this same process.
        let callback = apc.routine.callback as usize;
        let data = apc.routine.data as usize;
        if apc.kind == 2 {
            type Completion = unsafe extern "system" fn(u32, u32, usize);
            let routine = unsafe { core::mem::transmute::<usize, Completion>(callback) };
            unsafe { routine(crate::files::status_error(apc.status as i32), apc.bytes, data) };
        } else {
            let routine = unsafe { core::mem::transmute::<usize, ApcRoutine>(callback) };
            unsafe { routine(data) };
        }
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
            // Windows build 26100 marks an initialized section without an
            // allocated debug record with -1 on both x86 and x86_64.
            // DeleteCriticalSection clears this opaque field back to zero.
            debug_info: usize::MAX,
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
// Only a contended lock needs a kernel wake. Publish the waiter bit
// before compare-and-park so that the last holder cannot miss a sleeper.
const WAITERS: usize = 1 << (usize::BITS - 1);
const EXCLUSIVE: usize = WAITERS - 1;
unsafe fn wait_srw(word: &AtomicUsize, shared: bool) {
    let current = word.load(Ordering::Relaxed);
    let holders = current & !WAITERS;
    if holders == 0 || (shared && holders < EXCLUSIVE - 1) {
        return;
    }
    let marked = current | WAITERS;
    if current != marked
        && word.compare_exchange(current, marked, Ordering::Relaxed, Ordering::Relaxed).is_err()
    {
        return;
    }
    unsafe {
        WaitOnAddress(
            word.as_ptr().cast(),
            (&raw const marked).cast(),
            core::mem::size_of::<usize>(),
            u32::MAX,
        );
    }
}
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
    while (current & !WAITERS) < EXCLUSIVE - 1 {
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
            wait_srw(srw(lock), false);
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
            wait_srw(srw(lock), true);
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReleaseSRWLockExclusive(lock: *mut SrwLock) {
    let word = unsafe { srw(lock) };
    if word.swap(0, Ordering::Release) & WAITERS != 0 {
        unsafe { WakeByAddressAll(word.as_ptr().cast()) };
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReleaseSRWLockShared(lock: *mut SrwLock) {
    let word = unsafe { srw(lock) };
    let mut current = word.load(Ordering::Relaxed);
    loop {
        // Remove the waiter bit atomically with the final shared holder.
        let last = current & !WAITERS == 1;
        let next = if last { 0 } else { current.wrapping_sub(1) };
        match word.compare_exchange_weak(current, next, Ordering::Release, Ordering::Relaxed) {
            Ok(_) => {
                if last && current & WAITERS != 0 {
                    unsafe { WakeByAddressAll(word.as_ptr().cast()) };
                }
                return;
            }
            Err(actual) => current = actual,
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenSemaphoreA(
    access: u32,
    inherit: i32,
    name: *const u8,
) -> Handle {
    let mut output = [0u16; 260];
    let Ok(name) = (unsafe { ansi_name(name, &mut output) }) else {
        return 0;
    };
    unsafe { OpenSemaphoreW(access, inherit, name) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SignalObjectAndWait(
    signal: Handle,
    target: Handle,
    timeout: u32,
    alertable: i32,
) -> u32 {
    // Signalling and entering the wait need not be atomic. Resolve the
    // object kind in one dispatcher call so a reused handle cannot change it.
    unsafe {
        if modify(abi::SYNC_SIGNAL, signal, 1, ptr::null_mut()) == 0 {
            return u32::MAX;
        }
        crate::WaitForSingleObjectEx(target, timeout, alertable)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtSignalAndWaitForSingleObject(
    signal: Handle,
    target: Handle,
    alertable: u8,
    timeout: *const i64,
) -> i32 {
    unsafe {
        let status = native_modify(abi::SYNC_SIGNAL, signal, 1, ptr::null_mut());
        if status < 0 {
            return status;
        }
        crate::ntdll::NtWaitForSingleObject(target, alertable, timeout)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenEventA(access: u32, inherit: i32, name: *const u8) -> Handle {
    let mut buf = [0; 260];
    match unsafe { ansi_name(name, &mut buf) } {
        Ok(wide) => unsafe { OpenEventW(access, inherit, wide) },
        Err(()) => 0,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InterlockedCompareExchange(
    destination: *mut i32,
    exchange: i32,
    comparand: i32,
) -> i32 {
    // Win32 requires a writable LONG aligned on a 32-bit boundary.
    let cell = unsafe { AtomicI32::from_ptr(destination) };
    cell.compare_exchange(comparand, exchange, Ordering::SeqCst, Ordering::SeqCst)
        .unwrap_or_else(|old| old)
}
