//! Out-of-context WinEvents and the window queries that an occlusion tracker
//! makes from a worker thread. The exit status has one bit per failed check.
//! Its hooks observe the whole session, so run one instance at a time.
#![no_std]
#![no_main]
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use win32::*;

type EventProc = unsafe extern "system" fn(Handle, u32, Handle, i32, i32, u32, u32);
#[cfg_attr(
    target_arch = "x86",
    link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn SetWinEventHook(first: u32, last: u32, module: Handle, callback: Option<EventProc>, pid: u32, tid: u32, flags: u32) -> Handle;
    fn UnhookWinEvent(hook: Handle) -> i32;
    fn NotifyWinEvent(code: u32, window: Handle, object: i32, child: i32);
    fn IsWinEventHookInstalled(code: u32) -> i32;
    fn EnableWindow(window: Handle, enabled: i32) -> i32;
    fn EnumWindows(callback: unsafe extern "system" fn(Handle, isize) -> i32, data: isize) -> i32;
    fn GetClassNameA(window: Handle, name: *mut u8, count: i32) -> i32;
    fn GetDesktopWindow() -> Handle;
    fn GetQueueStatus(mask: u32) -> u32;
    fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
    fn GetWindowRgnBox(window: Handle, rect: *mut Rect) -> i32;
}

const MARK: u32 = 0x101;
const STOP: u32 = 99;
const METRICS: u32 = 0;
const HOOK_ERRORS: u32 = 1;
const UNHOOK_ERRORS: u32 = 2;
const CREATION: u32 = 3;
const PLACEMENT: u32 = 4;
const MINIMIZE: u32 = 5;
const ENABLE: u32 = 6;
const VISIBILITY: u32 = 7;
const TREE: u32 = 8;
const FOREGROUND: u32 = 9;
const OTHER_PROCESS: u32 = 10;
const TERMINATION: u32 = 11;
const STATUS: u32 = 12;
const ORDER: u32 = 13;
const RELEASE: u32 = 14;
const OWN_FILTERS: u32 = 15;
const FOREIGN_THREAD: u32 = 16;
const FOREIGN_PROCESS: u32 = 17;
const OCCLUSION: u32 = 18;
const SHOW_STATE: u32 = 19;
const SETUP: u32 = 30;

static FAILED: AtomicU32 = AtomicU32::new(0);
fn check(ok: bool, bit: u32) {
    if !ok {
        FAILED.fetch_or(1 << bit, AcqRel);
    }
}
unsafe fn failed_with(result: usize, error: u32) -> bool {
    result == 0 && unsafe { GetLastError() } == error
}

#[derive(Clone, Copy)]
struct Seen {
    code: u32,
    window: usize,
    object: i32,
    thread: u32,
}
const SEEN: usize = 2048;
static mut LOG: [Seen; SEEN] = [Seen { code: 0, window: 0, object: 0, thread: 0 }; SEEN];
static COUNT: AtomicUsize = AtomicUsize::new(0);
static READY: AtomicU32 = AtomicU32::new(0);
static REACHED: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn log(_: Handle, code: u32, window: Handle, object: i32, _: i32, thread: u32, _: u32) {
    let index = COUNT.load(Relaxed);
    if (code == MARK || object == 0) && index < SEEN {
        unsafe { LOG[index] = Seen { code, window: window as usize, object, thread } };
        COUNT.store(index + 1, Release);
    }
    if code == MARK {
        REACHED.store(object as u32, Release);
    }
}
static CHILD_EVENTS: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn from_child(_: Handle, _: u32, _: Handle, _: i32, _: i32, thread: u32, _: u32) {
    // This hook must not report any thread of the observing process.
    check(thread != MAIN.load(Acquire), OTHER_PROCESS);
    CHILD_EVENTS.fetch_add(1, AcqRel);
}
static MAIN: AtomicU32 = AtomicU32::new(0);
static CHILD: AtomicU32 = AtomicU32::new(0);

