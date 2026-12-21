//! AMD64 startup imports. Embed desktop_startup.manifest as RT_MANIFEST 1
//! and run as probe.exe in a disposable directory containing probe.dat.
#![no_std]
#![no_main]

use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use win32::{
    ConvertFiberToThread, CopyProgressRoutine, DeleteDC, DeleteFiber, ExitProcess, GetDeviceCaps,
    GetFileAttributesW, GetLastError, Handle, IsThreadAFiber, SwitchToFiber,
};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ConvertThreadToFiber(data: *mut c_void) -> *mut c_void;
    fn CreateFiber(
        commit: usize,
        start: unsafe extern "system" fn(*mut c_void),
        data: *mut c_void,
    ) -> *mut c_void;
    fn DeleteFileTransactedW(path: *const u16, transaction: Handle) -> i32;
    fn MoveFileTransactedW(
        from: *const u16,
        to: *const u16,
        progress: Option<CopyProgressRoutine>,
        data: *mut c_void,
        flags: u32,
        transaction: Handle,
    ) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateICW(
        driver: *const u16,
        device: *const u16,
        output: *const u16,
        mode: *const c_void,
    ) -> Handle;
}

#[link(name = "psapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn EnumProcessModules(
        process: Handle,
        modules: *mut Handle,
        bytes: u32,
        needed: *mut u32,
    ) -> i32;
    fn GetModuleBaseNameW(process: Handle, module: Handle, name: *mut u16, size: u32) -> u32;
    fn GetModuleBaseNameA(process: Handle, module: Handle, name: *mut u8, size: u32) -> u32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn InitializeSecurityDescriptor(sd: *mut c_void, revision: u32) -> i32;
    fn SetSecurityDescriptorDacl(
        sd: *mut c_void,
        present: i32,
        acl: *mut c_void,
        defaulted: i32,
    ) -> i32;
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAIoctl(
        s: usize,
        code: u32,
        input: *const u32,
        length: u32,
        output: *mut usize,
        size: u32,
        done: *mut u32,
        ov: usize,
        cb: usize,
    ) -> i32;
    fn WSASocketA(
        family: i32,
        kind: i32,
        protocol: i32,
        info: *const c_void,
        group: u32,
        flags: u32,
    ) -> usize;
}

// No external destination or adapter. Exercise the returned function
// pointers with a bound local TCP pair and an event-backed OVERLAPPED.
unsafe fn extensions(client: usize) {
    use win32::{Overlapped, ws2_32::*};
    type Connect = unsafe extern "system" fn(
        usize,
        *const SockAddrIn,
        i32,
        *const u8,
        u32,
        *mut u32,
        *mut Overlapped,
    ) -> i32;
    type Disconnect = unsafe extern "system" fn(usize, *mut Overlapped, u32, u32) -> i32;
    unsafe {
        let ids = [
            [0x25a207b9, 0x4660ddf3, 0xe576e98e, 0x3e06748c],
            [0x7fda2e11, 0x436f8630, 0x36f531a0, 0x57c1eea6],
            [0xb5367df1, 0x11cfcbac, 0x8000ca95, 0x92a1485f],
            [0xb5367df2, 0x11cfcbac, 0x8000ca95, 0x92a1485f],
        ];
        let mut funcs = [0usize; 4];
        let mut n = 0;
        for (i, id) in ids.iter().enumerate() {
            check(
                WSAIoctl(
                    client,
                    0xc8000006,
                    id.as_ptr(),
                    16,
                    &mut funcs[i],
                    8,
                    &mut n,
                    0,
                    0,
                ) == 0
                    && n == 8
                    && funcs[i] != 0,
                32,
            );
        }
        let mut bad = 0;
        check(
            WSAIoctl(
                client,
                0xc8000006,
                ids[0].as_ptr(),
                16,
                &mut bad,
                7,
                &mut n,
                0,
                0,
            ) == -1
                && WSAGetLastError() == 10014
                && bad == 0,
            33,
        );
        check(
            WSAIoctl(
                client,
                0xc8000006,
                [0u32; 4].as_ptr(),
                16,
                &mut bad,
                8,
                &mut n,
                0,
                0,
            ) == -1
                && WSAGetLastError() == 10022
                && bad == 0,
            34,
        );

        let connect: Connect = core::mem::transmute(funcs[0]);
        let disconnect: Disconnect = core::mem::transmute(funcs[1]);
        let listener = socket(2, 1, 6);
        let mut addr = SockAddrIn {
            family: 2,
            ip: u32::from_ne_bytes([127, 0, 0, 1]),
            ..Default::default()
        };
        let mut len = 16;
        check(
            bind(listener, &addr, 16) == 0
                && listen(listener, 1) == 0
                && bind(client, &addr, 16) == 0
                && getsockname(listener, &mut addr, &mut len) == 0,
            35,
        );
        let mut ov: Overlapped = core::mem::zeroed();
        ov.event = win32::CreateEventW(null(), 1, 0, null());
        check(!ov.event.is_null(), 36);
        let ok = connect(client, &addr, 16, null(), 0, null_mut(), &mut ov);
        check(
            (ok != 0 || WSAGetLastError() == 997)
                && win32::WaitForSingleObject(ov.event, 3000) == 0
                && ov.internal == 0,
            37,
        );
        check(setsockopt(client, 65535, 0x7010, null(), 0) == 0, 38);
        let peer = accept(listener, null_mut(), null_mut());
        let mut value = 0u8;
        check(
            peer != usize::MAX
                && send(client, &42, 1, 0) == 1
                && recv(peer, &mut value, 1, 0) == 1
                && value == 42,
            39,
        );
        check(disconnect(client, null_mut(), 0, 0) != 0, 40);
        check(
            closesocket(peer) == 0
                && closesocket(listener) == 0
                && win32::CloseHandle(ov.event) != 0,
            41,
        );
    }
}

