//! gdi32.dll.
use core::ffi::c_void;

use crate::{Handle, LogFont, Point};

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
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
