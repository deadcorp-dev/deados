//! Native entry points for the shared process heap and dispatcher.
use crate::heap::catalog::{HeapCreate, HeapDestroy};
use crate::*;
use core::{ffi::c_void, ptr};
use deados_bindings::{ConditionVariable, InitCallback, InitOnce, SrwLock};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlGetLastWin32Error() -> u32 {
    unsafe { GetLastError() }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlSetLastWin32Error(error: u32) {
    unsafe { SetLastError(error) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlQueryPerformanceCounter(out: *mut i64) -> u32 {
    unsafe { QueryPerformanceCounter(out) as u32 }
}

/// Caller-supplied storage, locks and tuning parameters are not supported.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlCreateHeap(
    flags: u32,
    base: *mut c_void,
    reserve: usize,
    commit: usize,
    lock: *mut c_void,
    parameters: *const c_void,
) -> Handle {
    const HEAP_GROWABLE: u32 = 2;
    if !base.is_null() || !lock.is_null() || !parameters.is_null() {
        return 0;
    }
    let maximum = if flags & HEAP_GROWABLE != 0 {
        0
    } else {
        reserve.max(commit).max(1)
    };
    unsafe { HeapCreate(flags & !HEAP_GROWABLE, commit, maximum) }
}

/// Returns NULL on success and the heap otherwise.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlDestroyHeap(heap: Handle) -> Handle {
    if unsafe { HeapDestroy(heap) } != 0 {
        0
    } else {
        heap
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "C" fn _strnicmp(a: *const u8, b: *const u8, count: usize) -> i32 {
    for index in 0..count {
        let [a, b] =
            unsafe { [*a.add(index), *b.add(index)] }.map(|unit| unit.to_ascii_lowercase());
        if a == 0 || a != b {
            return i32::from(a) - i32::from(b);
        }
    }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlAllocateHeap(
    heap: Handle,
    flags: u32,
    bytes: usize,
) -> *mut c_void {
    unsafe { HeapAlloc(heap, flags, bytes) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlReAllocateHeap(
    heap: Handle,
    flags: u32,
    memory: *mut c_void,
    bytes: usize,
) -> *mut c_void {
    unsafe { HeapReAlloc(heap, flags, memory, bytes) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlFreeHeap(heap: Handle, flags: u32, memory: *mut c_void) -> u8 {
    unsafe {
        let saved = GetLastError();
        let ok = HeapFree(heap, flags, memory);
        SetLastError(saved);
        u8::from(ok != 0)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlAcquireSRWLockExclusive(lock: *mut SrwLock) {
    unsafe { AcquireSRWLockExclusive(lock) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlAcquireSRWLockShared(lock: *mut SrwLock) {
    unsafe { AcquireSRWLockShared(lock) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlReleaseSRWLockExclusive(lock: *mut SrwLock) {
    unsafe { ReleaseSRWLockExclusive(lock) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlReleaseSRWLockShared(lock: *mut SrwLock) {
    unsafe { ReleaseSRWLockShared(lock) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlWakeAllConditionVariable(condition: *mut ConditionVariable) {
    unsafe { WakeAllConditionVariable(condition) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlSleepConditionVariableSRW(
    condition: *mut ConditionVariable,
    lock: *mut SrwLock,
    timeout: *const i64,
    flags: u32,
) -> i32 {
    if condition.is_null() || lock.is_null() || flags > 1 {
        return 0xc000000du32 as i32;
    }
    let ms = if timeout.is_null() {
        u32::MAX
    } else {
        let ticks = unsafe { timeout.read_unaligned() };
        let duration = if ticks > 0 {
            let mut now = FileTime { low: 0, high: 0 };
            unsafe { GetSystemTimeAsFileTime(&mut now) };
            (ticks as u64).saturating_sub((u64::from(now.high) << 32) | u64::from(now.low))
        } else {
            ticks.unsigned_abs()
        };
        // Never reinterpret a long finite interval as INFINITE.
        let ms = duration.div_ceil(10_000);
        if ms >= u64::from(u32::MAX) {
            return 0xc00000bbu32 as i32;
        }
        ms as u32
    };
    unsafe {
        let saved = GetLastError();
        let result = SleepConditionVariableSRW(condition, lock, ms, flags);
        let error = GetLastError();
        SetLastError(saved);
        match (result, error) {
            (0, 1460) => 0x102,
            (0, _) => 0xc0000001u32 as i32,
            _ => 0,
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlRunOnceInitialize(once: *mut InitOnce) {
    unsafe { once.write(InitOnce { ptr: 0 }) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlRunOnceExecuteOnce(
    once: *mut InitOnce,
    callback: Option<InitCallback>,
    parameter: *mut c_void,
    output: *mut *mut c_void,
) -> i32 {
    if once.is_null() || callback.is_none() {
        return 0xc000000du32 as i32;
    }
    // The callback returns a 32-bit truth value. The native entry itself
    // returns NTSTATUS. A failed initialization leaves the object retryable.
    let mut context = ptr::null_mut();
    if unsafe { InitOnceExecuteOnce(once, callback, parameter, &mut context) } == 0 {
        return 0xc0000001u32 as i32;
    }
    if !output.is_null() {
        unsafe { output.write(context) };
    }
    0
}
