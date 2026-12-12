//! Compare extended and pointer-width-sensitive waits against Windows.
//!
//! The non-extended cases run first so a provider without the extended
//! exports still reports pseudo-handle, delay and handle-array behavior. The
//! extended functions are resolved at run time for the same reason.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    mem::transmute,
    ptr::{null, null_mut},
    sync::atomic::{AtomicU32, Ordering},
};
use deados_bindings::*;

type WaitOneEx = unsafe extern "system" fn(Handle, u32, i32) -> u32;
type WaitManyEx = unsafe extern "system" fn(u32, *const Handle, i32, u32, i32) -> u32;
type ApcRoutine = unsafe extern "system" fn(usize);
type QueueApc = unsafe extern "system" fn(Option<ApcRoutine>, Handle, usize) -> u32;
type CreateTimer = unsafe extern "system" fn(*const c_void, i32, *const u16) -> Handle;
type OpenTimer = unsafe extern "system" fn(u32, i32, *const u16) -> Handle;
type SetTimer = unsafe extern "system" fn(
    Handle,
    *const i64,
    i32,
    Option<unsafe extern "system" fn(*mut c_void, u32, u32)>,
    *mut c_void,
    i32,
) -> i32;
type CancelTimer = unsafe extern "system" fn(Handle) -> i32;

const TIMEOUT: u32 = 258;
const FAILED: u32 = u32::MAX;
const IO_COMPLETION: u32 = 0xc0;
const KERNEL32: [u16; 13] = wide("kernel32.dll");

const fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut buffer = [0; N];
    let mut at = 0;
    while at < text.len() {
        buffer[at] = text.as_bytes()[at] as u16;
        at += 1;
    }
    buffer
}

fn require(good: bool, failure: u32) {
    if !good {
        unsafe { ExitProcess(failure) }
    }
}

fn failed_with(result: u32, error: u32) -> bool {
    result == FAILED && unsafe { GetLastError() } == error
}

/// Whether at least `milliseconds` have elapsed since `start`. Avoids 64-bit
/// division, which needs a CRT helper on i386.
unsafe fn at_least(start: i64, milliseconds: i64) -> bool {
    unsafe {
        let mut now = 0;
        let mut frequency = 0;
        QueryPerformanceCounter(&mut now);
        QueryPerformanceFrequency(&mut frequency);
        (now - start) * 1000 >= milliseconds * frequency
    }
}

unsafe fn counter() -> i64 {
    let mut now = 0;
    unsafe { QueryPerformanceCounter(&mut now) };
    now
}

unsafe fn event(manual: bool, signaled: bool) -> Handle {
    let handle = unsafe { CreateEventW(null(), i32::from(manual), i32::from(signaled), null()) };
    require(!handle.is_null(), 2);
    handle
}

unsafe extern "system" fn signal_later(event: *mut c_void) -> u32 {
    unsafe {
        Sleep(40);
        u32::from(SetEvent(event) == 0)
    }
}

static APC_SEQUENCE: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn record_apc(digit: usize) {
    let value = APC_SEQUENCE.load(Ordering::Relaxed);
    APC_SEQUENCE.store(value * 10 + digit as u32, Ordering::Relaxed);
}

struct AwaitApc {
    one: WaitOneEx,
    started: Handle,
    idle: Handle,
    tls: u32,
}

unsafe extern "system" fn await_apc(parameter: *mut c_void) -> u32 {
    unsafe {
        let args = &*parameter.cast::<AwaitApc>();
        if !TlsGetValue(args.tls).is_null() || TlsSetValue(args.tls, parameter) == 0 {
            return 1;
        }
        if SetEvent(args.started) == 0 || (args.one)(args.idle, 5000, 1) != IO_COMPLETION {
            return 2;
        }
        u32::from(TlsGetValue(args.tls) != parameter || APC_SEQUENCE.load(Ordering::Relaxed) != 123)
    }
}

unsafe extern "system" fn prestart_apc(_: *mut c_void) -> u32 {
    u32::from(APC_SEQUENCE.load(Ordering::Relaxed) != 1234)
}

