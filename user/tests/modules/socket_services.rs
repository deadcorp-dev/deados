#![no_std]
#![no_main]
use core::{ffi::c_void, ptr::null_mut};
use deados_bindings::*;
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
use deados_bindings::ws2_32::*;
unsafe fn bound(kind: i32) -> (usize, SockAddrIn) {
    unsafe {
        let id = socket(2, kind, 0);
        require(id != usize::MAX, 20);
        let mut a = SockAddrIn {
            family: 2,
            ip: htonl(0x7f000001),
            ..Default::default()
        };
        require(bind(id, &a, 16) == 0, 21);
        let mut len = 16;
        require(
            getsockname(id, &mut a, &mut len) == 0 && a.port != 0 && len == 16,
            22,
        );
        (id, a)
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        WSASetLastError(12345);
        require(WSAGetLastError() == 12345, 1);
        require(
            socket(2, 1, 0) == usize::MAX && WSAGetLastError() == 10093,
            2,
        );
        let mut w = core::mem::MaybeUninit::uninit();
        require(
            WSAStartup(0x202, w.as_mut_ptr()) == 0 && w.assume_init_ref().version == 0x202,
            3,
        );
        require(
            WSAStartup(0x202, w.as_mut_ptr()) == 0 && WSACleanup() == 0,
            4,
        );
        let ip = inet_addr(c"127.0.0.1".as_ptr().cast());
        require(ip == htonl(0x7f000001) && *inet_ntoa(ip) == 49, 5);
        let mut a = SockAddrIn {
            family: 2,
            port: htons(80),
            ip,
            ..Default::default()
        };
        let mut buf = [0u8; 256];
        let mut len = 256;
        require(
            WSAAddressToStringA(&mut a, 16, null_mut(), buf.as_mut_ptr(), &mut len) == 0
                && len == 13
                && &buf[..13] == b"127.0.0.1:80\0",
            6,
        );
        require(gethostname(buf.as_mut_ptr(), 256) == 0 && buf[0] != 0, 7);
        let h = gethostbyname(c"localhost".as_ptr().cast());
        require(!h.is_null() && (*h).family == 2 && (*h).length == 4, 8);
        require(!gethostbyaddr((&raw const ip).cast(), 4, 2).is_null(), 9);
        let t = c"tcp".as_ptr().cast();
        let service = getservbyname(c"http".as_ptr().cast(), t);
        require(
            !service.is_null() && ntohs((*service).port as u16) == 80,
            10,
        );
        require(!getservbyport(htons(80) as i32, t).is_null(), 11);
        let (listener, addr) = bound(1);
        require(listen(listener, 4) == 0, 23);
        let client = socket(2, 1, 0);
        require(connect(client, &addr, 16) == 0, 24);
        let peer = accept(listener, null_mut(), null_mut());
        require(peer != usize::MAX, 25);
        let mut opt = 1i32;
        let mut size = 4;
        require(
            setsockopt(client, 6, 1, (&raw const opt).cast(), 4) == 0,
            26,
        );
        opt = 0;
        require(
            getsockopt(client, 6, 1, (&raw mut opt).cast(), &mut size) == 0 && opt != 0,
            27,
        );
        let mut nonblock = 1;
        require(
            ioctlsocket(peer, 0x8004667eu32 as i32, &mut nonblock) == 0,
            28,
        );
        require(
            recv(peer, buf.as_mut_ptr(), 9, 0) == -1 && WSAGetLastError() == 10035,
            29,
        );
        require(send(client, b"hello".as_ptr(), 5, 0) == 5, 30);
        let mut set = FdSet {
            count: 1,
            sockets: [peer; 64],
        };
        let timeout = TimeVal {
            seconds: 2,
            micros: 0,
        };
        require(
            select(0, &mut set, null_mut(), null_mut(), &timeout) == 1
                && __WSAFDIsSet(peer, &set) != 0,
            31,
        );
        require(recv(peer, buf.as_mut_ptr(), 5, 2) == 5, 32);
        require(
            recv(peer, buf.as_mut_ptr(), 5, 0) == 5 && &buf[..5] == b"hello",
            33,
        );
        require(shutdown(client, 1) == 0, 34);
        require(
            select(0, &mut set, null_mut(), null_mut(), &timeout) == 1
                && recv(peer, buf.as_mut_ptr(), 4, 0) == 0,
            35,
        );
        let (u, dst) = bound(2);
        let (v, src) = bound(2);
        require(sendto(v, b"abc".as_ptr(), 3, 0, &dst, 16) == 3, 36);
        set.sockets[0] = u;
        require(
            select(0, &mut set, null_mut(), null_mut(), &timeout) == 1,
            37,
        );
        size = 16;
        require(
            recvfrom(u, buf.as_mut_ptr(), 8, 0, &mut a, &mut size) == 3
                && a.port == src.port
                && &buf[..3] == b"abc",
            38,
        );
        let short = TimeVal {
            seconds: 0,
            micros: 10000,
        };
        require(
            select(0, &mut set, null_mut(), null_mut(), &short) == 0 && set.count == 0,
            39,
        );
        for id in [u, v, client, peer, listener] {
            require(closesocket(id) == 0, 40)
        }
        require(
            closesocket(listener) == -1 && WSAGetLastError() == 10038,
            41,
        );
        require(
            WSACleanup() == 0 && WSACleanup() == -1 && WSAGetLastError() == 10093,
            42,
        );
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
