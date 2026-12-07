//! Shell32 ABI declarations. Convenience and loading policy live in deados-helpers.
use crate::Handle;
use core::ffi::c_void;

/// SHELLEXECUTEINFOW; the final handle is the hIcon/hMonitor union.
#[repr(C)]
pub struct ExecuteInfo {
    pub size: u32,
    pub mask: u32,
    pub window: Handle,
    pub verb: *const u16,
    pub file: *const u16,
    pub parameters: *const u16,
    pub directory: *const u16,
    pub show: i32,
    pub instance: Handle,
    pub id_list: *mut c_void,
    pub class: *const u16,
    pub class_key: Handle,
    pub hot_key: u32,
    pub icon: Handle,
    pub process: Handle,
}
const _: () = assert!(size_of::<ExecuteInfo>() == 112);

/// DeadOS Shell service options. The standard RunFileDlg ordinal cannot carry
/// an initial command. This extension preserves standalone Run prefill without
/// making a shared dialog interpret its caller's process command line.
#[repr(C)]
pub struct RunDialogOptions {
    pub size: u32,
    pub flags: u32,
    pub owner: Handle,
    pub icon: Handle,
    pub directory: *const u16,
    pub title: *const u16,
    pub description: *const u16,
    pub initial_command: *const u16,
}
const _: () = assert!(size_of::<RunDialogOptions>() == 56);

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn ShellExecuteExW(info: *mut ExecuteInfo) -> i32;
    pub fn ShellAboutW(window: Handle, app: *const u16, other: *const u16, icon: Handle) -> i32;
    #[link_ordinal(61)]
    pub fn RunFileDlg(
        owner: Handle,
        icon: Handle,
        directory: *const u16,
        title: *const u16,
        description: *const u16,
        flags: u32,
    );
    /// Returns 1 after launch, 0 on cancel, and -1 on failure (GetLastError).
    pub fn SHRunDialogW(options: *const RunDialogOptions) -> isize;
}