unsafe fn apc_cases(module: Handle, one: WaitOneEx, many: WaitManyEx, idle: Handle) {
    unsafe {
        let queue = GetProcAddress(module, c"QueueUserAPC".as_ptr().cast());
        require(!queue.is_null(), 100);
        let queue: QueueApc = transmute(queue);
        require(
            queue(Some(record_apc), null_mut(), 0) == 0 && GetLastError() == 6,
            101,
        );
        require(queue(Some(record_apc), GetCurrentThread(), 1) != 0, 102);
        require(queue(Some(record_apc), GetCurrentThread(), 2) != 0, 103);
        require(
            one(idle, 0, 0) == TIMEOUT && APC_SEQUENCE.load(Ordering::Relaxed) == 0,
            104,
        );
        let auto = event(false, true);
        let pair = [idle, auto];
        require(many(2, pair.as_ptr(), 0, 0, 1) == IO_COMPLETION, 105);
        require(APC_SEQUENCE.load(Ordering::Relaxed) == 12, 106);
        require(one(auto, 0, 1) == 0 && one(auto, 0, 1) == TIMEOUT, 107);
        require(CloseHandle(auto) != 0, 108);

        let started = event(true, false);
        let tls = TlsAlloc();
        require(tls != FAILED && TlsSetValue(tls, started) != 0, 109);
        let mut args = AwaitApc {
            one,
            started,
            idle,
            tls,
        };
        let thread = CreateThread(
            null(),
            0,
            Some(await_apc),
            (&raw mut args).cast(),
            0,
            null_mut(),
        );
        require(!thread.is_null() && one(started, 5000, 0) == 0, 110);
        Sleep(40);
        require(queue(Some(record_apc), thread, 3) != 0, 111);
        let mut code = FAILED;
        require(
            one(thread, 5000, 0) == 0 && GetExitCodeThread(thread, &mut code) != 0 && code == 0,
            112,
        );
        require(
            queue(Some(record_apc), thread, 0) == 0 && GetLastError() == 31,
            119,
        );
        require(
            CloseHandle(thread) != 0 && TlsGetValue(tls) == started && TlsFree(tls) != 0,
            113,
        );
        require(CloseHandle(started) != 0, 114);

        let thread = CreateThread(null(), 0, Some(prestart_apc), null_mut(), 4, null_mut());
        require(
            !thread.is_null() && queue(Some(record_apc), thread, 4) != 0,
            115,
        );
        require(ResumeThread(thread) == 1, 116);
        require(
            one(thread, 5000, 0) == 0 && GetExitCodeThread(thread, &mut code) != 0 && code == 0,
            117,
        );
        require(CloseHandle(thread) != 0, 118);
    }
}

