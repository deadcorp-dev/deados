//! Shared Win32 runtime implementations and the remaining legacy static clients.
//! The runtime DLL exports these implementations; imported applications use
//! deados-bindings. Kernel window/GDI state uses the private transport.
#![no_std]
#![allow(non_snake_case)]
extern crate alloc;
mod allocation;
mod printing;
mod trust;
mod accessibility;
mod subclass;
mod caret;
mod property_sheet;
mod dsound;
mod timer_procs;
mod color;
mod dinput;
mod dxgi;
mod d3d9;
mod ddraw;
mod hid;
mod avrt;
mod graphics_api;
mod setupapi;
mod pdh;
mod dwm;
mod oleacc;
mod netapi;
mod mpr;
mod wevtapi;
mod esent;
mod ncrypt;
mod services;
mod winevent;
mod window_properties;
mod restart;
mod keyboard;
mod tbs;
mod accounts;
mod winhttp;
mod internet;
mod ldap;
mod imm;
mod cng;
mod notifications;
mod raw_input;
mod monitors;
mod digitizer;
mod wts;
mod dpi;
mod winrt;
mod userenv;
mod tracing;
mod token;
mod shell_args;
mod sddl;
mod sspi;
mod access;
mod dwrite;
mod serial;
mod channels;
mod completion;
mod protection;
mod jobs;
mod power;
mod process_policy;
mod residency;
mod attributes;
mod packages;
mod native_support;
mod topology;
mod winmm;
mod thread_information;
mod process_images;
mod system_profile;
mod file_version;
mod ansi;
mod legacy;
mod builder;
mod combo;
mod comdlg;
pub use comdlg::{CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OpenFileName};
mod edit;
mod icon;
mod update;
mod scroll;
mod rebar;
pub use scroll::*;
pub use update::*;
mod pointer;
pub use pointer::*;
mod d3dkmt;
mod bitmap;
pub use bitmap::*;
mod imagelist;
pub use icon::{CreateIconFromResourceEx, DestroyIcon, DrawIconEx};
mod iphlp;
pub mod winsock;
mod listbox;
mod listview;
mod legacy_strings;
mod treeview;
mod arch;
mod atoms;
pub use atoms::{RegisterClipboardFormatW, RegisterWindowMessageA, RegisterWindowMessageW};
#[cfg(any(target_arch = "x86", test))]
mod arith32;
#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(include_str!("stack.S"));
#[cfg(target_arch = "x86")]
core::arch::global_asm!(include_str!("stack32.S"));
use deados_abi as abi;
mod cfgmgr;
mod console;
mod controls;
mod display;
mod debug;
mod formatted;
mod menu;
mod messagebox;
pub use menu::{
    AppendMenuW, CheckMenuItem, CreateMenu, CreatePopupMenu, DeleteMenu, DestroyMenu, DrawMenuBar,
    EnableMenuItem, EndMenu, GetMenu, GetMenuItemCount, GetMenuItemID, GetMenuState, GetSubMenu,
    GetMenuItemInfoW, GetMenuItemRect, GetMenuStringW, InsertMenuA, InsertMenuItemW, InsertMenuW,
    IsMenu, LoadMenuA, LoadMenuIndirectW, LoadMenuW, ModifyMenuW, RemoveMenu, SetMenu,
    SetMenuItemInfoW, TrackParameters, TrackPopupMenu, TrackPopupMenuEx,
};
mod modal;
mod forms;
mod hooks;
mod queue;
pub use hooks::*;
pub use queue::*;
mod accelerators;
mod wsprintf;
pub use forms::*;
pub use accelerators::*;
pub use wsprintf::{wsprintfA, wsprintfW};
pub use modal::{CreateDialogParamA, CreateDialogParamW, DialogBoxParamA, MapDialogRect, GetNextDlgTabItem};
pub use messagebox::MessageBoxW;
mod statusbar;
mod tab;
mod classic;
mod toolbar;
mod syslink;
pub use tab::InitCommonControlsEx;
mod template;
pub use controls::{GetWindowTextLengthW, GetWindowTextW, SendMessageW, SetWindowTextW};
pub use formatted::DrawTextW;
pub use modal::{DialogBoxIndirectParamW, DialogBoxParamW, EndDialog, IsDialogMessageW};
pub mod file_util;
mod namespace;
pub use namespace::*;
pub mod shell;
pub use shell::{ShellExecuteExW, ShellExecuteW};
mod clipboard;
pub use clipboard::*;
mod drop_files;
pub use drop_files::*;
mod folders;
pub use folders::*;
mod shell_about;
pub use shell_about::ShellAboutW;
mod shell_run;
mod shell_ui;
mod shlwapi;
pub use shell_run::{RunDialogOptions, RunFileDlg, SHRunDialogW};
mod directories;
pub mod files;
mod full_path;
pub use full_path::GetFullPathNameW;
mod version;
pub use version::{
    GetVersion, GetVersionExA, GetVersionExW, RtlVerifyVersionInfo, VerSetConditionMask,
    VerifyVersionInfoW,
};
mod temp_files;
pub use temp_files::{GetTempFileNameW, GetTempPath2W, GetTempPathW};
mod path_names;
pub use path_names::{GetLongPathNameA, GetLongPathNameW, GetShortPathNameA, GetShortPathNameW};
mod volumes;
pub use volumes::{
    GetDiskFreeSpaceExW, GetDiskFreeSpaceW,
    GetDriveTypeW, GetLogicalDriveStringsW, GetLogicalDrives, GetVolumeInformationW,
};
pub mod find;
pub mod ntdll;
pub mod text;
pub use find::{FileTime, FindClose, FindDataW, FindFirstFileExW, FindFirstFileW, FindNextFileW};
mod heap;
mod handles;
mod sections;
pub use sections::*;
mod loader;
mod loader_lists;
mod modules;
pub use loader::DeadosProcessStart;
mod exception;
mod nls;
mod profile;
#[cfg(target_arch = "x86_64")]
mod unwind;
pub use exception::{
    GetErrorMode, GetThreadErrorMode, RaiseException, RtlUnwind, SetErrorMode, SetThreadErrorMode,
    SetUnhandledExceptionFilter, UnhandledExceptionFilter,
};
#[cfg(target_arch = "x86")]
pub use exception::{RtlCaptureContext, RtlRestoreContext};
#[cfg(target_arch = "x86_64")]
pub use unwind::{
    RtlCaptureContext, RtlLookupFunctionEntry, RtlRestoreContext, RtlUnwindEx, RtlVirtualUnwind,
};
mod resources;
mod automation;
pub use automation::*;
mod ole;
mod audio;
mod diagnostics;
mod desktop_services;
mod gdiplus;
mod acm;
pub use ole::{
    CoCreateGuid, CoCreateInstance, CoGetObject, CoInitialize, CoInitializeEx, CoRegisterClassObject,
    CoRevokeClassObject, CoTaskMemAlloc, CoTaskMemFree, CoUninitialize, OleInitialize, OleUninitialize,
    RegisterDragDrop, RevokeDragDrop, StringFromGUID2,
};
use deados_protection::digest;
pub mod cert;
mod advapi;
mod transactions;
mod wic;
pub use advapi::*;
mod random;
pub use random::BCryptGenRandom;
mod rpc;
mod streams;
pub use streams::*;
mod zone;
pub use zone::*;
mod time;
pub use console::{GetConsoleCP, GetNumberOfConsoleInputEvents, PeekConsoleInputA, ReadConsoleA, ReadConsoleInputW, SetConsoleCtrlHandler, WriteConsoleInputW};
pub use process::{AreFileApisANSI, GetCommandLineA};
pub use nls::{
    CompareStringEx, EnumSystemLocalesW, GetCPInfo, GetLocaleInfoEx, GetOEMCP, GetUserDefaultLCID,
    IsValidCodePage, IsValidLocale, LCMapStringEx, LCMapStringW,
    CompareStringA, CompareStringW, GetACP, GetDateFormatW, GetLocaleInfoA, GetLocaleInfoW,
    GetStringTypeA, GetStringTypeExA, GetStringTypeExW, GetStringTypeW, GetTimeFormatW,
    MultiByteToWideChar, WideCharToMultiByte, lstrcmpA, lstrcmpW, lstrcmpiA, lstrcmpiW,
};
pub use resources::{
    FindResourceExW, FindResourceW, FreeResource, LoadResource, LoadStringW, LockResource,
    SizeofResource,
};
pub use time::{
    DynamicTimeZoneInformation, FileTimeToLocalFileTime, FileTimeToSystemTime,
    GetDynamicTimeZoneInformation, GetSystemTime, GetSystemTimeAsFileTime,
    GetSystemTimePreciseAsFileTime, GetTickCount,
    GetTimeZoneInformation, QueryPerformanceCounter, QueryPerformanceFrequency, SystemTimeToFileTime,
    TimeZoneInformation,
};
mod window;
mod window_query;
mod geometry;
mod placement;
mod class_info;
pub use placement::{BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, SetWindowPos};
pub use class_info::{GetClassInfoExW, GetClassInfoW, GetClassLongW, SetClassLongW};
mod drawing;
mod regions;
pub use regions::*;
mod window_messages;
pub use drawing::*;
pub use window_messages::*;
mod user_text;
mod dialog_items;
pub use geometry::*;
pub use user_text::*;
pub use dialog_items::*;
pub use combo::{ComboBoxInfo, GetComboBoxInfo};
pub use window::{GetWindowLongW, SetWindowLongW, SetWindowLongA, CallWindowProcW, GetWindowLongPtrW, MoveWindow, SetWindowLongPtrW};
pub use window_query::{
    EnumChildWindows, EnumThreadWindows, EnumWindows, GetForegroundWindow, GetWindow, GetWindowThreadProcessId, IsIconic, IsZoomed,
    SetForegroundWindow,
};
pub mod process;
mod processors;
mod snapshot;
mod synchronization;
mod station;
pub use station::*;
mod fls;
pub use fls::*;
mod trace;
pub use trace::*;
mod messages;
pub use messages::*;
mod threadpool;
pub use threadpool::*;
pub use abi::Size;
pub use abi::{Point, Rect};
pub use deados_bindings::Message;
pub use debug::{IsDebuggerPresent, OutputDebugStringA, OutputDebugStringW};
pub use directories::{GetSystemDirectoryA, GetSystemDirectoryW};
pub use files::{
    CompareFileTime, GetFileTime, GetFileInformationByHandle, GetFileInformationByHandleEx,
    GetFileType, SetFileInformationByHandle, SetFileTime,
    CopyFileW, CreateDirectoryW, CreateFileA, CreateFileW, DeleteFileW, FlushFileBuffers,
    GetFileAttributesA, GetFileAttributesExW, GetFileAttributesW, GetFileSize, GetFileSizeEx,
    MoveFileExW, MoveFileW, ReadFile, RemoveDirectoryW, ReplaceFileW, SetEndOfFile, SetFileAttributesW,
    SetFilePointer, SetFilePointerEx, WriteFile,
};
pub use handles::{DuplicateHandle, GetHandleInformation, SetHandleInformation};
pub use heap::{
    GetProcessHeap, HeapAlloc, HeapCompact, HeapFree, HeapQueryInformation, HeapReAlloc,
    HeapSetInformation, HeapSize, HeapValidate, HeapWalk,
    NtAllocateVirtualMemory, NtFreeVirtualMemory, NtProtectVirtualMemory, NtQueryVirtualMemory,
    VirtualAlloc, VirtualFree, VirtualProtect, VirtualProtectEx, VirtualQuery, VirtualQueryEx,
};
pub use heap::legacy::{
    GlobalAlloc, GlobalFlags, GlobalFree, GlobalHandle, GlobalLock, GlobalReAlloc, GlobalSize,
    GlobalUnlock, LocalAlloc, LocalFlags, LocalFree, LocalHandle, LocalLock, LocalReAlloc, LocalSize,
    LocalUnlock,
};
pub use legacy_strings::{
    lstrcatA, lstrcatW, lstrcpyA, lstrcpyW, lstrcpynA, lstrcpynW, lstrlenA, lstrlenW,
};
pub use modules::{
    FreeLibrary, GetModuleFileNameA, GetModuleFileNameW, GetModuleHandleW, GetProcAddress,
    LoadLibraryA, LoadLibraryExA, LoadLibraryExW, SetDllDirectoryW,
};
pub use ntdll::{NtClose, NtOpenKey, NtQueryKey, NtQueryValueKey, OsVersionInfo, RtlGetVersion};
pub use process::{
    CreateProcessA, CreateProcessW, ExpandEnvironmentStringsW, FreeEnvironmentStringsW, GetCommandLineW,
    GetCurrentDirectoryW, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId,
    GetEnvironmentStringsW, GetEnvironmentVariableW, GetStartupInfoW, GetStdHandle,
    ReadProcessMemory, SetCurrentDirectoryA, SetCurrentDirectoryW, SetEnvironmentVariableW,
    SetStdHandle, SetThreadExecutionState, Sleep, TerminateProcess,
};
pub use profile::{
    GetPrivateProfileIntA, GetPrivateProfileIntW, GetPrivateProfileStringA, GetPrivateProfileStringW,
    GetPrivateProfileStructA, GetPrivateProfileStructW, WritePrivateProfileSectionA,
    WritePrivateProfileSectionW, WritePrivateProfileStringA, WritePrivateProfileStringW,
    WritePrivateProfileStructA, WritePrivateProfileStructW,
};
pub use process::{
    CreateThread, ExitThread, GetCurrentThread, GetExitCodeProcess, GetExitCodeThread,
    GetPriorityClass, GetThreadPriority, ResumeThread, SetPriorityClass, SetThreadPriority,
    SuspendThread, TlsAlloc, TlsFree, TlsGetValue, TlsSetValue, WaitForSingleObject,
    WaitForSingleObjectEx,
};
pub use processors::{
    GetActiveProcessorCount, GetActiveProcessorGroupCount, GetCurrentProcessorNumber,
    GetNativeSystemInfo, GetProcessAffinityMask, GetSystemInfo, IsProcessorFeaturePresent,
    SetProcessAffinityMask, SetThreadAffinityMask,
};
pub use snapshot::{
    CreateToolhelp32Snapshot, GetProcessTimes, GetSystemTimes, GlobalMemoryStatusEx,
    K32EmptyWorkingSet, K32GetPerformanceInfo, K32GetProcessMemoryInfo, OpenProcess,
    Process32FirstW, Process32NextW, SetProcessWorkingSetSize,
};
pub use synchronization::*;
pub type Handle = usize;
pub type WindowProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;
pub const WM_CREATE: u32 = 1;
pub const WM_DESTROY: u32 = 2;
pub const WM_PAINT: u32 = 15;
pub const WM_CLOSE: u32 = 16;
pub const WM_KEYDOWN: u32 = 0x100;
pub const WM_CHAR: u32 = 0x102;
pub const WM_LBUTTONUP: u32 = 0x202;
pub const WM_TIMER: u32 = 0x113;
pub const WS_POPUP: u32 = 0x80000000;
pub const WS_CAPTION: u32 = 0x00c00000;
pub const WS_SYSMENU: u32 = 0x80000;
pub const SW_HIDE: i32 = 0;
pub const SW_SHOW: i32 = 5;
pub const SW_SHOWNOACTIVATE: i32 = 4;
#[repr(C)]
pub struct WindowClass {
    pub size: u32,
    pub style: u32,
    pub procedure: Option<WindowProc>,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: Handle,
    pub icon: Handle,
    pub cursor: Handle,
    pub background: Handle,
    pub menu_name: *const u16,
    pub class_name: *const u16,
    pub small_icon: Handle,
}
#[repr(C)]
pub struct PaintStruct {
    pub dc: Handle,
    pub erase: i32,
    pub rect: Rect,
    pub restore: i32,
    pub update: i32,
    pub reserved: [u8; 32],
}
impl PaintStruct {
    pub fn new() -> Self {
        Self {
            dc: 0,
            erase: 0,
            rect: Rect::default(),
            restore: 0,
            update: 0,
            reserved: [0; 32],
        }
    }
}
#[repr(C)]
#[derive(Default)]
pub struct ProcessInformation {
    pub process: Handle,
    pub thread: Handle,
    pub pid: u32,
    pub tid: u32,
}
#[repr(C)]
pub struct StartupInfo {
    pub size: u32,
    pub reserved: *mut u16,
    pub desktop: *mut u16,
    pub title: *mut u16,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub x_count: u32,
    pub y_count: u32,
    pub fill: u32,
    pub flags: u32,
    pub show: u16,
    pub reserved_bytes: u16,
    pub reserved_data: *mut u8,
    pub input: Handle,
    pub output: Handle,
    pub error: Handle,
}
pub use abi::SystemTime;
#[repr(C)]
pub struct BitmapInfoHeader {
    pub size: u32,
    pub width: i32,
    pub height: i32,
    pub planes: u16,
    pub bit_count: u16,
    pub compression: u32,
    pub size_image: u32,
    pub x_pixels_per_meter: i32,
    pub y_pixels_per_meter: i32,
    pub colors_used: u32,
    pub colors_important: u32,
}
impl BitmapInfoHeader {
    pub const fn top_down_32(width: i32, height: i32) -> Self {
        Self {
            size: 40,
            width,
            height: -height,
            planes: 1,
            bit_count: 32,
            compression: 0,
            size_image: 0,
            x_pixels_per_meter: 0,
            y_pixels_per_meter: 0,
            colors_used: 0,
            colors_important: 0,
        }
    }
}
#[derive(Clone, Copy)]
struct Class {
    ansi: bool,
    instance: Handle,
    icon: Handle,
    small_icon: Handle,
    cursor: Handle,
    name: [u16; 256],
    procedure: Option<WindowProc>,
    background: u32,
    brush: Handle,
    window_extra: usize,
    style: u32,
}
// Character translation is private to the input owner. Neither the x86
// MSG nor the padding of the x64 MSG belongs to the provider.
#[derive(Clone, Copy)]
struct KeyTranslation {
    message: u32,
    key: usize,
    character: u16,
}

