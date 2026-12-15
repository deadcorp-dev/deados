//! AMD64 UEFI 2.11 interface prefixes. Unused service slots are opaque.
//! See UEFI sections 4, 5, 7, 9, 12 and 13.
use core::ffi::c_void;
use core::mem::{offset_of, size_of};
pub type Handle = *mut c_void;
pub type Status = usize;
pub const ERROR: usize = 1 << 63;
pub const INVALID_PARAMETER: Status = ERROR | 2;
pub const LOAD_ERROR: Status = ERROR | 1;
pub const LOADER_CODE: u32 = 1;
pub const LOADER_DATA: u32 = 2;
pub const MAX_ADDRESS: u32 = 1;

#[repr(C)]
#[derive(PartialEq, Eq)]
pub struct Guid(u32, u16, u16, [u8; 8]);
pub const IMAGE: Guid = Guid(
    0x5b1b31a1,
    0x9562,
    0x11d2,
    [0x8e, 0x3f, 0, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
);
pub const FS: Guid = Guid(
    0x964e5b22,
    0x6459,
    0x11d2,
    [0x8e, 0x39, 0, 0xa0, 0xc9, 0x69, 0x72, 0x3b],
);
pub const GOP: Guid = Guid(
    0x9042a9de,
    0x23dc,
    0x4a38,
    [0x96, 0xfb, 0x7a, 0xde, 0xd0, 0x80, 0x51, 0x6a],
);
pub const EDID_ACTIVE: Guid = Guid(
    0xbd8c1056,
    0x9f36,
    0x44ec,
    [0x92, 0xa8, 0xa6, 0x33, 0x7f, 0x81, 0x79, 0x86],
);
#[repr(C)]
pub struct Edid {
    pub size: u32,
    pub data: *const u8,
}
const _: () = assert!(size_of::<Edid>() == 16 && offset_of!(Edid, data) == 8);
pub const ACPI2: Guid = Guid(
    0x8868e871,
    0xe4f1,
    0x11d3,
    [0xbc, 0x22, 0, 0x80, 0xc7, 0x3c, 0x88, 0x81],
);
pub const ACPI1: Guid = Guid(
    0xeb9d2d30,
    0x2d88,
    0x11d3,
    [0x9a, 0x16, 0, 0x90, 0x27, 0x3f, 0xc1, 0x4d],
);
#[repr(C)]
pub struct Header {
    pub signature: u64,
    pub revision: u32,
    pub size: u32,
    crc: u32,
    reserved: u32,
}
#[repr(C)]
pub struct System {
    pub header: Header,
    vendor: Handle,
    revision: u32,
    in_handle: Handle,
    pub input: *mut Input,
    pub out_handle: Handle,
    pub output: *mut Output,
    err_handle: Handle,
    error: Handle,
    runtime: Handle,
    pub services: *mut Services,
    pub count: usize,
    pub tables: *const Config,
}
#[repr(C)]
pub struct Config {
    pub guid: Guid,
    pub address: *const u8,
}
#[repr(C)]
pub struct Key {
    pub scan: u16,
    pub ch: u16,
}
#[repr(C)]
pub struct Input {
    reset: usize,
    pub read: unsafe extern "efiapi" fn(*mut Self, *mut Key) -> Status,
}
#[repr(C)]
pub struct Output {
    reset: usize,
    pub print: unsafe extern "efiapi" fn(*mut Self, *const u16) -> Status,
    unused: [usize; 4],
    pub clear: unsafe extern "efiapi" fn(*mut Self) -> Status,
}
#[repr(C)]
pub struct Services {
    pub header: Header,
    tpl: [usize; 2],
    pub allocate: unsafe extern "efiapi" fn(u32, u32, usize, *mut u64) -> Status,
    pub free: unsafe extern "efiapi" fn(u64, usize) -> Status,
    pub map:
        unsafe extern "efiapi" fn(*mut usize, *mut u8, *mut usize, *mut usize, *mut u32) -> Status,
    pool: usize,
    pub free_pool: unsafe extern "efiapi" fn(Handle) -> Status,
    events: [usize; 9],
    pub handle: unsafe extern "efiapi" fn(Handle, *const Guid, *mut Handle) -> Status,
    reserved: usize,
    register_notify: usize,
    pub locate_handle:
        unsafe extern "efiapi" fn(u32, *const Guid, Handle, *mut usize, *mut Handle) -> Status,
    protocols: [usize; 6],
    pub exit: unsafe extern "efiapi" fn(Handle, usize) -> Status,
    next: usize,
    pub stall: unsafe extern "efiapi" fn(usize) -> Status,
    pub watchdog: unsafe extern "efiapi" fn(usize, u64, usize, *const u16) -> Status,
    devices: [usize; 7],
    pub locate: unsafe extern "efiapi" fn(*const Guid, Handle, *mut Handle) -> Status,
}
#[repr(C)]
pub struct LoadedImage {
    revision: u32,
    parent: Handle,
    system: *mut System,
    pub device: Handle,
}
#[repr(C)]
pub struct FileSystem {
    revision: u64,
    pub root: unsafe extern "efiapi" fn(*mut Self, *mut *mut File) -> Status,
}
#[repr(C)]
pub struct File {
    revision: u64,
    pub open: unsafe extern "efiapi" fn(*mut Self, *mut *mut Self, *const u16, u64, u64) -> Status,
    pub close: unsafe extern "efiapi" fn(*mut Self) -> Status,
    delete: usize,
    pub read: unsafe extern "efiapi" fn(*mut Self, *mut usize, *mut u8) -> Status,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ModeInfo {
    pub version: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub masks: [u32; 4],
    pub stride: u32,
}
#[repr(C)]
pub struct Mode {
    pub count: u32,
    pub index: u32,
    pub info: *const ModeInfo,
    pub size: usize,
    pub base: u64,
    pub bytes: usize,
}
#[repr(C)]
pub struct Graphics {
    pub query: unsafe extern "efiapi" fn(*mut Self, u32, *mut usize, *mut *mut ModeInfo) -> Status,
    pub set: unsafe extern "efiapi" fn(*mut Self, u32) -> Status,
    blt: usize,
    pub mode: *const Mode,
}
const _: () = assert!(
    size_of::<Guid>() == 16
        && size_of::<System>() == 120
        && offset_of!(System, services) == 96
        && offset_of!(Services, allocate) == 40
        && offset_of!(Services, handle) == 152
        && offset_of!(Services, locate_handle) == 176
        && offset_of!(Services, exit) == 232
        && offset_of!(Services, stall) == 248
        && offset_of!(Services, locate) == 320
        && offset_of!(LoadedImage, device) == 24
        && offset_of!(File, read) == 32
        && offset_of!(Output, clear) == 48
        && size_of::<ModeInfo>() == 36
        && offset_of!(Mode, base) == 24
        && offset_of!(Graphics, mode) == 24
);
