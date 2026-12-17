//! gdi32.dll.
use core::ffi::c_void;

use crate::{Handle, LogFont, Point};

#[cfg_attr(target_arch = "x86", link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated"))]
#[cfg_attr(not(target_arch = "x86"), link(name = "gdi32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn ChoosePixelFormat(dc: Handle, format: *const PixelFormatDescriptor) -> i32;
    pub fn DescribePixelFormat(dc: Handle, index: i32, size: u32, format: *mut PixelFormatDescriptor) -> i32;
    pub fn SetPixelFormat(dc: Handle, index: i32, format: *const PixelFormatDescriptor) -> i32;
    pub fn GetPixelFormat(dc: Handle) -> i32;
    pub fn SwapBuffers(dc: Handle) -> i32;
    pub fn SetTextAlign(dc: Handle, flags: u32) -> u32;
    pub fn GetTextMetricsW(dc: Handle, metrics: *mut crate::TextMetricW) -> i32;
    pub fn ExtTextOutW(
        dc: Handle,
        x: i32,
        y: i32,
        options: u32,
        rect: *const crate::Rect,
        text: *const u16,
        count: u32,
        spacing: *const i32,
    ) -> i32;
    pub fn GetFontLanguageInfo(dc: Handle) -> u32;
    pub fn EnumFontsW(
        dc: Handle,
        face: *const u16,
        callback: Option<crate::FontEnumProcW>,
        param: isize,
    ) -> i32;
    pub fn CreateFontA(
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
        face: *const u8,
    ) -> Handle;
    pub fn MoveToEx(dc: Handle, x: i32, y: i32, old: *mut Point) -> i32;
    pub fn LineTo(dc: Handle, x: i32, y: i32) -> i32;
    pub fn Rectangle(dc: Handle, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    pub fn IntersectClipRect(dc: Handle, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    pub fn ExtSelectClipRgn(dc: Handle, region: Handle, mode: i32) -> i32;
    pub fn SetBrushOrgEx(dc: Handle, x: i32, y: i32, old: *mut Point) -> i32;
    pub fn CreatePatternBrush(bitmap: Handle) -> Handle;
    pub fn CreatePalette(palette: *const crate::LogPalette) -> Handle;
    pub fn SelectPalette(dc: Handle, palette: Handle, background: i32) -> Handle;
    pub fn RealizePalette(dc: Handle) -> u32;
    pub fn UpdateColors(dc: Handle) -> i32;
    pub fn CreateCompatibleDC(source: Handle) -> Handle;
    pub fn DeleteDC(dc: Handle) -> i32;
    pub fn CreateCompatibleBitmap(dc: Handle, width: i32, height: i32) -> Handle;
    pub fn CreateDIBSection(
        dc: Handle,
        info: *const crate::BitmapInfoHeader,
        usage: u32,
        bits: *mut *mut c_void,
        section: Handle,
        offset: u32,
    ) -> Handle;
    pub fn GetDIBColorTable(dc: Handle, start: u32, count: u32, output: *mut crate::RgbQuad)
    -> u32;
    pub fn GetDIBits(
        dc: Handle,
        bitmap: Handle,
        start: u32,
        count: u32,
        bits: *mut c_void,
        info: *mut crate::BitmapInfoHeader,
        usage: u32,
    ) -> i32;
    pub fn SetDIBits(
        dc: Handle,
        bitmap: Handle,
        start: u32,
        count: u32,
        bits: *const c_void,
        info: *const crate::BitmapInfoHeader,
        usage: u32,
    ) -> i32;
    pub fn BitBlt(
        dest: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: Handle,
        sx: i32,
        sy: i32,
        op: u32,
    ) -> i32;
    pub fn StretchBlt(
        dest: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: Handle,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        op: u32,
    ) -> i32;
    pub fn SetStretchBltMode(dc: Handle, mode: i32) -> i32;
    pub fn GetDeviceCaps(dc: Handle, index: i32) -> i32;
    pub fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> Handle;
    pub fn CreateRectRgnIndirect(rect: *const crate::Rect) -> Handle;
    pub fn CombineRgn(dest: Handle, first: Handle, second: Handle, mode: i32) -> i32;
    pub fn OffsetRgn(region: Handle, x: i32, y: i32) -> i32;
    pub fn FillRgn(dc: Handle, region: Handle, brush: Handle) -> i32;
    pub fn CreatePolyPolygonRgn(
        points: *const crate::Point,
        counts: *const i32,
        polygons: i32,
        mode: i32,
    ) -> Handle;
    pub fn CreateBrushIndirect(brush: *const crate::LogBrush) -> Handle;
    pub fn GetObjectW(object: Handle, count: i32, output: *mut c_void) -> i32;
    pub fn GetPixel(dc: Handle, x: i32, y: i32) -> u32;
    pub fn SetPixel(dc: Handle, x: i32, y: i32, color: u32) -> u32;
    pub fn GetNearestColor(dc: Handle, color: u32) -> u32;
    pub fn GetTextExtentPoint32A(
        dc: Handle,
        text: *const u8,
        count: i32,
        size: *mut crate::Size,
    ) -> i32;
    pub fn SetTextColor(dc: Handle, color: u32) -> u32;
    pub fn SetBkColor(dc: Handle, color: u32) -> u32;
    pub fn SetDIBitsToDevice(
        dc: Handle,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        source_x: i32,
        source_y: i32,
        first_scan: u32,
        scans: u32,
        bits: *const c_void,
        info: *const c_void,
        usage: u32,
    ) -> i32;
    pub fn CreateFontIndirectW(font: *const LogFont) -> Handle;
    pub fn SelectObject(dc: Handle, object: Handle) -> Handle;
    pub fn GetStockObject(index: i32) -> Handle;
    pub fn GetCurrentObject(dc: Handle, kind: u32) -> Handle;
    pub fn CreateFontW(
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
    ) -> Handle;
    pub fn GetTextExtentPoint32W(
        dc: Handle,
        text: *const u16,
        count: i32,
        size: *mut crate::Size,
    ) -> i32;
    pub fn CreateSolidBrush(color: u32) -> Handle;
    pub fn DeleteObject(object: Handle) -> i32;
    pub fn SetBkMode(dc: Handle, mode: i32) -> i32;
    pub fn CreatePen(style: i32, width: i32, color: u32) -> Handle;
    pub fn Polyline(dc: Handle, points: *const Point, count: i32) -> i32;
}

pub const BI_RGB: u32 = 0;
pub const DIB_RGB_COLORS: u32 = 0;

/// PIXELFORMATDESCRIPTOR (wingdi.h).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PixelFormatDescriptor {
    pub size: u16,
    pub version: u16,
    pub flags: u32,
    pub pixel_type: u8,
    pub color_bits: u8,
    pub red_bits: u8,
    pub red_shift: u8,
    pub green_bits: u8,
    pub green_shift: u8,
    pub blue_bits: u8,
    pub blue_shift: u8,
    pub alpha_bits: u8,
    pub alpha_shift: u8,
    pub accum_bits: u8,
    pub accum_red: u8,
    pub accum_green: u8,
    pub accum_blue: u8,
    pub accum_alpha: u8,
    pub depth_bits: u8,
    pub stencil_bits: u8,
    pub aux_buffers: u8,
    pub layer_type: u8,
    pub reserved: u8,
    pub layer_mask: u32,
    pub visible_mask: u32,
    pub damage_mask: u32,
}
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<PixelFormatDescriptor>() == 40);
    assert!(offset_of!(PixelFormatDescriptor, depth_bits) == 23);
    assert!(offset_of!(PixelFormatDescriptor, layer_mask) == 28);
};