/// Observe the session like Chromium's occlusion tracker: a worker thread
/// without windows waits for input and recalculates only after an event.
unsafe extern "system" fn observe(_: *mut c_void) -> u32 {
    unsafe {
        for (first, last) in [(MARK, MARK), (3, 3), (0xa, 0xb), (0x16, 0x17), (0x8000, 0x8003), (0x800a, 0x800b)] {
            if SetWinEventHook(first, last, null_mut(), Some(log), 0, 0, 0).is_null() {
                // Without an observer every later check fails immediately.
                check(false, SETUP);
                READY.store(3, Release);
                return 1;
            }
        }
        READY.store(1, Release);
        let mut message = Message::new();
        let mut child: Handle = null_mut();
        while REACHED.load(Acquire) != STOP {
            if MsgWaitForMultipleObjectsEx(0, null(), 8000, 0x4ff, 0) == 0x102 {
                check(false, SETUP);
                return 1;
            }
            while PeekMessageW(&mut message, null_mut(), 0, 0, 1) != 0 {}
            let pid = CHILD.load(Acquire);
            if pid != 0 && child.is_null() {
                child = SetWinEventHook(0x8000, 0x8003, null_mut(), Some(from_child), pid, 0, 0);
                READY.store(2, Release);
            }
            let target = TARGET.load(Acquire);
            if target != 0 {
                VISIBLE.store(1 + u32::from(uncovered(target as Handle)), Release);
            }
        }
    }
    0
}
unsafe fn mark(step: u32) {
    unsafe {
        Sleep(30);
        NotifyWinEvent(MARK, GetDesktopWindow(), step as i32, 0);
        for _ in 0..1000 {
            if REACHED.load(Acquire) == step || READY.load(Acquire) == 3 {
                return;
            }
            Sleep(5);
        }
        check(false, SETUP);
    }
}
static STEP: AtomicU32 = AtomicU32::new(100);
/// Finish one action. Compare what the windows reported since the last one.
unsafe fn expect(bit: u32, expected: &[(Handle, &[u32])]) {
    unsafe {
        let step = STEP.fetch_add(1, Relaxed);
        mark(step);
        for &(window, codes) in expected {
            check(since(window).filter(|code| *code != FOREGROUND_EVENT).eq(codes.iter().copied()), bit);
        }
        START.store(COUNT.load(Acquire), Relaxed);
    }
}
static START: AtomicUsize = AtomicUsize::new(0);
fn since(window: Handle) -> impl Iterator<Item = u32> {
    (START.load(Relaxed)..COUNT.load(Acquire)).filter_map(move |index| {
        let seen = unsafe { LOG[index] };
        (seen.window == window as usize && seen.code != MARK).then_some(seen.code)
    })
}
/// Creation also reports EVENT_SYSTEM_FOREGROUND, which has its own check.
const FOREGROUND_EVENT: u32 = 3;