#[derive(Clone, Copy)]
struct Window {
    id: Handle,
    class_index: usize,
    procedure: Option<WindowProc>,
    parent: Handle,
    control_id: Handle,
    menu: Handle,
    menu_selected: i32,
    translation: Option<KeyTranslation>,
    small_icon: Handle,
    large_icon: Handle,
    owned_icon: Handle,
    style: u32,
    full_client: bool,
    initial_geometry: bool,
    font: Handle,
    brush: Handle,
    text: [u16; 512],
    text_len: usize,
    state: u32,
    exstyle: u32,
    close_enabled: bool,
    system_menu: Handle,
    default_close: bool,
    instance: Handle,
    user_data: isize,
    extra: usize,
    extra_bytes: usize,
    bars: [scroll::Bar; 2],
}
// This process-local metadata table is separate from the session-wide HWND
// table. Leave room for nested dialogs without exhausting loader image space.
const WINDOW_CAPACITY: usize = 128;
const CLASS_CAPACITY: usize = 64;
static mut CLASSES: [Class; CLASS_CAPACITY] = [Class {
    ansi: false,
    instance: 0,
    icon: 0,
    small_icon: 0,
    cursor: 0,
    name: [0; 256],
    procedure: None,
    background: 0xf0f0f0,
    brush: 0,
    window_extra: 0,
    style: 0,
}; CLASS_CAPACITY];
impl Window {
    const EMPTY: Self = Self {
        id: 0,
        class_index: 0,
        procedure: None,
        parent: 0,
        control_id: 0,
        menu: 0,
        menu_selected: -1,
        translation: None,
        small_icon: 0,
        large_icon: 0,
        owned_icon: 0,
        style: 0,
        full_client: false,
        initial_geometry: false,
        font: 0,
        brush: 0,
        text: [0; 512],
        text_len: 0,
        state: 0,
        exstyle: 0,
        close_enabled: true,
        system_menu: 0,
        default_close: true,
        instance: 0,
        user_data: 0,
        extra: 0,
        extra_bytes: 0,
        bars: [scroll::Bar::NEW; 2],
    };
}
static mut WINDOWS: [Window; WINDOW_CAPACITY] = [Window::EMPTY; WINDOW_CAPACITY];
// Each queue alone can read or mutate its callback state. Other threads
// identify live classes from the atomic reservation and query HWNDs in
// the kernel. A slot is released only after WM_NCDESTROY returns.
static WINDOW_OWNERS: [core::sync::atomic::AtomicU64; WINDOW_CAPACITY] =
    [const { core::sync::atomic::AtomicU64::new(0) }; WINDOW_CAPACITY];

