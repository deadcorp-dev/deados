//! Worker context, deferred release, one-shot timer and signaled, expired and cancelled waits.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

use core::sync::atomic::{AtomicU32, Ordering};
static CALLS: AtomicU32 = AtomicU32::new(0);
static RESULT: AtomicU32 = AtomicU32::new(999);
static TID: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn work(instance: *mut c_void, context: *mut c_void, _object: *mut c_void) {
    unsafe {
        TID.store(GetCurrentThreadId(), Ordering::Release);
        let dll = LoadLibraryA(c"shlwapi.dll".as_ptr().cast());
        if !dll.is_null() {
            FreeLibraryWhenCallbackReturns(instance, dll);
            CALLS.fetch_add(1, Ordering::Relaxed);
        }
        SetEvent(context);
    }
}
unsafe extern "system" fn timer(
    _instance: *mut c_void,
    context: *mut c_void,
    _object: *mut c_void,
) {
    CALLS.fetch_add(1, Ordering::Relaxed);
    unsafe {
        SetEvent(context);
    }
}
unsafe extern "system" fn waited(
    _instance: *mut c_void,
    context: *mut c_void,
    _object: *mut c_void,
    result: u32,
) {
    RESULT.store(result, Ordering::Release);
    unsafe {
        SetEvent(context);
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let done = CreateEventW(null(), 0, 0, null());
        let input = CreateEventW(null(), 0, 0, null());
        require(!done.is_null() && !input.is_null(), 1);
        let w = CreateThreadpoolWork(Some(work), done, null());
        require(!w.is_null(), 2);
        SubmitThreadpoolWork(w);
        SubmitThreadpoolWork(w);
        WaitForThreadpoolWorkCallbacks(w, 0);
        require(
            CALLS.load(Ordering::Acquire) == 2
                && TID.load(Ordering::Acquire) != GetCurrentThreadId(),
            3,
        );
        CloseThreadpoolWork(w);
        ResetEvent(done);
        let t = CreateThreadpoolTimer(Some(timer), done, null());
        require(!t.is_null(), 4);
        let relative = -300000i64;
        let due = FileTime {
            low: relative as u32,
            high: (relative >> 32) as u32,
        };
        SetThreadpoolTimer(t, &due, 0, 0);
        require(WaitForSingleObject(done, 10000) == 0, 5);
        SetThreadpoolTimer(t, null(), 0, 0);
        WaitForThreadpoolTimerCallbacks(t, 1);
        require(CALLS.load(Ordering::Acquire) == 3, 6);
        CloseThreadpoolTimer(t);
        let v = CreateThreadpoolWait(Some(waited), done, null());
        require(!v.is_null(), 7);
        SetThreadpoolWait(v, input, null());
        SetEvent(input);
        require(
            WaitForSingleObject(done, 10000) == 0 && RESULT.load(Ordering::Acquire) == 0,
            8,
        );
        SetThreadpoolWait(v, input, &due);
        require(
            WaitForSingleObject(done, 10000) == 0 && RESULT.load(Ordering::Acquire) == 258,
            9,
        );
        SetThreadpoolWait(v, input, null());
        SetThreadpoolWait(v, null_mut(), null());
        WaitForThreadpoolWaitCallbacks(v, 1);
        SetEvent(input);
        require(WaitForSingleObject(done, 60) == 258, 10);
        CloseThreadpoolWait(v);
        require(CloseHandle(input) != 0 && CloseHandle(done) != 0, 11);
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