unsafe fn disk_space(executable: &[u16]) {
    let mut extended = [0u16; 264];
    extended[..4].copy_from_slice(&br"\\?\".map(u16::from));
    extended[4..4 + executable.len()].copy_from_slice(executable);
    let query = |path: &[u16], total: &mut u64| unsafe {
        win32::GetDiskFreeSpaceExW(path.as_ptr(), null_mut(), total, null_mut())
    };
    let mut capacity = 0;
    let mut other = 0;
    check(
        query(&extended, &mut capacity) == 0 && unsafe { GetLastError() } == 267,
        49,
    );
    let folder = executable.len() - 9;
    extended[4 + folder] = 0;
    check(
        query(&extended[4..], &mut capacity) != 0 && capacity > 0,
        50,
    );
    check(query(&extended, &mut other) != 0 && other == capacity, 51);
}

unsafe fn controls() {
    use win32::comctl32::{InitCommonControls, InitCommonControlsEx};
    unsafe {
        let font = win32::CreateFontW(
            -12,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            1,
            8,
            0,
            5,
            2,
            b"Tahoma\0".map(u16::from).as_ptr(),
        );
        check(!font.is_null() && win32::DeleteObject(font) != 0, 48);
        // ICC_STANDARD_CLASSES | ICC_PROGRESS_CLASS
        let request = InitCommonControls {
            size: 8,
            classes: 0x4020,
        };
        check(
            InitCommonControlsEx(&request) != 0 && InitCommonControlsEx(&request) != 0,
            43,
        );
        let window = |class: &[u16], style, parent| {
            win32::CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                style,
                0,
                0,
                120,
                25,
                parent,
                null_mut(),
                win32::GetModuleHandleW(null()),
                null(),
            )
        };
        let parent = window(&b"STATIC\0".map(u16::from), 0x80000000, null_mut());
        check(!parent.is_null(), 44);
        let progress = window(&b"msctls_progress32\0".map(u16::from), 0x40000000, parent);
        check(!progress.is_null(), 45);
        check(
            win32::SendMessageW(progress, 0x402, 37, 0) == 0
                && win32::SendMessageW(progress, 0x408, 0, 0) == 37,
            46,
        );
        check(
            win32::DestroyWindow(progress) != 0 && win32::DestroyWindow(parent) != 0,
            47,
        );
    }
}