unsafe fn timer_cases(module: Handle, one: WaitOneEx, many: WaitManyEx) {
    unsafe {
        let create = GetProcAddress(module, c"CreateWaitableTimerW".as_ptr().cast());
        let open = GetProcAddress(module, c"OpenWaitableTimerW".as_ptr().cast());
        let set = GetProcAddress(module, c"SetWaitableTimer".as_ptr().cast());
        let cancel = GetProcAddress(module, c"CancelWaitableTimer".as_ptr().cast());
        require(
            !create.is_null() && !open.is_null() && !set.is_null() && !cancel.is_null(),
            120,
        );
        let (create, open, set, cancel): (CreateTimer, OpenTimer, SetTimer, CancelTimer) = (
            transmute(create),
            transmute(open),
            transmute(set),
            transmute(cancel),
        );

        let timer = create(null(), 0, null());
        require(!timer.is_null() && one(timer, 0, 1) == TIMEOUT, 121);
        let due = -600000;
        let start = counter();
        require(set(timer, &due, 0, None, null_mut(), 0) != 0, 122);
        require(one(timer, 3000, 1) == 0 && at_least(start, 35), 123);
        require(one(timer, 0, 1) == TIMEOUT, 124);
        require(set(timer, &due, 160, None, null_mut(), 0) != 0, 125);
        let ready = event(true, true);
        let pair = [ready, timer];
        require(
            many(2, pair.as_ptr(), 1, 2000, 0) == 0 && one(timer, 2000, 0) == 0,
            126,
        );
        require(
            set(timer, &-2_000_000, 0, None, null_mut(), 0) != 0 && cancel(timer) != 0,
            127,
        );
        require(one(timer, 250, 1) == TIMEOUT, 128);
        require(CloseHandle(timer) != 0 && CloseHandle(ready) != 0, 129);

        let name = wide::<35>("Local\\DeadOSWaitTimer_573F2B69");
        let manual = create(null(), 1, name.as_ptr());
        require(!manual.is_null(), 130);
        let alias = open(0x0010_0000, 0, name.as_ptr()); // SYNCHRONIZE only.
        require(!alias.is_null(), 131);
        require(
            set(alias, &due, 0, None, null_mut(), 0) == 0 && GetLastError() == 5,
            132,
        );
        require(
            CreateEventW(null(), 1, 0, name.as_ptr()).is_null() && GetLastError() == 6,
            133,
        );
        require(set(manual, &0, 0, None, null_mut(), 0) != 0, 134); // A past UTC due time.
        require(
            one(alias, 2000, 0) == 0 && cancel(manual) != 0 && one(alias, 0, 0) == 0,
            135,
        );
        require(
            CloseHandle(manual) != 0 && one(alias, 0, 0) == 0 && CloseHandle(alias) != 0,
            136,
        );
        require(
            open(0x0010_0000, 0, name.as_ptr()).is_null() && GetLastError() == 2,
            137,
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let idle = event(true, false);
        let ready = event(true, true);

        // Pseudo handles are pointer-sized negative values for every caller.
        require(WaitForSingleObject(GetCurrentThread(), 0) == TIMEOUT, 10);
        require(WaitForSingleObject(GetCurrentProcess(), 0) == TIMEOUT, 11);
        require(failed_with(WaitForSingleObject(null_mut(), 0), 6), 12);

        // Sleep waits for at least the requested interval.
        let start = counter();
        Sleep(60);
        require(at_least(start, 50), 13);

        // Handle arrays use the caller's pointer width.
        let pair = [idle, ready];
        require(WaitForMultipleObjects(2, pair.as_ptr(), 0, 0) == 1, 20);
        require(
            WaitForMultipleObjects(2, pair.as_ptr(), 1, 0) == TIMEOUT,
            21,
        );
        let pseudo = [GetCurrentThread(), ready];
        // Multiple-object waits reject the current process and thread pseudo
        // handles (observed on Windows 11 24H2).
        require(
            failed_with(WaitForMultipleObjects(2, pseudo.as_ptr(), 0, 0), 6),
            22,
        );
        let process = [GetCurrentProcess()];
        require(
            failed_with(WaitForMultipleObjects(1, process.as_ptr(), 0, 0), 6),
            23,
        );

        let module = GetModuleHandleW(KERNEL32.as_ptr());
        require(!module.is_null(), 30);
        let one = GetProcAddress(module, c"WaitForSingleObjectEx".as_ptr().cast());
        let many = GetProcAddress(module, c"WaitForMultipleObjectsEx".as_ptr().cast());
        require(!one.is_null(), 31);
        require(!many.is_null(), 32);
        let one: WaitOneEx = transmute(one);
        let many: WaitManyEx = transmute(many);

        // With no APC queued to the thread, alertable and non-alertable waits
        // complete identically.
        for alertable in [0, 1] {
            let base = 40 + 30 * alertable as u32;
            require(one(ready, 0, alertable) == 0, base);
            require(one(idle, 0, alertable) == TIMEOUT, base + 1);
            require(one(GetCurrentThread(), 0, alertable) == TIMEOUT, base + 2);
            require(failed_with(one(null_mut(), 0, alertable), 6), base + 3);
            let start = counter();
            require(one(idle, 30, alertable) == TIMEOUT, base + 4);
            require(at_least(start, 25), base + 5);

            require(many(2, pair.as_ptr(), 0, 0, alertable) == 1, base + 6);
            require(many(2, pair.as_ptr(), 1, 0, alertable) == TIMEOUT, base + 7);
            require(
                failed_with(many(2, pseudo.as_ptr(), 0, 0, alertable), 6),
                base + 8,
            );
            require(
                failed_with(many(0, pair.as_ptr(), 0, 0, alertable), 87),
                base + 9,
            );
            let wide = [ready; 65];
            require(
                failed_with(many(65, wide.as_ptr(), 0, 0, alertable), 87),
                base + 10,
            );
            let duplicate = [ready, ready];
            require(
                failed_with(many(2, duplicate.as_ptr(), 1, 0, alertable), 87),
                base + 11,
            );
            let invalid = [ready, null_mut()];
            require(
                failed_with(many(2, invalid.as_ptr(), 0, 0, alertable), 6),
                base + 12,
            );

            // Wait-all acquires every auto-reset event together.
            let first = event(false, true);
            let second = event(false, true);
            let autos = [first, second];
            require(many(2, autos.as_ptr(), 1, 0, alertable) == 0, base + 13);
            require(one(first, 0, alertable) == TIMEOUT, base + 14);
            require(one(second, 0, alertable) == TIMEOUT, base + 15);
            require(
                CloseHandle(first) != 0 && CloseHandle(second) != 0,
                base + 16,
            );

            // A blocking wait completes when another thread signals the object.
            let later = event(true, false);
            let thread = CreateThread(null(), 0, Some(signal_later), later, 0, null_mut());
            require(!thread.is_null(), base + 17);
            let objects = [idle, later];
            require(
                many(2, objects.as_ptr(), 0, 5000, alertable) == 1,
                base + 18,
            );
            let mut code = FAILED;
            require(
                one(thread, 5000, alertable) == 0
                    && GetExitCodeThread(thread, &mut code) != 0
                    && code == 0,
                base + 19,
            );
            require(
                CloseHandle(thread) != 0 && CloseHandle(later) != 0,
                base + 20,
            );
        }
        apc_cases(module, one, many, idle);
        timer_cases(module, one, many);
        require(CloseHandle(idle) != 0 && CloseHandle(ready) != 0, 99);
        ExitProcess(0);
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
