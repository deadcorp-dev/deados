//! Same checks on Windows and DeadOS. No browser installation required.
use super::{RtlFreeUnicodeString, Wide, check};
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::*;
#[path = "face.rs"]
mod face;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateNamedPipeA(
        name: *const u8,
        flags: u32,
        mode: u32,
        max: u32,
        out: u32,
        input: u32,
        timeout: u32,
        security: *const c_void,
    ) -> Handle;
    fn ConnectNamedPipe(h: Handle, ov: *mut Overlapped) -> i32;
    fn GetOverlappedResultEx(
        h: Handle,
        ov: *mut Overlapped,
        n: *mut u32,
        timeout: u32,
        alert: i32,
    ) -> i32;
    fn CancelIoEx(h: Handle, ov: *mut Overlapped) -> i32;
    fn GetProcessIdOfThread(thread: Handle) -> u32;
    fn GetSystemWindowsDirectoryW(out: *mut u16, count: u32) -> u32;
    fn K32GetProcessImageFileNameW(process: Handle, out: *mut u16, count: u32) -> u32;
    fn GetSystemCpuSetInformation(
        out: *mut u32,
        bytes: u32,
        required: *mut u32,
        process: Handle,
        flags: u32,
    ) -> i32;
    fn QueueUserWorkItem(
        f: unsafe extern "system" fn(*mut c_void) -> u32,
        context: *mut c_void,
        flags: u32,
    ) -> i32;
    fn TrySubmitThreadpoolCallback(
        f: unsafe extern "system" fn(*mut c_void, *mut c_void),
        context: *mut c_void,
        env: *const c_void,
    ) -> i32;
}
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpenProcessToken(h: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        buffer: *mut c_void,
        len: u32,
        returned: *mut u32,
    ) -> i32;
    fn IsValidSid(sid: *const u8) -> i32;
    fn GetLengthSid(sid: *const u8) -> u32;
    fn CopySid(capacity: u32, dst: *mut u8, src: *const u8) -> i32;
    fn AllocateLocallyUniqueId(out: *mut u64) -> i32;
}
#[link(name = "propsys", kind = "raw-dylib")]
unsafe extern "system" {
    fn PropVariantToString(v: *const oleaut32::Variant, out: *mut u16, cap: u32) -> i32;
}
#[link(name = "api-ms-win-core-path-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    fn PathCchCanonicalize(out: *mut u16, cap: usize, input: *const u16) -> i32;
}
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAddGrowableFunctionTable(
        out: *mut usize,
        entries: *mut RuntimeFunction,
        count: u32,
        capacity: u32,
        base: u64,
        end: u64,
    ) -> u32;
    fn RtlDeleteGrowableFunctionTable(key: usize);
    fn RtlDosPathNameToNtPathName_U_WithStatus(
        name: *const u16,
        out: *mut Wide,
        leaf: *mut *mut u16,
        relative: *mut c_void,
    ) -> i32;
}
unsafe extern "system" fn work(arg: *mut c_void) -> u32 {
    unsafe { SetEvent(arg as Handle) };
    0
}
unsafe extern "system" fn simple(instance: *mut c_void, arg: *mut c_void) {
    if !instance.is_null() {
        unsafe { SetEvent(arg as Handle) };
    }
}

// The entry covers a larger interval than the lookup window.
unsafe fn table_range() {
    unsafe {
        let p = VirtualAlloc(null_mut(), 0x3000, 0x3000, 4);
        check(!p.is_null(), 63);
        let base = p as u64;
        let mut key = 0;
        let mut entry = RuntimeFunction {
            begin: 0x1000,
            end: 0x3000,
            unwind: 0x40,
        };
        let item = &raw mut entry;
        check(
            RtlAddGrowableFunctionTable(&mut key, item, 1, 1, base, base + 0x2000) == 0 && key != 0,
            64,
        );
        let mut found = 0;
        check(
            ntdll::RtlLookupFunctionEntry(base + 0x1fff, &mut found, null_mut()) == item
                && found == base,
            65,
        );
        check(
            ntdll::RtlLookupFunctionEntry(base + 0x2000, &mut found, null_mut()).is_null(),
            66,
        );
        RtlDeleteGrowableFunctionTable(key);
        check(
            ntdll::RtlLookupFunctionEntry(base + 0x1000, &mut found, null_mut()).is_null(),
            67,
        );
        check(VirtualFree(p, 0, 0x8000) != 0, 68);
    }
}

