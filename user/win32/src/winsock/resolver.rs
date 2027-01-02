//! IPv4 resolution for the same IPv4 and service namespace as
//! gethostbyname/getservbyname. Result nodes own their address and name.
use super::*;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Hints {
    flags: u32,
    family: i32,
    kind: i32,
    protocol: i32,
}

#[repr(C)]
pub struct AddrInfo<T = u8> {
    hints: Hints,
    len: usize,
    name: *mut T,
    addr: *mut SockAddrIn,
    next: *mut Self,
}
#[repr(C)]
pub struct AddrInfoEx {
    hints: Hints,
    len: usize,
    name: *mut u16,
    addr: *mut SockAddrIn,
    blob: *mut c_void,
    blob_len: usize,
    provider: *mut c_void,
    next: *mut Self,
}
const _: () = {
    assert!(size_of::<Hints>() == 16);
    assert!(size_of::<AddrInfo>() == 16 + 4 * size_of::<usize>());
    assert!(size_of::<AddrInfo<u16>>() == size_of::<AddrInfo>());
    assert!(core::mem::offset_of!(AddrInfo<u16>, addr) == 16 + 2 * size_of::<usize>());
    assert!(size_of::<AddrInfoEx>() == 16 + 7 * size_of::<usize>());
    assert!(core::mem::offset_of!(AddrInfoEx, addr) == 16 + 2 * size_of::<usize>());
    assert!(core::mem::offset_of!(AddrInfoEx, next) == 16 + 6 * size_of::<usize>());
};

#[repr(C)]
struct Node<I, T> {
    public: I,
    address: SockAddrIn,
    canonical: [T; 256],
}

pub(super) fn ipv4(name: &[u8], numeric: bool) -> Result<u32> {
    if let Some(address) = parse(name) {
        return Ok(address);
    }
    let text = name.strip_suffix(b".").unwrap_or(name);
    if numeric
        || text.is_empty()
        || text.len() > 253
        || text.iter().all(|c| c.is_ascii_digit() || *c == b'.')
        || text.rsplit(|c| *c == b'.').next().is_some_and(|label| {
            label.eq_ignore_ascii_case(b"invalid") || label.eq_ignore_ascii_case(b"localhost")
        })
    {
        return Err(11001);
    }
    let mut random = [0; 4];
    if !crate::random::fill(&mut random) {
        return Err(11002);
    }
    let token = u64::from(u32::from_ne_bytes(random));
    let status = unsafe {
        crate::arch::service(
            deados_abi::DNS_SERVICE,
            &[0, token, text.as_ptr() as u64, text.len() as u64],
        )
    };
    if status != 0 {
        return Err(status as u32);
    }
    loop {
        transport::wait_query(token as u32);
        let result = unsafe { crate::arch::service(deados_abi::DNS_SERVICE, &[1, token]) };
        if result & deados_abi::DNS_ADDRESS != 0 {
            return Ok(result as u32);
        }
        if result != 0 {
            return Err(result as u32);
        }
    }
}

fn resolve(node: Option<&[u8]>, service: Option<&[u8]>, h: Hints) -> Result<SockAddrIn> {
    if !locked(|n| n.users != 0) {
        return Err(NOT_STARTED);
    }
    if node.is_none() && service.is_none() {
        return Err(11001);
    }
    if !matches!(h.family, 0 | 2) {
        return Err(10047);
    }
    if h.flags & !0x80f != 0 {
        return Err(10022);
    }
    if !matches!(h.kind, 0 | TCP | UDP) {
        return Err(10044);
    }
    if !matches!(h.protocol, 0 | 6 | 17) || matches!((h.kind, h.protocol), (TCP, 17) | (UDP, 6)) {
        return Err(10043);
    }
    let ip = match node {
        None if h.flags & 1 != 0 => 0,
        None => LOCAL,
        Some(name)
            if h.flags & 4 == 0
                && (name.is_empty()
                    || name.eq_ignore_ascii_case(COMPUTER)
                    || name.eq_ignore_ascii_case(b"localhost")) =>
        {
            LOCAL
        }
        Some(name) => ipv4(name, h.flags & 4 != 0)?,
    };
    let port = match service {
        None | Some([]) => 0,
        Some(digits) if digits.iter().all(u8::is_ascii_digit) => digits
            .iter()
            .try_fold(0u16, |n, &c| {
                n.checked_mul(10)?.checked_add((c - b'0') as u16)
            })
            .ok_or(10109u32)?,
        Some(_) if h.flags & 8 != 0 => return Err(11001),
        Some(s) => SERVICES
            .iter()
            .find(|(name, _, proto)| {
                let tcp = *proto == b"tcp\0";
                s.eq_ignore_ascii_case(&name[..name.len() - 1])
                    && (h.kind == 0 || h.kind == if tcp { TCP } else { UDP })
                    && (h.protocol == 0 || h.protocol == if tcp { 6 } else { 17 })
            })
            .map(|(_, port, _)| *port)
            .ok_or(10109u32)?,
    };
    Ok(SockAddrIn {
        family: 2,
        ip,
        port: port.to_be(),
        zero: [0; 8],
    })
}

