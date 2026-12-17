//! Two separately initialized Winsock processes communicating on an ephemeral port.
//! The child receives only the port number. No handles are inherited.
#![no_std]
#![no_main]
use core::ptr::null_mut;
type H = usize;
#[repr(C)]
struct Address {
    family: u16,
    port: u16,
    ip: u32,
    pad: [u8; 8],
}
impl Address {
    fn local(port: u16) -> Self {
        Self {
            family: 2,
            port: port.to_be(),
            ip: u32::from_ne_bytes([127, 0, 0, 1]),
            pad: [0; 8],
        }
    }
}
#[repr(C)]
struct Poll {
    fd: H,
    events: i16,
    returned: i16,
}
#[repr(C)]
struct Child {
    process: H,
    thread: H,
    pid: u32,
    tid: u32,
}
const _: () = assert!(
    size_of::<Address>() == 16
        && size_of::<Child>() == 2 * size_of::<H>() + 8
        && core::mem::offset_of!(Poll, events) == size_of::<H>()
);
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn GetModuleFileNameW(module: H, path: *mut u16, len: u32) -> u32;
    fn CreateProcessW(
        path: *const u16,
        cmd: *mut u16,
        pa: H,
        ta: H,
        inherit: i32,
        flags: u32,
        env: H,
        dir: H,
        start: *const u64,
        info: *mut Child,
    ) -> i32;
    fn CloseHandle(h: H) -> i32;
    fn WaitForSingleObject(h: H, ms: u32) -> u32;
    fn GetExitCodeProcess(h: H, status: *mut u32) -> i32;
    fn ExitProcess(n: u32) -> !;
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "ws2_32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(target_arch = "x86_64", link(name = "ws2_32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn WSAStartup(v: u16, data: *mut u64) -> i32;
    fn WSACleanup() -> i32;
    fn WSAGetLastError() -> i32;
    fn socket(f: i32, t: i32, p: i32) -> H;
    fn bind(s: H, a: *const Address, n: i32) -> i32;
    fn getsockname(s: H, a: *mut Address, n: *mut i32) -> i32;
    fn listen(s: H, n: i32) -> i32;
    fn connect(s: H, a: *const Address, n: i32) -> i32;
    fn accept(s: H, a: *mut Address, n: *mut i32) -> H;
    fn shutdown(s: H, how: i32) -> i32;
    fn closesocket(s: H) -> i32;
    fn send(s: H, b: *const u8, n: i32, f: i32) -> i32;
    fn recv(s: H, b: *mut u8, n: i32, f: i32) -> i32;
    fn ioctlsocket(s: H, cmd: u32, v: *mut u32) -> i32;
    fn WSAPoll(p: *mut Poll, count: u32, ms: i32) -> i32;
    fn WSACreateEvent() -> H;
    fn WSACloseEvent(h: H) -> i32;
    fn WSAEventSelect(s: H, e: H, mask: u32) -> i32;
    fn WSAEnumNetworkEvents(s: H, e: H, out: *mut i32) -> i32;
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn ready(fd: H) {
    let mut p = Poll {
        fd,
        events: 0x100,
        returned: 0,
    };
    check(
        unsafe { WSAPoll(&mut p, 1, 7000) } == 1 && p.returned & 0x100 != 0,
        40,
    )
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut data = [0u64; 64];
        check(WSAStartup(0x202, data.as_mut_ptr()) == 0, 1);
        let s = socket(2, 1, 6);
        check(s != H::MAX, 2);
        let line = GetCommandLineW();
        let mut buf = [0u8; 8];
        if *line == 33 {
            let mut port = 0u16;
            for i in 1..6 {
                port = port * 10 + (*line.add(i) - 48)
            }
            let dst = Address::local(port);
            check(bind(s, &dst, 16) == -1 && WSAGetLastError() == 10048, 21);
            check(connect(s, &dst, 16) == 0, 22);
            check(send(s, b"ping".as_ptr(), 4, 0) == 4, 23);
            check(shutdown(s, 1) == 0, 24);
            check(
                send(s, b"x".as_ptr(), 1, 0) == -1 && WSAGetLastError() == 10058,
                25,
            );
            ready(s);
            check(
                recv(s, buf.as_mut_ptr(), 8, 0) == 4 && buf[..4] == *b"pong",
                26,
            );
            check(recv(s, buf.as_mut_ptr(), 8, 0) == 0, 27);
            // Let process teardown reclaim the socket.
            ExitProcess(0)
        }
        let mut addr = Address::local(0);
        let mut len = 16;
        check(
            bind(s, &addr, 16) == 0 && getsockname(s, &mut addr, &mut len) == 0 && addr.port != 0,
            3,
        );
        // A reserved port is not yet a listener. Check asynchronous refusal
        // via FD_CONNECT before allowing the real child to connect.
        let early = socket(2, 1, 6);
        let event = WSACreateEvent();
        check(
            early != H::MAX && event != 0 && WSAEventSelect(early, event, 16) == 0,
            30,
        );
        check(
            connect(early, &addr, 16) == -1 && WSAGetLastError() == 10035,
            31,
        );
        let mut failure = [0i32; 11];
        check(
            WaitForSingleObject(event, 7000) == 0
                && WSAEnumNetworkEvents(early, event, failure.as_mut_ptr()) == 0,
            32,
        );
        check(failure[0] == 16 && failure[5] == 10061, 33);
        check(closesocket(early) == 0 && WSACloseEvent(event) != 0, 34);
        check(listen(s, 4) == 0, 4);
        let e = WSACreateEvent();
        check(e != 0 && WSAEventSelect(s, e, 8) == 0, 5);
        check(
            accept(s, null_mut(), null_mut()) == H::MAX && WSAGetLastError() == 10035,
            6,
        );
        let mut path = [0u16; 260];
        let len = GetModuleFileNameW(0, path.as_mut_ptr(), 260);
        check(len > 0 && len < 260, 7);
        let mut cmd = [33u16, 0, 0, 0, 0, 0, 0];
        let mut port = u16::from_be(addr.port);
        for i in (1..6).rev() {
            cmd[i] = 48 + port % 10;
            port /= 10;
        }
        let mut info: Child = core::mem::zeroed();
        let mut si = [0u64; 13];
        si[0] = if size_of::<H>() == 4 { 68 } else { 104 };
        check(
            CreateProcessW(
                path.as_ptr(),
                cmd.as_mut_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                si.as_ptr(),
                &mut info,
            ) != 0,
            8,
        );
        check(CloseHandle(info.thread) != 0, 9);
        let mut events = [0i32; 11];
        check(
            WaitForSingleObject(e, 7000) == 0
                && WSAEnumNetworkEvents(s, e, events.as_mut_ptr()) == 0
                && events[0] & 8 != 0
                && events[4] == 0,
            10,
        );
        let mut remote = Address::local(0);
        let mut size = 16;
        let a = accept(s, &mut remote, &mut size);
        check(
            a != H::MAX && remote.ip == addr.ip && remote.port != 0 && size == 16,
            11,
        );
        check(
            WSAEventSelect(a, 0, 0) == 0 && ioctlsocket(a, 0x8004667e, &mut 0) == 0,
            12,
        );
        check(closesocket(s) == 0 && WSACloseEvent(e) != 0, 13);
        ready(a);
        let mut avail = 0;
        check(
            ioctlsocket(a, 0x4004667f, &mut avail) == 0 && avail == 4,
            14,
        );
        check(
            recv(a, buf.as_mut_ptr(), 2, 2) == 2 && buf[..2] == *b"pi",
            15,
        );
        check(
            recv(a, buf.as_mut_ptr(), 8, 0) == 4 && buf[..4] == *b"ping",
            16,
        );
        check(recv(a, buf.as_mut_ptr(), 8, 0) == 0, 17);
        check(
            send(a, b"pong".as_ptr(), 4, 0) == 4 && shutdown(a, 1) == 0,
            18,
        );
        let mut exit = 99;
        check(
            WaitForSingleObject(info.process, 9000) == 0
                && GetExitCodeProcess(info.process, &mut exit) != 0
                && exit == 0,
            19,
        );
        check(
            CloseHandle(info.process) != 0 && closesocket(a) == 0 && WSACleanup() == 0,
            20,
        );
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut core::ffi::c_void, v: i32, n: usize) -> *mut core::ffi::c_void {
    for i in 0..n {
        unsafe { p.cast::<u8>().add(i).write_volatile(v as u8) }
    }
    p
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}
