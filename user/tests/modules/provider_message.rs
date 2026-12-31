//! An HWND_MESSAGE popup receives messages but is absent from desktop enumeration.
use super::{H, record, w};
#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn StretchDIBits(
        dc: H,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        data: *const u32,
        info: *const i32,
        usage: u32,
        rop: u32,
    ) -> i32;
    fn SetPixel(dc: H, x: i32, y: i32, value: u32) -> u32;
    fn GetPixel(dc: H, x: i32, y: i32) -> u32;
    fn CreateRectRgn(l: i32, t: i32, r: i32, b: i32) -> H;
}
#[link(name = "comctl32", kind = "raw-dylib")]
unsafe extern "system" {
    fn InitCommonControlsEx(info: *const u32) -> i32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(code: u32);
    fn GetModuleHandleW(name: *const u16) -> H;
}
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn IsWindowArranged(hwnd: H) -> i32;
    fn GetWindowDisplayAffinity(hwnd: H, out: *mut u32) -> i32;
    fn SetWindowDisplayAffinity(hwnd: H, value: u32) -> i32;
    fn GetLastInputInfo(info: *mut u32) -> i32;
    fn GetQueueStatus(mask: u32) -> u32;
    fn GetMessageTime() -> i32;
    fn GetMessageExtraInfo() -> isize;
    fn GetDoubleClickTime() -> u32;
    fn GetCaretBlinkTime() -> u32;
    fn GetDesktopWindow() -> H;
    fn SetWindowRgn(h: H, region: H, redraw: i32) -> i32;
    fn GetWindowRgnBox(h: H, rect: *mut i32) -> i32;
    fn GetDC(h: H) -> H;
    fn ValidateRect(h: H, rect: *const i32) -> i32;
    fn InvalidateRect(h: H, rect: *const i32, erase: i32) -> i32;
    fn BeginPaint(h: H, paint: *mut u64) -> H;
    fn EndPaint(h: H, paint: *const u64) -> i32;
    fn ReleaseDC(h: H, dc: H) -> i32;
    fn WindowFromDC(dc: H) -> H;
    fn GetParent(h: H) -> H;
    fn GetAncestor(h: H, flags: u32) -> H;
    fn GetWindow(h: H, cmd: u32) -> H;
    fn SetWindowPos(hwnd: H, after: H, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn GetWindowPlacement(hwnd: H, placement: *mut i32) -> i32;
    fn GetWindowRect(h: H, r: *mut i32) -> i32;
    fn UnregisterClassW(name: *const u16, instance: H) -> i32;
    fn UnregisterClassA(name: *const u8, instance: H) -> i32;
    fn GetClassLongPtrW(h: H, index: i32) -> H;
    fn RegisterClassExW(class: *const u64) -> u16;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: H,
        menu: H,
        instance: H,
        p: H,
    ) -> H;
    fn DefWindowProcW(h: H, m: u32, w: H, l: isize) -> isize;
    fn SendMessageW(h: H, m: u32, w: H, l: isize) -> isize;
    fn PostMessageW(h: H, m: u32, w: H, l: isize) -> i32;
    fn PeekMessageW(msg: *mut u64, h: H, min: u32, max: u32, remove: u32) -> i32;
    fn EnumWindows(cb: unsafe extern "system" fn(H, H) -> i32, p: H) -> i32;
    fn IsWindowVisible(h: H) -> i32;
    fn ShowWindow(h: H, cmd: i32) -> i32;
    fn DestroyWindow(h: H) -> i32;
    fn IsWindow(h: H) -> i32;
}
#[link(name = "dwmapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn DwmDefWindowProc(h: H, msg: u32, wp: H, lp: isize, out: *mut isize) -> i32;
    fn DwmGetWindowAttribute(h: H, attr: u32, out: *mut u32, size: u32) -> u32;
    fn DwmSetWindowAttribute(h: H, attr: u32, value: *const u32, size: u32) -> u32;
    fn DwmExtendFrameIntoClientArea(h: H, margins: *const i32) -> u32;
    fn DwmGetCompositionTimingInfo(h: H, info: *mut u32) -> u32;
}
static CREATION_PARENT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
unsafe extern "system" fn procedure(h: H, m: u32, w: H, l: isize) -> isize {
    if m == 0x81 {
        // CREATESTRUCTW begins with lpCreateParams, hInstance, hMenu and hwndParent.
        CREATION_PARENT.store(unsafe { (l as *const H).add(3).read() }, Ordering::Release);
    }
    if m == 0x3d && l as i32 == 42 {
        return unsafe { super::provider_window_store::on_request(h, w) };
    }
    if m == 0x8041 {
        return w as isize + l;
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}
static ENUMERATED: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn find_window(h: H, target: H) -> i32 {
    if h == target {
        ENUMERATED.store(h, Ordering::Release);
    }
    1
}
static WORKER_DC: AtomicUsize = AtomicUsize::new(0);
extern "system" fn enum_worker(hwnd: H) -> u32 {
    unsafe {
        let dc = GetDC(hwnd);
        if dc != 0 {
            let info = [40, 1, -1, 0x200001, 0, 0, 0, 0, 0, 0];
            let mut result = usize::from(WindowFromDC(dc) == hwnd);
            let pixel = 0x123456u32;
            if StretchDIBits(dc, 0, 0, 1, 1, 0, 0, 1, 1, &pixel, info.as_ptr(), 0, 0xcc0020) == 1 {
                result |= 2;
            }
            if ReleaseDC(hwnd, dc) != 0 && WindowFromDC(dc) == 0 {
                result |= 4;
            }
            WORKER_DC.store(result, Ordering::Release);
        }
        EnumWindows(find_window, hwnd) as u32
    }
}
unsafe extern "system" fn other(h: H, p: H) -> i32 {
    i32::from(h != p)
}
pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let name = w(b"DeadOS.MessageProbe\0");
        let instance = GetModuleHandleW(core::ptr::null());
        let class = [
            80u64,
            procedure as *const () as u64,
            0,
            instance as u64,
            0,
            0,
            0,
            0,
            name.as_ptr() as u64,
            0,
        ];
        let atom = RegisterClassExW(class.as_ptr());
        check!("message.register", atom != 0);
        let h = CreateWindowExW(
            0,
            name.as_ptr(),
            core::ptr::null(),
            0x80000000,
            0,
            0,
            0,
            0,
            H::MAX - 2,
            0,
            instance,
            0,
        );
        check!("message.create", h != 0 && IsWindow(h) != 0);
        if h != 0 {
            check!(
                "message.busy",
                UnregisterClassW(name.as_ptr(), instance) == 0 && super::GetLastError() == 1412
            );
            check!(
                "message.class",
                GetClassLongPtrW(h, -16) == instance
                    && GetClassLongPtrW(h, -24) == procedure as *const () as H
            );
            ShowWindow(h, 5);
            check!(
                "message.hidden",
                IsWindowVisible(h) == 0 && EnumWindows(other, h) != 0
            );
            check!("message.send", SendMessageW(h, 0x8041, 27, 6) == 33);
            let mut probe = [0u64; 6];
            let posted = PostMessageW(h, 0x8061, 81, 0) != 0;
            let worker = CreateThread(0, 0, message_worker, atom as H, 0, core::ptr::null_mut());
            let finished = worker != 0 && super::WaitForSingleObject(worker, 5000) == 0;
            if worker != 0 {
                super::CloseHandle(worker);
            }
            let second = SECONDARY.load(Ordering::Acquire);
            check!(
                "message.worker",
                finished && second != 0 && RESULT.load(Ordering::Acquire) == 3
            );
            check!(
                "message.isolation",
                posted
                    && PeekMessageW(probe.as_mut_ptr(), 0, 0x8061, 0x8061, 1) != 0
                    && probe[0] == h as u64
                    && probe[2] == 81
            );
            check!(
                "message.retire",
                second != 0 && IsWindow(second) == 0 && IsWindow(h) != 0
            );
            let mut msg = [0u64; 6];
            check!(
                "message.post",
                PostMessageW(h, 0x8041, 73, 4) != 0
                    && PeekMessageW(msg.as_mut_ptr(), h, 0x8041, 0x8041, 1) != 0
                    && msg[0] == h as u64
                    && msg[1] as u32 == 0x8041
                    && msg[2] == 73
                    && msg[3] == 4
            );
            let mut last = [4, 777];
            check!(
                "input.size",
                GetLastInputInfo(last.as_mut_ptr()) == 0
                    && super::GetLastError() == 87
                    && last[1] == 777
            );
            last[0] = 8;
            check!(
                "input.last",
                GetLastInputInfo(last.as_mut_ptr()) != 0 && last[0] == 8
            );
            check!(
                "queue.flags",
                GetQueueStatus(u32::MAX) == 0 && super::GetLastError() == 1004
            );
            check!("message.time", GetMessageTime() as u32 == msg[4] as u32);
            check!("message.extra", GetMessageExtraInfo() == 0);
            check!("message.blink", GetCaretBlinkTime() != 0);
            check!("message.double", (1..=5000).contains(&GetDoubleClickTime()));
            GetQueueStatus(0x108);
            check!(
                "queue.new",
                PostMessageW(h, 0x8041, 21, 0) != 0 && GetQueueStatus(8) == 0x80008
            );
            check!("queue.mask", GetQueueStatus(0x108) == 0x1080100);
            check!(
                "queue.seen",
                GetQueueStatus(0x108) == 0x1080000
                    && PeekMessageW(msg.as_mut_ptr(), h, 0x8041, 0x8041, 1) != 0
                    && msg[2] == 21
            );
            let icc = [8u32, 255];
            check!(
                "icc.register",
                InitCommonControlsEx(icc.as_ptr()) != 0 && InitCommonControlsEx(icc.as_ptr()) != 0
            );
            let create = |cls: *const u16| {
                CreateWindowExW(
                    0,
                    cls,
                    core::ptr::null(),
                    0x40000000,
                    0,
                    0,
                    96,
                    24,
                    h,
                    0,
                    instance,
                    0,
                )
            };
            let progress = create(w(b"msctls_progress32\0").as_ptr());
            check!(
                "icc.progress",
                progress != 0
                    && SendMessageW(progress, 0x402, 32, 0) == 0
                    && SendMessageW(progress, 0x408, 0, 0) == 32
            );
            check!(
                "icc.step",
                SendMessageW(progress, 0x404, 4, 0) == 10
                    && SendMessageW(progress, 0x405, 0, 0) == 32
                    && SendMessageW(progress, 0x408, 0, 0) == 36
            );
            check!(
                "icc.clip",
                SendMessageW(progress, 0x402, 150, 0) == 36
                    && SendMessageW(progress, 0x408, 0, 0) == 100
            );
            let spin = create(w(b"msctls_updown32\0").as_ptr());
            SendMessageW(spin, 0x46f, 0, 9);
            SendMessageW(spin, 0x471, 0, 7);
            check!(
                "icc.spin",
                spin != 0 && SendMessageW(spin, 0x472, 0, 0) == 7
            );
            let track = create(w(b"msctls_trackbar32\0").as_ptr());
            SendMessageW(track, 0x406, 1, 50 << 16);
            SendMessageW(track, 0x405, 1, 75);
            check!(
                "icc.track",
                track != 0 && SendMessageW(track, 0x400, 0, 0) == 50
            );
            let hotkey = create(w(b"msctls_hotkey32\0").as_ptr());
            SendMessageW(hotkey, 0x401, 0x241, 0);
            check!(
                "icc.hotkey",
                hotkey != 0 && SendMessageW(hotkey, 0x402, 0, 0) == 0x241
            );
            let mut ok = true;
            for child in [progress, spin, track, hotkey] {
                ok &= DestroyWindow(child) != 0 && IsWindow(child) == 0;
            }
            check!("icc.destroy", ok);
            check!("message.destroy", DestroyWindow(h) != 0 && IsWindow(h) == 0);
        }
        let own_name = w(b"DeadOS.PrivateDC.Test\0");
        let mut own_class = class;
        own_class[0] |= 0x20u64 << 32;
        own_class[8] = own_name.as_ptr() as u64;
        let own = RegisterClassExW(own_class.as_ptr());
        check!("own.register", own != 0);
        if own != 0 {
            let worker = CreateThread(0, 0, hidden_worker, own as H, 0, core::ptr::null_mut());
            let finished = worker != 0 && super::WaitForSingleObject(worker, 5000) == 0;
            if worker != 0 {
                super::CloseHandle(worker);
            }
            check!(
                "own.worker",
                finished && HIDDEN.load(Ordering::Acquire) == 3
            );
            let make = || {
                CreateWindowExW(
                    0,
                    own_name.as_ptr(),
                    core::ptr::null(),
                    0x80000000,
                    0,
                    0,
                    80,
                    60,
                    0,
                    0,
                    instance,
                    0,
                )
            };
            let one = make();
            let two = make();
            check!("own.windows", one != 0 && two != 0 && one != two);
            if one != 0 && two != 0 {
                let dc = GetDC(one);
                let other = GetDC(two);
                check!(
                    "own.distinct",
                    dc != 0 && other != 0 && dc != other && WindowFromDC(dc) == one
                );
                check!(
                    "own.retain",
                    ReleaseDC(one, dc) != 0 && WindowFromDC(dc) == one && GetDC(one) == dc
                );
                let mut paint = [0u64; 10];
                check!(
                    "own.paint",
                    BeginPaint(one, paint.as_mut_ptr()) == dc
                        && EndPaint(one, paint.as_ptr()) != 0
                        && WindowFromDC(dc) == one
                );
                ShowWindow(one, 4);
                let patch = [0i32, 0, 8, 8];
                check!(
                    "own.partial",
                    ValidateRect(one, core::ptr::null()) != 0
                        && InvalidateRect(one, patch.as_ptr(), 0) != 0
                        && BeginPaint(one, paint.as_mut_ptr()) == dc
                        && EndPaint(one, paint.as_ptr()) != 0
                );
                check!(
                    "own.after",
                    GetDC(one) == dc
                        && SetPixel(dc, 22, 22, 0x321456) == 0x321456
                        && GetPixel(dc, 22, 22) == 0x321456
                        && ReleaseDC(one, dc) != 0
                );
                check!(
                    "own.destroy",
                    DestroyWindow(one) != 0
                        && WindowFromDC(dc) == 0
                        && WindowFromDC(other) == two
                        && DestroyWindow(two) != 0
                );
            }
            check!(
                "own.unregister",
                UnregisterClassW(own_name.as_ptr(), instance) != 0
            );
        }
        let default = i32::MIN;
        let normal = CreateWindowExW(
            0,
            name.as_ptr(),
            core::ptr::null(),
            0x020f0000,
            default,
            default,
            default,
            default,
            0,
            0,
            instance,
            0,
        );
        let mut r = [0i32; 4];
        check!(
            "default.normal",
            normal != 0
                && GetWindowRect(normal, r.as_mut_ptr()) != 0
                && r[0] != default
                && r[1] != default
                && r[2] > r[0]
                && r[3] > r[1]
                && IsWindowVisible(normal) == 0
        );
        let mut refreshed = [0i32; 4];
        check!(
            "place.frame",
            SetWindowPos(normal, 0, 0, 0, 0, 0, 0x737) != 0
                && GetWindowRect(normal, refreshed.as_mut_ptr()) != 0
                && refreshed == r
        );
        let mut placement = [0i32; 11];
        check!(
            "place.query",
            GetWindowPlacement(normal, placement.as_mut_ptr()) != 0
                && placement[..7] == [44, 0, 1, -1, -1, -1, -1]
                && placement[7..] == r
        );
        let saved = placement;
        check!(
            "place.invalid",
            GetWindowPlacement(0, placement.as_mut_ptr()) == 0
                && super::GetLastError() == 1400
                && saved == placement
        );
        let mut result = 123isize;
        record(
            "dwm.unhandled",
            DwmDefWindowProc(normal, 0, 0, 0, &mut result) as u32,
        );
        let mut frame = [0u32; 4];
        record(
            "dwm.cloak",
            DwmGetWindowAttribute(normal, 14, frame.as_mut_ptr(), 4),
        );
        record("dwm.state", frame[0]);
        record(
            "dwm.bounds",
            DwmGetWindowAttribute(normal, 9, frame.as_mut_ptr(), 16),
        );
        record(
            "dwm.short",
            DwmGetWindowAttribute(normal, 9, frame.as_mut_ptr(), 4),
        );
        record(
            "dwm.invalid",
            DwmGetWindowAttribute(0, 14, frame.as_mut_ptr(), 4),
        );
        record("dwm.readonly", DwmSetWindowAttribute(normal, 14, &0, 4));
        record(
            "dwm.reset",
            DwmExtendFrameIntoClientArea(normal, [0; 4].as_ptr()),
        );
        let mut timing = [0; 73];
        timing[0] = 292;
        record(
            "dwm.timing",
            DwmGetCompositionTimingInfo(normal, timing.as_mut_ptr()),
        );
        SetLastError(4242);
        record("snap.normal", IsWindowArranged(normal) as u32);
        record("snap.last", super::GetLastError());
        SetLastError(4242);
        record("snap.invalid", IsWindowArranged(0) as u32);
        record("snap.error", super::GetLastError());
        let mut affinity = u32::MAX;
        record(
            "affinity.default",
            GetWindowDisplayAffinity(normal, &mut affinity) as u32,
        );
        record("affinity.value", affinity);
        record("affinity.none", SetWindowDisplayAffinity(normal, 0) as u32);
        record(
            "affinity.invalid",
            GetWindowDisplayAffinity(0, &mut affinity) as u32,
        );
        record("affinity.error", super::GetLastError());
        failures += super::provider_window_store::test(normal);
        failures += event_test(normal);
        let worker = CreateThread(0, 0, enum_worker, normal, 0, core::ptr::null_mut());
        let done = worker != 0 && super::WaitForSingleObject(worker, 5000) == 0;
        if worker != 0 {
            super::CloseHandle(worker);
        }
        check!(
            "enum.worker",
            done && normal != 0 && ENUMERATED.load(Ordering::Acquire) == normal
        );
        let dc_result = WORKER_DC.load(Ordering::Acquire);
        check!("dc.worker.acquire", done && dc_result & 1 != 0);
        check!("dc.worker.stretch", done && dc_result & 2 != 0);
        check!("dc.worker.release", done && dc_result & 4 != 0);
        let mut bounds = [42i32; 4];
        check!(
            "box.none",
            GetWindowRgnBox(normal, bounds.as_mut_ptr()) == 0
        );
        let region = CreateRectRgn(3, 5, 50, 45);
        check!(
            "box.set",
            region != 0
                && SetWindowRgn(normal, region, 0) != 0
                && GetWindowRgnBox(normal, bounds.as_mut_ptr()) == 2
                && bounds == [3, 5, 50, 45]
        );
        check!(
            "box.reset",
            SetWindowRgn(normal, 0, 0) != 0 && GetWindowRgnBox(normal, bounds.as_mut_ptr()) == 0
        );
        let dc = GetDC(normal);
        check!("dc.window", dc != 0 && WindowFromDC(dc) == normal);
        check!(
            "dc.release.window",
            ReleaseDC(normal, dc) != 0 && WindowFromDC(dc) == 0
        );
        let screen = GetDC(0);
        check!(
            "dc.desktop",
            screen != 0 && WindowFromDC(screen) == GetDesktopWindow()
        );
        check!(
            "dc.release.screen",
            ReleaseDC(0, screen) != 0 && WindowFromDC(screen) == 0
        );
        check!("default.cleanup", DestroyWindow(normal) != 0);
        SetLastError(4242);
        record("snap.stale", IsWindowArranged(normal) as u32);
        record("snap.retired", super::GetLastError());
        let desktop = GetDesktopWindow();
        let hidden = CreateWindowExW(
            0,
            name.as_ptr(),
            core::ptr::null(),
            0x80000000,
            0,
            0,
            0,
            0,
            desktop,
            0,
            instance,
            0,
        );
        check!("desktop.popup", hidden != 0 && desktop != 0);
        check!(
            "desktop.owner",
            hidden != 0 && GetParent(hidden) == 0 && GetWindow(hidden, 4) == 0
        );
        check!(
            "desktop.parent",
            hidden != 0 && GetAncestor(hidden, 1) == desktop
        );
        record(
            "desktop.creation",
            u32::from(CREATION_PARENT.load(Ordering::Acquire) == desktop),
        );
        ShowWindow(hidden, 4);
        check!(
            "place.hide",
            IsWindowVisible(hidden) != 0
                && SetWindowPos(hidden, 0, 0, 0, 0, 0, 0x297) != 0
                && IsWindowVisible(hidden) == 0
                && SetWindowPos(hidden, 0, 0, 0, 0, 0, 0x297) != 0
        );
        check!("desktop.cleanup", DestroyWindow(hidden) != 0);
        let popup = CreateWindowExW(
            0,
            name.as_ptr(),
            core::ptr::null(),
            0x80000000,
            default,
            77,
            default,
            55,
            0,
            0,
            instance,
            0,
        );
        check!(
            "default.popup",
            popup != 0 && GetWindowRect(popup, r.as_mut_ptr()) != 0 && r == [0, 0, 0, 0]
        );
        check!("default.release", DestroyWindow(popup) != 0);
        check!(
            "message.unregister",
            UnregisterClassW(atom as *const u16, instance) != 0
        );
        check!(
            "message.stale",
            UnregisterClassW(name.as_ptr(), instance) == 0 && super::GetLastError() == 1411
        );
        check!(
            "message.reuse",
            RegisterClassExW(class.as_ptr()) != 0
                && UnregisterClassA(b"DeadOS.MessageProbe\0".as_ptr(), instance) != 0
        );
    }
    failures
}