fn window_owner(index: usize) -> u64 {
    WINDOW_OWNERS[index].load(core::sync::atomic::Ordering::Acquire)
}
fn local_slot(index: usize) -> bool {
    let owner = window_owner(index);
    owner != 0 && (owner >> 32) as u32 == unsafe { GetCurrentThreadId() }
}
fn local_window(index: usize) -> Window {
    if local_slot(index) {
        unsafe { (&raw const WINDOWS).cast::<Window>().add(index).read() }
    } else {
        Window::EMPTY
    }
}
unsafe fn window_record(id: Handle) -> Option<Window> {
    if id == 0 {
        return None;
    }
    for index in 0..WINDOW_CAPACITY {
        let record = local_window(index);
        if record.id == id {
            return Some(record);
        }
    }
    None
}
unsafe fn change_window(id: Handle, change: impl FnOnce(&mut Window)) -> bool {
    for index in 0..WINDOW_CAPACITY {
        if !local_slot(index) { continue; }
        let ptr = unsafe { (&raw mut WINDOWS).cast::<Window>().add(index) };
        if id != 0 && unsafe { (*ptr).id == id } {
            change(unsafe { &mut *ptr });
            if unsafe { (*ptr).id == 0 } {
                subclass::release(index);
                caret::release(index);
                controls::release_note(index);
                WINDOW_OWNERS[index].store(0, core::sync::atomic::Ordering::Release);
            }
            return true;
        }
    }
    false
}
// Convert the canonical hexadecimal spelling to the SDK GUID byte layout.
const fn guid(id: u128) -> [u8; 16] {
    let b = id.to_be_bytes();
    [
        b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13],
        b[14], b[15],
    ]
}
pub const fn wide<const N: usize>(text: &str) -> [u16; N] {
    let bytes = text.as_bytes();
    assert!(bytes.len() == N);
    let mut result = [0; N];
    let mut i = 0;
    while i < N {
        result[i] = bytes[i] as u16;
        i += 1;
    }
    result
}
unsafe fn length(text: *const u16) -> usize {
    if text.is_null() {
        return 0;
    }
    let mut n = 0;
    while n < 512 && unsafe { *text.add(n) } != 0 {
        n += 1;
    }
    n
}
unsafe fn equal(a: *const u16, b: *const u16) -> bool {
    let n = unsafe { length(a) };
    if n != unsafe { length(b) } {
        return false;
    }
    for i in 0..n {
        if unsafe { *a.add(i) != *b.add(i) }
            && !(unsafe { *a.add(i) <= 127 && *b.add(i) <= 127 }
                && unsafe { (*a.add(i) as u8).eq_ignore_ascii_case(&(*b.add(i) as u8)) })
        {
            return false;
        }
    }
    true
}
fn native(op: u64, a: u64, b: u64, c: u64) -> u64 {
    unsafe { arch::service(abi::GUI_SERVICE, &[op, a, b, c]) }
}

