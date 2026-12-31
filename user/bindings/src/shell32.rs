//! Shell32 ABI declarations. Convenience and loading policy live in deados-helpers.
use crate::Handle;
use core::ffi::c_void;

/// Opaque ITEMIDLIST. Each SHITEMID begins with its byte count.
#[repr(C, packed)]
pub struct IdList {
    pub size: u16,
    pub data: [u8; 1],
}

#[repr(C)]
pub struct ShellFolder {
    pub vtable: *const ShellFolderVtable,
}
pub type BindFolder = unsafe extern "system" fn(
    *mut ShellFolder,
    *const IdList,
    *mut c_void,
    *const [u8; 16],
    *mut *mut c_void,
) -> i32;

#[repr(C)]
pub struct ShellFolderVtable {
    pub query:
        unsafe extern "system" fn(*mut ShellFolder, *const [u8; 16], *mut *mut c_void) -> i32,
    pub add_ref: unsafe extern "system" fn(*mut ShellFolder) -> u32,
    pub release: unsafe extern "system" fn(*mut ShellFolder) -> u32,
    pub parse: unsafe extern "system" fn(
        *mut ShellFolder,
        Handle,
        *mut c_void,
        *mut u16,
        *mut u32,
        *mut *mut IdList,
        *mut u32,
    ) -> i32,
    pub enumerate:
        unsafe extern "system" fn(*mut ShellFolder, Handle, u32, *mut *mut c_void) -> i32,
    pub bind: BindFolder,
    pub storage: BindFolder,
    pub compare:
        unsafe extern "system" fn(*mut ShellFolder, isize, *const IdList, *const IdList) -> i32,
    pub view: unsafe extern "system" fn(
        *mut ShellFolder,
        Handle,
        *const [u8; 16],
        *mut *mut c_void,
    ) -> i32,
    pub attributes:
        unsafe extern "system" fn(*mut ShellFolder, u32, *const *const IdList, *mut u32) -> i32,
    pub ui: unsafe extern "system" fn(
        *mut ShellFolder,
        Handle,
        u32,
        *const *const IdList,
        *const [u8; 16],
        *mut u32,
        *mut *mut c_void,
    ) -> i32,
    pub display_name:
        unsafe extern "system" fn(*mut ShellFolder, *const IdList, u32, *mut c_void) -> i32,
    pub set_name: unsafe extern "system" fn(
        *mut ShellFolder,
        Handle,
        *const IdList,
        *const u16,
        u32,
        *mut *mut IdList,
    ) -> i32,
}

#[repr(C)]
pub struct BrowseInfo {
    pub owner: Handle,
    pub root: *const IdList,
    pub display: *mut u16,
    pub title: *const u16,
    pub flags: u32,
    pub callback: Option<unsafe extern "system" fn(Handle, u32, isize, isize) -> i32>,
    pub parameter: isize,
    pub image: i32,
}

// ShellAPI.h selects byte packing on 32-bit Windows only.
#[repr(C)]
#[cfg_attr(target_pointer_width = "32", repr(packed))]
pub struct AppBarData {
    pub size: u32,
    pub window: Handle,
    pub callback: u32,
    pub edge: u32,
    pub rect: crate::Rect,
    pub parameter: isize,
}
#[repr(C)]
#[cfg_attr(target_pointer_width = "32", repr(packed))]
pub struct FileOperation {
    pub window: Handle,
    pub function: u32,
    pub from: *const u16,
    pub to: *const u16,
    pub flags: u16,
    pub aborted: i32,
    pub mappings: *mut c_void,
    pub title: *const u16,
}
#[repr(C)]
#[cfg_attr(target_pointer_width = "32", repr(packed))]
pub struct NotifyIconData {
    pub size: u32,
    pub window: Handle,
    pub id: u32,
    pub flags: u32,
    pub callback: u32,
    pub icon: Handle,
    pub tip: [u16; 128],
    pub state: u32,
    pub state_mask: u32,
    pub info: [u16; 256],
    pub version: u32,
    pub info_title: [u16; 64],
    pub info_flags: u32,
    pub guid: [u8; 16],
    pub balloon_icon: Handle,
}

const _: () = {
    use core::mem::offset_of;
    let x64 = cfg!(target_pointer_width = "64");
    assert!(size_of::<IdList>() == 3);
    assert!(size_of::<ShellFolderVtable>() == 13 * size_of::<usize>());
    assert!(offset_of!(ShellFolderVtable, attributes) == 9 * size_of::<usize>());
    assert!(size_of::<BrowseInfo>() == if x64 { 64 } else { 32 });
    assert!(offset_of!(BrowseInfo, callback) == if x64 { 40 } else { 20 });
    assert!(size_of::<AppBarData>() == if x64 { 48 } else { 36 });
    assert!(offset_of!(AppBarData, rect) == if x64 { 24 } else { 16 });
    assert!(size_of::<FileOperation>() == if x64 { 56 } else { 30 });
    assert!(offset_of!(FileOperation, aborted) == if x64 { 36 } else { 18 });
    assert!(size_of::<NotifyIconData>() == if x64 { 976 } else { 956 });
    assert!(offset_of!(NotifyIconData, tip) == if x64 { 40 } else { 24 });
    assert!(offset_of!(NotifyIconData, guid) == if x64 { 952 } else { 936 });
};

