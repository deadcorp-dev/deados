//! Display settings ABI (Windows SDK DEVMODEW, display member of the union).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DevModeW {
    pub device_name: [u16; 32],
    pub spec_version: u16,
    pub driver_version: u16,
    pub size: u16,
    pub driver_extra: u16,
    pub fields: u32,
    pub position: crate::Point,
    pub display_orientation: u32,
    pub display_fixed_output: u32,
    pub color: i16,
    pub duplex: i16,
    pub y_resolution: i16,
    pub tt_option: i16,
    pub collate: i16,
    pub form_name: [u16; 32],
    pub log_pixels: u16,
    pub bits_per_pel: u32,
    pub pels_width: u32,
    pub pels_height: u32,
    pub display_flags: u32,
    pub display_frequency: u32,
    pub icm_method: u32,
    pub icm_intent: u32,
    pub media_type: u32,
    pub dither_type: u32,
    pub reserved1: u32,
    pub reserved2: u32,
    pub panning_width: u32,
    pub panning_height: u32,
}
impl DevModeW {
    pub fn new() -> Self {
        // All fields admit zero; no pointers or Rust enums.
        let mut value: Self = unsafe { core::mem::zeroed() };
        value.size = core::mem::size_of::<Self>() as u16;
        value
    }
}
const _: () = {
    assert!(core::mem::size_of::<DevModeW>() == 220);
    assert!(core::mem::align_of::<DevModeW>() == 4);
    assert!(core::mem::offset_of!(DevModeW, fields) == 72);
    assert!(core::mem::offset_of!(DevModeW, position) == 76);
    assert!(core::mem::offset_of!(DevModeW, bits_per_pel) == 168);
    assert!(core::mem::offset_of!(DevModeW, pels_width) == 172);
    assert!(core::mem::offset_of!(DevModeW, display_frequency) == 184);
};
pub const ENUM_CURRENT_SETTINGS: u32 = u32::MAX;
pub const ENUM_REGISTRY_SETTINGS: u32 = u32::MAX - 1;
pub const DM_BITSPERPEL: u32 = 0x40000;
pub const DM_PELSWIDTH: u32 = 0x80000;
pub const DM_PELSHEIGHT: u32 = 0x100000;
pub const DM_DISPLAYFLAGS: u32 = 0x200000;
pub const DM_DISPLAYFREQUENCY: u32 = 0x400000;
pub const CDS_UPDATEREGISTRY: u32 = 1;
pub const CDS_TEST: u32 = 2;
pub const DISP_CHANGE_SUCCESSFUL: i32 = 0;
pub const DISP_CHANGE_FAILED: i32 = -1;
pub const DISP_CHANGE_BADMODE: i32 = -2;
pub const DISP_CHANGE_NOTUPDATED: i32 = -3;
pub const DISP_CHANGE_BADFLAGS: i32 = -4;
pub const DISP_CHANGE_BADPARAM: i32 = -5;
#[repr(C)]
pub struct DisplayDeviceW {
    pub size: u32,
    pub name: [u16; 32],
    pub description: [u16; 128],
    pub state: u32,
    pub id: [u16; 128],
    pub key: [u16; 128],
}
const _: () = {
    assert!(size_of::<DisplayDeviceW>() == 840);
    assert!(core::mem::offset_of!(DisplayDeviceW, state) == 324);
    assert!(core::mem::offset_of!(DisplayDeviceW, key) == 584);
};

#[cfg_attr(
    target_arch = "x86",
    link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn EnumDisplayDevicesW(
        parent: *const u16,
        index: u32,
        out: *mut DisplayDeviceW,
        flags: u32,
    ) -> i32;
    pub fn EnumDisplaySettingsW(device: *const u16, mode: u32, output: *mut DevModeW) -> i32;
    pub fn ChangeDisplaySettingsW(mode: *const DevModeW, flags: u32) -> i32;
}
