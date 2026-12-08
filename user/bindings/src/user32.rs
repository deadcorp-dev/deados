//! user32.dll.
use core::ffi::c_void;

use crate::{DialogProc, Handle, Message, PaintStruct, Rect, TimerProc, WindowClass};

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CreateIconFromResourceEx(
        bits: *mut u8,
        size: u32,
        icon: i32,
        version: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Handle;
    pub fn DestroyIcon(icon: Handle) -> i32;
    pub fn LoadStringW(instance: Handle, id: u32, buffer: *mut u16, count: i32) -> i32;
    pub fn DialogBoxParamW(
        instance: Handle,
        name: *const u16,
        parent: Handle,
        callback: Option<DialogProc>,
        parameter: isize,
    ) -> isize;
    pub fn GetComboBoxInfo(window: Handle, info: *mut crate::ComboBoxInfo) -> i32;
    pub fn GetWindowRect(window: Handle, rect: *mut Rect) -> i32;
    pub fn CallWindowProcW(
        previous: Option<crate::WindowProc>,
        window: Handle,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
    pub fn DialogBoxIndirectParamW(
        instance: Handle,
        template: *const c_void,
        parent: Handle,
        procedure: Option<DialogProc>,
        parameter: isize,
    ) -> isize;
    pub fn EndDialog(dialog: Handle, result: isize) -> i32;
    pub fn GetDlgCtrlID(window: Handle) -> i32;
    pub fn BeginPaint(window: Handle, paint: *mut PaintStruct) -> Handle;
    pub fn EndPaint(window: Handle, paint: *const PaintStruct) -> i32;
    pub fn GetDC(window: Handle) -> Handle;
    pub fn ReleaseDC(window: Handle, dc: Handle) -> i32;
    pub fn GetClientRect(window: Handle, rect: *mut Rect) -> i32;
    pub fn GetSysColor(index: i32) -> u32;
    pub fn GetSysColorBrush(index: i32) -> Handle;
    pub fn GetSystemMetrics(index: i32) -> i32;
    pub fn RegisterClassExW(class: *const WindowClass) -> u16;
    pub fn CreateWindowExW(
        extended_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: *const c_void,
    ) -> Handle;
    pub fn DefWindowProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    pub fn TranslateMessage(message: *const Message) -> i32;
    pub fn DispatchMessageW(message: *const Message) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn SetTimer(
        window: Handle,
        id: usize,
        milliseconds: u32,
        procedure: Option<TimerProc>,
    ) -> usize;
    pub fn KillTimer(window: Handle, id: usize) -> i32;
    pub fn InvalidateRect(window: Handle, rect: *const Rect, erase: i32) -> i32;
    pub fn DrawTextW(
        dc: Handle,
        text: *const u16,
        length: i32,
        rect: *mut Rect,
        format: u32,
    ) -> i32;
    pub fn AdjustWindowRectEx(rect: *mut Rect, style: u32, menu: i32, ex_style: u32) -> i32;
    pub fn DefDlgProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn DestroyWindow(window: Handle) -> i32;
    pub fn ShowWindow(window: Handle, command: i32) -> i32;
    pub fn IsWindowVisible(window: Handle) -> i32;
    pub fn EnumWindows(
        callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
        parameter: isize,
    ) -> i32;
    pub fn GetWindowThreadProcessId(window: Handle, pid: *mut u32) -> u32;
    pub fn GetForegroundWindow() -> Handle;
    pub fn SetForegroundWindow(window: Handle) -> i32;
    pub fn IsIconic(window: Handle) -> i32;
    pub fn IsZoomed(window: Handle) -> i32;
    pub fn GetWindow(window: Handle, command: u32) -> Handle;
    pub fn MoveWindow(window: Handle, x: i32, y: i32, width: i32, height: i32, repaint: i32)
    -> i32;
    pub fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    pub fn GetDlgItem(window: Handle, id: i32) -> Handle;
    pub fn SetFocus(window: Handle) -> Handle;
    pub fn SetCapture(window: Handle) -> Handle;
    pub fn GetCapture() -> Handle;
    pub fn ReleaseCapture() -> i32;
    pub fn SendMessageW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn SetWindowTextW(window: Handle, text: *const u16) -> i32;
    pub fn GetWindowTextLengthW(window: Handle) -> i32;
    pub fn GetWindowTextW(window: Handle, text: *mut u16, count: i32) -> i32;
    pub fn MessageBoxW(owner: Handle, text: *const u16, caption: *const u16, kind: u32) -> i32;
    pub fn IsDialogMessageW(window: Handle, message: *mut Message) -> i32;
    pub fn FillRect(dc: Handle, rect: *const Rect, brush: Handle) -> i32;
    pub fn GetKeyState(key: i32) -> i16;
    pub fn EnableWindow(window: Handle, enabled: i32) -> i32;
    pub fn SetWindowLongPtrW(window: Handle, index: i32, value: isize) -> isize;
    pub fn GetWindowLongPtrW(window: Handle, index: i32) -> isize;
    pub fn CreateMenu() -> Handle;
    pub fn CreatePopupMenu() -> Handle;
    pub fn LoadMenuW(instance: Handle, name: *const u16) -> Handle;
    pub fn LoadMenuIndirectW(template: *const c_void) -> Handle;
    pub fn IsMenu(menu: Handle) -> i32;
    pub fn DestroyMenu(menu: Handle) -> i32;
    pub fn GetMenuItemCount(menu: Handle) -> i32;
    pub fn GetMenuItemID(menu: Handle, position: i32) -> u32;
    pub fn GetSubMenu(menu: Handle, position: i32) -> Handle;
    pub fn GetMenuState(menu: Handle, item: u32, flags: u32) -> u32;
    pub fn EnableMenuItem(menu: Handle, item: u32, flags: u32) -> u32;
    pub fn RemoveMenu(menu: Handle, item: u32, flags: u32) -> i32;
    pub fn DeleteMenu(menu: Handle, item: u32, flags: u32) -> i32;
    pub fn TrackPopupMenu(
        menu: Handle,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        owner: Handle,
        ignored: *const Rect,
    ) -> i32;
    pub fn TrackPopupMenuEx(
        menu: Handle,
        flags: u32,
        x: i32,
        y: i32,
        owner: Handle,
        parameters: *const TrackParameters,
    ) -> i32;
    pub fn EndMenu() -> i32;
    pub fn PostMessageW(window: Handle, message: u32, wp: usize, lp: isize) -> i32;
    pub fn AppendMenuW(menu: Handle, flags: u32, item: usize, title: *const u16) -> i32;
    pub fn SetMenu(window: Handle, menu: Handle) -> i32;
    pub fn DrawMenuBar(window: Handle) -> i32;
    pub fn CheckMenuItem(menu: Handle, item: u32, flags: u32) -> u32;
    pub fn GetMenu(window: Handle) -> Handle;
    pub fn GetFocus() -> Handle;
    pub fn RegisterHotKey(window: Handle, id: i32, modifiers: u32, key: u32) -> i32;
    pub fn UnregisterHotKey(window: Handle, id: i32) -> i32;
    pub fn OpenClipboard(window: Handle) -> i32;
    pub fn CloseClipboard() -> i32;
    pub fn GetClipboardData(format: u32) -> Handle;
    pub fn SetWindowPos(
        window: Handle,
        after: Handle,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
}

/// TPMPARAMS: optional rectangle excluded by TrackPopupMenuEx.
#[repr(C)]
pub struct TrackParameters {
    pub size: u32,
    pub exclude: Rect,
}

// Window messages.
pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_DISPLAYCHANGE: u32 = 0x007e;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_SETFONT: u32 = 0x0030;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_PAINT: u32 = 0x000f;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_INITDIALOG: u32 = 0x0110;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_CTLCOLORSTATIC: u32 = 0x0138;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_RBUTTONUP: u32 = 0x0205;

// System colors.
pub const COLOR_BTNFACE: i32 = 15;
pub const COLOR_BTNSHADOW: i32 = 16;
pub const COLOR_BTNTEXT: i32 = 18;

// ShowWindow commands.
pub const SW_HIDE: i32 = 0;
pub const SW_SHOWNOACTIVATE: i32 = 4;

// System metrics.
pub const SM_CXSCREEN: i32 = 0;
pub const SM_CYSCREEN: i32 = 1;

// Dialog command identifiers.
pub const IDOK: u16 = 1;
pub const IDCANCEL: u16 = 2;
pub const IDHELP: u16 = 9;

// Window styles.
pub const WS_POPUP: u32 = 0x8000_0000;
pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_CAPTION: u32 = 0x00c0_0000;
pub const WS_SYSMENU: u32 = 0x0008_0000;
pub const WS_TABSTOP: u32 = 0x0001_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_VSCROLL: u32 = 0x0020_0000;
pub const WS_HSCROLL: u32 = 0x0010_0000;
pub const WS_THICKFRAME: u32 = 0x0004_0000;
pub const WS_MINIMIZEBOX: u32 = 0x0002_0000;
pub const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub const WS_EX_CLIENTEDGE: u32 = 0x200;
pub const WS_EX_CONTROLPARENT: u32 = 0x0001_0000;
pub const ES_AUTOHSCROLL: u32 = 0x80;
pub const ES_MULTILINE: u32 = 0x4;
pub const ES_AUTOVSCROLL: u32 = 0x40;
pub const ES_WANTRETURN: u32 = 0x1000;
pub const EM_SETSEL: u32 = 0x00b1;
pub const EM_LIMITTEXT: u32 = 0x00c5;
pub const MB_ICONERROR: u32 = 0x10;
pub const MB_ICONWARNING: u32 = 0x30;
pub const MB_YESNO: u32 = 4;
pub const MB_YESNOCANCEL: u32 = 3;
pub const IDYES: i32 = 6;
pub const IDNO: i32 = 7;

// Extended window styles.
pub const WS_EX_TOPMOST: u32 = 0x8;
pub const WS_EX_TOOLWINDOW: u32 = 0x80;

// Dialog styles.
pub const DS_3DLOOK: u32 = 0x4;
/// DS_SETFONT | DS_FIXEDSYS.
pub const DS_SHELLFONT: u32 = 0x48;
pub const DS_MODALFRAME: u32 = 0x80;
pub const DS_CENTER: u32 = 0x0800;

// Control styles.
pub const SS_NOPREFIX: u32 = 0x80;
pub const BS_DEFPUSHBUTTON: u32 = 0x1;
pub const CBS_DROPDOWNLIST: u32 = 0x3;

// Combo box messages and WM_COMMAND notification codes.
pub const CB_ADDSTRING: u32 = 0x0143;
pub const CB_GETCURSEL: u32 = 0x0147;
pub const CB_SETCURSEL: u32 = 0x014e;
pub const CBN_SELCHANGE: u16 = 1;
pub const CBN_CLOSEUP: u16 = 8;

// DrawText formats.
pub const DT_LEFT: u32 = 0x0;
pub const DT_RIGHT: u32 = 0x2;
pub const DT_VCENTER: u32 = 0x4;
pub const DT_SINGLELINE: u32 = 0x20;
pub const DT_NOPREFIX: u32 = 0x800;

/// Predefined control class atoms for dialog item templates.
pub const BUTTON: u16 = 0x80;
pub const EDIT: u16 = 0x81;
pub const STATIC: u16 = 0x82;
pub const COMBOBOX: u16 = 0x85;