/// Private AMD64 session transport, exported only by the runtime DLL.
/// Authorization and all pointer checks belong to the kernel session.
#[cfg(all(feature = "exports", target_arch = "x86_64"))]
#[unsafe(no_mangle)]
pub extern "system" fn DeadOSCompositor(command: u64, buffer: *mut u32, argument: u64) -> u64 {
    native(abi::COMPOSITOR, command, buffer as u64, argument)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTickCount64() -> u64 {
    unsafe { arch::service(abi::TICK_SERVICE, &[]) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn MulDiv(number: i32, numerator: i32, denominator: i32) -> i32 {
    if denominator == 0 {
        return -1;
    }
    let wow64 = cfg!(target_arch = "x86");
    // The Windows AMD64 entry point rejects nonzero products with a
    // multiplicand whose signed magnitude cannot be represented.
    if !wow64 && number != 0 && numerator != 0 && (number == i32::MIN || numerator == i32::MIN) {
        return -1;
    }
    let product = i64::from(number) * i64::from(numerator);
    let divisor = u64::from(denominator.unsigned_abs());
    // WOW64 adds one to the rounded magnitude for the minimum divisor.
    let rounded = (product.unsigned_abs() + divisor / 2) / divisor
        + u64::from(wow64 && denominator == i32::MIN);
    let Ok(value) = i32::try_from(rounded) else {
        return -1;
    };
    if (number < 0) ^ (numerator < 0) ^ (denominator < 0) {
        -value
    } else {
        value
    }
}
pub fn rgb(r: u8, g: u8, b: u8) -> u32 {
    u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSystemMetrics(index: i32) -> i32 {
    if matches!(index, 19 | 75) {
        let caps = native(abi::POINTER_CAPS, 0, 0, 0);
        let mask = if index == 19 { 1 } else { 2 };
        return i32::from(caps != u64::MAX && caps & mask != 0);
    }
    let value = native(abi::SCREEN, 0, 0, 0);
    match index {
        0 => value as u32 as i32,
        1 => (value >> 32) as i32,
        4 => abi::CAPTION_HEIGHT,
        15 => abi::MENU_BAR_HEIGHT,
        2 | 3 | 9 | 10 => 16,
        11 | 12 => 32,
        49 | 50 => 16,
        20 | 21 => abi::CAPTION_BUTTON_WIDTH,
        28 | 34 => window::MINIMUM_TRACK.x,
        29 | 35 => window::MINIMUM_TRACK.y,
        5 | 6 => 1,
        7 | 8 | 32 | 33 => abi::FRAME_BORDER,
        45 | 46 => 2,
        _ => 0,
    }
}
/// Compute the outer rectangle using the same frame metrics as WIN32K.
/// Scrollbar styles do not change this API's result.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AdjustWindowRectEx(
    rect: *mut Rect,
    style: u32,
    menu: i32,
    ex_style: u32,
) -> i32 {
    unsafe { dpi::AdjustWindowRectExForDpi(rect, style, menu, ex_style, 96) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSysColor(index: i32) -> u32 {
    abi::system_color(index as u32)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSysColorBrush(index: i32) -> Handle {
    (0x80000000u64 | index as u32 as u64) as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterClassExW(class: *const WindowClass) -> u16 {
    unsafe { register_class_ex(class, false) }
}

unsafe fn register_class_ex(class: *const WindowClass, ansi: bool) -> u16 {
    if class.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let class = unsafe { &*class };
    if class.size as usize != core::mem::size_of::<WindowClass>()
        || class.procedure.is_none()
        || class.class_name as usize <= 65535
        || class.window_extra < 0
        || class.class_extra < 0
    {
        unsafe { SetLastError(87) };
        return 0;
    }
    if class.class_extra != 0
        || class.style & (0x40 | 0x80) != 0
        || !class.menu_name.is_null()
    {
        unsafe { SetLastError(50) };
        return 0;
    }
    let Some(name) = (unsafe { process::units(class.class_name, 255) }) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    // Registration retains the class independently of the caller's buffer.
    let mut owned_name = [0; 256];
    owned_name[..name.len()].copy_from_slice(name);
    for index in 0..crate::CLASS_CAPACITY {
        let value = unsafe { (&raw const CLASSES).cast::<Class>().add(index).read() };
        if value.procedure.is_some() && unsafe { equal(value.name.as_ptr(), owned_name.as_ptr()) } {
            unsafe { SetLastError(1410) };
            return 0;
        }
    }
    for index in 0..crate::CLASS_CAPACITY {
        let slot = unsafe { (&raw mut CLASSES).cast::<Class>().add(index) };
        if unsafe { (*slot).procedure.is_none() } {
            unsafe {
                slot.write(Class {
                    ansi,
                    instance: class.instance,
                    icon: class.icon,
                    small_icon: class.small_icon,
                    cursor: class.cursor,
                    name: owned_name,
                    procedure: class.procedure,
                    brush: class.background,
                    window_extra: class.window_extra as usize,
                    style: class.style,
                    background: if class.background & 0x80000000 != 0 {
                        GetSysColor((class.background & 255) as i32)
                    } else {
                        GetSysColor(15)
                    },
                });
            }
            return index as u16 + 1;
        }
    }
    unsafe { SetLastError(8) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateWindowExW(
    exstyle: u32,
    class: *const u16,
    title: *const u16,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: Handle,
    menu: Handle,
    instance: Handle,
    parameter: *const core::ffi::c_void,
) -> Handle {
    // An overlapped window has a caption even when WS_OVERLAPPED (0)
    // is the only style specified. An owner HWND does not make it a child.
    let overlapped = style & (WS_POPUP | 0x40000000) == 0;
    let style = if overlapped { style | WS_CAPTION } else { style };
    // Resolve CW_USEDEFAULT before allocating a surface or publishing
    // CREATESTRUCT. Under WS_VISIBLE, y may instead carry a show command.
    let show = if overlapped && x == i32::MIN && y != i32::MIN { y } else { SW_SHOW };
    let (x, y) = if x == i32::MIN {
        (0, 0)
    } else {
        (x, y)
    };
    let (width, height) = if width != i32::MIN {
        (width, height)
    } else if overlapped {
        let Some(screen) = geometry::screen() else {
            unsafe { SetLastError(1461) };
            return 0;
        };
        (
            screen.right.saturating_sub(x).min(screen.right),
            (screen.bottom - abi::TASKBAR_HEIGHT).saturating_sub(y).min(screen.bottom),
        )
    } else {
        (0, 0)
    };
    let class_selector = class;
    if style & 0x40000000 == 0 && menu != 0 {
        if let Err(error) = menu::bar::can_attach(menu) {
            unsafe {
                SetLastError(error);
            }
            return 0;
        }
    }
    unsafe {
        controls::register_builtin(class);
    }
    let mut selected = None;
    for index in 0..crate::CLASS_CAPACITY {
        let value = unsafe { (&raw const CLASSES).cast::<Class>().add(index).read() };
        if value.procedure.is_some()
            && (class as usize == index + 1
                || class as usize > 65535 && unsafe { equal(value.name.as_ptr(), class) })
        {
            selected = Some((index, value));
            break;
        }
    }
    let Some((class_index, class)) = selected else {
        unsafe {
            SetLastError(1407);
        }
        return 0;
    };
    let mut text = [0u16; 512];
    let text_len =
        if unsafe { edit::is_class(class.name.as_ptr()) || combo::is_class(class.name.as_ptr()) } {
            0
        } else {
            unsafe { length(title) }
        };
    if text_len >= text.len() {
        unsafe { SetLastError(8) };
        return 0;
    }
    if text_len != 0 {
        unsafe { core::ptr::copy_nonoverlapping(title, text.as_mut_ptr(), text_len) };
    }
    // An explicit desktop is not an owner for a top-level window.
    // Preserve the supplied HWND in CREATESTRUCT during both callbacks.
    let relation = if parent == update::DESKTOP && style & 0x40000000 == 0 {
        0
    } else {
        parent
    };
    let packet = abi::Create {
        x,
        y,
        width: if overlapped {
            width.max(window::MINIMUM_TRACK.x)
        } else {
            width
        },
        height: if overlapped {
            height.max(window::MINIMUM_TRACK.y)
        } else {
            height
        },
        style,
        exstyle,
        title: title as u64,
        title_units: if style & WS_CAPTION == WS_CAPTION {
            text_len as u32
        } else {
            0
        },
        background: class.background,
        parent: relation as u64,
        class_style: class.style & 0x28,
        reserved: 0,
    };
    let extra = if class.window_extra == 0 {
        0
    } else {
        let memory = unsafe { HeapAlloc(GetProcessHeap(), 8, class.window_extra) };
        if memory.is_null() {
            unsafe { SetLastError(8) };
            return 0;
        }
        memory as usize
    };
    let id = native(abi::CREATE, (&raw const packet) as u64, 0, 0) as Handle;
    if id == usize::MAX || id == 0 {
        if extra != 0 {
            unsafe { HeapFree(GetProcessHeap(), 0, extra as *mut core::ffi::c_void) };
        }
        return 0;
    }
    let reservation = (u64::from(unsafe { GetCurrentThreadId() }) << 32) | (class_index as u64 + 1);
    for index in 0..WINDOW_CAPACITY {
        let slot = unsafe { (&raw mut WINDOWS).cast::<Window>().add(index) };
        if WINDOW_OWNERS[index].compare_exchange(
            0, reservation, core::sync::atomic::Ordering::AcqRel, core::sync::atomic::Ordering::Acquire,
        ).is_ok() {
            unsafe {
                slot.write(Window {
                    id,
                    class_index,
                    procedure: class.procedure,
                    parent: relation,
                    control_id: if style & 0x40000000 != 0 { menu } else { 0 },
                    menu: 0,
                    menu_selected: -1,
                    translation: None,
                    small_icon: 0,
                    large_icon: 0,
                    owned_icon: 0,
                    style,
                    full_client: style & WS_CAPTION == 0,
                    initial_geometry: style & 0x40000000 == 0 && parent != usize::MAX - 2,
                    font: 0,
                    brush: class.brush,
                    text,
                    text_len,
                    state: 0,
                    exstyle,
                    close_enabled: true,
                    system_menu: 0,
                    default_close: true,
                    instance,
                    user_data: 0,
                    extra,
                    extra_bytes: class.window_extra,
                    bars: [scroll::Bar::NEW; 2],
                });
            }
            if style & (WS_CAPTION | 0x40000000) == WS_CAPTION
                && (class.small_icon != 0 || class.icon != 0)
            {
                unsafe { icon::publish(id, 0, 0, &class) };
            }
            if style & 0x40000000 == 0 && menu != 0 {
                if let Err(error) = unsafe { menu::bar::attach(id, menu, false) } {
                    unsafe {
                        window::destroy(id, false);
                        SetLastError(error);
                    }
                    return 0;
                }
            }
            let (width, height) = if overlapped {
                let Some(size) = (unsafe { window::initial_size(id, (width, height), &packet) }) else {
                    return 0;
                };
                size
            } else {
                (width, height)
            };
            let Some(callback) = (unsafe { procedure(id) }) else {
                return 0;
            };
            use crate::window::Creation;
            let creation = Creation {
                parameter,
                instance,
                menu,
                parent,
                height,
                width,
                y,
                x,
                style,
                title,
                class: class_selector,
                exstyle,
            };
            let creation = &creation as *const Creation as isize;
            if unsafe { dpi::dispatch_nc_create(callback, id, creation) } == 0 {
                unsafe { window::destroy(id, false) };
                return 0;
            }
            let Some(callback) = (unsafe { procedure(id) }) else {
                return 0;
            };
            if unsafe { callback(id, WM_CREATE, 0, creation) } == -1 {
                unsafe { DestroyWindow(id) };
                return 0;
            }
            if unsafe { procedure(id) }.is_none() {
                return 0;
            }
            if !overlapped {
                unsafe { window::initial_geometry(id) };
                if unsafe { procedure(id) }.is_none() {
                    return 0;
                }
            }
            if style & 0x10000000 != 0 {
                unsafe {
                    ShowWindow(id, show);
                }
            }
            return id;
        }
    }
    native(abi::DESTROY, id as u64, 0, 0);
    if extra != 0 {
        unsafe { HeapFree(GetProcessHeap(), 0, extra as *mut core::ffi::c_void) };
    }
    0
}
unsafe fn ansi_window(window: Handle) -> bool {
    let Some(w) = (unsafe { window_record(window) }) else {
        return false;
    };
    // Class slots remain registered while any local window uses the class.
    unsafe { (*(&raw const CLASSES).cast::<Class>().add(w.class_index)).ansi }
}
unsafe fn procedure(window: Handle) -> Option<WindowProc> {
    for i in 0..WINDOW_CAPACITY {
        let value = crate::local_window(i);
        if value.id == window {
            return value.procedure;
        }
    }
    None
}
// Shared controls scroll three rows per full vertical wheel detent.
// Positive wheel motion moves the first visible row toward the top.
fn wheel_rows(wparam: usize) -> isize {
    -((wparam >> 16) as i16 as isize / 120) * abi::WHEEL_LINES as isize
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DefWindowProcW(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if let Some(result) = unsafe { menu::bar::nonclient(window, message, wparam, lparam) } {
        return result;
    }
    if let Some(result) = unsafe { window::nonclient_sizing(window, message, wparam, lparam) } {
        return result;
    }
    match message {
        WM_PAINT => {
            let mut paint = PaintStruct::new();
            if unsafe { BeginPaint(window, &mut paint) } != 0 {
                unsafe { EndPaint(window, &paint) };
            }
            0
        }
        0x7f | 0x80 => unsafe { icon::window_icon(window, message, wparam, lparam) },
        0x20a => {
            // WM_MOUSEWHEEL keeps screen coordinates up the parent chain.
            if let Some(record) = unsafe { window_record(window) }
                && record.style & 0x40000000 != 0
                && record.parent != 0
            {
                return unsafe { SendMessageW(record.parent, message, wparam, lparam) };
            }
            0
        }
        0x104 if wparam == 115 && lparam & (1 << 29) != 0 => {
            let mut root = window;
            while let Some(record) = unsafe { window_record(root) } {
                if record.style & 0x40000000 == 0 {
                    break;
                }
                root = record.parent;
            }
            if unsafe { window_record(root) }.is_some_and(|record| record.close_enabled) {
                unsafe {
                    SendMessageW(root, 0x112, 0xf060, 0);
                }
            }
            0
        }
        0x112 if matches!(wparam & 0xfff0, 0xf020 | 0xf030 | 0xf120) => {
            let command = match wparam & 0xfff0 {
                0xf020 => 6,
                0xf030 => 3,
                _ => 9,
            };
            unsafe {
                ShowWindow(window, command);
            }
            0
        }
        0x112 if wparam & 0xfff0 == 0xf060 => {
            if unsafe { window_record(window) }.is_some_and(|record| record.close_enabled) {
                unsafe {
                    SendMessageW(window, WM_CLOSE, 0, lparam);
                }
            }
            0
        }
        0x47 => unsafe { window::position_changed(window, lparam) },
        0x83 => unsafe { window::calculate_client(window, wparam, lparam) },
        0x0c | 0x0d | 0x0e => unsafe { controls::text_message(window, message, wparam, lparam) },
        0x86 => {
            (native(
                abi::CAPTION_ACTIVE,
                window as u64,
                u64::from(wparam as u16 != 0),
                u64::from(lparam != -1),
            ) == 1) as isize
        }
        0x14 => {
            let Some(record) = (unsafe { window_record(window) }) else {
                return 0;
            };
            if record.brush == 0 {
                return 0;
            }
            let mut rect = Rect::default();
            (unsafe {
                GetClientRect(window, &mut rect);
                FillRect(wparam, &rect, record.brush)
            }) as isize
        }
        0x138 | 0x135 => {
            (unsafe {
                SetTextColor(wparam, GetSysColor(8));
                SetBkColor(wparam, GetSysColor(5));
                GetSysColorBrush(5)
            }) as isize
        }
        0x81 => 1,
        WM_CLOSE => {
            unsafe {
                DestroyWindow(window);
            }
            0
        }
        _ => 0,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DestroyWindow(window: Handle) -> i32 {
    unsafe { window::destroy(window, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShowWindow(window: Handle, show: i32) -> i32 {
    let show = process::startup_show(show);
    let resize = matches!(show, 1 | 3 | 9)
        && unsafe { window_record(window) }.is_some_and(|w| {
            w.style & 0x40c00000 == 0x00c00000 && w.parent != usize::MAX - 2
        })
        && window_query::query(window).is_some_and(|w| {
            w.minimized != 0 || (w.maximized != 0) != (show == 3)
        });
    let result = native(abi::SHOW, window as u64, show as u64, u64::from(resize));
    if result == u64::MAX {
        unsafe {
            SetLastError(6);
        }
        0
    } else {
        unsafe {
            change_window(window, |record| {
                if show == 0 {
                    record.style &= !0x10000000;
                } else {
                    record.style |= 0x10000000;
                }
            });
            let visibility = (result != 0) != (show != 0);
            if resize || visibility {
                placement::show_changed(window, show, resize, visibility);
            }
            if show != 0 {
                window::initial_geometry(window);
            }
        }
        result as i32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsWindowVisible(window: Handle) -> i32 {
    i32::from(window_query::query(window).is_some_and(|w| w.visible != 0))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EnableWindow(window: Handle, enabled: i32) -> i32 {
    let result = native(
        abi::ENABLE_WINDOW,
        window as u64,
        u64::from(enabled != 0),
        0,
    );
    if result == u64::MAX {
        unsafe {
            SetLastError(6);
        }
        0
    } else {
        unsafe {
            change_window(window, |record| {
                if enabled == 0 {
                    record.style |= 0x08000000;
                } else {
                    record.style &= !0x08000000;
                }
            })
        };
        result as i32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetFocus() -> Handle {
    native(abi::GET_FOCUS, 0, 0, 0) as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDlgItem(parent: Handle, id: i32) -> Handle {
    if unsafe { procedure(parent) }.is_none() {
        unsafe { SetLastError(6) };
        return 0;
    }
    for index in 0..WINDOW_CAPACITY {
        let window = crate::local_window(index);
        if window.id != 0 && window.parent == parent && window.control_id as i32 == id {
            return window.id;
        }
    }
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDlgCtrlID(window: Handle) -> i32 {
    for index in 0..WINDOW_CAPACITY {
        let item = crate::local_window(index);
        if item.id == window && window != 0 {
            return item.control_id as i32;
        }
    }
    unsafe { SetLastError(6) };
    0
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetFocus(window: Handle) -> Handle {
    let old = native(abi::SET_FOCUS, window as u64, 1, 0);
    if old == u64::MAX {
        unsafe { SetLastError(1400) };
        0
    } else {
        if old as Handle != window {
            unsafe {
                if window_record(old as Handle).is_some() {
                    SendMessageW(old as Handle, 8, window, 0);
                }
                // A WM_KILLFOCUS callback can redirect or destroy the target.
                if window != 0 && GetFocus() == window && window_record(window).is_some() {
                    SendMessageW(window, 7, old as usize, 0);
                }
            }
        }
        old as Handle
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCapture() -> Handle {
    native(abi::GET_CAPTURE, 0, 0, 0) as Handle
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetCapture(window: Handle) -> Handle {
    let old = native(abi::SET_CAPTURE, window as u64, 1, 0);
    if old == u64::MAX {
        unsafe { SetLastError(1400) };
        0
    } else {
        if old != 0 && old as Handle != window {
            unsafe {
                SendMessageW(old as Handle, 0x215, 0, window as isize);
            }
        }
        old as Handle
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReleaseCapture() -> i32 {
    let old = unsafe { GetCapture() };
    let result = native(abi::RELEASE_CAPTURE, 0, 1, 0) == 1;
    if result && old != 0 {
        unsafe {
            SendMessageW(old, 0x215, 0, 0);
        }
    }
    i32::from(result)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetWindowRect(window: Handle, output: *mut Rect) -> i32 {
    if output.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    if window == update::DESKTOP {
        return unsafe { GetClientRect(window, output) };
    }
    let result = native(abi::WINDOW_RECT, window as u64, output as u64, 0);
    if result == u64::MAX {
        unsafe { SetLastError(6) };
        0
    } else {
        result as i32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetKeyboardState(state: *mut u8) -> i32 {
    if native(abi::KEYBOARD_STATE, state as u64, 0, 0) != 1 {
        unsafe { SetLastError(998) };
        return 0;
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetAsyncKeyState(key: i32) -> i16 {
    if !(0..256).contains(&key) {
        return 0;
    }
    native(abi::ASYNC_KEY_STATE, key as u64, 0, 0) as i16
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetKeyState(key: i32) -> i16 {
    if !(0..256).contains(&key) {
        return 0;
    }
    native(abi::KEY_STATE, key as u64, 0, 0) as i16
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetBkColor(dc: Handle, color: u32) -> u32 {
    if bitmap::local(dc) {
        return bitmap::memory_color(dc, true, Some(color));
    }
    native(abi::BACKGROUND_COLOR, dc as u64, u64::from(color), 0) as u32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetBkMode(dc: Handle, mode: i32) -> i32 {
    if bitmap::local(dc) {
        return bitmap::set_background_mode(dc, mode);
    }
    let old = native(abi::BACKGROUND_MODE, dc as u64, mode as u64, 0);
    if old == u64::MAX {
        unsafe { SetLastError(87) };
        0
    } else {
        old as i32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetMessageW(
    message: *mut Message,
    window: Handle,
    first: u32,
    last: u32,
) -> i32 {
    unsafe { queue::retrieve(message, window, first, last, None) }
}
unsafe fn publish_message(message: *mut Message, packet: abi::Message) {
    let mut value = Message {
        window: packet.window as _,
        message: packet.message,
        wparam: packet.wparam as usize,
        lparam: packet.lparam as isize,
        time: packet.time,
        point: deados_bindings::Point { x: packet.point.x, y: packet.point.y },
    };
    if value.message == WM_TIMER && value.lparam == 0 {
        value.lparam = timer_procs::get(value.window as usize, value.wparam) as isize;
    }
    if matches!(value.message, WM_KEYDOWN | 0x104) {
        let translation = (packet.private & 0x80000000 != 0).then_some(KeyTranslation {
            message: value.message,
            key: value.wparam,
            character: packet.private as u16,
        });
        unsafe { change_window(value.window as Handle, |w| w.translation = translation) };
    }
    unsafe { message.write(value) };
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TranslateMessage(message: *const Message) -> i32 {
    let message = unsafe { &*message };
    match message.message {
        WM_KEYDOWN | 0x104 => {}
        0x101 | 0x105 => return 1,
        _ => return 0,
    }
    // A caller can translate a saved MSG after retrieving another key.
    // Use the queue's current modifiers, as for ToUnicodeEx. The driver
    // character saved by publish_message belongs to console input.
    let mut state = [0; 256];
    if unsafe { GetKeyboardState(state.as_mut_ptr()) } == 0 {
        return 0;
    }
    let scan = (message.lparam as u32 >> 16) & 0xff;
    let Some(character) = keyboard::translated(message.wparam as u32, scan, &state, 0) else {
        return 1;
    };
    let next = abi::Message {
        window: message.window as u64,
        message: if message.message == 0x104 { 0x106 } else { WM_CHAR },
        wparam: u64::from(character),
        lparam: message.lparam as i64,
        time: message.time,
        point: Point { x: message.point.x, y: message.point.y },
        ..abi::Message::default()
    };
    i32::from(native(abi::POST, (&raw const next) as u64, 0, 0) == 1)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DispatchMessageW(message: *const Message) -> isize {
    let message = unsafe { &*message };
    if unsafe { menu::bar::key(message) } {
        return 0;
    }
    // A WM_TIMER callback runs instead of the window procedure.
    if message.message == WM_TIMER && message.lparam != 0 {
        if timer_procs::registered(message.lparam as usize) {
            let callback: unsafe extern "system" fn(Handle, u32, usize, u32) =
                unsafe { core::mem::transmute(message.lparam) };
            unsafe { callback(message.window as Handle, WM_TIMER, message.wparam, GetTickCount()) };
        }
        return 0;
    }
    if let Some(proc) = unsafe { procedure(message.window as Handle) } {
        let result = unsafe {
            proc(
                message.window as Handle,
                message.message,
                message.wparam as usize,
                message.lparam as isize,
            )
        };
        if message.message == WM_PAINT && unsafe { GetMenu(message.window as Handle) } != 0 {
            unsafe {
                DrawMenuBar(message.window as Handle);
            }
        }
        result
    } else {
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PostQuitMessage(status: i32) {
    let message = abi::Message {
        message: 0x12,
        wparam: status as u64,
        ..abi::Message::default()
    };
    native(abi::POST, (&raw const message) as u64, 0, 0);
}
/// Posts follow the target window?s queue. For foreign top-level windows the
/// interactive kernel admits only a pointer-free WM_CLOSE request. Broadcast
/// and other cross-process messages remain unsupported.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn PostMessageW(
    window: Handle,
    message: u32,
    wp: usize,
    lp: isize,
) -> i32 {
    if window == 0xffff {
        unsafe { SetLastError(50) };
        return 0;
    }
    let foreign = window != 0 && unsafe { window_record(window) }.is_none()
        && !window_query::query(window).is_some_and(|info| info.pid == unsafe { GetCurrentProcessId() });
    if foreign
        && (window_query::query(window).is_none() || message != WM_CLOSE || wp != 0 || lp != 0)
    {
        unsafe { SetLastError(1400) };
        return 0;
    }
    // Asynchronous system messages carrying pointers cannot outlive caller data.
    if matches!(
        message,
        0x0c | 0x0d | 0x24 | 0x46 | 0x47 | 0x4a | 0x81 | 0x83 | 0x214
    ) {
        unsafe { SetLastError(87) };
        return 0;
    }
    let packet = abi::Message {
        window: window as u64,
        message,
        wparam: wp as u64,
        lparam: lp as i64,
        ..abi::Message::default()
    };
    if native(abi::POST, (&raw const packet) as u64, 0, 0) != 1 {
        unsafe { SetLastError(if foreign { 5 } else { 1816 }) };
        return 0;
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BeginPaint(window: Handle, paint: *mut PaintStruct) -> Handle {
    if paint.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe { update::begin(window, paint) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn EndPaint(window: Handle, paint: *const PaintStruct) -> i32 {
    if paint.is_null() {
        return 0;
    }
    let dc = unsafe { (*paint).dc } as Handle;
    // EndPaint's documented return is always nonzero, including a DC already
    // released by ReleaseDC. The kernel still validates and retires a live DC.
    match native(abi::END_PAINT, window as u64, dc as u64, 0) {
        1 => bitmap::release_style(dc),
        2 => bitmap::end_clip(dc),
        _ => {}
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetDC(window: Handle) -> Handle {
    let result = if window == 0 || window == update::DESKTOP {
        native(abi::SCREEN_DC, 0, 0, 0)
    } else {
        native(abi::GET_DC, window as u64, 0, 0)
    };
    if result == u64::MAX {
        0
    } else {
        result as Handle
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WindowFromDC(dc: Handle) -> Handle {
    match native(abi::SCREEN_DC, 3, dc as u64, 0) {
        u64::MAX => 0,
        0 => update::DESKTOP,
        window => window as Handle,
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReleaseDC(window: Handle, dc: Handle) -> i32 {
    let result = if window == 0 || window == update::DESKTOP {
        native(abi::SCREEN_DC, 2, dc as u64, 0)
    } else {
        native(abi::RELEASE_DC, window as u64, dc as u64, 0)
    };
    if result == 1 {
        bitmap::release_style(dc);
    }
    i32::from(matches!(result, 1 | 2))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetClientRect(window: Handle, rect: *mut Rect) -> i32 {
    if window == update::DESKTOP {
        if let Some(area) = geometry::screen().filter(|_| !rect.is_null()) {
            unsafe { rect.write(area) };
            return 1;
        }
        return 0;
    }
    i32::from(native(abi::CLIENT_RECT, window as u64, rect as u64, 0) != u64::MAX)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FillRect(dc: Handle, rect: *const Rect, brush: Handle) -> i32 {
    if rect.is_null() {
        return 0;
    }
    if let Some(result) = bitmap::fill(dc, unsafe { *rect }, brush) {
        return result;
    }
    i32::from(fill_window(dc, unsafe { *rect }, brush))
}

fn fill_window(dc: Handle, rect: Rect, brush: Handle) -> bool {
    let fill = abi::Fill {
        rect,
        brush: brush as u64,
    };
    native(abi::FILL, dc as u64, (&raw const fill) as u64, 0) != u64::MAX
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateSolidBrush(value: u32) -> Handle {
    let result = native(abi::CREATE_BRUSH, value as u64, 0, 0);
    if result == u64::MAX {
        unsafe { SetLastError(8) };
        0
    } else {
        result as Handle
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFontIndirectW(font: *const abi::LogicalFont) -> Handle {
    if font.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    bitmap::create_logical_font(unsafe { font.read_unaligned() })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateFontW(
    height: i32,
    width: i32,
    escapement: i32,
    orientation: i32,
    weight: i32,
    italic: u32,
    underline: u32,
    strikeout: u32,
    charset: u32,
    output_precision: u32,
    clip_precision: u32,
    quality: u32,
    pitch_family: u32,
    face: *const u16,
) -> Handle {
    if [
        italic,
        underline,
        strikeout,
        charset,
        output_precision,
        clip_precision,
        quality,
        pitch_family,
    ]
    .iter()
    .any(|v| *v > 255)
    {
        return 0;
    }
    let mut font = abi::LogicalFont {
        height,
        width,
        escapement,
        orientation,
        weight,
        italic: italic as u8,
        underline: underline as u8,
        strikeout: strikeout as u8,
        charset: charset as u8,
        output_precision: output_precision as u8,
        clip_precision: clip_precision as u8,
        quality: quality as u8,
        pitch_family: pitch_family as u8,
        ..abi::LogicalFont::default()
    };
    if !face.is_null() {
        for index in 0..31 {
            let unit = unsafe { *face.add(index) };
            if unit == 0 {
                break;
            }
            font.face[index] = unit;
        }
    }
    let result = native(abi::CREATE_FONT, (&raw const font) as u64, 0, 0);
    if result == u64::MAX {
        0
    } else {
        result as Handle
    }
}
pub unsafe fn create_font(height: i32, weight: i32) -> Handle {
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            core::ptr::null(),
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SelectObject(dc: Handle, font: Handle) -> Handle {
    if let Some(previous) = bitmap::select_tool(dc, font) {
        return previous;
    }
    if bitmap::local(dc) {
        return bitmap::select(dc, font);
    }
    let result = native(abi::SELECT_FONT, dc as u64, font as u64, 0);
    if result == u64::MAX {
        0
    } else {
        result as Handle
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetStockObject(index: i32) -> Handle {
    if let Some(h) = bitmap::stock(index) {
        return h;
    }
    let result = native(abi::STOCK_OBJECT, index as u64, 0, 0);
    if result == u64::MAX {
        0
    } else {
        result as Handle
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetCurrentObject(dc: Handle, kind: u32) -> Handle {
    if matches!(kind, 1 | 2 | 5) {
        return bitmap::selected(dc, kind);
    }
    if bitmap::local(dc) {
        return bitmap::current(dc, kind);
    }
    let result = native(abi::CURRENT_OBJECT, dc as u64, kind as u64, 0);
    if result == u64::MAX {
        0
    } else {
        result as Handle
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteObject(object: Handle) -> i32 {
    if let Some(result) = bitmap::delete_tool(object) {
        return result;
    }
    if bitmap::local(object) {
        return bitmap::delete(object);
    }
    if unsafe { regions::delete(object) } {
        return 1;
    }
    i32::from(native(abi::DELETE_OBJECT, object as u64, 0, 0) != u64::MAX)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetTextColor(dc: Handle, color: u32) -> u32 {
    if bitmap::local(dc) {
        return bitmap::memory_color(dc, false, Some(color));
    }
    native(abi::TEXT_COLOR, dc as u64, color as u64, 0) as u32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn TextOutW(
    dc: Handle,
    x: i32,
    y: i32,
    text: *const u16,
    units: i32,
) -> i32 {
    if units < 0 {
        return 0;
    }
    unsafe { ExtTextOutW(dc, x, y, 0, core::ptr::null(), text, units as u32, core::ptr::null()) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTextExtentPoint32W(
    dc: Handle,
    text: *const u16,
    units: i32,
    size: *mut Size,
) -> i32 {
    if units < 0 || size.is_null() {
        return 0;
    }
    let packet = abi::Text {
        text: text as u64,
        units: units as u32,
        ..abi::Text::default()
    };
    let (op, object) = if bitmap::local(dc) {
        let font = bitmap::current(dc, 6);
        if font == 0 {
            return 0;
        }
        (abi::FONT_EXTENT, font)
    } else {
        (abi::TEXT_EXTENT, dc)
    };
    if native(op, object as u64, (&raw const packet) as u64, size as u64) == u64::MAX {
        return 0;
    }
    let width = i64::from(unsafe { (*size).width }) + i64::from(bitmap::extra_spacing(dc)) * i64::from(units);
    let Ok(width) = i32::try_from(width) else {
        unsafe { SetLastError(87) };
        return 0;
    };
    unsafe { (*size).width = width };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetDIBitsToDevice(
    dc: Handle,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    source_x: i32,
    source_y: i32,
    start: u32,
    lines: u32,
    bits: *const core::ffi::c_void,
    info: *const BitmapInfoHeader,
    colors: u32,
) -> i32 {
    if info.is_null() || bits.is_null() {
        return 0;
    }
    let info = unsafe { &*info };
    if info.size != 40
        || info.width <= 0
        || info.width as u32 != width
        || info.height.unsigned_abs() != height
        || info.planes != 1
        || info.bit_count != 32
        || info.compression != 0
        || colors != 0
        || source_x != 0
        || source_y != 0
        || start != 0
        || lines != height
        || width > 8192
    {
        return 0;
    }
    let (x, y) = bitmap::mapping(dc).device(x, y);
    if bitmap::local(dc) {
        return unsafe { bitmap::upload(dc, x, y, info, bits.cast()) };
    }
    let packet = abi::Blit {
        x,
        y,
        width,
        height,
        stride: width * 4,
        bottom_up: u32::from(info.height > 0),
        pixels: bits as u64,
    };
    let result = native(abi::BLIT, dc as u64, (&raw const packet) as u64, 0);
    if result == u64::MAX { 0 } else { result as i32 }
}
// Internal raster spans are already clipped and in device coordinates.
fn upload_window(dc: Handle, x: i32, y: i32, width: usize, height: usize, pixels: &[u32]) -> i32 {
    if pixels.len() < width.saturating_mul(height) || width > 8192 || height > 8192 {
        return 0;
    }
    let packet = abi::Blit {
        x,
        y,
        width: width as u32,
        height: height as u32,
        stride: width as u32 * 4,
        bottom_up: 0,
        pixels: pixels.as_ptr() as u64,
    };
    i32::try_from(native(abi::BLIT, dc as u64, (&raw const packet) as u64, 0)).unwrap_or(0)
}

pub unsafe fn dib(dc: Handle, x: i32, y: i32, width: usize, height: usize, pixels: &[u32]) -> i32 {
    if pixels.len() < width.saturating_mul(height) || width > 8192 || height > 8192 {
        return 0;
    }
    let info = BitmapInfoHeader::top_down_32(width as i32, height as i32);
    unsafe {
        SetDIBitsToDevice(
            dc,
            x,
            y,
            width as u32,
            height as u32,
            0,
            0,
            0,
            height as u32,
            pixels.as_ptr().cast(),
            &info,
            0,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InvalidateRect(window: Handle, rect: *const Rect, erase: i32) -> i32 {
    unsafe { RedrawWindow(window, rect, 0, if erase != 0 { 5 } else { 1 }) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RegisterHotKey(
    window: Handle,
    id: i32,
    modifiers: u32,
    key: u32,
) -> i32 {
    if window == 0 {
        unsafe {
            SetLastError(50);
        }
        return 0;
    }
    let result = native(
        abi::REGISTER_HOTKEY,
        window as u64,
        id as u32 as u64,
        u64::from(modifiers) | (u64::from(key) << 32),
    );
    if result == 0 {
        1
    } else {
        unsafe {
            SetLastError(if result == u64::MAX {
                1400
            } else {
                result as u32
            });
        }
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn UnregisterHotKey(window: Handle, id: i32) -> i32 {
    let result = native(abi::UNREGISTER_HOTKEY, window as u64, id as u32 as u64, 0);
    if result == 0 {
        1
    } else {
        unsafe {
            SetLastError(if result == u64::MAX {
                1400
            } else {
                result as u32
            });
        }
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetTimer(
    window: Handle,
    id: usize,
    milliseconds: u32,
    callback: Option<unsafe extern "system" fn(Handle, u32, usize, u32)>,
) -> usize {
    let result = native(
        abi::TIMER,
        window as u64,
        id as u64,
        u64::from(milliseconds.clamp(10, 0x7fffffff)),
    );
    if result == u64::MAX {
        return 0;
    }
    // A timer without a window gets its ID from the session.
    let key = if window == 0 { result as usize } else { id };
    if !timer_procs::set(window as usize, key, callback.map_or(0, |f| f as usize)) {
        native(abi::KILL_TIMER, window as u64, key as u64, 0);
        unsafe { SetLastError(8) };
        return 0;
    }
    result as usize
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn KillTimer(window: Handle, id: usize) -> i32 {
    let value = native(abi::KILL_TIMER, window as u64, id as u64, 0);
    if value == u64::MAX {
        unsafe { SetLastError(1400) };
        0
    } else {
        if value != 0 {
            timer_procs::set(window as usize, id, 0);
        }
        value as i32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLocalTime(time: *mut SystemTime) {
    native(abi::CLOCK, time as u64, 0, 0);
}
pub unsafe fn launch(command: *const u16, information: *mut ProcessInformation) -> i32 {
    let mut startup: StartupInfo = unsafe { core::mem::zeroed() };
    startup.size = core::mem::size_of::<StartupInfo>() as u32;
    unsafe {
        CreateProcessW(
            core::ptr::null(),
            command as *mut u16,
            core::ptr::null(),
            core::ptr::null(),
            0,
            0,
            core::ptr::null(),
            core::ptr::null(),
            &startup,
            information,
        )
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CloseHandle(handle: Handle) -> i32 {
    let status = unsafe { NtClose(handle) };
    if status < 0 {
        unsafe {
            SetLastError(files::status_error(status));
        }
        0
    } else {
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetLastError() -> u32 {
    arch::teb_u32(arch::offsets::TEB_LAST_ERROR)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetLastError(value: u32) {
    arch::set_teb_u32(arch::offsets::TEB_LAST_ERROR, value)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlAdjustPrivilege(
    privilege: u32,
    enabled: u8,
    thread: u8,
    previous: *mut u8,
) -> i32 {
    if thread != 0 {
        return 0xc00000bbu32 as i32;
    }
    if native(
        abi::ADJUST_PRIVILEGE,
        privilege as u64,
        enabled as u64,
        previous as u64,
    ) == u64::MAX
    {
        0xc0000061u32 as i32
    } else {
        0
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn NtShutdownSystem(action: u32) -> i32 {
    unsafe { arch::service(0x1c6, &[u64::from(action)]) as i32 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ExitProcess(status: u32) -> ! {
    let _ = loader::shutdown();
    unsafe {
        ntdll::NtTerminateProcess(usize::MAX, status as i32);
    }
    loop {
        core::hint::spin_loop();
    }
}
pub unsafe fn paint_text(dc: Handle, x: i32, y: i32, text: &str) {
    let mut units = [0; 512];
    let mut count = 0;
    for unit in text.encode_utf16() {
        if count == 512 {
            break;
        }
        units[count] = unit;
        count += 1;
    }
    unsafe {
        TextOutW(dc, x, y, units.as_ptr(), count as i32);
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(1) }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(
    destination: *mut core::ffi::c_void,
    source: *const core::ffi::c_void,
    length: usize,
) -> *mut core::ffi::c_void {
    for index in 0..length {
        unsafe {
            destination
                .cast::<u8>()
                .add(index)
                .write_volatile(source.cast::<u8>().add(index).read_volatile());
        }
    }
    destination
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memmove(
    destination: *mut core::ffi::c_void,
    source: *const core::ffi::c_void,
    length: usize,
) -> *mut core::ffi::c_void {
    if (destination as usize) > (source as usize) {
        for index in (0..length).rev() {
            unsafe {
                destination
                    .cast::<u8>()
                    .add(index)
                    .write_volatile(source.cast::<u8>().add(index).read_volatile());
            }
        }
    } else {
        for index in 0..length {
            unsafe {
                destination
                    .cast::<u8>()
                    .add(index)
                    .write_volatile(source.cast::<u8>().add(index).read_volatile());
            }
        }
    }
    destination
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wcslen(text: *const u16) -> usize {
    let mut count = 0;
    while unsafe { text.add(count).read_volatile() } != 0 {
        count += 1;
    }
    count
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn strlen(text: *const core::ffi::c_char) -> usize {
    let mut count = 0;
    while unsafe { text.add(count).read_volatile() } != 0 {
        count += 1;
    }
    count
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(
    destination: *mut core::ffi::c_void,
    value: i32,
    length: usize,
) -> *mut core::ffi::c_void {
    for index in 0..length {
        unsafe {
            destination
                .cast::<u8>()
                .add(index)
                .write_volatile(value as u8);
        }
    }
    destination
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(
    first: *const core::ffi::c_void,
    second: *const core::ffi::c_void,
    length: usize,
) -> i32 {
    let first = first.cast::<u8>();
    let second = second.cast::<u8>();
    for index in 0..length {
        let a = unsafe { first.add(index).read_volatile() };
        let b = unsafe { second.add(index).read_volatile() };
        if a != b {
            return i32::from(a) - i32::from(b);
        }
    }
    0
}
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;
/// Prebuilt core/alloc code carries MSVC exception metadata naming this
/// personality. Rust panics abort in this provider, so it never unwinds C++
/// frames; an OS exception passing a provider frame continues its search.
/// The i386 personality is cdecl; the AMD64 one uses the native convention.
#[cfg(target_arch = "x86_64")]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __CxxFrameHandler3(_: usize, _: usize, _: usize, _: usize) -> i32 {
    1
}
#[cfg(target_arch = "x86")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __CxxFrameHandler3(_: usize, _: usize, _: usize, _: usize) -> i32 {
    1
}
