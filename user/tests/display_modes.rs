//! Public display-mode contract probe, unchanged on native NT and DeadOS.
//! Only CDS_TEST is used on the build host; no host mode is changed.
#![no_std]
#![no_main]
extern crate deados_startup;
use core::ptr::null;
use win32::{display::*, *};
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut current = DevModeW::new();
        require(
            EnumDisplaySettingsW(null(), ENUM_CURRENT_SETTINGS, &mut current) != 0,
            10,
        );
        require(
            current.pels_width == GetSystemMetrics(SM_CXSCREEN) as u32
                && current.pels_height == GetSystemMetrics(SM_CYSCREEN) as u32
                && current.bits_per_pel == 32,
            11,
        );
        let mut first = DevModeW::new();
        require(
            EnumDisplaySettingsW(null(), 0, &mut first) != 0
                && first.pels_width > 0
                && first.pels_height > 0,
            12,
        );
        let mut request = DevModeW::new();
        request.fields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL;
        request.pels_width = current.pels_width;
        request.pels_height = current.pels_height;
        request.bits_per_pel = 32;
        require(
            ChangeDisplaySettingsW(&request, CDS_TEST) == DISP_CHANGE_SUCCESSFUL,
            13,
        );
        request.pels_width = 1;
        request.pels_height = 1;
        require(
            ChangeDisplaySettingsW(&request, CDS_TEST) != DISP_CHANGE_SUCCESSFUL,
            14,
        );
        let mut after = DevModeW::new();
        require(
            EnumDisplaySettingsW(null(), ENUM_CURRENT_SETTINGS, &mut after) != 0
                && after.pels_width == current.pels_width
                && after.pels_height == current.pels_height,
            15,
        );
        require(
            EnumDisplaySettingsW(null(), 0x7fffffff, &mut after) == 0,
            16,
        );
        ExitProcess(0)
    }
}
