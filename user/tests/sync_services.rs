//! Identical PE verifies observable NT 10 and DeadOS synchronization.
#![no_std]
#![no_main]
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, AtomicUsize, Ordering::*},
};
use win32::*;

static AUTO: AtomicUsize = AtomicUsize::new(0);
static MANUAL: AtomicUsize = AtomicUsize::new(0);
static MUTEX: AtomicUsize = AtomicUsize::new(0);
static STARTED: AtomicU32 = AtomicU32::new(0);
static PASSED: AtomicU32 = AtomicU32::new(0);
static VALUE: AtomicU32 = AtomicU32::new(0);
static SHARED: AtomicU32 = AtomicU32::new(0);
static mut CS: core::mem::MaybeUninit<CriticalSection> = core::mem::MaybeUninit::uninit();
static mut SRW: core::mem::MaybeUninit<SrwLock> = core::mem::MaybeUninit::uninit();

const TIMEOUT: u32 = 258;
const ABANDONED: u32 = 128;
const FAILED: u32 = u32::MAX;
fn require(good: bool, failure: u32) {
    if !good {
        unsafe { ExitProcess(failure) }
    }
}
fn until(condition: impl Fn() -> bool, failure: u32) {
    for _ in 0..10_000_000 {
        if condition() {
            return;
        }
        core::hint::spin_loop();
    }
    require(false, failure);
}
unsafe fn thread(
    entry: unsafe extern "system" fn(*mut c_void) -> u32,
    parameter: *mut c_void,
) -> Handle {
    let handle = unsafe { CreateThread(null(), 0, Some(entry), parameter, 0, null_mut()) };
    require(!handle.is_null(), 10);
    handle
}
unsafe fn join(handle: Handle) {
    unsafe {
        let mut code = 0;
        require(
            WaitForSingleObject(handle, 10000) == 0
                && GetExitCodeThread(handle, &mut code) != 0
                && code == 0,
            11,
        );
        require(CloseHandle(handle) != 0, 12);
    }
}

unsafe extern "system" fn gate(_: *mut c_void) -> u32 {
    unsafe {
        STARTED.fetch_add(1, Release);
        require(
            WaitForSingleObject(AUTO.load(Relaxed) as Handle, 5000) == 0,
            13,
        );
        PASSED.fetch_add(1, Release);
        require(
            WaitForSingleObject(MANUAL.load(Relaxed) as Handle, 5000) == 0,
            14,
        );
        PASSED.fetch_add(1, Release);
    }
    0
}
unsafe extern "system" fn abandon(_: *mut c_void) -> u32 {
    unsafe {
        require(
            WaitForSingleObject(MUTEX.load(Relaxed) as Handle, 5000) == 0,
            15,
        );
    }
    0
}
unsafe extern "system" fn wait_address(_: *mut c_void) -> u32 {
    STARTED.store(1, Release);
    while VALUE.load(Acquire) == 0 {
        let zero = 0u32;
        unsafe {
            require(
                WaitOnAddress((&raw const VALUE).cast(), (&raw const zero).cast(), 4, 5000) != 0,
                16,
            );
        }
    }
    require(VALUE.load(Acquire) == 42, 17);
    0
}
unsafe extern "system" fn locks(_: *mut c_void) -> u32 {
    unsafe {
        let section = (&raw mut CS).cast::<CriticalSection>();
        let lock = (&raw mut SRW).cast::<SrwLock>();
        require(TryEnterCriticalSection(section) == 0, 18);
        STARTED.fetch_add(1, Release);
        for _ in 0..50 {
            EnterCriticalSection(section);
            let v = VALUE.load(Relaxed);
            // Make lost updates observable; atomics keep the probe defined
            // even if the implementation fails to serialize.
            for _ in 0..32 {
                core::hint::spin_loop();
            }
            VALUE.store(v + 1, Relaxed);
            LeaveCriticalSection(section);
            AcquireSRWLockExclusive(lock);
            let v = SHARED.load(Relaxed);
            for _ in 0..32 {
                core::hint::spin_loop();
            }
            SHARED.store(v + 1, Relaxed);
            ReleaseSRWLockExclusive(lock);
        }
        AcquireSRWLockShared(lock);
        require(TryAcquireSRWLockExclusive(lock) == 0, 19);
        ReleaseSRWLockShared(lock);
    }
    0
}

