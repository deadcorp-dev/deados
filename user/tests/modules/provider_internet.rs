//! Same-process loopback HTTP and Win32 provider checks, shared by Windows and DeadOS.
use super::{H, record, w};
use core::ptr::null_mut;
#[repr(C)]
struct Url {
    size: u32,
    scheme: *mut u8,
    scheme_len: u32,
    protocol: u32,
    host: *mut u8,
    host_len: u32,
    port: u16,
    user: *mut u8,
    user_len: u32,
    password: *mut u8,
    password_len: u32,
    path: *mut u8,
    path_len: u32,
    extra: *mut u8,
    extra_len: u32,
}
#[repr(C)]
struct Buffers {
    size: u32,
    next: *mut Buffers,
    header: *const u8,
    headers: u32,
    header_total: u32,
    buffer: *mut u8,
    length: u32,
    total: u32,
    low: u32,
    high: u32,
}
#[repr(C)]
struct Address {
    family: u16,
    port: u16,
    ip: u32,
    zero: [u8; 8],
}
#[link(name = "wininet", kind = "raw-dylib")]
unsafe extern "system" {
    fn InternetCrackUrlA(url: *const u8, n: u32, flags: u32, out: *mut Url) -> i32;
    fn InternetOpenA(name: *const u8, mode: u32, proxy: H, bypass: H, flags: u32) -> H;
    fn InternetConnectA(
        h: H,
        name: *const u8,
        port: u16,
        u: H,
        p: H,
        service: u32,
        flags: u32,
        ctx: H,
    ) -> H;
    fn InternetSetOptionA(h: H, opt: u32, v: *const u32, n: u32) -> i32;
    fn HttpOpenRequestA(
        h: H,
        method: H,
        path: *const u8,
        v: *const u8,
        r: H,
        a: H,
        flags: u32,
        c: H,
    ) -> H;
    fn HttpSendRequestA(h: H, headers: H, n: u32, b: H, size: u32) -> i32;
    fn HttpQueryInfoA(h: H, l: u32, b: *mut u8, n: *mut u32, index: H) -> i32;
    fn InternetReadFileExA(h: H, b: *mut Buffers, f: u32, c: H) -> i32;
    fn InternetSetStatusCallbackA(h: H, callback: H) -> H;
    fn InternetCloseHandle(h: H) -> i32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(
        sa: H,
        size: H,
        f: extern "system" fn(H) -> u32,
        arg: H,
        flags: u32,
        id: *mut u32,
    ) -> H;
    fn WaitForSingleObject(h: H, ms: u32) -> u32;
    fn CloseHandle(h: H) -> i32;
    fn GetLastError() -> u32;
    fn LocalFree(h: H) -> H;
    fn GetCompressedFileSizeW(p: *const u16, high: *mut u32) -> u32;
    fn GetModuleFileNameW(h: H, p: *mut u16, n: u32) -> u32;
}
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetShellWindow() -> H;
}
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        p: *const u16,
        rev: u32,
        out: *mut H,
        n: *mut u32,
    ) -> i32;
    fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
        d: H,
        rev: u32,
        flags: u32,
        out: *mut *mut u16,
        n: *mut u32,
    ) -> i32;
    fn OpenProcessToken(h: H, access: u32, out: *mut H) -> i32;
    fn DuplicateToken(h: H, level: u32, out: *mut H) -> i32;
    fn GetTokenInformation(h: H, kind: u32, p: H, n: u32, written: *mut u32) -> i32;
}
#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAStartup(v: u16, data: *mut u64) -> i32;
    fn WSACleanup() -> i32;
    fn socket(f: i32, t: i32, p: i32) -> H;
    fn bind(h: H, p: *const Address, n: i32) -> i32;
    fn getsockname(h: H, p: *mut Address, n: *mut i32) -> i32;
    fn listen(h: H, b: i32) -> i32;
    fn accept(h: H, p: H, n: H) -> H;
    fn closesocket(h: H) -> i32;
    fn recv(h: H, p: *mut u8, n: i32, f: i32) -> i32;
    fn send(h: H, p: *const u8, n: i32, f: i32) -> i32;
}
extern "system" fn serve(listener: H) -> u32 {
    unsafe {
        let s = accept(listener, 0, 0);
        if s == H::MAX {
            return 1;
        }
        let mut buf = [0; 1024];
        let reply = b"HTTP/1.0 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello";
        let mut n = 0;
        while n < buf.len() {
            let count = recv(s, buf.as_mut_ptr().add(n), (buf.len() - n) as i32, 0);
            if count <= 0 {
                break;
            }
            n += count as usize;
            if buf[..n].windows(4).any(|s| s == b"\r\n\r\n") {
                break;
            }
        }
        if buf[..n].starts_with(b"GET /probe ") {
            send(s, reply.as_ptr(), reply.len() as i32, 0);
        }
        closesocket(s);
        0
    }
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: H, flags: u32) -> H;
    fn FreeLibrary(h: H) -> i32;
    fn GetProcAddress(h: H, name: *const u8) -> H;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> H;
    fn Process32FirstW(h: H, p: *mut u64) -> i32;
    fn Thread32First(h: H, p: *mut u32) -> i32;
    fn Thread32Next(h: H, p: *mut u32) -> i32;
    fn GetSystemWow64DirectoryW(p: *mut u16, n: u32) -> u32;
}
#[link(name = "rpcrt4", kind = "raw-dylib")]
unsafe extern "system" {
    fn UuidToStringA(id: *const u32, out: *mut *mut u8) -> i32;
    fn RpcStringFreeA(text: *mut *mut u8) -> i32;
}
#[link(name = "crypt32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptStringToBinaryW(
        s: *const u16,
        n: u32,
        f: u32,
        out: *mut u8,
        len: *mut u32,
        skip: H,
        fmt: H,
    ) -> i32;
}
#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn inet_pton(family: i32, input: *const u8, out: *mut u8) -> i32;
    fn WSAStringToAddressW(input: *mut u16, f: i32, p: H, out: *mut Address, len: *mut i32) -> i32;
    fn WSAAddressToStringW(input: *mut Address, len: u32, p: H, out: *mut u16, n: *mut u32) -> i32;
}
use core::sync::atomic::{AtomicBool, Ordering};
static SENT: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn progress(_h: H, ctx: H, status: u32, _p: H, _size: u32) {
    if ctx == 7 && status == 31 {
        SENT.store(true, Ordering::Relaxed)
    }
}
pub unsafe fn test() -> u32 {
    let mut errors = 0;
    macro_rules! check {
        ($label:literal,$ok:expr) => {{
            let ok = $ok;
            record($label, ok as u32);
            errors += (!ok) as u32;
        }};
    }
    unsafe {
        let module = LoadLibraryExW(
            w(b"api-ms-win-appmodel-runtime-l1-1-2\0").as_ptr(),
            0,
            0x800,
        );
        check!("inet-appmodel", module != 0);
        if module != 0 {
            for (label, key, expected) in [
                ("inet-package", b"GetCurrentPackageId\0".as_slice(), 15700),
                (
                    "inet-family",
                    b"GetCurrentPackageFamilyName\0".as_slice(),
                    15700,
                ),
                (
                    "inet-full",
                    b"GetCurrentPackageFullName\0".as_slice(),
                    15700,
                ),
                (
                    "inet-appid",
                    b"GetCurrentApplicationUserModelId\0".as_slice(),
                    15703,
                ),
            ] {
                let addr = GetProcAddress(module, key.as_ptr());
                let ok = if addr == 0 {
                    false
                } else {
                    let query: unsafe extern "system" fn(*mut u32, *mut u16) -> i32 =
                        core::mem::transmute(addr);
                    query(&mut 0, null_mut()) == expected
                };
                record(label, ok as u32);
                errors += (!ok) as u32;
            }
            let addr = GetProcAddress(module, b"AppPolicyGetProcessTerminationMethod\0".as_ptr());
            let mut method = -1i32;
            let ok = if addr == 0 {
                false
            } else {
                let query: unsafe extern "system" fn(H, *mut i32) -> i32 =
                    core::mem::transmute(addr);
                query(H::MAX - 3, &mut method) == 0 && method == 0 && query(0, &mut method) == 87
            };
            check!("inet-policy", ok);
            check!("inet-unload", FreeLibrary(module) != 0);
        }
        let mut wow = [0u16; 260];
        let count = GetSystemWow64DirectoryW(wow.as_mut_ptr(), 260);
        check!(
            "inet-wow",
            count >= 9
                && count < 260
                && wow[count as usize] == 0
                && wow[count as usize - 9..count as usize]
                    .iter()
                    .zip(b"\\syswow64")
                    .all(|(&c, b)| c < 128 && (c as u8).eq_ignore_ascii_case(b))
        );
        let mut uuid = null_mut();
        check!(
            "inet-uuid",
            UuidToStringA([1u32, 0, 0, 0].as_ptr(), &mut uuid) == 0
                && !uuid.is_null()
                && core::slice::from_raw_parts(uuid, 37)
                    == b"00000001-0000-0000-0000-000000000000\0"
        );
        check!(
            "inet-rpc-free",
            RpcStringFreeA(&mut uuid) == 0 && uuid.is_null()
        );
        let mut bytes = [0u8; 16];
        let mut len = 16;
        check!(
            "inet-decode",
            CryptStringToBinaryW(
                w(b"aGVsbG8=\0").as_ptr(),
                0,
                1,
                bytes.as_mut_ptr(),
                &mut len,
                0,
                0
            ) != 0
                && len == 5
                && &bytes[..5] == b"hello"
        );
        check!(
            "inet-pton",
            inet_pton(23, b"::1\0".as_ptr(), bytes.as_mut_ptr()) == 1
                && bytes[..15] == [0; 15]
                && bytes[15] == 1
        );
        let snapshot = CreateToolhelp32Snapshot(6, 0);
        let mut t = [0u32; 7];
        t[0] = 28;
        let mut p = [0u64; 71];
        p[0] = 568;
        let first = Thread32First(snapshot, t.as_mut_ptr()) != 0;
        let saved = t[2];
        let walk = Process32FirstW(snapshot, p.as_mut_ptr()) != 0;
        let tid = GetCurrentThreadId();
        let pid = GetCurrentProcessId();
        let mut found = false;
        if first {
            loop {
                if t[2] == tid && t[3] == pid {
                    found = true
                }
                if Thread32Next(snapshot, t.as_mut_ptr()) == 0 {
                    break;
                }
            }
        }
        check!(
            "inet-thread-walk",
            first && walk && found && GetLastError() == 18
        );
        check!(
            "inet-rewind",
            Thread32First(snapshot, t.as_mut_ptr()) != 0
                && t[2] == saved
                && CloseHandle(snapshot) != 0
        );
        let mut file = [0u16; 260];
        let mut hi = 1;
        let n = GetModuleFileNameW(0, file.as_mut_ptr(), 260);
        check!(
            "inet-file",
            n > 0
                && n < 260
                && matches!(
                    GetCompressedFileSizeW(file.as_ptr(), &mut hi),
                    1..=0xfffffffe
                )
                && hi == 0
        );
        check!("inet-shell", GetShellWindow() != 0);
        let mut token = 0;
        let mut dup = 0;
        let mut size = 0;
        let mut kind = 0;
        check!(
            "inet-dup",
            OpenProcessToken(H::MAX, 10, &mut token) != 0
                && DuplicateToken(token, 2, &mut dup) != 0
                && GetTokenInformation(dup, 8, (&raw mut kind) as H, 4, &mut size) != 0
                && kind == 2
                && size == 4
        );
        if token != 0 {
            CloseHandle(token);
        }
        if dup != 0 {
            check!("inet-dup-close", CloseHandle(dup) != 0);
        }
        let s = w(b"O:SYG:BAD:(A;;GA;;;WD)\0");
        let mut sd = 0;
        let mut out = null_mut();
        check!(
            "inet-sddl",
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                s.as_ptr(),
                1,
                &mut sd,
                null_mut()
            ) != 0
                && ConvertSecurityDescriptorToStringSecurityDescriptorW(
                    sd, 1, 7, &mut out, &mut size
                ) != 0
                && size == s.len() as u32
                && !out.is_null()
                && core::slice::from_raw_parts(out, s.len()) == s
        );
        if sd != 0 {
            LocalFree(sd);
        }
        if !out.is_null() {
            check!("inet-free", LocalFree(out as H) == 0);
        }
        let input = b"https://example.com:8443/f?x#f\0";
        let mut host = [0u8; 16];
        let mut u: Url = core::mem::zeroed();
        u.size = size_of::<Url>() as u32;
        u.host = host.as_mut_ptr();
        u.host_len = 16;
        u.path_len = 1;
        u.extra_len = 1;
        check!(
            "inet-url",
            InternetCrackUrlA(input.as_ptr(), 0, 0, &mut u) != 0
                && u.protocol == 4
                && u.port == 8443
                && u.host_len == 11
                && &host[..12] == b"example.com\0"
                && u.path_len == 2
                && u.path == input.as_ptr().add(24).cast_mut()
                && u.extra_len == 4
        );
        u.path = null_mut();
        u.extra = null_mut();
        u.host_len = 3;
        check!(
            "inet-small",
            InternetCrackUrlA(input.as_ptr(), 0, 0, &mut u) == 0
                && GetLastError() == 122
                && u.host_len == 12
        );
        let mut data = [0u64; 64];
        check!("inet-wsa", WSAStartup(0x202, data.as_mut_ptr()) == 0);
        let mut endpoint = w(b"127.0.0.1:8080\0");
        let mut address: Address = core::mem::zeroed();
        let mut length = 16;
        let mut text = [0u16; 32];
        let mut cap = 32;
        check!(
            "inet-endpoint",
            WSAStringToAddressW(endpoint.as_mut_ptr(), 2, 0, &mut address, &mut length) == 0
                && address.port.to_be() == 8080
                && WSAAddressToStringW(&mut address, 16, 0, text.as_mut_ptr(), &mut cap) == 0
                && cap == 15
                && text[..15] == w(b"127.0.0.1:8080\0")
        );
        let server = socket(2, 1, 6);
        let mut addr = Address {
            family: 2,
            port: 0,
            ip: u32::from_ne_bytes([127, 0, 0, 1]),
            zero: [0; 8],
        };
        let mut len = 16;
        check!(
            "inet-listen",
            server != H::MAX
                && bind(server, &addr, 16) == 0
                && getsockname(server, &mut addr, &mut len) == 0
                && listen(server, 1) == 0
        );
        let thread = CreateThread(0, 0, serve, server, 0, null_mut());
        check!("inet-thread", thread != 0);
        let session = InternetOpenA(b"DeadOS probe\0".as_ptr(), 1, 0, 0, 0);
        check!(
            "inet-session",
            session != 0 && InternetSetOptionA(session, 6, &5000, 4) != 0
        );
        let conn = InternetConnectA(
            session,
            b"127.0.0.1\0".as_ptr(),
            u16::from_be(addr.port),
            0,
            0,
            3,
            0,
            0,
        );
        check!("inet-connect", conn != 0);
        let req = HttpOpenRequestA(
            conn,
            0,
            b"/probe\0".as_ptr(),
            b"HTTP/1.0\0".as_ptr(),
            0,
            0,
            0x84080000,
            7,
        );
        check!("inet-req", req != 0);
        SENT.store(false, Ordering::Relaxed);
        check!(
            "inet-callback",
            InternetSetStatusCallbackA(req, progress as *const () as H) != H::MAX
        );
        check!("inet-send", HttpSendRequestA(req, 0, 0, 0, 0) != 0);
        check!("inet-notified", SENT.load(Ordering::Relaxed));
        let mut short = 0;
        check!(
            "inet-short-status",
            HttpQueryInfoA(req, 19, null_mut(), &mut short, 0) == 0
                && GetLastError() == 122
                && short == 4
        );
        let mut status = 0u32;
        let mut n = 4;
        check!(
            "inet-status",
            HttpQueryInfoA(req, 0x20000013, (&raw mut status).cast(), &mut n, 0) != 0
                && status == 200
                && n == 4
        );
        let mut buf = [0; 32];
        let mut b: Buffers = core::mem::zeroed();
        b.size = size_of::<Buffers>() as u32;
        b.buffer = buf.as_mut_ptr();
        b.length = 32;
        check!(
            "inet-body",
            InternetReadFileExA(req, &mut b, 0, 0) != 0 && b.length == 5 && &buf[..5] == b"hello"
        );
        b.length = 32;
        check!(
            "inet-eof",
            InternetReadFileExA(req, &mut b, 0, 0) != 0 && b.length == 0
        );
        check!(
            "inet-close",
            InternetCloseHandle(req) != 0
                && InternetCloseHandle(conn) != 0
                && InternetCloseHandle(session) != 0
        );
        closesocket(server);
        check!(
            "inet-clean",
            WaitForSingleObject(thread, 5000) == 0 && CloseHandle(thread) != 0 && WSACleanup() == 0
        );
    }
    errors
}