type EventCallback = unsafe extern "system" fn(H, u32, H, i32, i32, u32, u32);
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetWinEventHook(
        first: u32,
        last: u32,
        module: H,
        callback: EventCallback,
        pid: u32,
        tid: u32,
        flags: u32,
    ) -> H;
    fn NotifyWinEvent(code: u32, hwnd: H, object: i32, child: i32);
    fn UnhookWinEvent(hook: H) -> i32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
    fn Sleep(ms: u32);
}
use core::sync::atomic::{AtomicUsize, Ordering};
static NOTIFIED: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn event_callback(
    _: H,
    code: u32,
    hwnd: H,
    object: i32,
    child: i32,
    tid: u32,
    _: u32,
) {
    if code == 0x800c && object == -4 && child == 0 && tid == unsafe { GetCurrentThreadId() } {
        NOTIFIED.store(hwnd, Ordering::Release);
    } else {
        NOTIFIED.store(H::MAX, Ordering::Release);
    }
}
unsafe fn event_test(hwnd: H) -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let hook = SetWinEventHook(
            0x800c,
            0x800c,
            0,
            event_callback,
            GetCurrentProcessId(),
            GetCurrentThreadId(),
            0,
        );
        check!("winevent.attach", hook != 0);
        let mut msg = [0u64; 6];
        // Out-of-context callbacks wait for a message retrieval; the
        // notifying call itself never runs them.
        NotifyWinEvent(0x800c, hwnd, -4, 0);
        check!("winevent.pending", NOTIFIED.load(Ordering::Acquire) == 0);
        for _ in 0..64 {
            Sleep(5);
            PeekMessageW(msg.as_mut_ptr(), 0, 0, 0, 1);
            if NOTIFIED.load(Ordering::Acquire) != 0 {
                break;
            }
        }
        record(
            "winevent.any",
            (NOTIFIED.load(Ordering::Acquire) != 0) as u32,
        );
        check!(
            "winevent.callback",
            NOTIFIED.swap(0, Ordering::AcqRel) == hwnd
        );
        check!("winevent.release", UnhookWinEvent(hook) != 0);
        NotifyWinEvent(0x800c, hwnd, -4, 0);
        PeekMessageW(msg.as_mut_ptr(), 0, 0, 0, 1);
        check!("winevent.removed", NOTIFIED.load(Ordering::Acquire) == 0);
    }
    failures
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(
        sa: H,
        size: H,
        start: extern "system" fn(H) -> u32,
        arg: H,
        flags: u32,
        id: *mut u32,
    ) -> H;
}
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetWindowThreadProcessId(hwnd: H, pid: *mut u32) -> u32;
}
static HIDDEN: AtomicUsize = AtomicUsize::new(0);
extern "system" fn hidden_worker(atom: H) -> u32 {
    unsafe {
        let instance = GetModuleHandleW(core::ptr::null());
        let h = CreateWindowExW(
            0,
            atom as *const u16,
            core::ptr::null(),
            0xcf0000,
            0,
            0,
            180,
            120,
            0,
            0,
            instance,
            0,
        );
        if h == 0 {
            return 1;
        }
        let mut pid = 0;
        let mut rect = [0; 4];
        let mut result = usize::from(
            GetWindowThreadProcessId(h, &mut pid) == GetCurrentThreadId()
                && pid == GetCurrentProcessId()
                && IsWindowVisible(h) == 0
                && GetWindowRect(h, rect.as_mut_ptr()) != 0,
        );
        let dc = GetDC(h);
        if dc != 0
            && WindowFromDC(dc) == h
            && ReleaseDC(h, dc) != 0
            && DestroyWindow(h) != 0
            && WindowFromDC(dc) == 0
        {
            result |= 2;
        }
        HIDDEN.store(result, Ordering::Release);
    }
    0
}
static SECONDARY: AtomicUsize = AtomicUsize::new(0);
static RESULT: AtomicUsize = AtomicUsize::new(0);
extern "system" fn message_worker(atom: H) -> u32 {
    unsafe {
        let instance = GetModuleHandleW(core::ptr::null());
        let h = CreateWindowExW(
            0,
            atom as *const u16,
            core::ptr::null(),
            0x80000000,
            0,
            0,
            0,
            0,
            H::MAX - 2,
            0,
            instance,
            0,
        );
        SECONDARY.store(h, Ordering::Release);
        if h == 0 {
            return 1;
        }
        let mut msg = [0u64; 6];
        let mut pid = 0;
        let mut result = usize::from(
            GetWindowThreadProcessId(h, &mut pid) == GetCurrentThreadId()
                && pid == GetCurrentProcessId(),
        );
        let posted = PostMessageW(h, 0x8061, 25, 0) != 0;
        let received = PeekMessageW(msg.as_mut_ptr(), 0, 0x8061, 0x8061, 1) != 0;
        if posted && received && msg[0] == h as u64 && msg[2] == 25 {
            result |= 2;
        }
        RESULT.store(result, Ordering::Release);
        // Normal thread exit must retire any remaining HWND.
        0
    }
}