static TARGET: AtomicUsize = AtomicUsize::new(0);
static VISIBLE: AtomicU32 = AtomicU32::new(0);
struct Cover {
    target: Handle,
    left: [u32; 64],
}
fn inside(rect: &Rect, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}
/// Whether a sample of the window is on the virtual screen and not below an
/// opaque window. All other windows belong to different threads.
unsafe fn uncovered(target: Handle) -> bool {
    unsafe {
        let (x, y) = (GetSystemMetrics(76), GetSystemMetrics(77));
        let screen = Rect { left: x, top: y, right: x + GetSystemMetrics(78), bottom: y + GetSystemMetrics(79) };
        let mut rect = Rect::default();
        GetWindowRect(target, &mut rect);
        let mut cover = Cover { target, left: [0; 64] };
        for (index, sample) in cover.left.iter_mut().enumerate() {
            let x = rect.left + (rect.right - rect.left) * (index as i32 % 8) / 8;
            let y = rect.top + (rect.bottom - rect.top) * (index as i32 / 8) / 8;
            *sample = if inside(&screen, x, y) { (x as u32 & 0xffff) | (y as u32) << 16 } else { u32::MAX };
        }
        EnumWindows(cover_samples, (&raw mut cover) as isize);
        IsWindowVisible(target) != 0 && IsIconic(target) == 0 && cover.left.iter().any(|sample| *sample != u32::MAX)
    }
}
unsafe extern "system" fn cover_samples(window: Handle, cover: isize) -> i32 {
    unsafe {
        let cover = &mut *(cover as *mut Cover);
        if window == cover.target {
            return 0;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let mut rect = Rect::default();
        // Only this process's windows are predictable on a shared desktop.
        if pid == GetCurrentProcessId()
            && IsWindowVisible(window) != 0
            && IsIconic(window) == 0
            && GetWindowLongW(window, -16) as u32 & 0x1000_0000 != 0
            && GetWindowLongW(window, -20) as u32 & 0x0008_0020 == 0
            && GetWindowRect(window, &mut rect) != 0
        {
            for sample in &mut cover.left {
                if *sample != u32::MAX && inside(&rect, (*sample & 0xffff) as i32, (*sample >> 16) as i32) {
                    *sample = u32::MAX;
                }
            }
        }
        1
    }
}
unsafe fn settles(visible: bool) {
    for _ in 0..400 {
        if VISIBLE.load(Acquire) == 1 + u32::from(visible) {
            return;
        }
        if READY.load(Acquire) == 3 {
            break;
        }
        unsafe { Sleep(5) };
    }
    check(false, OCCLUSION);
}

fn class() -> [u16; 15] {
    b"DeadOS observed".map(u16::from)
}
unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe { DefWindowProcW(window, message, wp, lp) }
}
const QUIET: u32 = 0x0800_0088; // NOACTIVATE, TOOLWINDOW and TOPMOST
const POPUP: u32 = 0x8000_0000;
const VISIBLE_POPUP: u32 = 0x9000_0000;
unsafe fn create(extended: u32, style: u32, x: i32, y: i32, parent: Handle) -> Handle {
    let mut name = [0u16; 16];
    name[..15].copy_from_slice(&class());
    let window = unsafe {
        CreateWindowExW(extended, name.as_ptr(), name.as_ptr(), style, x, y, 160, 120, parent, null_mut(), GetModuleHandleW(null()), null())
    };
    check(!window.is_null(), SETUP);
    window
}
unsafe fn place(window: Handle, x: i32, y: i32) {
    check(unsafe { SetWindowPos(window, null_mut(), x, y, 160, 120, 0x14) } != 0, SETUP);
}
/// Windows adds WS_CLIPSIBLINGS to top-level windows.
unsafe fn foreign_queries(window: Handle, style: u32, bit: u32) {
    unsafe {
        SetLastError(0);
        check(GetWindowLongW(window, -16) as u32 & !0x0400_0000 == style, bit);
        check(GetWindowLongW(window, -20) as u32 == QUIET, bit);
        check(GetLastError() == 0, bit);
        let mut wide = [0u16; 32];
        check(GetClassNameW(window, wide.as_mut_ptr(), 32) == 15 && wide[..15] == class(), bit);
        let mut ansi = [0u8; 32];
        check(GetClassNameA(window, ansi.as_mut_ptr(), 32) == 15 && &ansi[..15] == b"DeadOS observed", bit);
        check(GetClassNameW(window, wide.as_mut_ptr(), 7) == 6 && wide[6] == 0, bit);
        check(IsWindowVisible(window) == i32::from(style & 0x1000_0000 != 0), bit);
        check(IsIconic(window) == i32::from(style & 0x2000_0000 != 0), bit);
        check(GetWindowRgnBox(window, &mut Rect::default()) == 0, bit);
        let (mut outer, mut client, mut origin) = (Rect::default(), Rect::default(), Point { x: 0, y: 0 });
        check(GetWindowRect(window, &mut outer) != 0 && GetClientRect(window, &mut client) != 0, bit);
        // A minimized window has the size and position of its icon.
        if style & 0x2000_0000 == 0 {
            check((outer.right - outer.left, outer.bottom - outer.top) == (160, 120), bit);
            check((client.left, client.top, client.right, client.bottom) == (0, 0, 160, 120), bit);
            check(ClientToScreen(window, &mut origin) != 0 && (origin.x, origin.y) == (outer.left, outer.top), bit);
        }
        for query in [GetWindowRect, GetClientRect] {
            let mut kept = Rect { left: 7, top: 7, right: 7, bottom: 7 };
            SetLastError(0);
            check(query(0x7fff_fff0 as Handle, &mut kept) == 0 && GetLastError() == 1400, bit);
            check((kept.left, kept.right) == (7, 7), bit);
        }
    }
}