#[link(name = "imm32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ImmGetDescriptionW(layout: Handle, out: *mut u16, count: u32) -> u32;
}

unsafe fn pipe_wait() {
    unsafe {
        let h = CreateNamedPipeA(
            c"\\\\.\\pipe\\DeadOSNativeStartupWait".as_ptr().cast(),
            0x40000003,
            0,
            1,
            1024,
            1024,
            0,
            null(),
        );
        check(h as usize != usize::MAX, 69);
        let mut ov = Overlapped::default();
        ov.event = CreateEventW(null(), 1, 0, null());
        check(!ov.event.is_null(), 70);
        check(
            ConnectNamedPipe(h, &mut ov) == 0 && GetLastError() == 997,
            71,
        );
        let mut n = 0;
        check(
            GetOverlappedResultEx(h, &mut ov, &mut n, 0, 0) == 0 && GetLastError() == 996,
            72,
        );
        check(
            GetOverlappedResultEx(h, &mut ov, &mut n, 10, 1) == 0 && GetLastError() == 258,
            73,
        );
        check(CancelIoEx(h, &mut ov) != 0, 74);
        check(
            GetOverlappedResultEx(h, &mut ov, &mut n, 5000, 0) == 0 && GetLastError() == 995,
            75,
        );
        check(CloseHandle(ov.event) != 0 && CloseHandle(h) != 0, 76);
        let mut text = [99u16; 16];
        check(
            ImmGetDescriptionW(0x04090409usize as Handle, text.as_mut_ptr(), 16) == 0
                && text[0] == 99,
            77,
        );
    }
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetClassWord(hwnd: Handle, index: i32) -> u16;
    fn GetClassLongPtrW(hwnd: Handle, index: i32) -> usize;
    fn SetClassLongPtrW(hwnd: Handle, index: i32, v: isize) -> usize;
    fn UnregisterClassW(name: *const u16, instance: Handle) -> i32;
    fn IsGUIThread(convert: i32) -> i32;
    fn InSendMessageEx(reserved: *const c_void) -> u32;
}
#[repr(C)]
struct GuiThreadInfo {
    size: u32,
    flags: u32,
    active: Handle,
    focus: Handle,
    capture: Handle,
    menu: Handle,
    moving: Handle,
    caret: Handle,
    bounds: [i32; 4],
}
const _: () = assert!(size_of::<GuiThreadInfo>() == 72);

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetGUIThreadInfo(id: u32, info: *mut GuiThreadInfo) -> i32;
    fn CreateCaret(w: Handle, bitmap: Handle, width: i32, height: i32) -> i32;
    fn SetCaretPos(x: i32, y: i32) -> i32;
    fn DestroyCaret() -> i32;
}

unsafe fn gui_info(w: Handle) {
    unsafe {
        let id = GetCurrentThreadId();
        let mut info: GuiThreadInfo = core::mem::zeroed();
        info.flags = 123;
        check(
            GetGUIThreadInfo(id, &mut info) == 0 && GetLastError() == 87 && info.flags == 123,
            101,
        );
        info.size = size_of::<GuiThreadInfo>() as u32;
        check(
            GetGUIThreadInfo(id, &mut info) != 0
                && info.active == GetActiveWindow()
                && info.focus == GetFocus()
                && info.capture == GetCapture()
                && info.caret.is_null(),
            102,
        );
        check(
            CreateCaret(w, null_mut(), 2, 6) != 0 && SetCaretPos(3, 5) != 0,
            103,
        );
        check(
            GetGUIThreadInfo(id, &mut info) != 0
                && info.caret == w
                && info.bounds == [3, 5, 5, 11]
                && info.flags & 1 == 0,
            104,
        );
        check(
            DestroyCaret() != 0 && GetGUIThreadInfo(id, &mut info) != 0 && info.caret.is_null(),
            105,
        );
        check(
            GetGUIThreadInfo(id, null_mut()) == 0 && GetLastError() == 998,
            106,
        );
    }
}

