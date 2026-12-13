//! Pointer-free ADVAPI requests shared by both PE machines.
pub const OPEN: u64 = 0;
pub const CREATE: u64 = 1;
pub const CLOSE: u64 = 2;
pub const QUERY: u64 = 3;
pub const SET: u64 = 4;
pub const REMOVE_VALUE: u64 = 5;
pub const REMOVE_KEY: u64 = 6;
pub const ENUM: u64 = 7;
/// Native calls carry a captured array of seven zero-extended arguments.
pub const NATIVE_OPEN: u64 = 8;
pub const NATIVE_CREATE: u64 = 9;
pub const NATIVE_SET: u64 = 10;
pub const NATIVE_DELETE: u64 = 11;
/// Return name, value type and bytes at a zero-based value index.
pub const ENUM_VALUE: u64 = 12;
/// Current desktop token profile, shared with the volatile HKCU root.
pub const PROFILE_PATH: &[u8] = br"\REGISTRY\USER\S-1-5-18";
pub const MAX_DATA: usize = 2048;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Request {
    pub root: u32,
    pub access: u32,
    pub options: u32,
    /// Value type, enumeration index or returned create disposition.
    pub kind: u32,
    pub size: u32,
    pub units: u32,
    pub name: [u16; 512],
    pub data: [u8; MAX_DATA],
}
const _: () = {
    assert!(core::mem::size_of::<Request>() == 3096);
    assert!(core::mem::align_of::<Request>() == 4);
    assert!(core::mem::offset_of!(Request, name) == 24);
    assert!(core::mem::offset_of!(Request, data) == 1048);
};
