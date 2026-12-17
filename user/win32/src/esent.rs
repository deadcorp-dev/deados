//! There is no ESE engine. Reject initialization before touching any database.
use core::ffi::c_void;
const FEATURE_NOT_AVAILABLE: i32 = -1001;
const INVALID_INSTANCE: i32 = -1115;
const INVALID_SESSION: i32 = -1104;
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetCreateInstanceW(_instance: *mut usize, _name: *const u16) -> i32 {
    FEATURE_NOT_AVAILABLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetInit(_instance: *mut usize) -> i32 {
    FEATURE_NOT_AVAILABLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetSetSystemParameterW(
    _instance: *mut usize,
    _session: usize,
    _id: u32,
    _param: usize,
    _text: *const u16,
) -> i32 {
    FEATURE_NOT_AVAILABLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetTerm(_instance: usize) -> i32 {
    INVALID_INSTANCE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetBeginSessionW(
    _instance: usize,
    _session: *mut usize,
    _user: *const u16,
    _password: *const u16,
) -> i32 {
    INVALID_INSTANCE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetAttachDatabase2W(
    _session: usize,
    _file: *const u16,
    _pages: u32,
    _flags: u32,
) -> i32 {
    INVALID_SESSION
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetOpenDatabaseW(
    _session: usize,
    _path: *const u16,
    _connect: *const u16,
    _id: *mut u32,
    _flags: u32,
) -> i32 {
    INVALID_SESSION
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetOpenTableW(
    _session: usize,
    _db: u32,
    _name: *const u16,
    _params: *const c_void,
    _size: u32,
    _flags: u32,
    _table: *mut usize,
) -> i32 {
    INVALID_SESSION
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetCloseTable(_session: usize, _table: usize) -> i32 {
    INVALID_SESSION
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetGetTableColumnInfoW(
    _session: usize,
    _table: usize,
    _name: *const u16,
    _out: *mut c_void,
    _size: u32,
    _level: u32,
) -> i32 {
    INVALID_SESSION
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetMove(
    _session: usize,
    _table: usize,
    _rows: i32,
    _flags: u32,
) -> i32 {
    INVALID_SESSION
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn JetRetrieveColumn(
    _session: usize,
    _table: usize,
    _column: u32,
    _data: *mut c_void,
    _size: u32,
    _actual: *mut u32,
    _flags: u32,
    _info: *mut c_void,
) -> i32 {
    INVALID_SESSION
}
