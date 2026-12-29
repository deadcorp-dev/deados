//! Windows and guest comparison using loopback only.
use super::{H, record};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Addr {
    family: u16,
    port: u16,
    ip: u32,
    zero: [u8; 8],
}
#[repr(C)]
struct Buf {
    len: u32,
    ptr: *mut u8,
}

#[repr(C)]
struct Info<const N: usize> {
    flags: u32,
    family: i32,
    kind: i32,
    protocol: i32,
    len: usize,
    canon: usize,
    addr: *const Addr,
    tail: [usize; N],
}
#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAStartup(version: u16, out: *mut u64) -> i32;
    fn WSAEnumProtocolsW(filter: *const i32, out: *mut u32, len: *mut u32) -> i32;
    fn WSCEnumProtocols(filter: *const i32, out: *mut u32, len: *mut u32, error: *mut i32) -> i32;
    fn WSCGetProviderPath(
        provider: *const u32,
        out: *mut u16,
        len: *mut i32,
        error: *mut i32,
    ) -> i32;
    fn WSADuplicateSocketW(s: H, pid: u32, out: *mut u32) -> i32;
    fn WSAEnumNameSpaceProvidersW(len: *mut u32, out: *mut H) -> i32;
    fn WSASetServiceW(query: *const H, operation: i32, flags: u32) -> i32;
    fn WSALookupServiceBeginW(query: *const H, flags: u32, out: *mut H) -> i32;
    fn WSALookupServiceNextW(handle: H, flags: u32, len: *mut u32, out: *mut H) -> i32;
    fn WSALookupServiceEnd(handle: H) -> i32;
    fn WSAGetLastError() -> i32;
    fn WSACleanup() -> i32;
    fn getaddrinfo(
        host: *const u8,
        service: *const u8,
        hints: *const Info<1>,
        out: *mut *mut Info<1>,
    ) -> i32;
    fn freeaddrinfo(out: *mut Info<1>);
    fn GetAddrInfoW(
        host: *const u16,
        service: *const u16,
        hints: *const Info<1>,
        out: *mut *mut Info<1>,
    ) -> i32;
    fn FreeAddrInfoW(out: *mut Info<1>);
    fn GetAddrInfoExW(
        host: *const u16,
        service: *const u16,
        namespace: u32,
        provider: H,
        hints: H,
        out: *mut *mut Info<4>,
        timeout: H,
        ov: H,
        cb: H,
        handle: H,
    ) -> i32;
    fn GetAddrInfoExCancel(handle: *mut H) -> i32;
    fn WSAGetOverlappedResult(
        id: H,
        ov: *mut H,
        bytes: *mut u32,
        wait: i32,
        flags: *mut u32,
    ) -> i32;
    fn FreeAddrInfoExW(out: *mut Info<4>);
    fn WSASocketW(family: i32, kind: i32, protocol: i32, info: H, group: u32, flags: u32) -> H;
    fn bind(s: H, a: *const Addr, n: i32) -> i32;
    fn getsockname(s: H, a: *mut Addr, n: *mut i32) -> i32;
    fn connect(s: H, a: *const Addr, n: i32) -> i32;
    fn closesocket(s: H) -> i32;
    #[link_ordinal(5)]
    fn getpeername(s: H, a: *mut Addr, n: *mut i32) -> i32;
    #[link_ordinal(14)]
    fn ntohl(n: u32) -> u32;
    fn inet_ntop(family: i32, ip: *const u8, dest: *mut u8, len: usize) -> *const u8;
    fn WSACreateEvent() -> H;
    fn WSASetEvent(event: H) -> i32;
    fn WSAResetEvent(event: H) -> i32;
    fn WSACloseEvent(event: H) -> i32;
    fn WSAWaitForMultipleEvents(n: u32, a: *const H, all: i32, time: u32, alert: i32) -> u32;
    fn WSAEventSelect(s: H, event: H, mask: u32) -> i32;
    fn WSAEnumNetworkEvents(s: H, event: H, events: *mut u32) -> i32;
    fn WSAIoctl(
        s: H,
        op: u32,
        input: H,
        inlen: u32,
        out: *mut u32,
        len: u32,
        n: *mut u32,
        ov: H,
        cb: H,
    ) -> i32;
    fn WSASend(s: H, b: *const Buf, count: u32, n: *mut u32, flags: u32, ov: H, cb: H) -> i32;
    fn WSASendTo(
        s: H,
        b: *const Buf,
        count: u32,
        n: *mut u32,
        flags: u32,
        a: *const Addr,
        l: i32,
        ov: H,
        cb: H,
    ) -> i32;
    fn WSARecv(s: H, b: *const Buf, count: u32, n: *mut u32, flags: *mut u32, ov: H, cb: H) -> i32;
    fn WSARecvFrom(
        s: H,
        b: *const Buf,
        count: u32,
        n: *mut u32,
        flags: *mut u32,
        a: *mut Addr,
        l: *mut i32,
        ov: H,
        cb: H,
    ) -> i32;
}