#[link(name = "wininet", kind = "raw-dylib")]
unsafe extern "system" {
    fn InternetQueryOptionW(
        handle: Handle,
        option: u32,
        buffer: *mut c_void,
        bytes: *mut u32,
    ) -> i32;
    fn InternetGetConnectedState(flags: *mut u32, reserved: u32) -> i32;
    fn InternetGetConnectedStateExW(
        flags: *mut u32,
        name: *mut u16,
        count: u32,
        reserved: u32,
    ) -> i32;
}
unsafe fn connectivity() {
    unsafe {
        let mut flags = u32::MAX;
        let mut name = [123u16; 4];
        check(
            InternetGetConnectedStateExW(&mut flags, name.as_mut_ptr(), 3, 1) == 0
                && GetLastError() == 87
                && flags == 0
                && name == [0, 123, 123, 123],
            107,
        );
        let connected = InternetGetConnectedStateExW(&mut flags, name.as_mut_ptr(), 3, 0);
        check(
            if connected != 0 {
                flags & 2 != 0 && name == [76, 65, 0, 123]
            } else {
                flags == 0 && name[0] == 0 && name[3] == 123 && GetLastError() == 0
            },
            108,
        );
        let mut basic = u32::MAX;
        check(
            InternetGetConnectedState(&mut basic, 0) == connected && basic == flags,
            109,
        );
        check(
            InternetGetConnectedStateExW(null_mut(), null_mut(), 0, 0) == connected,
            110,
        );
        let mut bytes = 0;
        check(
            InternetQueryOptionW(null_mut(), 50, null_mut(), &mut bytes) == 0
                && GetLastError() == 122
                && bytes == 4,
            111,
        );
        let mut state = [123u32; 2];
        bytes = 8;
        check(
            InternetQueryOptionW(null_mut(), 50, state.as_mut_ptr().cast(), &mut bytes) != 0
                && bytes == 4
                && state == [if connected != 0 { 1 } else { 2 }, 123],
            112,
        );
        let mut proxy = [usize::MAX; 4];
        bytes = 23;
        check(
            InternetQueryOptionW(null_mut(), 38, proxy.as_mut_ptr().cast(), &mut bytes) == 0
                && GetLastError() == 122
                && bytes == 24
                && proxy == [0, 0, 0xff00_0000_0000_0000, usize::MAX],
            113,
        );
        check(
            InternetQueryOptionW(null_mut(), 38, proxy.as_mut_ptr().cast(), &mut bytes) != 0
                && bytes == 24
                && proxy == [1, 0, 0, usize::MAX],
            114,
        );
        check(
            InternetQueryOptionW(null_mut(), 9999, state.as_mut_ptr().cast(), &mut bytes) == 0
                && GetLastError() == 12009
                && bytes == 0,
            115,
        );
    }
}

#[repr(C)]
struct Position {
    window: Handle,
    after: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
}
const _: () = assert!(size_of::<Position>() == 40);

static mut NOTICES: u32 = 0;
unsafe extern "system" fn observe(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == 0x47 && lp != 0 {
            let pos = &*(lp as *const Position);
            let mut r = Rect::default();
            if pos.window == w
                && GetWindowRect(w, &mut r) != 0
                && pos.flags & 1 == 0
                && (pos.x, pos.y, pos.width, pos.height)
                    == (r.left, r.top, r.right - r.left, r.bottom - r.top)
            {
                NOTICES |= 1;
                if pos.flags & 0x40 != 0 {
                    NOTICES |= 2;
                }
            }
        }
        if msg == 5 {
            let mut r = Rect::default();
            if GetClientRect(w, &mut r) != 0
                && lp as u32 == (r.right as u32 | ((r.bottom as u32) << 16))
            {
                if wp == 2 {
                    NOTICES |= 4;
                }
                if wp == 0 {
                    NOTICES |= 8;
                }
            }
        }
        DefWindowProcW(w, msg, wp, lp)
    }
}
unsafe fn maximize(w: Handle) {
    unsafe {
        NOTICES = 0;
        ShowWindow(w, 3);
        check(NOTICES & 7 == 7 && IsZoomed(w) != 0, 120);
        NOTICES = 0;
        ShowWindow(w, 9);
        check(NOTICES & 9 == 9 && IsZoomed(w) == 0, 121);
        ShowWindow(w, 0);
    }
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetKeyboardState(state: *const u8) -> i32;
}