static OWN: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn own(_: Handle, code: u32, _: Handle, _: i32, _: i32, _: u32, _: u32) {
    OWN.fetch_add(1, AcqRel);
    if code == 0x12 {
        unsafe { PostMessageW(null_mut(), 0x8002, 0, 0) };
    }
}
static WINDOW: AtomicUsize = AtomicUsize::new(0);
static STAGE: AtomicU32 = AtomicU32::new(0);
static FOREIGN_HOOK: AtomicUsize = AtomicUsize::new(0);
/// Delivery to a queue without windows, and queries of the main thread's.
unsafe extern "system" fn deliver(_: *mut c_void) -> u32 {
    unsafe {
        let mut message = Message::new();
        let hook = |first, last, flags| SetWinEventHook(first, last, null_mut(), Some(own), 0, 0, flags);
        let raise = |code| {
            OWN.store(0, Release);
            NotifyWinEvent(code, WINDOW.load(Acquire) as Handle, 5, 6);
            Sleep(40);
        };
        let mut peek = |first, last, flags| {
            let result = PeekMessageW(&mut message, null_mut(), first, last, flags);
            (result != 0).then_some(message.message)
        };
        peek(0, 0, 0);
        let first = hook(0x7001, 0x7001, 0);
        FOREIGN_HOOK.store(first as usize, Release);

        raise(0x7001);
        check(OWN.load(Acquire) == 0, STATUS);
        check(MsgWaitForMultipleObjectsEx(0, null(), 0, 0x8, 0) == 0x102, STATUS);
        check(MsgWaitForMultipleObjectsEx(0, null(), 1000, 0x4ff, 0) == 0, STATUS);
        check(MsgWaitForMultipleObjectsEx(0, null(), 0, 0x4ff, 0) == 0, STATUS);
        check(GetQueueStatus(0x4ff) & 0x0040_0040 == 0x0040_0040, STATUS);
        check(GetQueueStatus(0x4ff) & 0x0040_0040 == 0x0040_0000, STATUS);
        check(MsgWaitForMultipleObjectsEx(0, null(), 0, 0x4ff, 0) == 0x102, STATUS);
        check(MsgWaitForMultipleObjectsEx(0, null(), 0, 0x4ff, 4) == 0, STATUS);
        check(peek(0x7ff0, 0x7ff1, 0).is_none() && OWN.load(Acquire) == 1, STATUS);
        check(GetQueueStatus(0x4ff) & 0x0040_0000 == 0, STATUS);

        PostMessageW(null_mut(), 0x8001, 0, 0);
        raise(0x7001);
        check(peek(0, 0, 1) == Some(0x8001) && OWN.load(Acquire) == 0, ORDER);
        check(peek(0, 0, 1).is_none() && OWN.load(Acquire) == 1, ORDER);

        check(IsWinEventHookInstalled(0x7001) == 1, RELEASE);
        raise(0x7001);
        STAGE.store(1, Release);
        while STAGE.load(Acquire) != 2 {
            Sleep(5);
        }
        check(UnhookWinEvent(first) == 1, RELEASE);
        check(peek(0, 0, 1).is_none() && OWN.load(Acquire) == 0, RELEASE);
        SetLastError(0);
        check(failed_with(UnhookWinEvent(first) as usize, 6), UNHOOK_ERRORS);

        // The source is the main thread, which owns the window, and not the
        // caller. No filter selects the desktop window's system thread.
        let (caller, main, pid) = (GetCurrentThreadId(), MAIN.load(Acquire), GetCurrentProcessId());
        for (pid, thread, flags, window, desktop) in [
            (0, 0, 0, 1, 1), (0, 0, 1, 1, 1), (0, 0, 2, 0, 1), (0, 0, 3, 0, 1),
            (0, caller, 0, 0, 0), (0, main, 0, 1, 0), (pid, 0, 0, 1, 0), (pid, main, 1, 1, 0), (pid, 0, 2, 0, 0),
        ] {
            let hook = SetWinEventHook(0x7001, 0x7001, null_mut(), Some(own), pid, thread, flags);
            raise(0x7001);
            peek(0, 0, 1);
            check(!hook.is_null() && OWN.load(Acquire) == window, OWN_FILTERS);
            OWN.store(0, Release);
            NotifyWinEvent(0x7001, GetDesktopWindow(), 5, 6);
            Sleep(40);
            peek(0, 0, 1);
            check(OWN.load(Acquire) == desktop, OWN_FILTERS);
            UnhookWinEvent(hook);
        }
        // An event number equal to WM_QUIT must not end the message loop.
        let quit = hook(0x12, 0x12, 0);
        raise(0x12);
        let mut next = Message::new();
        check(GetMessageW(&mut next, null_mut(), 0, 0) == 1 && next.message == 0x8002, ORDER);
        check(OWN.load(Acquire) == 1, ORDER);
        UnhookWinEvent(quit);

        foreign_queries(WINDOW.load(Acquire) as Handle, VISIBLE_POPUP, FOREIGN_THREAD);
    }
    0
}