pub unsafe fn test(guest: bool) -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($key:expr,$e:expr) => {{
            let ok = $e;
            record($key, ok as u32);
            if !ok {
                failures += 1;
            }
        }};
    }
    unsafe {
        let mut data = [0u64; 51];
        if WSAStartup(0x202, data.as_mut_ptr()) != 0 {
            return 1;
        }
        check!("ntohl", ntohl(0x12345678) == 0x78563412);
        let mut info = core::ptr::null_mut();
        let hints = Info {
            flags: 4,
            family: 2,
            kind: 1,
            protocol: 6,
            len: 0,
            canon: 0,
            addr: core::ptr::null(),
            tail: [0],
        };
        let result = getaddrinfo(
            c"127.0.0.1".as_ptr().cast(),
            c"443".as_ptr().cast(),
            &hints,
            &mut info,
        );
        check!(
            "address",
            result == 0
                && !info.is_null()
                && (*info).len == 16
                && (*(*info).addr).port == 443u16.to_be()
                && (*(*info).addr).ip == 0x0100007f
        );
        if result == 0 {
            freeaddrinfo(info);
        }
        info = core::ptr::null_mut();
        let result = getaddrinfo(c"bad".as_ptr().cast(), core::ptr::null(), &hints, &mut info);
        check!("numeric-reject", result == 11001 && info.is_null());
        let result = GetAddrInfoW(
            super::w(b"127.0.0.1\0").as_ptr(),
            super::w(b"22\0").as_ptr(),
            &hints,
            &mut info,
        );
        check!(
            "address-wide",
            result == 0 && !info.is_null() && (*info).len == 16
                && (*(*info).addr).port == 22u16.to_be()
                && (*(*info).addr).ip == 0x0100007f
        );
        if result == 0 {
            FreeAddrInfoW(info);
        }
        info = core::ptr::null_mut();
        let result = GetAddrInfoW(
            super::w(b"bad\0").as_ptr(), core::ptr::null(), &hints, &mut info,
        );
        check!("numeric-reject-wide", result == 11001 && info.is_null());
        let mut wide = core::ptr::null_mut();
        let result = GetAddrInfoExW(
            super::w(b"127.0.0.1\0").as_ptr(),
            super::w(b"80\0").as_ptr(),
            0,
            0,
            0,
            &mut wide,
            0,
            0,
            0,
            0,
        );
        check!(
            "address-ex",
            result == 0
                && !wide.is_null()
                && (*wide).len == 16
                && (*(*wide).addr).port == 80u16.to_be()
        );
        if result == 0 {
            FreeAddrInfoExW(wide);
        }
        let event = WSACreateEvent();
        let host = super::w(b"127.0.0.1\0");
        let port = super::w(b"80\0");
        for cancel in [false, true] {
            let mut ov = [0, 0, 0, event];
            let mut id = 0usize;
            wide = core::ptr::null_mut();
            WSAResetEvent(event);
            let start = GetAddrInfoExW(
                host.as_ptr(),
                port.as_ptr(),
                0,
                0,
                0,
                &mut wide,
                0,
                ov.as_mut_ptr() as H,
                0,
                &mut id as *mut H as H,
            );
            let cancelled = if cancel && start == 997 && id != 0 {
                GetAddrInfoExCancel(&mut id)
            } else {
                6
            };
            let finished =
                start == 0 || start == 997 && WSAWaitForMultipleEvents(1, &event, 0, 3000, 0) == 0;
            let good = finished
                && ((cancelled == 0 && wide.is_null() && ov[0] == 10111)
                    || (cancelled == 6
                        && !wide.is_null()
                        && (*wide).len == 16
                        && (*(*wide).addr).port == 80u16.to_be()));
            check!(
                if cancel {
                    "lookup-cancel"
                } else {
                    "lookup-complete"
                },
                good
            );
            if !wide.is_null() {
                FreeAddrInfoExW(wide)
            }
        }
        check!("lookup-event-close", WSACloseEvent(event) != 0);
        let mut dst = [0u8; 46];
        let ip = [127, 0, 0, 1];
        check!(
            "ntop",
            !inet_ntop(2, ip.as_ptr(), dst.as_mut_ptr(), 46).is_null()
                && dst[0] == 49
                && dst[8] == 49
                && dst[9] == 0
        );
        let mut ip6 = [0; 16];
        ip6[15] = 1;
        check!(
            "ntop6",
            !inet_ntop(23, ip6.as_ptr(), dst.as_mut_ptr(), 46).is_null()
                && dst[0] == 58
                && dst[1] == 58
                && dst[2] == 49
                && dst[3] == 0
        );
        let e = WSACreateEvent();
        check!(
            "socket-event",
            e != 0
                && WSASetEvent(e) != 0
                && WSAWaitForMultipleEvents(1, &e, 0, 10, 0) == 0
                && WSAResetEvent(e) != 0
                && WSAWaitForMultipleEvents(1, &e, 0, 0, 0) == 258
        );
        let mut size = 0;
        let mut storage = [0usize; 1024];
        check!(
            "ns-size",
            WSAEnumNameSpaceProvidersW(&mut size, core::ptr::null_mut()) == -1 && size >= 40
        );
        size = 8192;
        check!(
            "ns-list",
            WSAEnumNameSpaceProvidersW(&mut size, storage.as_mut_ptr()) > 0
                && storage[4] != 0
                && *(storage[4] as *const u16) != 0
        );
        if guest {
            let addr = Addr {
                family: 2,
                ip: 0x0100007f,
                port: 4080u16.to_be(),
                ..Addr::default()
            };
            // The probe is AMD64. Each WSAQUERYSETW field occupies one slot.
            let class = [0x8c1ac6ddu32, 0x446dde66, 0x5b212db2, 0xa127db9f];
            let name = [65u16, 66, 0];
            let pair = [0usize, 0, &addr as *const _ as usize, 16, 2 | (17 << 32)];
            let mut query = [0usize; 15];
            query[0] = 120;
            query[1] = name.as_ptr() as usize;
            query[2] = class.as_ptr() as usize;
            query[5] = 10;
            query[11] = 1;
            query[12] = pair.as_ptr() as usize;
            check!("svc-register", WSASetServiceW(query.as_ptr(), 0, 0) == 0);
            query[11] = 0;
            query[12] = 0;
            let mut handle = 0;
            check!(
                "svc-start",
                WSALookupServiceBeginW(query.as_ptr(), 0x130, &mut handle) == 0
            );
            check!("svc-remove", WSASetServiceW(query.as_ptr(), 1, 0) == 0);
            let mut bytes = 120;
            check!(
                "svc-size",
                WSALookupServiceNextW(handle, 0, &mut bytes, storage.as_mut_ptr()) == -1
                    && WSAGetLastError() == 10014
                    && bytes > 120
                    && bytes <= 8192
            );
            check!(
                "svc-read",
                WSALookupServiceNextW(handle, 0, &mut bytes, storage.as_mut_ptr()) == 0
                    && storage[1] != 0
                    && *(storage[1] as *const u16) == 65
                    && storage[2] != 0
                    && *(storage[2] as *const u32) == class[0]
                    && storage[11] == 1
                    && storage[12] != 0
                    && *((storage[12] as *const H).add(2)) != 0
                    && (*(*((storage[12] as *const H).add(2)) as *const Addr)).port == addr.port
            );
            check!(
                "svc-end",
                WSALookupServiceNextW(handle, 0, &mut bytes, storage.as_mut_ptr()) == -1
                    && WSAGetLastError() == 10110
            );
            check!(
                "svc-close",
                WSALookupServiceEnd(handle) == 0 && WSALookupServiceEnd(handle) == -1
            );
        }
        let filter = [6, 0];
        let mut size = 0;
        let mut err = 0;
        let mut protocols = [0u32; 157 * 48];
        check!(
            "protocol-size",
            WSAEnumProtocolsW(filter.as_ptr(), core::ptr::null_mut(), &mut size) == -1
                && size >= 628
        );
        size = core::mem::size_of_val(&protocols) as u32;
        check!(
            "protocol-filter",
            WSAEnumProtocolsW(filter.as_ptr(), protocols.as_mut_ptr(), &mut size) > 0
                && protocols[23] == 6
        );
        size = core::mem::size_of_val(&protocols) as u32;
        check!(
            "protocol-spi",
            WSCEnumProtocols(filter.as_ptr(), protocols.as_mut_ptr(), &mut size, &mut err) > 0
                && protocols[23] == 6
        );
        let mut path = [0u16; 512];
        let mut plen = 512;
        check!(
            "provider-path",
            WSCGetProviderPath(
                protocols.as_ptr().add(5),
                path.as_mut_ptr(),
                &mut plen,
                &mut err
            ) == 0
                && path[0] != 0
        );
        let rx = WSASocketW(2, 2, 17, 0, 0, 1);
        let tx = WSASocketW(2, 2, 17, 0, 0, 1);
        let mut local = Addr {
            family: 2,
            ip: u32::from_ne_bytes(ip),
            ..Default::default()
        };
        let mut remote = Addr::default();
        let mut len = 16;
        check!(
            "wsasocket",
            tx != H::MAX
                && rx != H::MAX
                && bind(rx, &local, 16) == 0
                && getsockname(rx, &mut local, &mut len) == 0
        );
        check!("select-event", WSAEventSelect(rx, e, 1 | 4) == 0);
        let mut msg = *b"abcd";
        let mut out = [0u8; 4];
        let input = [
            Buf {
                len: 2,
                ptr: msg.as_mut_ptr(),
            },
            Buf {
                len: 2,
                ptr: msg.as_mut_ptr().add(2),
            },
        ];
        let output = [
            Buf {
                len: 1,
                ptr: out.as_mut_ptr(),
            },
            Buf {
                len: 3,
                ptr: out.as_mut_ptr().add(1),
            },
        ];
        let mut bytes = 0;
        check!(
            "send-to",
            WSASendTo(tx, input.as_ptr(), 2, &mut bytes, 0, &local, 16, 0, 0) == 0 && bytes == 4
        );
        let mut events = [0u32; 11];
        check!(
            "read-event",
            WSAWaitForMultipleEvents(1, &e, 0, 500, 0) == 0
                && WSAEnumNetworkEvents(rx, e, events.as_mut_ptr()) == 0
                && events[0] == 1
                && WSAWaitForMultipleEvents(1, &e, 0, 0, 0) == 258
        );
        let mut available = 0;
        check!(
            "ioctl",
            WSAIoctl(rx, 0x4004667f, 0, 0, &mut available, 4, &mut bytes, 0, 0) == 0
                && available == 4
                && bytes == 4
        );
        let mut flags = 0;
        check!(
            "recv-from",
            WSARecvFrom(
                rx,
                output.as_ptr(),
                2,
                &mut bytes,
                &mut flags,
                &mut remote,
                &mut len,
                0,
                0
            ) == 0
                && bytes == 4
                && out == msg
                && remote.port != 0
        );
        check!(
            "peer",
            connect(tx, &local, 16) == 0
                && getpeername(tx, &mut remote, &mut len) == 0
                && remote.port == local.port
        );
        msg[0] = 42;
        check!(
            "send",
            WSASend(tx, input.as_ptr(), 2, &mut bytes, 0, 0, 0) == 0 && bytes == 4
        );
        check!(
            "recv",
            WSAWaitForMultipleEvents(1, &e, 0, 500, 0) == 0
                && WSARecv(rx, output.as_ptr(), 2, &mut bytes, &mut flags, 0, 0) == 0
                && bytes == 4
                && out == msg
        );
        let ready = WSACreateEvent();
        let sent = WSACreateEvent();
        let mut read_ov = [0, 0, 0, ready];
        let mut write_ov = [0, 0, 0, sent];
        check!(
            "socket-pending",
            WSARecv(
                rx,
                output.as_ptr(),
                2,
                &mut bytes,
                &mut flags,
                read_ov.as_mut_ptr() as H,
                0
            ) == -1
                && WSAGetLastError() == 997
        );
        check!(
            "socket-incomplete",
            WSAGetOverlappedResult(rx, read_ov.as_mut_ptr(), &mut bytes, 0, &mut flags) == 0
                && WSAGetLastError() == 996
        );
        msg[0] = 77;
        let posted = WSASend(
            tx,
            input.as_ptr(),
            2,
            &mut bytes,
            0,
            write_ov.as_mut_ptr() as H,
            0,
        );
        check!(
            "socket-written",
            (posted == 0 || WSAGetLastError() == 997)
                && WSAWaitForMultipleEvents(1, &sent, 0, 2000, 0) == 0
                && WSAGetOverlappedResult(tx, write_ov.as_mut_ptr(), &mut bytes, 1, &mut flags)
                    != 0
                && bytes == 4
        );
        check!(
            "socket-received",
            WSAWaitForMultipleEvents(1, &ready, 0, 2000, 0) == 0
                && WSAGetOverlappedResult(rx, read_ov.as_mut_ptr(), &mut bytes, 1, &mut flags) != 0
                && bytes == 4
                && out == msg
                && flags == 0
        );
        check!(
            "socket-events-close",
            WSACloseEvent(ready) != 0 && WSACloseEvent(sent) != 0
        );
        check!(
            "duplicate-ticket",
            WSADuplicateSocketW(tx, super::GetCurrentProcessId(), protocols.as_mut_ptr()) == 0
        );
        let alias = WSASocketW(-1, -1, -1, protocols.as_ptr() as H, 0, 0);
        check!(
            "duplicate-lifetime",
            alias != H::MAX
                && closesocket(tx) == 0
                && getpeername(alias, &mut remote, &mut len) == 0
                && remote.port == local.port
        );
        check!(
            "socket-close",
            closesocket(rx) == 0
                && closesocket(alias) == 0
                && WSACloseEvent(e) != 0
                && WSACleanup() == 0
        );
    }
    failures
}