// Exercise translation on a private window, without sending host input.
unsafe fn translation(w: Handle) {
    unsafe {
        let mut saved = [0; 256];
        check(GetKeyboardState(saved.as_mut_ptr()) != 0, 140);
        let mut state = [0u8; 256];
        let mut key = Message::new();
        key.window = w;
        key.message = WM_KEYDOWN;
        key.wparam = b'L' as usize;
        key.lparam = 0x260001;
        let mut out = Message::new();
        for (modifier, expected) in [(0, b'l'), (16, b'L'), (17, 12)] {
            state.fill(0);
            if modifier != 0 {
                state[modifier] = 128;
            }
            check(SetKeyboardState(state.as_ptr()) != 0, 141);
            check(TranslateMessage(&key) != 0, 142);
            check(PeekMessageW(&mut out, w, WM_CHAR, WM_CHAR, 1) != 0, 143);
            check(
                out.window == w
                    && out.message == WM_CHAR
                    && out.wparam == expected as usize
                    && out.lparam == key.lparam,
                144,
            );
        }
        check(SetKeyboardState([0; 256].as_ptr()) != 0, 145);
        key.message = 0x101;
        key.lparam = 0xc0260001u32 as isize;
        check(TranslateMessage(&key) != 0, 146);
        key.message = WM_KEYDOWN;
        key.wparam = 0x70;
        key.lparam = 0x3b0001;
        check(TranslateMessage(&key) != 0, 147);
        check(PeekMessageW(&mut out, w, WM_CHAR, WM_CHAR, 1) == 0, 148);
        check(TranslateMessage(&Message::new()) == 0, 149);
        check(SetKeyboardState(saved.as_ptr()) != 0, 150);
    }
}

unsafe fn window_class() {
    unsafe {
        let name = [78u16, 97, 116, 105, 118, 101, 87, 105, 110, 0];
        let instance = GetModuleHandleW(null());
        let cursor = LoadCursorW(null_mut(), 32512usize as *const u16);
        let mut class: WindowClass = core::mem::zeroed();
        class.size = size_of::<WindowClass>() as u32;
        class.procedure = Some(observe);
        class.instance = instance;
        class.class_name = name.as_ptr();
        let atom = RegisterClassExW(&class);
        check(atom != 0 && !cursor.is_null(), 78);
        let w = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0,
            0,
            0,
            160,
            100,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        check(!w.is_null() && GetClassWord(w, -32) == atom, 79);
        gui_info(w);
        maximize(w);
        translation(w);
        check(IsGUIThread(0) != 0 && InSendMessageEx(null()) == 0, 80);
        check(
            SetClassLongPtrW(w, -12, cursor as isize) == 0
                && GetClassLongPtrW(w, -12) == cursor as usize,
            81,
        );
        check(
            SetClassLongPtrW(w, -12, 0) == cursor as usize && GetClassLongPtrW(w, -12) == 0,
            82,
        );
        check(
            DestroyWindow(w) != 0 && UnregisterClassW(name.as_ptr(), instance) != 0,
            83,
        );
    }
}

