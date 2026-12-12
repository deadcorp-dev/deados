//! Common-dialog ABI declarations, with no GUI fallback or allocation policy.
use crate::Handle;
use core::ffi::c_void;

/// OPENFILENAMEW.
#[repr(C)]
pub struct OpenFileName {
    pub size: u32,
    pub window: Handle,
    pub instance: Handle,
    pub filter: *const u16,
    pub custom_filter: *mut u16,
    pub custom_filter_size: u32,
    pub filter_index: u32,
    pub file: *mut u16,
    pub max_file: u32,
    pub file_title: *mut u16,
    pub max_file_title: u32,
    pub directory: *const u16,
    pub title: *const u16,
    pub flags: u32,
    pub file_offset: u16,
    pub extension_offset: u16,
    pub default_extension: *const u16,
    pub parameter: isize,
    pub hook: Option<unsafe extern "system" fn(Handle, u32, usize, isize) -> usize>,
    pub template_name: *const u16,
    pub reserved: *mut c_void,
    pub reserved_flags: u32,
    pub extended_flags: u32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<OpenFileName>() == 152);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<OpenFileName>() == 88);

#[link(name = "comdlg32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetOpenFileNameW(info: *mut OpenFileName) -> i32;
    pub fn GetSaveFileNameW(info: *mut OpenFileName) -> i32;
    pub fn CommDlgExtendedError() -> u32;
}
