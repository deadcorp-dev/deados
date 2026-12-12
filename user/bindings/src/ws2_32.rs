//! Windows Sockets 2 ABI (winsock2.h and ws2def.h).
use core::{ffi::c_void, mem::offset_of};

#[repr(C)]
pub struct WsaData {
    pub version: u16,
    pub high: u16,
    #[cfg(target_arch = "x86")]
    pub description: [u8; 257],
    #[cfg(target_arch = "x86")]
    pub status: [u8; 129],
    pub sockets: u16,
    pub datagram: u16,
    pub vendor: *mut u8,
    #[cfg(target_arch = "x86_64")]
    pub description: [u8; 257],
    #[cfg(target_arch = "x86_64")]
    pub status: [u8; 129],
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
#[repr(C)]
pub struct SockAddrIn {
    pub family: u16,
    pub port: u16,
    pub ip: u32,
    pub zero: [u8; 8],
}
#[repr(C)]
pub struct FdSet {
    pub count: u32,
    pub sockets: [usize; 64],
}
#[repr(C)]
pub struct TimeVal {
    pub seconds: i32,
    pub micros: i32,
}
#[repr(C)]
pub struct HostEnt {
    pub name: *mut u8,
    pub aliases: *mut *mut u8,
    pub family: i16,
    pub length: i16,
    pub addresses: *mut *mut u8,
}
#[repr(C)]
pub struct ServEnt {
    pub name: *mut u8,
    pub aliases: *mut *mut u8,
    #[cfg(target_arch = "x86_64")]
    pub protocol: *mut u8,
    pub port: i16,
    #[cfg(target_arch = "x86")]
    pub protocol: *mut u8,
}
const _: () = {
    let wide = usize::BITS == 64;
    assert!(size_of::<WsaData>() == if wide { 408 } else { 400 });
    assert!(offset_of!(WsaData, vendor) == if wide { 8 } else { 396 });
    assert!(size_of::<SockAddrIn>() == 16 && offset_of!(SockAddrIn, ip) == 4);
    assert!(offset_of!(FdSet, sockets) == size_of::<usize>());
    assert!(size_of::<TimeVal>() == 8);
    assert!(size_of::<HostEnt>() == 4 * size_of::<usize>());
    assert!(offset_of!(ServEnt, port) == if wide { 24 } else { 8 });
};

#[cfg_attr(
    target_arch = "x86",
    link(name = "ws2_32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "ws2_32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn WSAGetLastError() -> i32;
    pub fn WSASetLastError(error: i32);
    pub fn WSAStartup(version: u16, data: *mut WsaData) -> i32;
    pub fn WSACleanup() -> i32;
    pub fn htonl(n: u32) -> u32;
    pub fn htons(n: u16) -> u16;
    pub fn ntohs(n: u16) -> u16;
    pub fn socket(family: i32, kind: i32, protocol: i32) -> usize;
    pub fn closesocket(id: usize) -> i32;
    pub fn bind(id: usize, addr: *const SockAddrIn, len: i32) -> i32;
    pub fn getsockname(id: usize, addr: *mut SockAddrIn, len: *mut i32) -> i32;
    pub fn listen(id: usize, backlog: i32) -> i32;
    pub fn connect(id: usize, addr: *const SockAddrIn, len: i32) -> i32;
    pub fn accept(id: usize, addr: *mut SockAddrIn, len: *mut i32) -> usize;
    pub fn shutdown(id: usize, how: i32) -> i32;
    pub fn send(id: usize, data: *const u8, len: i32, flags: i32) -> i32;
    pub fn sendto(
        id: usize,
        data: *const u8,
        len: i32,
        flags: i32,
        addr: *const SockAddrIn,
        size: i32,
    ) -> i32;
    pub fn recv(id: usize, data: *mut u8, len: i32, flags: i32) -> i32;
    pub fn recvfrom(
        id: usize,
        data: *mut u8,
        len: i32,
        flags: i32,
        addr: *mut SockAddrIn,
        size: *mut i32,
    ) -> i32;
    pub fn ioctlsocket(id: usize, cmd: i32, arg: *mut u32) -> i32;
    pub fn getsockopt(id: usize, level: i32, name: i32, data: *mut u8, size: *mut i32) -> i32;
    pub fn setsockopt(id: usize, level: i32, name: i32, data: *const u8, size: i32) -> i32;
    pub fn __WSAFDIsSet(id: usize, set: *const FdSet) -> i32;
    pub fn select(
        _nfds: i32,
        read: *mut FdSet,
        write: *mut FdSet,
        except: *mut FdSet,
        time: *const TimeVal,
    ) -> i32;
    pub fn inet_addr(name: *const u8) -> u32;
    pub fn inet_ntoa(ip: u32) -> *mut u8;
    pub fn WSAAddressToStringA(
        addr: *mut SockAddrIn,
        size: u32,
        protocol: *mut c_void,
        dst: *mut u8,
        len: *mut u32,
    ) -> i32;
    pub fn gethostname(dst: *mut u8, len: i32) -> i32;
    pub fn gethostbyname(name: *const u8) -> *mut HostEnt;
    pub fn gethostbyaddr(addr: *const u8, len: i32, family: i32) -> *mut HostEnt;
    pub fn getservbyname(name: *const u8, protocol: *const u8) -> *mut ServEnt;
    pub fn getservbyport(port: i32, protocol: *const u8) -> *mut ServEnt;
}
