//! Unchanged native NT 10/DeadOS PE: thread-local error/TLS state, suspend
//! counts, suspended creation and resumption of actually executing workers.
#![no_std]
#![no_main]
extern crate deados_startup;
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, Ordering::*},
};
use win32::*;

static INDEX: AtomicU32 = AtomicU32::new(u32::MAX);
static PHASE: AtomicU32 = AtomicU32::new(0);
static WORK: AtomicU32 = AtomicU32::new(0);
static FINISH: AtomicU32 = AtomicU32::new(0);
static RELEASE: AtomicU32 = AtomicU32::new(0);

fn require(good: bool, failure: u32) {
    if !good {
        unsafe { ExitProcess(failure) }
    }
}
fn until(condition: impl Fn() -> bool, failure: u32) {
    for _ in 0..100_000_000 {
        if condition() {
            return;
        }
        core::hint::spin_loop();
    }
    require(false, failure);
}

unsafe extern "system" fn worker(_: *mut c_void) -> u32 {
    unsafe {
        let index = INDEX.load(Relaxed);
        require(GetThreadErrorMode() == 0, 10);
        SetLastError(4321);
        require(TlsGetValue(index).is_null() && GetLastError() == 0, 11);
        require(TlsSetValue(index, 0x9876usize as *mut c_void) != 0, 12);
        let mut previous = 99u32;
        require(
            SetThreadErrorMode(2, &mut previous) != 0 && previous == 0,
            13,
        );
        PHASE.store(1, Release);
        until(|| RELEASE.load(Acquire) != 0, 14);
        require(
            TlsGetValue(index) as usize == 0x9876 && GetThreadErrorMode() == 2,
            15,
        );
        PHASE.store(2, Release);
        while FINISH.load(Acquire) == 0 {
            WORK.fetch_add(1, Relaxed);
            core::hint::spin_loop();
        }
        require(TlsGetValue(index) as usize == 0x9876, 16);
    }
    7
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let original = GetErrorMode();
        SetErrorMode(1);
        require(GetThreadErrorMode() == 0, 20);
        let mut old = 99u32;
        SetLastError(777);
        require(
            SetThreadErrorMode(0x8000, &mut old) != 0 && old == 0 && GetLastError() == 777,
            21,
        );
        require(GetErrorMode() == 1 && GetThreadErrorMode() == 0x8000, 22);
        old = 99;
        require(
            SetThreadErrorMode(4, &mut old) == 0
                && old == 99
                && GetLastError() == 87
                && GetThreadErrorMode() == 0x8000,
            23,
        );

        let index = TlsAlloc();
        require(index != u32::MAX, 24);
        INDEX.store(index, Relaxed);
        SetLastError(1234);
        require(TlsGetValue(index).is_null() && GetLastError() == 0, 25);
        require(TlsSetValue(index, 0x1234usize as *mut c_void) != 0, 26);
        let thread = CreateThread(null(), 0, Some(worker), null_mut(), 4, null_mut());
        require(!thread.is_null(), 27);
        require(GetThreadPriority(thread) == 0, 51);
        for priority in [-15, -2, -1, 1, 2, 15, 0] {
            require(
                SetThreadPriority(thread, priority) != 0 && GetThreadPriority(thread) == priority,
                52,
            );
        }
        require(
            SetThreadPriority(thread, 3) == 0
                && GetLastError() == 87
                && GetThreadPriority(thread) == 0,
            53,
        );
        require(
            GetThreadPriority(null_mut()) == i32::MAX && GetLastError() == 6,
            54,
        );
        Sleep(40);
        require(
            PHASE.load(Acquire) == 0 && WaitForSingleObject(thread, 0) == 258,
            28,
        );
        require(SuspendThread(thread) == 1, 29);
        require(ResumeThread(thread) == 2, 30);
        Sleep(30);
        require(PHASE.load(Acquire) == 0, 31);
        require(ResumeThread(thread) == 1 && ResumeThread(thread) == 0, 32);
        until(|| PHASE.load(Acquire) == 1, 33);
        require(
            TlsGetValue(index) as usize == 0x1234 && GetThreadErrorMode() == 0x8000,
            34,
        );
        RELEASE.store(1, Release);
        until(|| PHASE.load(Acquire) == 2 && WORK.load(Relaxed) > 0, 35);
        require(SuspendThread(thread) == 0, 36);
        // Let the native asynchronous suspend settle before sampling.
        Sleep(30);
        let frozen = WORK.load(Relaxed);
        Sleep(40);
        require(WORK.load(Relaxed) == frozen, 37);
        require(ResumeThread(thread) == 1, 38);
        until(|| WORK.load(Relaxed) != frozen, 39);
        FINISH.store(1, Release);
        require(WaitForSingleObject(thread, 5000) == 0, 40);
        let mut code = 0u32;
        require(
            GetExitCodeThread(thread, &mut code) != 0 && code == 7 && CloseHandle(thread) != 0,
            41,
        );

        // Base slots still return a successful NULL after free; bad index
        // and repeated free fail. Reallocation must start cleared.
        require(TlsFree(index) != 0, 42);
        if index < 64 {
            require(TlsGetValue(index).is_null() && GetLastError() == 0, 43);
        }
        require(TlsFree(index) == 0 && GetLastError() == 87, 44);
        require(TlsGetValue(1088).is_null() && GetLastError() == 87, 45);
        let next = TlsAlloc();
        require(
            next != u32::MAX
                && TlsGetValue(next).is_null()
                && GetLastError() == 0
                && TlsFree(next) != 0,
            46,
        );
        // Exercise expansion slots as well as the 64 minimum base slots.
        let mut slots = [u32::MAX; 80];
        for id in &mut slots {
            *id = TlsAlloc();
            require(*id != u32::MAX, 47);
        }
        let expansion = *slots.last().unwrap();
        require(
            expansion >= 64
                && TlsSetValue(expansion, 0xabcusize as *mut c_void) != 0
                && TlsGetValue(expansion) as usize == 0xabc,
            48,
        );
        for id in slots {
            require(TlsFree(id) != 0, 49);
        }
        require(
            SetThreadErrorMode(0, &mut old) != 0 && old == 0x8000 && GetThreadErrorMode() == 0,
            50,
        );
        SetErrorMode(original);
        ExitProcess(0);
    }
}