unsafe fn startup() {
    use win32::ws2_32::*;
    unsafe {
        let process = win32::GetCurrentProcess();
        let mut first = null_mut();
        let mut bytes = 0;
        check(
            EnumProcessModules(process, &mut first, 8, &mut bytes) != 0
                && bytes >= 8
                && first == win32::GetModuleHandleW(null()),
            17,
        );
        let mut name = [0u8; 32];
        check(
            GetModuleBaseNameA(process, first, name.as_mut_ptr(), 32) == 9
                && name[..10].eq_ignore_ascii_case(b"probe.exe\0"),
            18,
        );
        check(
            GetModuleBaseNameA(process, null_mut(), name.as_mut_ptr(), 3) == 3 && name[2] == 0,
            19,
        );

        let mut wide = [0u16; 32];
        check(
            GetModuleBaseNameW(process, first, wide.as_mut_ptr(), 32) == 9
                && wide[..10] == b"probe.exe\0".map(u16::from),
            31,
        );

        let mut data = core::mem::MaybeUninit::<WsaData>::uninit();
        check(WSAStartup(0x202, data.as_mut_ptr()) == 0, 20);
        let socket = WSASocketA(2, 1, 6, null(), 0, 1);
        check(socket != usize::MAX, 21);
        extensions(socket);
        check(closesocket(socket) == 0, 42);
        let old = win32::LoadLibraryA(c"wsock32.dll".as_ptr().cast());
        check(!old.is_null(), 22);
        for ordinal in [1141usize, 1142] {
            check(
                !win32::GetProcAddress(old, ordinal as *const u8).is_null(),
                23,
            );
        }
        check(win32::FreeLibrary(old) != 0 && WSACleanup() == 0, 24);

        let mut sd = [0usize; 5];
        let a = win32::SecurityAttributes {
            length: size_of::<win32::SecurityAttributes>() as u32,
            descriptor: sd.as_mut_ptr().cast(),
            inherit: 0,
        };
        check(
            InitializeSecurityDescriptor(a.descriptor, 1) != 0
                && SetSecurityDescriptorDacl(a.descriptor, 1, null_mut(), 0) != 0,
            25,
        );
        let event = win32::CreateEventW((&raw const a).cast(), 0, 1, null());
        check(
            !event.is_null()
                && win32::WaitForSingleObject(event, 0) == 0
                && win32::WaitForSingleObject(event, 0) == 258
                && win32::CloseHandle(event) != 0,
            26,
        );

        let drive = b"=R:\0".map(u16::from);
        let path = b"R:\\Apps\0".map(u16::from);
        let mut buf = [0u16; 16];
        check(
            win32::SetEnvironmentVariableW(drive.as_ptr(), path.as_ptr()) != 0,
            27,
        );
        check(
            win32::GetEnvironmentVariableW(drive.as_ptr(), buf.as_mut_ptr(), 16) == 7
                && buf[..8] == path,
            28,
        );
        check(
            win32::SetEnvironmentVariableW(drive.as_ptr(), null()) != 0,
            29,
        );
        check(
            win32::SetEnvironmentVariableW(b"R=X\0".map(u16::from).as_ptr(), path.as_ptr()) == 0
                && GetLastError() == 87,
            30,
        );
    }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

struct State {
    caller: *mut c_void,
    ran: bool,
}

unsafe extern "system" fn child(data: *mut c_void) {
    unsafe {
        let state = data.cast::<State>();
        (*state).ran = true;
        SwitchToFiber((*state).caller);
        ExitProcess(6);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let ntdll = win32::GetModuleHandleW(b"ntdll.dll\0".map(u16::from).as_ptr());
        let addr = win32::GetProcAddress(ntdll, c"RtlCaptureStackBackTrace".as_ptr().cast());
        check(!addr.is_null(), 16);
        let capture: unsafe extern "system" fn(u32, u32, *mut *mut c_void, *mut u32) -> u16 =
            core::mem::transmute(addr);
        let mut frame = null_mut();
        check(
            capture(0, 1, &mut frame, null_mut()) == 1 && !frame.is_null(),
            1,
        );
        let caller = ConvertThreadToFiber(null_mut());
        check(!caller.is_null() && IsThreadAFiber() != 0, 2);
        check(
            ConvertThreadToFiber(null_mut()).is_null() && GetLastError() == 1280,
            3,
        );
        let mut state = State { caller, ran: false };
        let fiber = CreateFiber(65536, child, (&raw mut state).cast());
        check(!fiber.is_null(), 4);
        SwitchToFiber(fiber);
        check(state.ran, 5);
        DeleteFiber(fiber);
        check(ConvertFiberToThread() != 0 && IsThreadAFiber() == 0, 7);

        let display = b"DISPLAY\0".map(u16::from);
        let dc = CreateICW(display.as_ptr(), null(), null(), null());
        check(!dc.is_null(), 8);
        check(GetDeviceCaps(dc, 8) > 0 && GetDeviceCaps(dc, 10) > 0, 9);
        check(DeleteDC(dc) != 0 && DeleteDC(dc) == 0, 10);

        let mut from = [0u16; 260];
        let length = win32::GetModuleFileNameW(null_mut(), from.as_mut_ptr(), 260) as usize;
        check((9..260).contains(&length), 15);
        disk_space(&from[..length]);
        let mut to = from;
        from[length - 9..length].copy_from_slice(&b"probe.dat".map(u16::from));
        to[length - 9..length].copy_from_slice(&b"moved.dat".map(u16::from));
        let intact = || {
            GetFileAttributesW(from.as_ptr()) != u32::MAX
                && GetFileAttributesW(to.as_ptr()) == u32::MAX
        };
        check(intact(), 11);
        for tx in [null_mut(), usize::MAX as Handle] {
            check(
                MoveFileTransactedW(from.as_ptr(), to.as_ptr(), None, null_mut(), 0, tx) == 0
                    && GetLastError() == 6700,
                12,
            );
            check(
                DeleteFileTransactedW(from.as_ptr(), tx) == 0 && GetLastError() == 6700,
                13,
            );
            check(intact(), 14);
        }
        startup();
        controls();
        ExitProcess(0);
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