const CHILD_READY: u32 = 50;
/// The observed process, which ends without destroying its window.
unsafe fn child() -> ! {
    unsafe {
        let window = create(QUIET, VISIBLE_POPUP, 300, 40, null_mut());
        place(window, 320, 40);
        ShowWindow(window, 7);
        ShowWindow(window, 4);
        ShowWindow(window, 0);
        ShowWindow(window, 8);
        NotifyWinEvent(MARK, window, CHILD_READY as i32, 0);
        Sleep(10_000);
        ExitProcess(1)
    }
}
unsafe fn other_process() {
    unsafe {
        let mut image = [0u16; 512];
        GetModuleFileNameW(null_mut(), image.as_mut_ptr(), 512);
        let mut line = [b'#' as u16, 0];
        let mut info = ProcessInformation::new();
        const SUSPENDED: u32 = 4;
        if CreateProcessW(image.as_ptr(), line.as_mut_ptr(), null(), null(), 0, SUSPENDED, null(), null(), &StartupInfo::new(), &mut info) == 0 {
            return check(false, SETUP);
        }
        CHILD.store(info.process_id, Release);
        mark(49);
        for _ in 0..200 {
            if READY.load(Acquire) >= 2 {
                break;
            }
            Sleep(5);
        }
        START.store(COUNT.load(Acquire), Relaxed);
        ResumeThread(info.thread);
        for _ in 0..1000 {
            if REACHED.load(Acquire) == CHILD_READY || READY.load(Acquire) == 3 {
                break;
            }
            Sleep(5);
        }
        check(REACHED.load(Acquire) == CHILD_READY, SETUP);
        let end = COUNT.load(Acquire);
        let Some(ready) = (START.load(Relaxed)..end).map(|i| LOG[i]).find(|seen| seen.code == MARK && seen.object == CHILD_READY as i32) else {
            check(false, OTHER_PROCESS);
            TerminateProcess(info.process, 7);
            return;
        };
        let window = ready.window as Handle;
        check(ready.thread == GetWindowThreadProcessId(window, null_mut()), OTHER_PROCESS);
        check((START.load(Relaxed)..end).all(|i| LOG[i].window != ready.window || LOG[i].thread == ready.thread), OTHER_PROCESS);
        expect(OTHER_PROCESS, &[(window, &[0x8000, 0x8002, 0x800b, 0x800b, 0x16, 0x800b, 0x17, 0x8003, 0x8002])]);
        check(CHILD_EVENTS.load(Acquire) >= 4, OTHER_PROCESS);
        foreign_queries(window, VISIBLE_POPUP, FOREIGN_PROCESS);
        TerminateProcess(info.process, 7);
        WaitForSingleObject(info.process, 5000);
        Sleep(100);
        expect(TERMINATION, &[(window, &[0x8003, 0x8001])]);
        CloseHandle(info.process);
        CloseHandle(info.thread);
    }
}