unsafe fn principals() {
    unsafe {
        let mut token = null_mut();
        check(
            OpenProcessToken(GetCurrentProcess(), 8, &mut token) != 0,
            53,
        );
        for class in [4, 5] {
            let code = 54 + 4 * (class - 4);
            let mut size = 0;
            check(
                GetTokenInformation(token, class, null_mut(), 0, &mut size) == 0
                    && GetLastError() == 122
                    && (16..=80).contains(&size),
                code,
            );
            let mut buf = [0x44cusize; 10];
            let base = buf.as_mut_ptr();
            check(
                GetTokenInformation(token, class, base.cast(), size, &mut size) != 0,
                code + 1,
            );
            let sid = buf[0] as *const u8;
            let offset = buf[0].wrapping_sub(base as usize);
            check(
                offset >= size_of::<usize>() && offset <= size as usize - 8 && IsValidSid(sid) != 0,
                code + 2,
            );
            let n = GetLengthSid(sid);
            let mut copy = [0u8; 68];
            check(
                n >= 8
                    && offset + n as usize <= size as usize
                    && CopySid(68, copy.as_mut_ptr(), sid) != 0
                    && copy[0] == 1,
                code + 3,
            );
        }
        check(CloseHandle(token) != 0, 62);
    }
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHGetKnownFolderPath(
        folder: *const u32,
        flags: u32,
        token: Handle,
        path: *mut *mut u16,
    ) -> i32;
}

unsafe fn native_entry() {
    type Query = unsafe extern "system" fn(Handle, u32, *mut c_void, u32, *mut u32) -> i32;
    unsafe {
        let module = GetModuleHandleW((*b"ntdll.dll\0").map(u16::from).as_ptr());
        let address = GetProcAddress(module, c"NtQueryObject".as_ptr().cast());
        check(!module.is_null() && !address.is_null(), 116);
        let mut info: MemoryBasicInformation = core::mem::zeroed();
        let size = size_of::<MemoryBasicInformation>();
        check(
            VirtualQuery(address, &mut info, size) == size
                && info.allocation_base == module
                && info.protect & 0xf0 != 0,
            117,
        );
        let query: Query = core::mem::transmute(address);
        let event = CreateEventW(null(), 1, 0, null());
        let mut basic = [0u32; 14];
        let mut bytes = 0;
        check(
            !event.is_null()
                && query(event, 0, basic.as_mut_ptr().cast(), 56, &mut bytes) == 0
                && bytes == 56
                && basic[2] != 0,
            118,
        );
        check(CloseHandle(event) != 0, 119);
    }
}

unsafe fn profile_folders() {
    let roaming = [0x3eb685db, 0x4cf665f9, 0xefe33aa0, 0x3d9f7265];
    let local = [0xf1b32785, 0x4fcf6fba, 0x8e7b559d, 0x9170157f];
    for (code, key, id) in [(95, roaming, 0x1a), (98, local, 0x1c)] {
        let mut path = [0u16; 260];
        let mut result = null_mut();
        unsafe {
            check(
                shell32::SHGetFolderPathW(
                    null_mut(),
                    id | 0x4000,
                    null_mut(),
                    0,
                    path.as_mut_ptr(),
                ) == 0
                    && path[0] != 0,
                code,
            );
            check(
                SHGetKnownFolderPath(key.as_ptr(), 0x5100, null_mut(), &mut result) == 0
                    && !result.is_null(),
                code + 1,
            );
            let same = lstrcmpW(path.as_ptr(), result) == 0;
            ole32::CoTaskMemFree(result.cast());
            check(same, code + 2);
        }
    }
}