unsafe fn allocate<I, T: Copy + From<u8>>(
    name: Option<&[u8]>,
    service: Option<&[u8]>,
    h: Hints,
    build: impl FnOnce(Hints, *mut SockAddrIn, *mut T) -> I,
) -> Result<*mut I> {
    let address = resolve(name, service, h)?;
    let memory =
        unsafe { HeapAlloc(GetProcessHeap(), 8, size_of::<Node<I, T>>()) }.cast::<Node<I, T>>();
    if memory.is_null() {
        return Err(8);
    }
    // The returned record is the first field. The heap owns the complete
    // node and the paired free never depends on mutable caller fields.
    unsafe {
        let addr = &raw mut (*memory).address;
        addr.write(address);
        let mut canon = ptr::null_mut();
        if h.flags & 2 != 0
            && let Some(s) = name
        {
            canon = (&raw mut (*memory).canonical).cast::<T>();
            for (i, &c) in s.iter().enumerate() {
                canon.add(i).write(c.into());
            }
        }
        let public = &raw mut (*memory).public;
        public.write(build(
            Hints {
                family: 2,
                flags: 0,
                ..h
            },
            addr,
            canon,
        ));
        Ok(public)
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn getaddrinfo(
    node: *const u8,
    service: *const u8,
    hints: *const AddrInfo,
    result: *mut *mut AddrInfo,
) -> i32 {
    let read = |s: *const u8| {
        if s.is_null() {
            Ok(None)
        } else {
            unsafe { text(s) }.map(Some)
        }
    };
    unsafe { lookup(hints, result, || Ok((read(node)?, read(service)?))) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetAddrInfoW(
    node: *const u16,
    service: *const u16,
    hints: *const AddrInfo<u16>,
    result: *mut *mut AddrInfo<u16>,
) -> i32 {
    let mut host = [0; 256];
    let mut port = [0; 256];
    unsafe {
        lookup(hints, result, || {
            Ok((ascii(node, &mut host)?, ascii(service, &mut port)?))
        })
    }
}

unsafe fn lookup<'a, T: Copy + From<u8>>(
    hints: *const AddrInfo<T>,
    result: *mut *mut AddrInfo<T>,
    names: impl FnOnce() -> Result<(Option<&'a [u8]>, Option<&'a [u8]>)>,
) -> i32 {
    if result.is_null() {
        return fail(FAULT, FAULT as i32);
    }
    unsafe { result.write(ptr::null_mut()) };
    let r = (|| unsafe {
        let h = if hints.is_null() {
            Hints::default()
        } else {
            (*hints).hints
        };
        let (node, service) = names()?;
        allocate(node, service, h, |hints, addr, name| AddrInfo {
            hints,
            len: 16,
            name,
            addr,
            next: ptr::null_mut(),
        })
    })();
    match r {
        Ok(v) => {
            unsafe { result.write(v) };
            0
        }
        Err(e) => fail(e, e as i32),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeAddrInfoW(info: *mut AddrInfo<u16>) {
    unsafe { freeaddrinfo(info.cast()) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn freeaddrinfo(info: *mut AddrInfo) {
    if !info.is_null() {
        unsafe { HeapFree(GetProcessHeap(), 0, info.cast()) };
    }
}

unsafe fn ascii<'a>(s: *const u16, buf: &'a mut [u8; 256]) -> Result<Option<&'a [u8]>> {
    if s.is_null() {
        return Ok(None);
    }
    let txt = unsafe { process::units(s, 255) }.ok_or(11001u32)?;
    for (i, &c) in txt.iter().enumerate() {
        buf[i] = u8::try_from(c).map_err(|_| 11001u32)?;
    }
    Ok(Some(&buf[..txt.len()]))
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetAddrInfoExW(
    node: *const u16,
    service: *const u16,
    namespace: u32,
    provider: *const c_void,
    hints: *const AddrInfoEx,
    result: *mut *mut AddrInfoEx,
    timeout: *const TimeVal,
    overlapped: *mut c_void,
    callback: *const c_void,
    cancel: *mut Handle,
) -> i32 {
    if result.is_null() {
        return fail(FAULT, FAULT as i32);
    }
    unsafe { result.write(ptr::null_mut()) };
    if !matches!(namespace, 0 | 12)
        || !provider.is_null()
        || !timeout.is_null()
        || !callback.is_null()
        || (overlapped.is_null() && !cancel.is_null())
    {
        return fail(UNSUPPORTED, UNSUPPORTED as i32);
    }
    let mut request = Request {
        hints: if hints.is_null() {
            Hints::default()
        } else {
            unsafe { (*hints).hints }
        },
        host: [0; 256],
        service: [0; 256],
        host_len: None,
        service_len: None,
    };
    let setup = (|| unsafe {
        request.host_len = ascii(node, &mut request.host)?.map(|s| s.len());
        request.service_len = ascii(service, &mut request.service)?.map(|s| s.len());
        Ok::<(), u32>(())
    })();
    if let Err(e) = setup {
        return fail(e, e as i32);
    }
    if !overlapped.is_null() {
        return unsafe { begin(request, result, overlapped.cast(), cancel) };
    }
    let r = request.run();
    match r {
        Ok(v) => {
            unsafe { result.write(v) };
            0
        }
        Err(e) => fail(e, e as i32),
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeAddrInfoExW(info: *mut AddrInfoEx) {
    if !info.is_null() {
        unsafe { HeapFree(GetProcessHeap(), 0, info.cast()) };
    }
}

use deados_bindings::kernel32::Overlapped;
#[derive(Clone, Copy)]
struct Request {
    hints: Hints,
    host: [u8; 256],
    service: [u8; 256],
    host_len: Option<usize>,
    service_len: Option<usize>,
}
impl Request {
    fn run(&self) -> Result<*mut AddrInfoEx> {
        unsafe {
            allocate(
                self.host_len.map(|n| &self.host[..n]),
                self.service_len.map(|n| &self.service[..n]),
                self.hints,
                |hints, addr, name| AddrInfoEx {
                    hints,
                    len: 16,
                    name,
                    addr,
                    blob: ptr::null_mut(),
                    blob_len: 0,
                    provider: ptr::null_mut(),
                    next: ptr::null_mut(),
                },
            )
        }
    }
}
pub(super) struct Resolution {
    id: usize,
    request: Request,
    ov: *mut Overlapped,
    out: *mut *mut AddrInfoEx,
    event: Handle,
}
impl Resolution {
    // Removing the request from the table transfers exclusive ownership
    // of the caller's completion record to the winner of the race.
    fn finish(self, value: Result<*mut AddrInfoEx>) {
        unsafe {
            self.out.write(value.unwrap_or(ptr::null_mut()));
            (&raw mut (*self.ov).offset)
                .cast::<usize>()
                .write_unaligned(self.out as usize);
            (*self.ov).internal_high = 0;
            (*self.ov).internal = value.err().unwrap_or(0) as usize;
            SetEvent(self.event);
            CloseHandle(self.event);
        }
    }
}
fn take(n: &mut Net, id: usize) -> Option<Resolution> {
    let i = n.resolutions.iter().position(|v| v.id == id)?;
    Some(n.resolutions.swap_remove(i))
}
pub(super) fn cancel_all(n: &mut Net) {
    for v in n.resolutions.drain(..) {
        v.finish(Err(10111))
    }
}
unsafe extern "system" fn worker(arg: *mut c_void) -> u32 {
    let id = arg as usize;
    let Some(input) = locked(|n| n.resolutions.iter().find(|r| r.id == id).map(|r| r.request))
    else {
        return 0;
    };
    let result = input.run();
    locked(|n| {
        if let Some(item) = take(n, id) {
            item.finish(result)
        } else if let Ok(p) = result {
            unsafe { FreeAddrInfoExW(p) }
        }
    });
    0
}
unsafe fn begin(
    request: Request,
    out: *mut *mut AddrInfoEx,
    ov: *mut Overlapped,
    cancel: *mut Handle,
) -> i32 {
    let result = locked(|net| unsafe {
        if net.users == 0 {
            return Err(NOT_STARTED);
        }
        if net.resolutions.iter().any(|r| r.ov == ov) {
            return Err(INVALID);
        }
        if net.resolutions.len() >= 32 {
            return Err(10055);
        }
        net.resolutions.try_reserve(1).map_err(|_| 10055u32)?;
        let id = net.next;
        net.next = net.next.checked_add(1).ok_or(10024u32)?;
        let event = extended::event_for(ov)?;
        let thread = CreateThread(
            ptr::null(),
            0,
            Some(worker),
            id as *mut c_void,
            0,
            ptr::null_mut(),
        );
        if thread == 0 {
            CloseHandle(event);
            return Err(10055);
        }
        CloseHandle(thread);
        (*ov).internal = 997;
        if !cancel.is_null() {
            cancel.write(id)
        }
        net.resolutions.push(Resolution {
            id,
            request,
            ov,
            out,
            event,
        });
        Ok(997u32)
    });
    let code = result.unwrap_or_else(|e| e);
    fail(code, code as i32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetAddrInfoExCancel(handle: *const Handle) -> i32 {
    if handle.is_null() {
        return fail(6, 6);
    }
    let id = unsafe { handle.read() };
    locked(|n| {
        if let Some(item) = take(n, id) {
            item.finish(Err(10111));
            0
        } else {
            fail(6, 6)
        }
    })
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn getnameinfo(
    addr: *const SockAddrIn,
    size: i32,
    host: *mut u8,
    host_len: u32,
    service: *mut u8,
    service_len: u32,
    flags: i32,
) -> i32 {
    if !locked(|n| n.users != 0) {
        return fail(NOT_STARTED, NOT_STARTED as i32);
    }
    if addr.is_null() || size < 16 {
        return fail(FAULT, FAULT as i32);
    }
    if flags & !31 != 0 {
        return fail(10022, 10022);
    }
    let address = unsafe { addr.read_unaligned() };
    if address.family != 2 {
        return fail(10047, 10047);
    }
    let want_host = !host.is_null() && host_len != 0;
    let want_service = !service.is_null() && service_len != 0;
    if !want_host && !want_service {
        return fail(11001, 11001);
    }
    let ip = address.ip.to_ne_bytes();
    let dotted = iphlp::dotted(ip);
    let name = if flags & 2 == 0 && ip == [127, 0, 0, 1] {
        &b"localhost"[..]
    } else {
        if want_host && flags & 6 == 4 {
            return fail(11001, 11001);
        }
        &dotted[..dotted.iter().position(|&b| b == 0).unwrap()]
    };
    let mut digits = [0u8; 5];
    let mut port = u16::from_be(address.port);
    let mut i = digits.len();
    loop {
        i -= 1;
        digits[i] = b'0' + (port % 10) as u8;
        port /= 10;
        if port == 0 {
            break;
        }
    }
    let protocol = if flags & 16 == 0 { b"tcp\0" } else { b"udp\0" };
    let number = SERVICES
        .iter()
        .find(|&&(_, p, proto)| {
            flags & 8 == 0 && p == u16::from_be(address.port) && proto == protocol
        })
        .map_or(&digits[i..], |&(name, _, _)| &name[..name.len() - 1]);
    if want_host && host_len as usize <= name.len()
        || want_service && service_len as usize <= number.len()
    {
        return fail(FAULT, FAULT as i32);
    }
    for (needed, dest, s) in [(want_host, host, name), (want_service, service, number)] {
        if needed {
            unsafe {
                ptr::copy_nonoverlapping(s.as_ptr(), dest, s.len());
                dest.add(s.len()).write(0)
            }
        }
    }
    0
}
