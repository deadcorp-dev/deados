//! DrawPixels has a wider set of input types than the texture upload
//! and readback paths. Keep the conversions local to the draw layout.
use super::{Context, Layout};
use deados_softgl::{Command, Surface};

pub(in super::super) unsafe fn draw(
    c: &mut Context,
    s: &mut Surface,
    size: [i32; 2],
    format: u32,
    kind: u32,
    pixels: *const u8,
) {
    if !c.outside() {
        return;
    }
    let [w, h] = size;
    if w < 0 || h < 0 {
        return c.submit(s, Command::ListError(0x501));
    }
    if format == 0x1901 && kind == 0x1a00 {
        // SAFETY: the caller provides bit rows for the current unpack state.
        return unsafe { c.draw_stencil_bits(s, size, pixels) };
    }
    let channels = match format {
        0x1901..=0x1906 | 0x1909 => 1,
        0x190a | 0x8227 => 2,
        0x1907 | 0x80e0 => 3,
        0x1908 | 0x80e1 => 4,
        0x84f9 => 1,
        0x1900 => return c.submit(s, Command::ListError(0x502)),
        _ => return c.submit(s, Command::ListError(0x500)),
    };
    let (datum, count) = match kind {
        0x1400 | 0x1401 => (1, channels),
        0x1402 | 0x1403 => (2, channels),
        0x1404..=0x1406 => (4, channels),
        0x8032 | 0x8362 if format == 0x1907 => (1, 1),
        0x8363 | 0x8364 if format == 0x1907 => (2, 1),
        0x8033 | 0x8034 | 0x8365 | 0x8366 if channels == 4 => (2, 1),
        0x8035 | 0x8036 | 0x8367 | 0x8368 if channels == 4 => (4, 1),
        0x84fa if format == 0x84f9 => (4, 1),
        0x8dad if format == 0x84f9 => (8, 1),
        0x8032..=0x8036 | 0x8362..=0x8368 | 0x84fa | 0x8dad | 0x1a00 => {
            return c.submit(s, Command::ListError(0x502));
        }
        _ => return c.submit(s, Command::ListError(0x500)),
    };
    if format == 0x84f9 && !matches!(kind, 0x84fa | 0x8dad) {
        return c.submit(s, Command::ListError(0x502));
    }
    let bytes = datum * count;
    let Some(rows) = c.pixel_rows(false, w, h, bytes) else {
        return;
    };
    let layout = Layout {
        rows,
        bytes,
        datum,
        format,
        kind,
    };
    let Some(p) = c.draw_pixel_address(pixels, layout.rows.extent, datum) else {
        return;
    };
    if p.is_null() && layout.rows.extent != 0 {
        return c.error(0x501);
    }
    // SAFETY: offset uses the checked row extent and the input type
    // determines the exact bytes per pixel. No access spans row padding.
    unsafe {
        match format {
            0x84f9 => c.draw_pixels(s, size, |x, y| layout.fetch_packed(p, x, y)),
            0x1901 => c.draw_pixels(s, size, |x, y| {
                let v = layout.bits(p.add(layout.offset(x, y)));
                if kind == 0x1406 {
                    f32::from_bits(v) as i32 as u8
                } else {
                    v as u8
                }
            }),
            0x1902 => c.draw_pixels(s, size, |x, y| layout.scalar(p.add(layout.offset(x, y)))),
            _ if matches!(kind, 0x1401 | 0x8035 | 0x8367) => {
                c.draw_pixels(s, size, |x, y| layout.fetch(p, x, y))
            }
            _ => c.draw_pixels(s, size, |x, y| {
                layout.components(p.add(layout.offset(x, y)))
            }),
        }
    }
}

impl Layout {
    // SAFETY: p must address one complete scalar or packed element.
    unsafe fn bits(&self, p: *const u8) -> u32 {
        unsafe {
            match self.datum {
                1 => u32::from(*p),
                2 => u32::from(self.short(p.cast::<u16>().read_unaligned())),
                4 => self.word(p.cast::<u32>().read_unaligned()),
                _ => unreachable!(),
            }
        }
    }

    unsafe fn scalar(&self, p: *const u8) -> f32 {
        let v = unsafe { self.bits(p) };
        match self.kind {
            0x1400 => v as i8 as f32 / i8::MAX as f32,
            0x1401 => v as f32 / 255.,
            0x1402 => v as i16 as f32 / i16::MAX as f32,
            0x1403 => v as f32 / 65535.,
            0x1404 => (v as i32 as f64 / i32::MAX as f64) as f32,
            0x1405 => (v as f64 / u32::MAX as f64) as f32,
            0x1406 => f32::from_bits(v),
            _ => unreachable!(),
        }
    }

    // SAFETY: p addresses a full pixel. Packed words and scalar
    // components both obey SWAP_BYTES at the datum boundary.
    unsafe fn components(&self, p: *const u8) -> [f32; 4] {
        let mut v = [0., 0., 0., 1.];
        if matches!(self.kind, 0x1400..=0x1406) {
            for (i, c) in v[..self.bytes / self.datum].iter_mut().enumerate() {
                *c = unsafe { self.scalar(p.add(self.datum * i)) };
            }
        } else {
            let bits = unsafe { self.bits(p) };
            let widths = match self.kind {
                0x8032 | 0x8362 => [3, 3, 2, 0],
                0x8363 | 0x8364 => [5, 6, 5, 0],
                0x8033 | 0x8365 => [4; 4],
                0x8034 | 0x8366 => [5, 5, 5, 1],
                0x8036 | 0x8368 => [10, 10, 10, 2],
                _ => unreachable!(),
            };
            let mut used = 0;
            let reverse = matches!(self.kind, 0x8362 | 0x8364..=0x8366 | 0x8368);
            for (c, n) in v.iter_mut().zip(widths) {
                if n == 0 {
                    break;
                }
                let shift = if reverse {
                    used
                } else {
                    self.datum * 8 - used - n
                };
                let mask = (1u32 << n) - 1;
                *c = ((bits >> shift) & mask) as f32 / mask as f32;
                used += n;
            }
        }
        let [r, g, b, a] = v;
        match self.format {
            0x1904 => [0., r, 0., 1.],
            0x1905 => [0., 0., r, 1.],
            0x1906 => [0., 0., 0., r],
            0x1909 => [r, r, r, 1.],
            0x190a => [r, r, r, g],
            0x80e0 | 0x80e1 => [b, g, r, a],
            _ => v,
        }
    }
}