pub(super) unsafe fn run() {
    unsafe {
        principals();
        table_range();
        pipe_wait();
        window_class();
        face::run();
        native_entry();
        profile_folders();
        connectivity();
    }
    unsafe {
        check(
            GetProcessIdOfThread(GetCurrentThread()) == GetCurrentProcessId(),
            36,
        );
        check(
            GetProcessIdOfThread(null_mut()) == 0 && GetLastError() == 6,
            37,
        );
        let mut a = 0;
        let mut b = 0;
        check(
            AllocateLocallyUniqueId(&mut a) != 0 && AllocateLocallyUniqueId(&mut b) != 0 && a != b,
            38,
        );
        let mut path = [0u16; 512];
        let n = GetSystemWindowsDirectoryW(path.as_mut_ptr(), 512) as usize;
        check((3..512).contains(&n) && path[n] == 0, 39);
        let n = K32GetProcessImageFileNameW(GetCurrentProcess(), path.as_mut_ptr(), 512) as usize;
        check((3..512).contains(&n) && path[0] == 92 && path[n] == 0, 40);
        let mut required = 0;
        check(
            GetSystemCpuSetInformation(null_mut(), 0, &mut required, null_mut(), 0) == 0
                && GetLastError() == 122
                && required >= 32,
            41,
        );
        let sets = HeapAlloc(GetProcessHeap(), 0, required as usize).cast::<u32>();
        check(
            !sets.is_null()
                && GetSystemCpuSetInformation(sets, required, &mut required, null_mut(), 0) != 0
                && *sets >= 32
                && *sets.add(1) == 0
                && HeapFree(GetProcessHeap(), 0, sets.cast()) != 0,
            42,
        );
        let e = CreateEventW(null(), 0, 0, null());
        check(!e.is_null(), 43);
        check(
            QueueUserWorkItem(work, e, 0) != 0 && WaitForSingleObject(e, 5000) == 0,
            44,
        );
        check(
            TrySubmitThreadpoolCallback(simple, e, null()) != 0
                && WaitForSingleObject(e, 5000) == 0,
            45,
        );
        check(CloseHandle(e) != 0, 46);
        let source = [67u16, 58, 92, 97, 92, 46, 46, 92, 98, 0];
        let mut out = [99u16; 16];
        check(
            PathCchCanonicalize(out.as_mut_ptr(), 16, source.as_ptr()) == 0
                && out[..5] == [67, 58, 92, 98, 0],
            47,
        );
        check(
            PathCchCanonicalize(out.as_mut_ptr(), 4, source.as_ptr()) as u32 == 0x8007007a,
            48,
        );
        let mut nt = Wide::default();
        let mut leaf = null_mut();
        check(
            RtlDosPathNameToNtPathName_U_WithStatus(
                source.as_ptr(),
                &mut nt,
                &mut leaf,
                null_mut(),
            ) == 0,
            49,
        );
        check(
            nt.length == 16
                && core::slice::from_raw_parts(nt.buffer, 9) == [92, 63, 63, 92, 67, 58, 92, 98, 0]
                && leaf == nt.buffer.add(7).cast_mut(),
            50,
        );
        RtlFreeUnicodeString(&mut nt);
        let v = oleaut32::Variant {
            kind: 31,
            reserved: [0; 3],
            value: oleaut32::VariantValue {
                pointer: source.as_ptr().cast_mut().cast(),
            },
        };
        check(
            PropVariantToString(&v, out.as_mut_ptr(), 16) == 0 && out[..10] == source,
            51,
        );
        check(
            PropVariantToString(&v, out.as_mut_ptr(), 3) as u32 == 0x8007007a
                && out[..3] == [67, 58, 0],
            52,
        );
    }
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn InitializeProcThreadAttributeList(
        list: *mut c_void,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut c_void,
        flags: u32,
        key: usize,
        value: *mut c_void,
        bytes: usize,
        previous: *mut c_void,
        returned: *mut usize,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut c_void);
}