unsafe extern "system" fn final_waiter(parameter: *mut c_void) -> u32 {
    STARTED.store(1, Release);
    unsafe {
        WaitForSingleObject(parameter, u32::MAX);
    }
    // The owning process exits while this wait still retains the object.
    99
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        // Auto reset, manual reset, all-or-nothing wait-all and index ordering.
        let a = CreateEventW(null(), 0, 1, null());
        let m = CreateEventW(null(), 1, 0, null());
        require(!a.is_null() && !m.is_null(), 20);
        let handles = [a, m];
        require(
            WaitForMultipleObjects(2, handles.as_ptr(), 1, 0) == TIMEOUT,
            21,
        );
        require(
            WaitForSingleObject(a, 0) == 0 && WaitForSingleObject(a, 0) == TIMEOUT,
            22,
        );
        require(SetEvent(a) != 0 && SetEvent(m) != 0, 23);
        require(WaitForMultipleObjects(2, handles.as_ptr(), 0, 0) == 0, 24);
        require(WaitForMultipleObjects(2, handles.as_ptr(), 0, 0) == 1, 25);
        require(WaitForSingleObject(m, 0) == 0 && ResetEvent(m) != 0, 26);
        require(WaitForSingleObject(m, 5) == TIMEOUT, 27);
        let duplicate = [a, a];
        require(
            WaitForMultipleObjects(2, duplicate.as_ptr(), 1, 0) == FAILED && GetLastError() == 87,
            28,
        );
        require(
            WaitForMultipleObjects(0, null(), 0, 0) == FAILED && GetLastError() == 87,
            29,
        );
        let invalid = [m, null_mut()];
        require(
            WaitForMultipleObjects(2, invalid.as_ptr(), 0, 0) == FAILED && GetLastError() == 6,
            30,
        );

        // Namespace, original initial state, access rights and name retirement.
        let name: [u16; 18] = [
            68, 101, 97, 100, 79, 83, 83, 121, 110, 99, 80, 114, 111, 98, 101, 49, 50, 0,
        ];
        let named = CreateEventW(null(), 0, 0, name.as_ptr());
        require(!named.is_null(), 31);
        let alias = CreateEventW(null(), 1, 1, name.as_ptr());
        require(!alias.is_null() && GetLastError() == 183, 32);
        require(WaitForSingleObject(alias, 0) == TIMEOUT, 33);
        require(
            CreateMutexW(null(), 0, name.as_ptr()).is_null() && GetLastError() == 6,
            34,
        );
        let read = OpenEventW(0x100000, 0, name.as_ptr());
        require(
            !read.is_null() && SetEvent(read) == 0 && GetLastError() == 5,
            35,
        );
        require(
            SetEvent(alias) != 0 && WaitForSingleObject(read, 0) == 0,
            36,
        );
        require(
            CloseHandle(named) != 0 && CloseHandle(alias) != 0 && CloseHandle(read) != 0,
            37,
        );
        require(
            OpenEventW(0x100000, 0, name.as_ptr()).is_null() && GetLastError() == 2,
            38,
        );

        // Empty strings create unnamed objects but cannot be opened by name.
        // Observe the distinct NT 10 error from a nonempty missing name.
        let empty = [0u16];
        require(
            OpenEventW(0x100000, 0, empty.as_ptr()).is_null() && GetLastError() == 6,
            78,
        );
        require(
            OpenMutexW(0x100000, 0, empty.as_ptr()).is_null() && GetLastError() == 6,
            79,
        );
        require(
            OpenSemaphoreW(0x100000, 0, empty.as_ptr()).is_null() && GetLastError() == 6,
            80,
        );
        let unnamed = CreateEventW(null(), 0, 1, empty.as_ptr());
        require(!unnamed.is_null() && WaitForSingleObject(unnamed, 0) == 0, 81);
        require(CloseHandle(unnamed) != 0, 82);

        // Semaphore capacity, previous count and non-owner mutex release.
        require(
            CreateSemaphoreW(null(), 3, 2, null()).is_null() && GetLastError() == 87,
            40,
        );
        let s = CreateSemaphoreW(null(), 1, 2, null());
        require(!s.is_null(), 41);
        let mut previous = -9i32;
        require(
            ReleaseSemaphore(s, 2, &mut previous) == 0 && GetLastError() == 298 && previous == -9,
            42,
        );
        require(
            ReleaseSemaphore(s, 1, &mut previous) != 0 && previous == 1,
            43,
        );
        require(
            WaitForSingleObject(s, 0) == 0
                && WaitForSingleObject(s, 0) == 0
                && WaitForSingleObject(s, 0) == TIMEOUT,
            44,
        );
        require(
            ReleaseSemaphore(s, 0, null_mut()) == 0 && GetLastError() == 87,
            45,
        );
        let mx = CreateMutexW(null(), 1, null());
        require(!mx.is_null() && WaitForSingleObject(mx, 0) == 0, 46);
        require(ReleaseMutex(mx) != 0 && ReleaseMutex(mx) != 0, 47);
        require(ReleaseMutex(mx) == 0 && GetLastError() == 288, 48);
        MUTEX.store(mx as usize, Relaxed);
        let th = thread(abandon, null_mut());
        join(th);
        require(SetEvent(m) != 0, 49);
        let abandoned = [m, mx];
        require(
            WaitForMultipleObjects(2, abandoned.as_ptr(), 1, 0) == ABANDONED,
            50,
        );
        require(ReleaseMutex(mx) != 0, 51);
        require(ResetEvent(m) != 0, 52);

        // Real blocking across processors. One auto-reset signal per waiter.
        AUTO.store(a as usize, Relaxed);
        MANUAL.store(m as usize, Relaxed);
        let t1 = thread(gate, null_mut());
        let t2 = thread(gate, null_mut());
        until(|| STARTED.load(Acquire) == 2, 53);
        Sleep(30);
        require(SetEvent(a) != 0, 54);
        until(|| PASSED.load(Acquire) == 1, 55);
        Sleep(20);
        require(PASSED.load(Acquire) == 1, 56);
        require(SetEvent(a) != 0, 57);
        until(|| PASSED.load(Acquire) == 2, 58);
        require(SetEvent(m) != 0, 59);
        let both = [t1, t2];
        require(WaitForMultipleObjects(2, both.as_ptr(), 1, 5000) == 0, 60);
        join(t1);
        join(t2);
        require(PASSED.load(Acquire) == 4, 61);
        for handle in [a, m, s, mx] {
            require(CloseHandle(handle) != 0, 62);
        }

        // Address wait comparison, timeout, wake, and contention-aware locks.
        VALUE.store(0, Relaxed);
        STARTED.store(0, Relaxed);
        let zero = 0u32;
        let one = 1u32;
        require(
            WaitOnAddress((&raw const VALUE).cast(), (&raw const one).cast(), 4, 0) != 0,
            63,
        );
        require(
            WaitOnAddress((&raw const VALUE).cast(), (&raw const zero).cast(), 4, 5) == 0
                && GetLastError() == 1460,
            64,
        );
        let th = thread(wait_address, null_mut());
        until(|| STARTED.load(Acquire) == 1, 65);
        Sleep(30);
        VALUE.store(42, Release);
        WakeByAddressAll((&raw const VALUE).cast());
        join(th);
        VALUE.store(0, Relaxed);
        STARTED.store(0, Relaxed);
        let section = (&raw mut CS).cast::<CriticalSection>();
        let lock = (&raw mut SRW).cast::<SrwLock>();
        InitializeCriticalSection(section);
        InitializeSRWLock(lock);
        EnterCriticalSection(section);
        require(TryEnterCriticalSection(section) != 0, 66);
        AcquireSRWLockShared(lock);
        require(TryAcquireSRWLockExclusive(lock) == 0, 68);
        ReleaseSRWLockShared(lock);
        let c1 = thread(locks, null_mut());
        let c2 = thread(locks, null_mut());
        let c3 = thread(locks, null_mut());
        until(|| STARTED.load(Acquire) == 3, 69);
        LeaveCriticalSection(section);
        Sleep(20);
        require(VALUE.load(Relaxed) == 0, 70);
        LeaveCriticalSection(section);
        join(c1);
        join(c2);
        join(c3);
        require(
            VALUE.load(Relaxed) == 150 && SHARED.load(Relaxed) == 150,
            71,
        );
        DeleteCriticalSection(section);

        // The documented maximum wait set, not just the previous 16 handles.
        let mut many = [null_mut(); 64];
        for handle in &mut many {
            *handle = CreateEventA(null(), 1, 1, null());
            require(!handle.is_null(), 72);
        }
        require(WaitForMultipleObjects(64, many.as_ptr(), 1, 0) == 0, 73);
        for handle in many {
            require(CloseHandle(handle) != 0, 74);
        }
        STARTED.store(0, Relaxed);
        let pending = CreateEventW(null(), 0, 0, null());
        require(!pending.is_null(), 75);
        let th = thread(final_waiter, pending);
        until(|| STARTED.load(Acquire) == 1, 76);
        Sleep(30);
        require(WaitForSingleObject(th, 0) == TIMEOUT, 77);
        ExitProcess(0);
    }
}