// Private DeadOS shell host operations. The registered window receives
// notifications at its chosen WM_APP base, +1 for selection, +2 for refresh.
pub const HOST_REGISTER: u32 = 0;
pub const HOST_COUNT: u32 = 1;
pub const HOST_DRAW: u32 = 2;
pub const HOST_CLICK: u32 = 3;
pub const HOST_SELECTION: u32 = 4;
/// Query (0), toggle mute (1), set output percent (2, data) or test stereo (3).
/// Zero means unavailable. Otherwise the low byte is percent + 1 and
/// bits 8 to 11 indicate mute, headphones, claimed output and active recording.
pub const HOST_AUDIO: u32 = 9;
pub const AUDIO_HEADPHONES: usize = 1 << 9;
pub const AUDIO_CLAIMED: usize = 1 << 10;
pub const AUDIO_RECORDING: usize = 1 << 11;
pub const HOST_TASK_ICON: u32 = 10;
/// Register the shell desktop HWND after registering the taskbar.
pub const HOST_DESKTOP: u32 = 11;
/// Private installation service. Parameter 0 probes live media, 1 queries
/// a target and 2/3 begin/advance a confirmed installation (InstallTarget pointer).
pub const HOST_INSTALL: u32 = 12;
/// Mounted USB drive letters for the registered taskbar, bit zero is A:.
pub const HOST_USB_DRIVES: u32 = 13;
pub const HOST_BRIGHTNESS: u32 = 14;
pub const HOST_SLEEP: u32 = 15;
pub const HOST_BLUETOOTH: u32 = 17;
pub const HOST_CAMERA: u32 = 16;
pub const HOST_PROJECT: u32 = 18;
/// Apply Classic (0), Windows 11 Light (1) or Windows 11 Dark (2). Returns one on success.
pub const HOST_APPEARANCE: u32 = 19;
/// Copy the task's 16x16 AND/XOR pixels to the registered host.
pub const HOST_TASK_PIXELS: u32 = 20;
/// Power off or restart (SHUTDOWN_* parameter, owner HWND data). If changes to
/// open files cannot be saved, ask whether to continue without them. Returns
/// one if the user kept the session running, or zero on failure.
pub const HOST_SHUTDOWN: u32 = 21;

/// DROPFILES, followed by a double-NUL-terminated file list.
#[repr(C)]
pub struct DropFiles {
    pub offset: u32,
    pub point: crate::Point,
    pub non_client: i32,
    pub wide: i32,
}
const _: () = {
    assert!(size_of::<DropFiles>() == 20);
    assert!(core::mem::offset_of!(DropFiles, point) == 4);
    assert!(core::mem::offset_of!(DropFiles, wide) == 16);
};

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
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<ExecuteInfo>() == 112);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<ExecuteInfo>() == 60);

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
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<RunDialogOptions>() == 56);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<RunDialogOptions>() == 32);

#[cfg_attr(target_arch = "x86", link(name = "shell32", kind = "raw-dylib", import_name_type = "undecorated"))]
#[cfg_attr(not(target_arch = "x86"), link(name = "shell32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn SHBrowseForFolderW(info: *mut BrowseInfo) -> *mut IdList;
    pub fn SHAppBarMessage(message: u32, data: *mut AppBarData) -> usize;
    pub fn SHGetDesktopFolder(folder: *mut *mut ShellFolder) -> i32;
    pub fn SHOpenFolderAndSelectItems(
        folder: *const IdList,
        count: u32,
        children: *const *const IdList,
        flags: u32,
    ) -> i32;
    pub fn SHGetMalloc(allocator: *mut *mut c_void) -> i32;
    pub fn SHGetPathFromIDListA(item: *const IdList, path: *mut u8) -> i32;
    pub fn SHGetPathFromIDListW(item: *const IdList, path: *mut u16) -> i32;
    pub fn SHChangeNotify(event: i32, flags: u32, first: *const c_void, second: *const c_void);
    pub fn SHFileOperationW(operation: *mut FileOperation) -> i32;
    pub fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconData) -> i32;
    pub fn ILFree(item: *mut IdList);
    pub fn SHDesktopService(operation: u32, parameter: usize, data: isize) -> usize;
    pub fn DragFinish(drop: Handle);
    pub fn DragQueryPoint(drop: Handle, point: *mut crate::Point) -> i32;
    pub fn DragQueryFileW(drop: Handle, index: u32, output: *mut u16, capacity: u32) -> u32;
    pub fn SHGetSpecialFolderPathW(
        owner: Handle,
        output: *mut u16,
        folder: i32,
        create: i32,
    ) -> i32;
    pub fn SHGetFolderPathA(
        owner: Handle,
        folder: i32,
        token: Handle,
        flags: u32,
        output: *mut u8,
    ) -> i32;
    pub fn SHGetFolderPathW(
        owner: Handle,
        folder: i32,
        token: Handle,
        flags: u32,
        output: *mut u16,
    ) -> i32;
    pub fn ShellExecuteW(
        owner: Handle,
        verb: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show: i32,
    ) -> Handle;
    pub fn ShellExecuteExW(info: *mut ExecuteInfo) -> i32;
    pub fn ShellAboutW(window: Handle, app: *const u16, other: *const u16, icon: Handle) -> i32;
    pub fn IsUserAnAdmin() -> i32;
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