/// Exercise background launch with the same suspended, extended startup
/// combination used by desktop applications spawning a helper.
pub(super) unsafe fn background_launch() {
    #[repr(C)]
    struct Extended {
        startup: StartupInfo,
        attributes: *mut c_void,
    }
    const _: () =
        assert!(size_of::<Extended>() == 112 && core::mem::offset_of!(Extended, attributes) == 104);
    unsafe {
        if *GetCommandLineW() == b'!' as u16 {
            let console = GetConsoleWindow();
            check(console.is_null() || IsWindowVisible(console) == 0, 122);
            let transfer = *GetCommandLineW().add(1) == b'2' as u16;
            let mut handles = [0usize; 3];
            for (slot, value) in handles.iter_mut().enumerate() {
                for i in 0..8 {
                    let digit = *GetCommandLineW().add(2 + slot * 8 + i) as u32;
                    *value = (*value << 4)
                        | char::from_u32(digit).unwrap().to_digit(16).unwrap() as usize;
                }
            }
            let [input, output, excluded] = handles;
            check(
                GetStdHandle(-10i32 as u32) as usize == input
                    && GetStdHandle(-11i32 as u32) as usize == output,
                132,
            );
            check((SetEvent(input as Handle) != 0) == transfer, 130);
            check((SetEvent(output as Handle) != 0) == transfer, 131);
            // An omitted numeric slot may have been reused in this process.
            // Check the original event in the parent.
            SetEvent(excluded as Handle);
            ExitProcess(42)
        }
        let mut path = [0; 260];
        let count = GetModuleFileNameW(null_mut(), path.as_mut_ptr(), path.len() as u32);
        check(count > 0 && count < path.len() as u32, 123);
        let mut events = [null_mut(); 3];
        for event in &mut events {
            *event = CreateEventW(null(), 0, 0, null());
            check(
                !event.is_null()
                    && u32::try_from(*event as usize).is_ok()
                    && SetHandleInformation(*event, 1, 1) != 0,
                133,
            );
        }
        let [input, output, excluded] = events;
        let mut command = [0u16; 27];
        command[0] = b'!' as u16;
        for (slot, event) in events.into_iter().enumerate() {
            for i in 0..8 {
                command[slot * 8 + 9 - i] =
                    b"0123456789abcdef"[(event as usize >> (4 * i)) & 15] as u16;
            }
        }
        let mut startup: Extended = core::mem::zeroed();
        startup.startup.size = size_of::<Extended>() as u32;
        let mut child: ProcessInformation = core::mem::zeroed();
        let mut storage = [0usize; 64];
        startup.attributes = storage.as_mut_ptr().cast();
        // All-null, valid and mixed lists, in that order. The zero
        // case still passes three entries to UpdateProcThreadAttribute.
        for count in [0, 2, 3] {
            let mut bytes = size_of_val(&storage);
            let mut selected = [null_mut(); 3];
            if count != 0 {
                selected = [input, output, null_mut()];
                startup.startup.flags = 0x100;
                startup.startup.standard_input = input;
                startup.startup.standard_output = output;
            }
            check(
                InitializeProcThreadAttributeList(startup.attributes, 1, 0, &mut bytes) != 0,
                134,
            );
            check(
                UpdateProcThreadAttribute(
                    startup.attributes,
                    0,
                    0x20002,
                    selected.as_mut_ptr().cast(),
                    if count == 2 {
                        2 * size_of::<Handle>()
                    } else {
                        size_of_val(&selected)
                    },
                    null_mut(),
                    null_mut(),
                ) != 0,
                135,
            );
            let mut text = command;
            text[1] = b'0' as u16 + count;
            let created = CreateProcessW(
                path.as_ptr(),
                text.as_mut_ptr(),
                null(),
                null(),
                1,
                0x0800_0000 | 0x80000 | 0x400 | 4,
                null(),
                null(),
                &startup.startup,
                &mut child,
            );
            let error = GetLastError();
            DeleteProcThreadAttributeList(startup.attributes);
            if count == 0 {
                check(created == 0 && error == 87, 136);
                continue;
            }
            check(created != 0, 124);
            check(
                child.process_id != 0
                    && child.thread_id != 0
                    && WaitForSingleObject(child.process, 0) == 258,
                125,
            );
            check(ResumeThread(child.thread) == 1, 126);
            check(WaitForSingleObject(child.process, 15000) == 0, 127);
            let mut status = 0;
            check(GetExitCodeProcess(child.process, &mut status) != 0, 128);
            check(
                status == 42,
                if (130..=132).contains(&status) {
                    status
                } else {
                    128
                },
            );
            check(
                CloseHandle(child.thread) != 0 && CloseHandle(child.process) != 0,
                129,
            );
            let expected = if count == 2 { 0 } else { 258 };
            check(
                WaitForSingleObject(input, 0) == expected
                    && WaitForSingleObject(output, 0) == expected,
                137,
            );
            check(WaitForSingleObject(excluded, 0) == 258, 138);
        }
        for event in events {
            check(CloseHandle(event) != 0, 139);
        }
    }
}