unsafe fn argument_errors() {
    unsafe {
        let hook = |first, last, callback, thread, flags| {
            SetLastError(0);
            SetWinEventHook(first, last, null_mut(), callback, 0, thread, flags) as usize
        };
        check(failed_with(hook(5, 5, None, 0, 0), 1427), HOOK_ERRORS);
        check(failed_with(hook(5, 4, Some(own), 0, 0), 1426), HOOK_ERRORS);
        check(failed_with(hook(5, 5, Some(own), 0, 0x100), 1004), HOOK_ERRORS);
        check(failed_with(hook(5, 5, Some(own), 0, 4), 1428), HOOK_ERRORS);
        check(failed_with(hook(5, 5, Some(own), 0xffff_fff0, 0), 1444), HOOK_ERRORS);
        SetLastError(0);
        check(failed_with(UnhookWinEvent(null_mut()) as usize, 6), UNHOOK_ERRORS);

        let (width, height) = (GetSystemMetrics(78), GetSystemMetrics(79));
        check(GetSystemMetrics(76) <= 0 && GetSystemMetrics(77) <= 0, METRICS);
        check(GetSystemMetrics(76) + width >= GetSystemMetrics(0) && GetSystemMetrics(0) > 0, METRICS);
        check(GetSystemMetrics(77) + height >= GetSystemMetrics(1) && GetSystemMetrics(1) > 0, METRICS);
        check(GetSystemMetrics(80) >= 1 && GetSystemMetrics(81) == 1, METRICS);
        check(GetSystemMetricsForDpi(78, 192) == width && GetSystemMetricsForDpi(80, 192) == GetSystemMetrics(80), METRICS);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut name = [0u16; 16];
        name[..15].copy_from_slice(&class());
        RegisterClassW(&WndClassW {
            class_name: name.as_ptr(),
            instance: GetModuleHandleW(null()),
            procedure: Some(procedure),
            ..Default::default()
        });
        if *GetCommandLineW() == b'#' as u16 {
            child();
        }
        MAIN.store(GetCurrentThreadId(), Release);
        // The first window makes this the process's desktop thread.
        let window = create(QUIET, VISIBLE_POPUP, 40, 40, null_mut());
        WINDOW.store(window as usize, Release);
        argument_errors();
        let worker = CreateThread(null(), 0, Some(deliver), null_mut(), 0, null_mut());
        while STAGE.load(Acquire) != 1 {
            Sleep(5);
        }
        SetLastError(0);
        check(failed_with(UnhookWinEvent(FOREIGN_HOOK.load(Acquire) as Handle) as usize, 6), UNHOOK_ERRORS);
        STAGE.store(2, Release);
        check(WaitForSingleObject(worker, 8000) == 0, SETUP);

        let observer = CreateThread(null(), 0, Some(observe), null_mut(), 0, null_mut());
        while READY.load(Acquire) == 0 {
            Sleep(5);
        }
        let popup = create(QUIET, VISIBLE_POPUP, 60, 60, null_mut());
        expect(CREATION, &[(popup, &[0x8000, 0x8002])]);
        place(popup, 60, 60);
        expect(PLACEMENT, &[(popup, &[])]);
        place(popup, 70, 60);
        place(popup, 80, 60);
        expect(PLACEMENT, &[(popup, &[0x800b, 0x800b])]);
        ShowWindow(popup, 7);
        ShowWindow(popup, 7);
        expect(MINIMIZE, &[(popup, &[0x800b, 0x16])]);
        foreign_queries(popup, VISIBLE_POPUP | 0x2000_0000, MINIMIZE);
        ShowWindow(popup, 4);
        expect(MINIMIZE, &[(popup, &[0x800b, 0x17])]);
        check(IsIconic(popup) == 0, MINIMIZE);
        EnableWindow(popup, 0);
        EnableWindow(popup, 0);
        expect(ENABLE, &[(popup, &[0x800a])]);
        EnableWindow(popup, 1);
        expect(ENABLE, &[(popup, &[0x800a])]);
        ShowWindow(popup, 0);
        ShowWindow(popup, 0);
        expect(VISIBILITY, &[(popup, &[0x8003])]);
        place(popup, 90, 60);
        expect(VISIBILITY, &[(popup, &[0x800b])]);
        ShowWindow(popup, 8);
        ShowWindow(popup, 8);
        expect(VISIBILITY, &[(popup, &[0x8002])]);

        let button = create(0, 0x5000_0000, 5, 5, popup);
        expect(TREE, &[(button, &[0x8000, 0x8002])]);
        place(button, 9, 9);
        expect(TREE, &[(button, &[0x800b]), (popup, &[])]);
        let hidden = create(QUIET, POPUP, 40, 40, null_mut());
        let owned = create(QUIET, VISIBLE_POPUP, 40, 40, hidden);
        expect(TREE, &[]);
        DestroyWindow(hidden);
        expect(TREE, &[(owned, &[0x8003, 0x8001]), (hidden, &[0x8001])]);
        DestroyWindow(popup);
        expect(TREE, &[(button, &[]), (popup, &[0x8003, 0x8001])]);

        // Foreground permission depends on how this process was started.
        let main = create(0, 0x10cf_0000, 200, 200, null_mut());
        Sleep(50);
        let foreground = GetForegroundWindow() == main;
        mark(48);
        let order = |code| since(main).position(|seen| seen == code);
        check(order(0x8000) == Some(0) && order(0x8002).is_some(), FOREGROUND);
        // Windows can also report a window that was denied the foreground.
        let reported = order(FOREGROUND_EVENT);
        check(!foreground || reported.is_some(), FOREGROUND);
        check(reported.is_none_or(|at| Some(at) > order(0x8002)), FOREGROUND);
        // A maximized or minimized state survives SW_SHOWNA but not
        // SW_SHOWNOACTIVATE. Neither changes the foreground window.
        ShowWindow(main, 3);
        let before = GetForegroundWindow();
        ShowWindow(main, 0);
        let hidden = GetForegroundWindow();
        ShowWindow(main, 8);
        check(IsZoomed(main) != 0 && GetForegroundWindow() == hidden, SHOW_STATE);
        ShowWindow(main, 4);
        check(IsZoomed(main) == 0 && GetForegroundWindow() == hidden, SHOW_STATE);
        check((before == main) == foreground, SHOW_STATE);
        ShowWindow(main, 7);
        ShowWindow(main, 8);
        check(IsIconic(main) != 0, SHOW_STATE);
        SetWindowPos(main, null_mut(), 0, 0, 0, 0, 0x57);
        check(IsIconic(main) != 0, SHOW_STATE);
        ShowWindow(main, 4);
        check(IsIconic(main) == 0 && IsWindowVisible(main) != 0, SHOW_STATE);
        DestroyWindow(main);
        START.store(COUNT.load(Acquire), Relaxed);

        other_process();

        // The first window becomes covered and uncovered by a second one.
        TARGET.store(window as usize, Release);
        let cover = create(QUIET, VISIBLE_POPUP, 40, 40, null_mut());
        settles(false);
        place(cover, 240, 40);
        settles(true);
        place(cover, 40, 40);
        settles(false);
        ShowWindow(cover, 7);
        settles(true);
        ShowWindow(cover, 4);
        settles(false);
        ShowWindow(cover, 0);
        settles(true);
        ShowWindow(cover, 8);
        settles(false);
        DestroyWindow(cover);
        settles(true);
        TARGET.store(0, Release);

        mark(STOP);
        check(WaitForSingleObject(observer, 8000) == 0, SETUP);
        ExitProcess(FAILED.load(Acquire))
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(1 << 30 | 1 << 29) }
}
