//! Actual imported application exercises modal errors and confirmation results.
use super::{require, wide};
use win32::*;
static mut OWNER_CLICKS: usize = 0;
unsafe extern "system" fn procedure(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if message == WM_LBUTTONUP {
            OWNER_CLICKS += 1;
            return 0;
        }
        DefWindowProcW(window, message, wp, lp)
    }
}
pub unsafe fn interactive() {
    unsafe {
        let null = core::ptr::null_mut();
        let instance = GetModuleHandleW(core::ptr::null());
        require(
            RegisterClassExW(&WindowClass {
                size: core::mem::size_of::<WindowClass>() as u32,
                style: 0,
                procedure: Some(procedure),
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: null,
                cursor: null,
                background: GetSysColorBrush(15),
                menu_name: core::ptr::null(),
                class_name: w!("MessageBoxContract").as_ptr(),
                small_icon: null,
            }) != 0,
            660,
        );
        let owner = CreateWindowExW(
            0,
            w!("MessageBoxContract").as_ptr(),
            w!("Message box owner").as_ptr(),
            WS_CAPTION | WS_SYSMENU,
            20,
            20,
            600,
            400,
            null,
            null,
            instance,
            core::ptr::null(),
        );
        require(!owner.is_null(), 661);
        ShowWindow(owner, 5);
        SetFocus(owner);
        require(MessageBoxW(owner,w!("Could not open the requested application. (Windows error 2)\r\nThe typed command must remain available after this dialog closes.").as_ptr(),w!("Run command").as_ptr(),0x10)==1,662);
        require(OWNER_CLICKS == 0 && GetFocus() == owner, 663);
        require(
            MessageBoxW(
                owner,
                w!("Replace the existing file?").as_ptr(),
                w!("Default No").as_ptr(),
                0x134,
            ) == 7,
            664,
        );
        require(
            MessageBoxW(
                owner,
                w!("Select Yes using its mnemonic.").as_ptr(),
                w!("Yes No Cancel").as_ptr(),
                0x33,
            ) == 6,
            665,
        );
        require(
            MessageBoxW(
                owner,
                w!("Escape must return Cancel.").as_ptr(),
                w!("OK Cancel").as_ptr(),
                1,
            ) == 2,
            666,
        );
        require(
            MessageBoxW(
                owner,
                w!("Escape must return OK.").as_ptr(),
                w!("OK").as_ptr(),
                0,
            ) == 1,
            667,
        );
        require(
            MessageBoxW(owner, core::ptr::null(), core::ptr::null(), 0x246) == 11,
            671,
        );
        require(
            MessageBoxW(
                owner,
                w!("Choose Retry.").as_ptr(),
                w!("Abort Retry Ignore").as_ptr(),
                0x122,
            ) == 4,
            672,
        );
        require(
            MessageBoxW(
                owner,
                w!("Tab to Cancel, then press Space.").as_ptr(),
                w!("Retry Cancel").as_ptr(),
                5,
            ) == 2,
            673,
        );
        require(
            MessageBoxW(
                owner,
                w!("Alt F4 must close this dialog.").as_ptr(),
                w!("Alt F4").as_ptr(),
                0,
            ) == 1,
            674,
        );
        require(DestroyWindow(owner) != 0, 668);
    }
}
pub unsafe fn invalid() {
    unsafe {
        SetLastError(0);
        require(
            MessageBoxW(
                0x76543210usize as Handle,
                w!("text").as_ptr(),
                w!("caption").as_ptr(),
                0,
            ) == 0
                && GetLastError() == 1400,
            669,
        );
        SetLastError(0);
        require(
            MessageBoxW(
                core::ptr::null_mut(),
                w!("text").as_ptr(),
                w!("caption").as_ptr(),
                0x200000,
            ) == 0
                && GetLastError() == 50,
            670,
        );
    }
}
