//! Shared release label, colors and artwork for DeadOS programs.
//!
//! The artwork comes as coverage masks rendered by scripts/render_branding.py
//! from branding/ and the packaged OFL Selawik face; see branding/README.md. A program
//! tints a mask with [`RED`] over its own background, so the artwork follows
//! the color scheme.
#![no_std]

pub mod classic;
pub mod desktop;
pub mod program;
pub mod wallpaper;
mod start;
mod wordmark;

/// Installed OS release, including when displayed by a 32-bit process.
pub const RELEASE: &str = concat!(env!("CARGO_PKG_VERSION"), "-x86_64");

/// The DeadOS red, #A4262C, as a COLORREF (0x00BBGGRR).
pub const RED: u32 = colorref(0xa4, 0x26, 0x2c);
// A DIB pixel reads as 0x00RRGGBB, the CSS order: tie RED to the hex above.
const _: () = assert!(dib_pixel(RED) == 0xa4262c);

/// A COLORREF from its red, green and blue intensities.
pub const fn colorref(red: u8, green: u8, blue: u8) -> u32 {
    red as u32 | (green as u32) << 8 | (blue as u32) << 16
}

/// An 8-bit coverage mask, one byte per pixel, rows from the top down.
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub coverage: &'static [u8],
}

/// The chevron and "DeadOS", for the About banner.
pub const WORDMARK: Mask = Mask {
    width: wordmark::WIDTH,
    height: wordmark::HEIGHT,
    coverage: &wordmark::COVERAGE,
};
/// The chevron alone, for the taskbar's start button.
pub const START: Mask = Mask {
    width: start::WIDTH,
    height: start::HEIGHT,
    coverage: &start::COVERAGE,
};

impl Mask {
    /// Fill `pixels`, a top-down 32bpp BI_RGB DIB of the mask's size, with
    /// `color` laid over `background` at the mask's coverage. Both colors are
    /// COLORREFs.
    pub fn tint(&self, background: u32, color: u32, pixels: &mut [u32]) {
        for (pixel, &coverage) in pixels.iter_mut().zip(self.coverage) {
            *pixel = dib_pixel(blend(background, color, coverage));
        }
    }
}

/// `under` covered by `over` at `coverage` out of 255, per channel.
pub fn blend(under: u32, over: u32, coverage: u8) -> u32 {
    let coverage = u32::from(coverage);
    let mut result = 0;
    for shift in [0, 8, 16] {
        let (low, high) = ((under >> shift) & 0xff, (over >> shift) & 0xff);
        result |= ((low * (255 - coverage) + high * coverage + 127) / 255) << shift;
    }
    result
}

/// A 32bpp BI_RGB DIB pixel (blue, green, red, unused) from a COLORREF.
pub const fn dib_pixel(color: u32) -> u32 {
    (color & 0xff) << 16 | (color & 0xff00) | (color >> 16) & 0xff
}
