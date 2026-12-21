//! user32.dll.
use core::ffi::c_void;

use crate::{DialogProc, Handle, Message, PaintStruct, Rect, TimerProc, WindowClass};

#[cfg_attr(target_arch = "x86", link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated"))]
#[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn MessageBeep(kind: u32) -> i32;
    pub fn GetProcessWindowStation() -> Handle;
    pub fn GetUserObjectInformationW(
        handle: Handle, index: i32, data: *mut core::ffi::c_void, size: u32, needed: *mut u32,
    ) -> i32;
    pub fn GetDesktopWindow() -> Handle;
    pub fn GetSystemMenu(window: Handle, revert: i32) -> Handle;
    pub fn AttachThreadInput(from: u32, to: u32, attach: i32) -> i32;
    pub fn ReplyMessage(result: isize) -> i32;
    pub fn RedrawWindow(window: Handle, rect: *const Rect, region: Handle, flags: u32) -> i32;
    pub fn ValidateRect(window: Handle, rect: *const Rect) -> i32;
    pub fn GetUpdateRgn(window: Handle, region: Handle, erase: i32) -> i32;
    pub fn UpdateWindow(window: Handle) -> i32;
    pub fn GetUpdateRect(window: Handle, rect: *mut Rect, erase: i32) -> i32;
    pub fn SetParent(window: Handle, parent: Handle) -> Handle;
    pub fn DestroyCursor(cursor: Handle) -> i32;
    pub fn ShowCursor(show: i32) -> i32;
    pub fn SetCursorPos(x: i32, y: i32) -> i32;
    pub fn FlashWindowEx(info: *const crate::FlashWindowInfo) -> i32;
    pub fn SetCursor(cursor: Handle) -> Handle;
    pub fn TrackMouseEvent(event: *mut crate::MouseTracking) -> i32;
    pub fn LoadIconW(instance: Handle, name: *const u16) -> Handle;
    pub fn LoadImageW(
        instance: Handle,
        name: *const u16,
        kind: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Handle;
    pub fn CreateIconIndirect(info: *const crate::IconInfo) -> Handle;
    pub fn PeekMessageW(
        message: *mut Message,
        window: Handle,
        first: u32,
        last: u32,
        flags: u32,
    ) -> i32;
    pub fn PostThreadMessageW(thread: u32, message: u32, wp: usize, lp: isize) -> i32;
    pub fn MsgWaitForMultipleObjectsEx(
        count: u32,
        handles: *const Handle,
        timeout: u32,
        mask: u32,
        flags: u32,
    ) -> u32;
    pub fn GetWindowDC(window: Handle) -> Handle;
    pub fn GetDCEx(window: Handle, region: Handle, flags: u32) -> Handle;
    pub fn SetActiveWindow(window: Handle) -> Handle;
    pub fn BringWindowToTop(window: Handle) -> i32;
    pub fn ShowWindowAsync(window: Handle, show: i32) -> i32;
    pub fn SetWindowsHookExW(
        kind: i32,
        callback: Option<crate::HookProc>,
        module: Handle,
        thread: u32,
    ) -> Handle;
    pub fn UnhookWindowsHookEx(hook: Handle) -> i32;
    pub fn CallMsgFilterW(message: *mut Message, code: i32) -> i32;
    pub fn CallNextHookEx(hook: Handle, code: i32, wp: usize, lp: isize) -> isize;
    pub fn CallWindowProcA(
        previous: Option<crate::WindowProc>,
        window: Handle,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
    pub fn DefWindowProcA(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn FindWindowExW(
        parent: Handle,
        after: Handle,
        class: *const u16,
        title: *const u16,
    ) -> Handle;
    pub fn FindWindowW(class: *const u16, title: *const u16) -> Handle;
    pub fn GetShellWindow() -> Handle;
    pub fn LoadAcceleratorsW(instance: Handle, name: *const u16) -> Handle;
    pub fn LoadAcceleratorsA(instance: Handle, name: *const u8) -> Handle;
    pub fn TranslateAcceleratorW(window: Handle, table: Handle, message: *mut Message) -> i32;
    pub fn SystemParametersInfoA(action: u32, param: u32, data: *mut c_void, flags: u32) -> i32;
    pub fn SystemParametersInfoW(action: u32, param: u32, data: *mut c_void, flags: u32) -> i32;
    pub fn MessageBoxIndirectW(params: *const crate::MsgBoxParamsW) -> i32;
    pub fn CreateDialogParamW(
        instance: Handle,
        name: *const u16,
        parent: Handle,
        callback: Option<DialogProc>,
        parameter: isize,
    ) -> Handle;
    pub fn CreateDialogParamA(
        instance: Handle,
        name: *const u8,
        parent: Handle,
        callback: Option<DialogProc>,
        parameter: isize,
    ) -> Handle;
    pub fn DialogBoxParamA(
        instance: Handle,
        name: *const u8,
        parent: Handle,
        callback: Option<DialogProc>,
        parameter: isize,
    ) -> isize;
    pub fn MapDialogRect(window: Handle, rect: *mut Rect) -> i32;
    pub fn GetNextDlgTabItem(window: Handle, control: Handle, previous: i32) -> Handle;
    pub fn SetWindowRgn(window: Handle, region: Handle, redraw: i32) -> i32;
    pub fn GetWindowRgn(window: Handle, region: Handle) -> i32;
    pub fn BeginDeferWindowPos(count: i32) -> Handle;
    pub fn DeferWindowPos(
        batch: Handle,
        window: Handle,
        after: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> Handle;
    pub fn EndDeferWindowPos(batch: Handle) -> i32;
    pub fn GetClassInfoW(instance: Handle, name: *const u16, output: *mut crate::WndClassW) -> i32;
    pub fn GetClassInfoExW(
        instance: Handle,
        name: *const u16,
        output: *mut crate::WindowClass,
    ) -> i32;
    pub fn GetClassLongW(window: Handle, index: i32) -> u32;
    pub fn SetClassLongW(window: Handle, index: i32, value: i32) -> u32;
    pub fn DrawIconEx(
        dc: Handle,
        x: i32,
        y: i32,
        icon: Handle,
        width: i32,
        height: i32,
        step: u32,
        brush: Handle,
        flags: u32,
    ) -> i32;
    pub fn DrawFocusRect(dc: Handle, rect: *const Rect) -> i32;
    pub fn DrawTextA(dc: Handle, text: *const u8, count: i32, rect: *mut Rect, format: u32) -> i32;
    pub fn SetRectEmpty(rect: *mut Rect) -> i32;
    pub fn SendNotifyMessageW(window: Handle, message: u32, wp: usize, lp: isize) -> i32;
    pub fn SendMessageCallbackW(
        window: Handle,
        message: u32,
        wp: usize,
        lp: isize,
        callback: Option<unsafe extern "system" fn(Handle, u32, usize, isize)>,
        data: usize,
    ) -> i32;
    pub fn SendMessageTimeoutW(
        window: Handle,
        message: u32,
        wp: usize,
        lp: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
    pub fn SetPropW(window: Handle, name: *const u16, value: Handle) -> i32;
    pub fn SetPropA(window: Handle, name: *const u8, value: Handle) -> i32;
    pub fn GetPropW(window: Handle, name: *const u16) -> Handle;
    pub fn RemovePropW(window: Handle, name: *const u16) -> Handle;
    pub fn RemovePropA(window: Handle, name: *const u8) -> Handle;
    pub fn MonitorFromPoint(point: crate::Point, flags: u32) -> Handle;
    pub fn MonitorFromRect(rect: *const Rect, flags: u32) -> Handle;
    pub fn MonitorFromWindow(window: Handle, flags: u32) -> Handle;
    pub fn GetMonitorInfoA(monitor: Handle, info: *mut crate::MonitorInfo) -> i32;
    pub fn GetMonitorInfoW(monitor: Handle, info: *mut crate::MonitorInfo) -> i32;
    pub fn SetRect(rect: *mut Rect, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    pub fn CopyRect(output: *mut Rect, source: *const Rect) -> i32;
    pub fn EqualRect(first: *const Rect, second: *const Rect) -> i32;
    pub fn OffsetRect(rect: *mut Rect, x: i32, y: i32) -> i32;
    pub fn InflateRect(rect: *mut Rect, x: i32, y: i32) -> i32;
    pub fn PtInRect(rect: *const Rect, point: crate::Point) -> i32;
    pub fn IsWindow(window: Handle) -> i32;
    pub fn IsWindowUnicode(window: Handle) -> i32;
    pub fn IsWindowEnabled(window: Handle) -> i32;
    pub fn GetParent(window: Handle) -> Handle;
    pub fn GetAncestor(window: Handle, flags: u32) -> Handle;
    pub fn IsChild(parent: Handle, child: Handle) -> i32;
    pub fn ChildWindowFromPoint(parent: Handle, point: crate::Point) -> Handle;
    pub fn ChildWindowFromPointEx(parent: Handle, point: crate::Point, flags: u32) -> Handle;
    pub fn WindowFromPoint(point: crate::Point) -> Handle;
    pub fn GetActiveWindow() -> Handle;
    pub fn GetCursorPos(point: *mut crate::Point) -> i32;
    pub fn GetMessagePos() -> u32;
    pub fn MapWindowPoints(from: Handle, to: Handle, points: *mut crate::Point, count: u32) -> i32;
    pub fn ClientToScreen(window: Handle, point: *mut crate::Point) -> i32;
    pub fn ScreenToClient(window: Handle, point: *mut crate::Point) -> i32;
    pub fn EnumChildWindows(
        parent: Handle,
        callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
        parameter: isize,
    ) -> i32;
    pub fn EnumThreadWindows(
        thread: u32,
        callback: Option<unsafe extern "system" fn(Handle, isize) -> i32>,
        parameter: isize,
    ) -> i32;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn RegisterWindowMessageA(name: *const u8) -> u32;
    pub fn RegisterClipboardFormatW(name: *const u16) -> u32;
    pub fn CharPrevA(start: *const u8, current: *const u8) -> *mut u8;
    pub fn CharPrevW(start: *const u16, current: *const u16) -> *mut u16;
    pub fn CharNextA(current: *const u8) -> *mut u8;
    pub fn CharNextW(current: *const u16) -> *mut u16;
    pub fn CharUpperBuffA(text: *mut u8, count: u32) -> u32;
    pub fn CharUpperBuffW(text: *mut u16, count: u32) -> u32;
    pub fn CharLowerBuffW(text: *mut u16, count: u32) -> u32;
    pub fn CharUpperW(text: *mut u16) -> *mut u16;
    pub fn RegisterClassW(class: *const crate::WndClassW) -> u16;
    pub fn GetClassNameW(window: Handle, text: *mut u16, count: i32) -> i32;
    pub fn GetClassNameA(window: Handle, text: *mut u8, count: i32) -> i32;
    pub fn GetWindowLongW(window: Handle, index: i32) -> i32;
    pub fn SetWindowLongW(window: Handle, index: i32, value: i32) -> i32;
    pub fn SetWindowLongA(window: Handle, index: i32, value: i32) -> i32;
    pub fn SetWindowTextA(window: Handle, text: *const u8) -> i32;
    pub fn GetWindowTextA(window: Handle, text: *mut u8, count: i32) -> i32;
    pub fn SendMessageA(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    pub fn SetDlgItemTextA(window: Handle, id: i32, text: *const u8) -> i32;
    pub fn SetDlgItemTextW(window: Handle, id: i32, text: *const u16) -> i32;
    pub fn GetDlgItemTextA(window: Handle, id: i32, text: *mut u8, count: i32) -> u32;
    pub fn GetDlgItemTextW(window: Handle, id: i32, text: *mut u16, count: i32) -> u32;
    pub fn SendDlgItemMessageA(
        window: Handle,
        id: i32,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
    pub fn SendDlgItemMessageW(
        window: Handle,
        id: i32,
        message: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize;
    pub fn CheckDlgButton(window: Handle, id: i32, check: u32) -> i32;
    pub fn IsDlgButtonChecked(window: Handle, id: i32) -> u32;
    pub fn SetDlgItemInt(window: Handle, id: i32, value: u32, signed: i32) -> i32;
    pub fn GetDlgItemInt(window: Handle, id: i32, translated: *mut i32, signed: i32) -> u32;
    pub fn LoadStringA(instance: Handle, id: u32, buffer: *mut u8, count: i32) -> i32;
    pub fn MessageBoxA(owner: Handle, text: *const u8, caption: *const u8, kind: u32) -> i32;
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
    pub fn FrameRect(dc: Handle, rect: *const Rect, brush: Handle) -> i32;
    pub fn GetKeyState(key: i32) -> i16;
    pub fn GetKeyboardState(state: *mut u8) -> i32;
    pub fn GetAsyncKeyState(key: i32) -> i16;
    pub fn EnableWindow(window: Handle, enabled: i32) -> i32;
    pub fn SetWindowLongPtrW(window: Handle, index: i32, value: isize) -> isize;
    pub fn GetWindowLongPtrW(window: Handle, index: i32) -> isize;
    pub fn CreateMenu() -> Handle;
    pub fn CreatePopupMenu() -> Handle;
    pub fn LoadMenuA(instance: Handle, name: *const u8) -> Handle;
    pub fn InsertMenuW(menu: Handle, item: u32, flags: u32, id: usize, text: *const u16) -> i32;
    pub fn InsertMenuA(menu: Handle, item: u32, flags: u32, id: usize, text: *const u8) -> i32;
    pub fn ModifyMenuW(menu: Handle, item: u32, flags: u32, id: usize, text: *const u16) -> i32;
    pub fn GetMenuStringA(menu: Handle, item: u32, text: *mut u8, count: i32, flags: u32) -> i32;
    pub fn GetMenuStringW(menu: Handle, item: u32, text: *mut u16, count: i32, flags: u32) -> i32;
    pub fn GetMenuItemRect(window: Handle, menu: Handle, index: u32, rect: *mut Rect) -> i32;
    pub fn GetMenuItemInfoA(menu: Handle, item: u32, by_position: i32, info: *mut crate::MenuItemInfo) -> i32;
    pub fn GetMenuItemInfoW(menu: Handle, item: u32, by_position: i32, info: *mut crate::MenuItemInfo) -> i32;
    pub fn InsertMenuItemA(menu: Handle, item: u32, by_position: i32, info: *const crate::MenuItemInfo) -> i32;
    pub fn InsertMenuItemW(menu: Handle, item: u32, by_position: i32, info: *const crate::MenuItemInfo) -> i32;
    pub fn SetMenuItemInfoA(menu: Handle, item: u32, by_position: i32, info: *const crate::MenuItemInfo) -> i32;
    pub fn SetMenuItemInfoW(menu: Handle, item: u32, by_position: i32, info: *const crate::MenuItemInfo) -> i32;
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
    pub fn EmptyClipboard() -> i32;
    pub fn SetClipboardData(format: u32, data: Handle) -> Handle;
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

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "C" {
    pub fn wsprintfA(output: *mut u8, format: *const u8, ...) -> i32;
    pub fn wsprintfW(output: *mut u16, format: *const u16, ...) -> i32;
}
