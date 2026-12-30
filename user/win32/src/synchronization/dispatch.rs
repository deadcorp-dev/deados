//! Dispatcher object creation, synchronous initialization and SRW conditions.
use super::*;
use deados_bindings::{ConditionVariable, InitCallback, InitOnce, SListEntry, SListHeader};

fn invalid() -> i32 {
    unsafe { SetLastError(87) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateEventExW(
    attributes: *const c_void,
    name: *const u16,
    flags: u32,
    access: u32,
) -> Handle {
    let Some(descriptor) = (unsafe { creation_descriptor(attributes) }) else {
        return 0;
    };
    if flags & !3 != 0 {
        invalid();
        return 0;
    }
    unsafe {
        create(
            0,
            flags & 1,
            (flags >> 1) as i32,
            0,
            name,
            false,
            Some(access),
            descriptor,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateSemaphoreExW(
    attributes: *const c_void,
    initial: i32,
    maximum: i32,
    name: *const u16,
    flags: u32,
    access: u32,
) -> Handle {
    let Some(descriptor) = (unsafe { creation_descriptor(attributes) }) else {
        return 0;
    };
    if flags != 0 || initial < 0 || maximum <= 0 || initial > maximum {
        invalid();
        return 0;
    }
    unsafe { create(2, 0, initial, maximum, name, false, Some(access), descriptor) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SwitchToThread() -> i32 {
    unsafe { invoke(abi::SYNC_SERVICE, abi::SYNC_YIELD, 0, 0, 0, 0, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FlushProcessWriteBuffers() {
    unsafe {
        invoke(abi::SYNC_SERVICE, abi::SYNC_FLUSH_WRITES, 0, 0, 0, 0, 0);
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitOnceExecuteOnce(
    once: *mut InitOnce,
    callback: Option<InitCallback>,
    parameter: *mut c_void,
    context: *mut *mut c_void,
) -> i32 {
    let Some(callback) = callback else {
        return invalid();
    };
    let mut pending = 0;
    if unsafe { InitOnceBeginInitialize(once, 0, &mut pending, context) } == 0 {
        return 0;
    }
    if pending == 0 {
        return 1;
    }
    let mut value = ptr::null_mut();
    let ok = unsafe { callback(once, parameter, &mut value) } != 0;
    if !ok || value as usize & 3 != 0 {
        unsafe { InitOnceComplete(once, 4, ptr::null_mut()) };
        return if ok { invalid() } else { 0 };
    }
    if unsafe { InitOnceComplete(once, 0, value) } == 0 {
        return 0;
    }
    if !context.is_null() {
        unsafe { context.write(value) };
    }
    1
}

// The two reserved low bits encode uninitialized, synchronous owner,
// published context, or asynchronous contenders. Only synchronous waiters
// park, and an abandoned asynchronous attempt leaves other contenders free.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitOnceBeginInitialize(
    once: *mut InitOnce,
    flags: u32,
    pending: *mut i32,
    context: *mut *mut c_void,
) -> i32 {
    if once.is_null() || pending.is_null() || flags > 2 {
        return invalid();
    }
    let word = unsafe { AtomicUsize::from_ptr(&raw mut (*once).ptr) };
    loop {
        let seen = word.load(Ordering::Acquire);
        match seen & 3 {
            2 => {
                if !context.is_null() {
                    unsafe { context.write((seen & !3) as *mut c_void) };
                }
                unsafe { pending.write(0) };
                return 1;
            }
            _ if flags == 1 => {
                unsafe { SetLastError(31) };
                return 0;
            }
            0 if seen == 0 => {
                if word.compare_exchange(0, 1 | flags as usize, Ordering::Acquire, Ordering::Relaxed).is_ok() {
                    break;
                }
            }
            3 if flags == 2 => break,
            1 if flags == 0 => {
                if unsafe { WaitOnAddress(once.cast(), (&raw const seen).cast(), size_of::<usize>(), u32::MAX) } == 0 {
                    return 0;
                }
            }
            _ => return invalid(),
        }
    }
    unsafe { pending.write(1) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitOnceComplete(
    once: *mut InitOnce,
    flags: u32,
    context: *mut c_void,
) -> i32 {
    if once.is_null() || !matches!(flags, 0 | 2 | 4) || context as usize & 3 != 0
        || flags == 4 && !context.is_null() {
        return invalid();
    }
    let word = unsafe { AtomicUsize::from_ptr(&raw mut (*once).ptr) };
    let expected = if flags == 2 { 3 } else { 1 };
    let value = if flags == 4 { 0 } else { context as usize | 2 };
    if word.compare_exchange(expected, value, Ordering::Release, Ordering::Relaxed).is_err() {
        unsafe { SetLastError(31) };
        return 0;
    }
    if expected == 1 {
        unsafe { WakeByAddressAll(once.cast()) };
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateWaitableTimerExW(
    attributes: *const c_void, name: *const u16, flags: u32, access: u32,
) -> Handle {
    let Some(descriptor) = (unsafe { creation_descriptor(attributes) }) else {
        return 0;
    };
    if flags & !3 != 0 {
        invalid();
        return 0;
    }
    if flags & 2 != 0 {
        // The current timer backend cannot guarantee high resolution.
        unsafe { SetLastError(50) };
        return 0;
    }
    unsafe { create(3, flags, 0, 0, name, false, Some(access), descriptor) }
}

// Snapshot the wake generation before unlocking. A concurrent wake is
// visible to the kernel's compare-and-park even before the waiter queues.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SleepConditionVariableSRW(
    condition: *mut ConditionVariable,
    lock: *mut SrwLock,
    timeout: u32,
    flags: u32,
) -> i32 {
    if condition.is_null() || lock.is_null() || flags > 1 {
        return invalid();
    }
    unsafe {
        let seen = AtomicUsize::from_ptr(&raw mut (*condition).ptr).load(Ordering::Acquire);
        if flags == 1 {
            ReleaseSRWLockShared(lock)
        } else {
            ReleaseSRWLockExclusive(lock)
        }
        let ok = WaitOnAddress(
            condition.cast(),
            (&raw const seen).cast(),
            size_of::<usize>(),
            timeout,
        );
        let error = crate::GetLastError();
        if flags == 1 {
            AcquireSRWLockShared(lock)
        } else {
            AcquireSRWLockExclusive(lock)
        }
        if ok == 0 {
            SetLastError(error)
        }
        ok
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeConditionVariable(
    condition: *mut deados_bindings::ConditionVariable,
) {
    unsafe {
        condition.write(ConditionVariable { ptr: 0 });
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SleepConditionVariableCS(
    condition: *mut deados_bindings::ConditionVariable,
    section: *mut deados_bindings::CriticalSection,
    timeout: u32,
) -> i32 {
    if condition.is_null() || section.is_null() {
        return invalid();
    }
    unsafe {
        if owner(section).load(Ordering::Acquire) != crate::GetCurrentThreadId() as usize
            || recursion(section).load(Ordering::Relaxed) != 1
        {
            return invalid();
        }
        let seen = AtomicUsize::from_ptr(&raw mut (*condition).ptr).load(Ordering::Acquire);
        LeaveCriticalSection(section);
        let ok = WaitOnAddress(
            condition.cast(),
            (&raw const seen).cast(),
            size_of::<usize>(),
            timeout,
        );
        let error = crate::GetLastError();
        EnterCriticalSection(section);
        if ok == 0 {
            SetLastError(error);
        }
        ok
    }
}

unsafe fn wake(condition: *mut ConditionVariable, all: bool) {
    unsafe {
        AtomicUsize::from_ptr(&raw mut (*condition).ptr).fetch_add(1, Ordering::Release);
        if all {
            WakeByAddressAll(condition.cast())
        } else {
            WakeByAddressSingle(condition.cast())
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WakeConditionVariable(condition: *mut ConditionVariable) {
    unsafe { wake(condition, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WakeAllConditionVariable(condition: *mut ConditionVariable) {
    unsafe { wake(condition, true) }
}

// Removing a node transfers its lifetime to the caller. Serialize removals
// so a concurrent flush or pop cannot free the node whose next link is
// being read. Concurrent pushes still compare and swap the complete header.
static REMOVING: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
unsafe fn remove_entries(head: *mut SListHeader, pop: bool) -> *mut SListEntry {
    while REMOVING.swap(true, Ordering::Acquire) {
        core::hint::spin_loop();
    }
    let old = unsafe { change(head, ptr::null_mut(), pop) };
    REMOVING.store(false, Ordering::Release);
    old
}

#[cfg(target_arch = "x86")]
unsafe fn change(head: *mut SListHeader, entry: *mut SListEntry, pop: bool) -> *mut SListEntry {
    use core::sync::atomic::AtomicU64;
    let word = unsafe { AtomicU64::from_ptr(head.cast()) };
    let mut before = word.load(Ordering::Acquire);
    loop {
        let old = before as u32 as *mut SListEntry;
        let next = if pop && !old.is_null() {
            let depth = ((before >> 32) as u16).wrapping_sub(1);
            (before & 0xffff000000000000) | (u64::from(depth) << 32) | unsafe { (*old).next as u64 }
        } else if entry.is_null() {
            before & 0xffff000000000000
        } else {
            unsafe { (*entry).next = old }
            let depth = ((before >> 32) as u16).wrapping_add(1);
            let sequence = ((before >> 48) as u16).wrapping_add(1);
            (u64::from(sequence) << 48) | (u64::from(depth) << 32) | entry as u64
        };
        match word.compare_exchange_weak(before, next, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return old,
            Err(actual) => before = actual,
        }
    }
}
#[cfg(target_arch = "x86_64")]
unsafe fn change(head: *mut SListHeader, entry: *mut SListEntry, pop: bool) -> *mut SListEntry {
    // The public operations share a process-local lock on machines
    // without CMPXCHG16B. No callbacks or kernel operations hold the lock.
    use core::arch::x86_64::{__cpuid, cmpxchg16b};

    let native = __cpuid(1).ecx & (1 << 13) != 0;
    let mut before = 0u128;
    if !native {
        while SERIAL.swap(true, Ordering::Acquire) {
            core::hint::spin_loop()
        }
        before = unsafe { head.cast::<u128>().read() };
    }
    loop {
        let old = (before >> 64) as *mut SListEntry;
        let next = if pop && !old.is_null() {
            let depth = (before as u16).wrapping_sub(1);
            let link = unsafe { (*old).next as u128 };
            (link << 64) | (before & 0xffffffffffff0000) | u128::from(depth)
        } else if entry.is_null() {
            before & 0xffffffffffff0000
        } else {
            unsafe { (*entry).next = old }
            let depth = (before as u16).wrapping_add(1);
            let serial = (before as u64 & !0xffff).wrapping_add(0x20000);
            ((entry as u128) << 64) | u128::from(serial) | u128::from(depth)
        };
        if !native {
            unsafe { head.cast::<u128>().write(next) }
            SERIAL.store(false, Ordering::Release);
            return old;
        }
        let actual = unsafe {
            cmpxchg16b(
                head.cast(),
                before,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
        };
        if actual == before {
            return old;
        }
        before = actual;
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InterlockedPushEntrySList(
    head: *mut SListHeader,
    entry: *mut SListEntry,
) -> *mut SListEntry {
    unsafe { change(head, entry, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InterlockedFlushSList(head: *mut SListHeader) -> *mut SListEntry {
    unsafe { remove_entries(head, false) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InterlockedPopEntrySList(head: *mut SListHeader) -> *mut SListEntry {
    unsafe { remove_entries(head, true) }
}

#[cfg(target_arch = "x86_64")]
static SERIAL: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryDepthSList(head: *mut SListHeader) -> u16 {
    #[cfg(target_arch = "x86")]
    {
        let word = unsafe { core::sync::atomic::AtomicU64::from_ptr(head.cast()) };
        (word.load(Ordering::Acquire) >> 32) as u16
    }
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::{__cpuid, cmpxchg16b};
        if __cpuid(1).ecx & (1 << 13) != 0 {
            return unsafe { cmpxchg16b(head.cast(), 0, 0, Ordering::Acquire, Ordering::Acquire) }
                as u16;
        }
        while SERIAL.swap(true, Ordering::Acquire) {
            core::hint::spin_loop()
        }
        let depth = unsafe { head.cast::<u16>().read() };
        SERIAL.store(false, Ordering::Release);
        depth
    }
}
