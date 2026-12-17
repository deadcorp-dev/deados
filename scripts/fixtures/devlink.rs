//! AMD64 development link interoperability probe, identical PE on both hosts.
use super::*;
#[path = "lab/mod.rs"]
mod lab;
use deados_protection::tls::{Client, Error, Wire};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn Sleep(ms: u32);
}
#[link(name = "bcryptprimitives", kind = "raw-dylib")]
unsafe extern "system" {
    fn ProcessPrng(p: *mut u8, n: usize) -> i32;
}
#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut usize) -> i32;
    fn WSACleanup() -> i32;
    fn WSAGetLastError() -> u32;
    fn getaddrinfo(
        name: *const u8,
        service: *const u8,
        hints: *const c_void,
        output: *mut *mut AddressInfo,
    ) -> i32;
    fn freeaddrinfo(info: *mut AddressInfo);
    fn socket(family: i32, kind: i32, protocol: i32) -> usize;
    fn connect(s: usize, address: *const u8, len: i32) -> i32;
    fn closesocket(s: usize) -> i32;
    fn send(s: usize, p: *const u8, n: i32, flags: i32) -> i32;
    fn recv(s: usize, p: *mut u8, n: i32, flags: i32) -> i32;
    fn setsockopt(s: usize, level: i32, key: i32, value: *const u32, size: i32) -> i32;
}
#[repr(C)]
struct AddressInfo {
    flags: i32,
    family: i32,
    kind: i32,
    protocol: i32,
    size: usize,
    name: *mut u8,
    address: *mut u8,
    next: *mut AddressInfo,
}
const _: () = {
    assert!(size_of::<AddressInfo>() == 48);
    assert!(core::mem::offset_of!(AddressInfo, address) == 32);
};

fn dns() -> Result<(), u32> {
    trace(c"devlink DNS lookup");
    let mut list = ptr::null_mut();
    let hints = AddressInfo {
        flags: 0,
        family: 2,
        kind: 1,
        protocol: 0,
        size: 0,
        name: ptr::null_mut(),
        address: ptr::null_mut(),
        next: ptr::null_mut(),
    };
    let status = unsafe {
        getaddrinfo(
            c"example.com".as_ptr().cast(),
            ptr::null(),
            (&raw const hints).cast(),
            &mut list,
        )
    };
    if status != 0 {
        return Err(status as u32);
    }
    if list.is_null() {
        return Err(13);
    }
    let valid = unsafe {
        (*list).family == 2
            && (*list).size == 16
            && !(*list).address.is_null()
            && matches!((*list).address.add(4).read(), 1..=126 | 128..=223)
    };
    unsafe {
        freeaddrinfo(list);
    }
    if !valid {
        return Err(13);
    }
    trace(c"devlink DNS verified");
    show(b"Resolved example.com");
    Ok(())
}

struct Socket(usize);
impl Drop for Socket {
    fn drop(&mut self) {
        unsafe {
            closesocket(self.0);
        }
    }
}
impl Wire for Socket {
    fn send_all(&mut self, mut data: &[u8]) -> Result<(), Error> {
        while !data.is_empty() {
            let n = unsafe { send(self.0, data.as_ptr(), data.len() as i32, 0) };
            if n <= 0 {
                return Err(Error::Io);
            }
            data = &data[n as usize..];
        }
        Ok(())
    }
    fn read_all(&mut self, mut data: &mut [u8]) -> Result<(), Error> {
        while !data.is_empty() {
            let n = unsafe { recv(self.0, data.as_mut_ptr(), data.len() as i32, 0) };
            if n <= 0 {
                return Err(Error::Io);
            }
            data = &mut data[n as usize..];
        }
        Ok(())
    }
}

