//! Local export symbols and frame walking. Minidump writing is unavailable.
mod symbols;
use crate::{Handle, SetLastError};
use core::ffi::c_void;
fn unsupported() -> i32 {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymEnumerateModules(
    _process: Handle,
    _callback: usize,
    _context: *mut c_void,
) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymGetModuleInfo(
    _process: Handle,
    _address: u32,
    _module: *mut c_void,
) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SymGetSymFromAddr(
    _process: Handle,
    _address: u32,
    _displacement: *mut u32,
    _symbol: *mut c_void,
) -> i32 {
    unsupported()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn MiniDumpWriteDump(
    _process: Handle,
    _pid: u32,
    _file: Handle,
    _kind: u32,
    _exception: *const c_void,
    _streams: *const c_void,
    _callback: *const c_void,
) -> i32 {
    unsupported()
}
