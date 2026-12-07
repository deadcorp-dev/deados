//! COMCTL32 ABI for the selected tab-control profile.
use crate::Handle;
#[repr(C)]
pub struct InitCommonControls {
    pub size: u32,
    pub classes: u32,
}
#[repr(C)]
pub struct TabItem {
    pub mask: u32,
    pub state: u32,
    pub state_mask: u32,
    pub text: *mut u16,
    pub text_max: i32,
    pub image: i32,
    pub parameter: isize,
}
#[repr(C)]
pub struct NotifyHeader {
    pub window: Handle,
    pub id: usize,
    pub code: u32,
}
const _: () = assert!(
    size_of::<InitCommonControls>() == 8
        && size_of::<TabItem>() == 40
        && core::mem::offset_of!(TabItem, text) == 16
        && core::mem::offset_of!(TabItem, parameter) == 32
        && size_of::<NotifyHeader>() == 24
        && core::mem::offset_of!(NotifyHeader, code) == 16
);
#[link(name = "comctl32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn InitCommonControlsEx(controls: *const InitCommonControls) -> i32;
}
pub const ICC_TAB_CLASSES: u32 = 0x8;
pub const TCIF_TEXT: u32 = 1;
pub const TCM_INSERTITEMW: u32 = 0x133e;
pub const TCM_GETCURSEL: u32 = 0x130b;
pub const TCM_SETCURSEL: u32 = 0x130c;
pub const TCN_SELCHANGE: u32 = (-551i32) as u32;
pub const TCN_SELCHANGING: u32 = (-552i32) as u32;
