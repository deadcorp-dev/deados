//! The taskbar's face, drawn as one 32bpp DIB, with the clock's text over it.
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicPtr, Ordering};

use branding::{Mask, RED, START as CHEVRON, blend, dib_pixel};
use win32::*;

use crate::HEIGHT;

/// Windows 11's light taskbar: its surface, the hairline along its top edge
/// and the clock's text.
const SURFACE: u32 = rgb(0xf3, 0xf3, 0xf3);
const EDGE: u32 = rgb(0xe0, 0xe0, 0xe0);
const TEXT: u32 = rgb(0x1a, 0x1a, 0x1a);
/// The start button: a square cell at the left end, the chevron centered in it.
pub const START: Rect = Rect { left: 0, top: 0, right: HEIGHT, bottom: HEIGHT };
/// The clock's box, right-aligned with this margin, and its two lines.
const CLOCK_WIDTH: i32 = 96;
const CLOCK_MARGIN: i32 = 12;
const TIME_TOP: i32 = 7;
const DATE_TOP: i32 = 24;
const LINE: i32 = 17;
/// The widest screen the face buffer covers.
const MAX_WIDTH: usize = 2560;
const FACE_PIXELS: usize = MAX_WIDTH * HEIGHT as usize;

/// The face's DIB, written only while painting on the program's one thread.
struct Pixels(UnsafeCell<[u32; FACE_PIXELS]>);
// SAFETY: explorer has one thread, and only paint() touches the buffer.
unsafe impl Sync for Pixels {}
static FACE: Pixels = Pixels(UnsafeCell::new([0; FACE_PIXELS]));
/// The clock's font, created on first use and kept for the process's life.
static FONT: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(core::ptr::null_mut());

/// The clock's box in client coordinates.
pub fn clock(window: Handle) -> Rect {
    let mut client = Rect::default();
    unsafe { GetClientRect(window, &mut client) };
    Rect { left: client.right - CLOCK_MARGIN - CLOCK_WIDTH, top: 0, right: client.right - CLOCK_MARGIN,
        bottom: HEIGHT }
}

/// Paint the whole taskbar: the surface with its top edge, the start chevron
/// and the clock.
pub fn paint(window: Handle, dc: Handle) {
    let mut client = Rect::default();
    unsafe { GetClientRect(window, &mut client) };
    let width = (client.right.max(0) as usize).min(MAX_WIDTH);

    // SAFETY: only this function, on the program's one thread, uses the buffer.
    let face = unsafe { &mut *FACE.0.get() };
    let face = &mut face[..width * HEIGHT as usize];
    face.fill(dib_pixel(SURFACE));
    face[..width].fill(dib_pixel(EDGE));
    let Mask { width: chevron_width, height: chevron_height, coverage } = CHEVRON;
    let left = (START.right as usize - chevron_width) / 2;
    let top = (START.bottom as usize - chevron_height) / 2;
    for (row, line) in coverage.chunks_exact(chevron_width).enumerate() {
        let start = (top + row) * width + left;
        for (pixel, &cover) in face[start..start + chevron_width].iter_mut().zip(line) {
            *pixel = dib_pixel(blend(SURFACE, RED, cover));
        }
    }
    let info = BitmapInfoHeader::top_down_32(width as i32, HEIGHT);
    unsafe {
        SetDIBitsToDevice(dc, 0, 0, width as u32, HEIGHT as u32, 0, 0, 0, HEIGHT as u32,
            face.as_ptr().cast(), (&raw const info).cast(), DIB_RGB_COLORS);
    }

    // The taskbar's text face, as Windows draws it; DeadOS answers with Selawik.
    let mut font = FONT.load(Ordering::Relaxed);
    if font.is_null() {
        font = unsafe { CreateFontIndirectW(&LogFont::new(-12, 400, "Segoe UI")) };
        FONT.store(font, Ordering::Relaxed);
    }
    let (time, date) = crate::clock::lines();
    let area = clock(window);
    unsafe {
        let previous = SelectObject(dc, font);
        SetTextColor(dc, TEXT);
        SetBkColor(dc, SURFACE);
        for (text, top) in [(time.as_units(), TIME_TOP), (date.as_units(), DATE_TOP)] {
            let mut line = Rect { top, bottom: top + LINE, ..area };
            DrawTextW(dc, text.as_ptr(), text.len() as i32, &mut line, DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX);
        }
        SelectObject(dc, previous);
    }
}
