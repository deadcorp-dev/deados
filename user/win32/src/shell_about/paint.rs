//! The banner and separator, drawn as 32bpp DIBs in the dialog's own colors.
use core::cell::UnsafeCell;

use crate::*;
use deados_branding::{Mask, RED, WORDMARK, dib_pixel};

/// The banner's top edge and the separator's row, in client pixels.
const BANNER_TOP: i32 = 14;
const DIB_RGB_COLORS: u32 = 0;
const SEPARATOR_TOP: i32 = 80;
const MARGIN: i32 = 24;
const SEPARATOR_PIXELS: usize = 1024;
const BANNER_PIXELS: usize = WORDMARK.width * WORDMARK.height;

/// DIB pixel buffers, written only while painting on the program's one thread.
struct Pixels<const N: usize>(UnsafeCell<[u32; N]>);
// SAFETY: this runtime profile has one GUI thread; paint() has no callbacks.
unsafe impl<const N: usize> Sync for Pixels<N> {}
static BANNER: Pixels<BANNER_PIXELS> = Pixels(UnsafeCell::new([0; BANNER_PIXELS]));
static SEPARATOR: Pixels<SEPARATOR_PIXELS> = Pixels(UnsafeCell::new([0; SEPARATOR_PIXELS]));

/// Draw one top-down DIB of `width` x `height` pixels at a client position.
fn blit(dc: Handle, x: i32, y: i32, width: usize, height: usize, pixels: &[u32]) {
    let info = BitmapInfoHeader::top_down_32(width as i32, height as i32);
    unsafe {
        SetDIBitsToDevice(
            dc,
            x,
            y,
            width as u32,
            height as u32,
            0,
            0,
            0,
            height as u32,
            pixels.as_ptr().cast(),
            (&raw const info).cast(),
            DIB_RGB_COLORS,
        );
    }
}

/// Paint the banner centered at the top of the client area and the separator
/// under it. The dialog manager has already erased the background.
pub fn paint(window: Handle, dc: Handle) {
    let mut client = Rect::default();
    unsafe { GetClientRect(window, &mut client) };
    let face = unsafe { GetSysColor(15) };

    // SAFETY: only this function, on the program's one thread, uses the buffers.
    let banner = unsafe { &mut *BANNER.0.get() };
    let Mask { width, height, .. } = WORDMARK;
    WORDMARK.tint(face, RED, banner);
    blit(
        dc,
        (client.right - width as i32) / 2,
        BANNER_TOP,
        width,
        height,
        banner,
    );

    let length = (client.right - 2 * MARGIN).clamp(0, SEPARATOR_PIXELS as i32) as usize;
    let separator = unsafe { &mut *SEPARATOR.0.get() };
    separator[..length].fill(dib_pixel(unsafe { GetSysColor(16) }));
    blit(dc, MARGIN, SEPARATOR_TOP, length, 1, &separator[..length]);
}