fn file(name: &str, write: bool) -> Result<Owned, u32> {
    let mut path = [0; 512];
    let len = unsafe { GetModuleFileNameW(0, path.as_mut_ptr(), 512) } as usize;
    if len == 0 || len >= path.len() {
        return Err(206);
    }
    let at = path[..len].iter().rposition(|&x| x == 92).ok_or(3u32)? + 1;
    if name.len() + at >= path.len() {
        return Err(206);
    }
    path[at..].fill(0);
    for (out, c) in path[at..].iter_mut().zip(name.encode_utf16()) {
        *out = c;
    }
    unsafe {
        // Never overwrite an existing source file or captured log.
        let h = CreateFileW(
            path.as_ptr(),
            if write { 0x40000000 } else { 0x80000000 },
            1,
            0,
            if write { 1 } else { 3 },
            0,
            0,
        );
        if h == usize::MAX {
            return Err(GetLastError());
        }
        Ok(Owned(h))
    }
}

fn read(name: &str, out: &mut [u8]) -> Result<usize, u32> {
    let input = file(name, false)?;
    let mut size = 0;
    let mut n = 0;
    unsafe {
        if GetFileSizeEx(input.0, &mut size) == 0 {
            return Err(GetLastError());
        }
        if size > out.len() as u64 {
            return Err(223);
        }
        if ReadFile(input.0, out.as_mut_ptr(), size as u32, &mut n, 0) == 0 {
            return Err(GetLastError());
        }
    }
    if u64::from(n) != size {
        return Err(38);
    }
    Ok(n as usize)
}

