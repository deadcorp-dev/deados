//! This profile has no SCM database or service handles. A kernel object
//! handle is never interchangeable with an SC_HANDLE.
use crate::{Handle, SetLastError};
fn invalid_service() -> i32 {
    unsafe { SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenSCManagerA(
    _machine: *const u8,
    _database: *const u8,
    _access: u32,
) -> Handle {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenServiceA(
    _manager: Handle,
    _name: *const u8,
    _access: u32,
) -> Handle {
    invalid_service();
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateServiceA(
    _manager: Handle,
    _name: *const u8,
    _display: *const u8,
    _access: u32,
    _kind: u32,
    _start: u32,
    _error: u32,
    _path: *const u8,
    _group: *const u8,
    _tag: *mut u32,
    _dependencies: *const u8,
    _account: *const u8,
    _password: *const u8,
) -> Handle {
    invalid_service();
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StartServiceA(
    _service: Handle,
    _count: u32,
    _args: *const *const u8,
) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ControlService(
    _service: Handle,
    _control: u32,
    _status: *mut u8,
) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteService(_service: Handle) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseServiceHandle(_service: Handle) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryServiceConfigA(
    _service: Handle,
    _config: *mut u8,
    _capacity: u32,
    _needed: *mut u32,
) -> i32 {
    invalid_service()
}

// The SCM profile rejects manager creation before reading names.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenSCManagerW(
    _machine: *const u16,
    _database: *const u16,
    _access: u32,
) -> Handle {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenServiceW(
    _manager: Handle,
    _name: *const u16,
    _access: u32,
) -> Handle {
    invalid_service();
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryServiceConfigW(
    _service: Handle,
    _config: *mut u8,
    _capacity: u32,
    _needed: *mut u32,
) -> i32 {
    invalid_service()
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateServiceW(
    _manager: Handle,
    _name: *const u16,
    _display: *const u16,
    _access: u32,
    _kind: u32,
    _start: u32,
    _error: u32,
    _binary: *const u16,
    _group: *const u16,
    _tag: *mut u32,
    _dependencies: *const u16,
    _account: *const u16,
    _password: *const u16,
) -> Handle {
    invalid_service() as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChangeServiceConfigW(
    _service: Handle,
    _kind: u32,
    _start: u32,
    _error: u32,
    _binary: *const u16,
    _group: *const u16,
    _tag: *mut u32,
    _dependencies: *const u16,
    _account: *const u16,
    _password: *const u16,
    _display: *const u16,
) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryServiceObjectSecurity(
    _service: Handle,
    _info: u32,
    _descriptor: *mut u8,
    _size: u32,
    _needed: *mut u32,
) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetServiceObjectSecurity(
    _service: Handle,
    _info: u32,
    _descriptor: *const u8,
) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryServiceStatus(_service: Handle, _out: *mut u32) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StartServiceW(
    _service: Handle,
    _count: u32,
    _args: *const *const u16,
) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetServiceStatus(_status: Handle, _state: *const u32) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn StartServiceCtrlDispatcherW(_table: *const core::ffi::c_void) -> i32 {
    unsafe { SetLastError(1063) }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterServiceCtrlHandlerExW(
    _name: *const u16,
    _handler: usize,
    _context: usize,
) -> Handle {
    unsafe { SetLastError(1063) }
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QueryServiceStatusEx(
    _service: Handle,
    _level: i32,
    _buffer: *mut u8,
    _size: u32,
    _needed: *mut u32,
) -> i32 {
    invalid_service()
}

// No event log service is present. Ordinary file handles cannot address logs.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenEventLogA(_server: *const u8, _source: *const u8) -> Handle {
    unsafe { SetLastError(50) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadEventLogW(
    _log: Handle,
    _flags: u32,
    _offset: u32,
    _buffer: *mut u8,
    _size: u32,
    _read: *mut u32,
    _needed: *mut u32,
) -> i32 {
    invalid_service()
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseEventLog(_log: Handle) -> i32 {
    invalid_service()
}
