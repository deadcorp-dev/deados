//! No event channels, query handles or rendering contexts.
use crate::SetLastError;
fn reject(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EvtQuery(
    _session: usize,
    _path: *const u16,
    _query: *const u16,
    _flags: u32,
) -> usize {
    reject(50) as usize
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EvtCreateRenderContext(
    _count: u32,
    _paths: *const *const u16,
    _flags: u32,
) -> usize {
    reject(50) as usize
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EvtNext(
    _set: usize,
    _size: u32,
    _events: *mut usize,
    _timeout: u32,
    _flags: u32,
    _returned: *mut u32,
) -> i32 {
    reject(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EvtRender(
    _context: usize,
    _event: usize,
    _flags: u32,
    _size: u32,
    _data: *mut u8,
    _used: *mut u32,
    _properties: *mut u32,
) -> i32 {
    reject(6)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EvtClose(_handle: usize) -> i32 {
    reject(6)
}