fn write(h: usize, data: &[u8]) -> Result<(), u32> {
    let mut n = 0;
    if unsafe { WriteFile(h, data.as_ptr(), data.len() as u32, &mut n, 0) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    if n as usize != data.len() {
        return Err(29);
    }
    Ok(())
}

fn show(message: &[u8]) {
    let h = unsafe { GetStdHandle(-11i32 as u32) };
    let _ = write(h, message);
    let _ = write(h, b"\r\n");
}

fn command(out: &mut [u8]) -> Result<usize, u32> {
    let line = unsafe { GetCommandLineW() };
    let mut n = 0;
    while n < 4096 && unsafe { line.add(n).read() } != 0 {
        n += 1;
    }
    if n == 4096 {
        return Err(206);
    }
    let line = unsafe { core::slice::from_raw_parts(line, n) };
    let mut quoted = false;
    let split = line
        .iter()
        .position(|&c| {
            if c == 34 {
                quoted = !quoted;
            }
            !quoted && c <= 32
        })
        .unwrap_or(n);
    let mut pos = 0;
    for ch in char::decode_utf16(line[split..].iter().copied().skip_while(|c| *c <= 32)) {
        let ch = ch.map_err(|_| 87u32)?;
        if pos + ch.len_utf8() > out.len() {
            return Err(206);
        }
        pos += ch.encode_utf8(&mut out[pos..]).len();
    }
    if pos == 0 {
        out[..6].copy_from_slice(b"status");
        return Ok(6);
    }
    if &out[..pos] == b"log" {
        out[3] = 32;
        return Ok(4 + read("build.log", &mut out[4..])?);
    }
    if !matches!(
        &out[..pos],
        b"status"
            | b"fetch"
            | b"build"
            | b"dns"
            | b"serve"
            | b"serve-screen"
            | b"wlan-worker"
            | b"gen6-worker"
            | b"wlan-handshake"
    ) && !out[..pos].starts_with(b"ask ")
        && !out[..pos].starts_with(b"serve ")
        && !out[..pos].starts_with(b"serve-screen ")
    {
        show(b"dc status | dns | fetch | build | log | ask <question> | serve | serve-screen | wlan-handshake");
        return Err(87);
    }
    Ok(pos)
}

fn build() -> Result<(), u32> {
    trace(c"devlink local build");
    let log = file("build.log", true)?;
    let mut logged = Ok(());
    let mut capture = |data: &[u8]| {
        show(data);
        if logged.is_ok() {
            logged = write(log.0, data);
        }
    };
    let result = launch_to(
        br"rust\bin\rustc.exe",
        b"--edition=2024 -Cpanic=abort -O --emit=obj work.rs -o work.obj",
        &mut capture,
    );
    if result.is_ok() {
        capture(b"Compiled work.obj\r\n");
    }
    result.and(logged)?;
    trace(c"devlink compile verified");
    Ok(())
}

fn trace(s: &'static core::ffi::CStr) {
    unsafe { OutputDebugStringA(s.as_ptr().cast()) }
}

fn run() -> Result<(), u32> {
    let mut request = [0; 4097];
    let n = command(&mut request[2..])?;
    if &request[2..n + 2] == b"wlan-handshake" {
        if !lab::handshake_check() {
            return Err(13);
        }
        show(b"Synthetic WPA2 handshake passed. Intel framing and CCMP passed. No radio access.");
        return Ok(());
    }
    if &request[2..n + 2] == b"wlan-worker" {
        return lab::worker();
    }
    if &request[2..n + 2] == b"gen6-worker" {
        return lab::gen6_worker();
    }
    if &request[2..n + 2] == b"dns" {
        return dns();
    }
    if &request[2..n + 2] == b"build" {
        return build();
    }
    let fetch = &request[2..n + 2] == b"fetch";
    request[..2].copy_from_slice(&(n as u16).to_be_bytes());
    let mut words = request[2..n + 2].split(|&b| b == b' ');
    let verb = words.next().unwrap();
    let session = matches!(verb, b"serve" | b"serve-screen");
    let mut config = [0; 38];
    if session {
        let drive = match (words.next(), words.next()) {
            (None, None) => b'D',
            (Some([c]), None) if (b'D'..=b'K').contains(&c.to_ascii_uppercase()) => {
                c.to_ascii_uppercase()
            }
            _ => return Err(87),
        };
        lab::pair(&mut config, drive)?;
    } else if read("link.bin", &mut config)? != 38 {
        return Err(13);
    }
    let mut address = [0u8; 16];
    address[0] = 2;
    address[2..8].copy_from_slice(&config[..6]);
    let mut random = [0u8; 32];
    if unsafe { ProcessPrng(random.as_mut_ptr(), 32) } == 0 {
        return Err(21);
    }
    let s = Socket(unsafe { socket(2, 1, 6) });
    if s.0 == usize::MAX {
        return Err(unsafe { WSAGetLastError() });
    }
    for key in [0x1005, 0x1006] {
        if unsafe { setsockopt(s.0, 65535, key, &240000, 4) } != 0 {
            return Err(unsafe { WSAGetLastError() });
        }
    }
    trace(c"devlink connecting");
    for attempt in 0..80 {
        if unsafe { connect(s.0, address.as_ptr(), 16) } == 0 {
            break;
        }
        let error = unsafe { WSAGetLastError() };
        if error != 10051 || attempt == 79 {
            return Err(error);
        }
        unsafe {
            Sleep(125);
        }
    }
    trace(c"devlink TCP connected");
    let channel = Client::connect(s, config[6..].try_into().unwrap(), &random);
    deados_protection::clear(&mut config);
    let mut channel = channel.map_err(|e| 20000 + e as u32)?;
    trace(c"devlink TLS authenticated");
    if session {
        return lab::serve(channel, verb == b"serve-screen");
    }
    channel.send(&request[..n + 2]).map_err(|_| 20100u32)?;
    let mut reply = [0; 4097];
    let n = channel.receive(&mut reply).map_err(|_| 20101u32)?;
    channel.close().map_err(|_| 20103u32)?;
    if n == 0 {
        return Err(20102);
    }
    if reply[0] != 0 {
        show(&reply[1..n]);
        return Err(20104);
    }
    if fetch {
        let output = file("work.rs", true)?;
        write(output.0, &reply[1..n])?;
        show(b"Saved work.rs");
    } else {
        if &request[2..8] == b"status" && !reply[1..n].starts_with(b"Codex ready ") {
            return Err(20102);
        }
        show(&reply[1..n]);
    }
    trace(c"devlink reply verified");
    Ok(())
}

pub(super) fn main() -> ! {
    let mut data = [0usize; 64];
    let mut code = unsafe { WSAStartup(0x202, data.as_mut_ptr()) } as u32;
    if code == 0 {
        code = run().err().unwrap_or(0);
        unsafe {
            WSACleanup();
        }
    }
    if code != 0 {
        status(code);
    }
    unsafe { ExitProcess(code) }
}
