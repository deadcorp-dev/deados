//! Original DirectDraw surface records from the Windows SDK ddraw.h.
use core::mem::{offset_of, size_of};
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PixelFormat {
    pub size: u32,
    pub flags: u32,
    pub fourcc: u32,
    pub bits: u32,
    pub red: u32,
    pub green: u32,
    pub blue: u32,
    pub alpha: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SurfaceDesc {
    pub size: u32,
    pub flags: u32,
    pub height: u32,
    pub width: u32,
    pub pitch: i32,
    pub back_buffers: u32,
    pub refresh: u32,
    pub alpha_depth: u32,
    pub reserved: u32,
    pub surface: *mut u8,
    pub keys: [[u32; 2]; 4],
    pub format: PixelFormat,
    pub caps: u32,
}
const _: () = {
    assert!(size_of::<PixelFormat>() == 32);
    let x86 = size_of::<usize>() == 4;
    assert!(size_of::<SurfaceDesc>() == if x86 { 108 } else { 120 });
    assert!(offset_of!(SurfaceDesc, surface) == if x86 { 36 } else { 40 });
    assert!(offset_of!(SurfaceDesc, format) == if x86 { 72 } else { 80 });
    assert!(offset_of!(SurfaceDesc, caps) == if x86 { 104 } else { 112 });
};
