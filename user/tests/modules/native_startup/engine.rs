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
unsafe fn window_class() {
    unsafe {
        let name = [78u16, 97, 116, 105, 118, 101, 87, 105, 110, 0];
        let instance = GetModuleHandleW(null());
        let cursor = LoadCursorW(null_mut(), 32512usize as *const u16);
        let mut class: WindowClass = core::mem::zeroed();
        class.size = size_of::<WindowClass>() as u32;
        class.procedure = Some(DefWindowProcW);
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

pub(super) unsafe fn run() {
    unsafe {
        principals();
        table_range();
        pipe_wait();
        window_class();
        face::run();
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
