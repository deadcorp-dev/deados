//! Basic Winsock 2 forms without connect data, QOS or conditional accept.
use super::*;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAAccept(
    id: usize,
    addr: *mut SockAddrIn,
    len: *mut i32,
    condition: usize,
    _data: usize,
) -> usize {
    if condition != 0 {
        return call(BAD, |net| {
            net.get(id)?;
            Err(UNSUPPORTED)
        });
    }
    unsafe { accept(id, addr, len) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAConnect(
    id: usize,
    addr: *const SockAddrIn,
    len: i32,
    caller: *const c_void,
    callee: *mut c_void,
    send_qos: *const c_void,
    group_qos: *const c_void,
) -> i32 {
    if !caller.is_null() || !callee.is_null() || !send_qos.is_null() || !group_qos.is_null() {
        return call(-1, |net| {
            net.get(id)?;
            Err(UNSUPPORTED)
        });
    }
    unsafe { connect(id, addr, len) }
}
unsafe fn order<T: Copy>(id: usize, value: T, out: *mut T) -> i32 {
    call(-1, |net| {
        net.get(id)?;
        if out.is_null() {
            return Err(FAULT);
        }
        unsafe { out.write_unaligned(value) }
        Ok(0)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSAHtonl(id: usize, value: u32, out: *mut u32) -> i32 {
    unsafe { order(id, value.to_be(), out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSANtohl(id: usize, value: u32, out: *mut u32) -> i32 {
    unsafe { order(id, u32::from_be(value), out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WSANtohs(id: usize, value: u16, out: *mut u16) -> i32 {
    unsafe { order(id, u16::from_be(value), out) }
}
