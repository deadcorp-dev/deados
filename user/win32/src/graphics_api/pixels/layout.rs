//! Pixel addresses can be unaligned in client memory. Buffer offsets
//! additionally require alignment to the type of one input or output datum.
use deados_softgl::{Context, PixelRows};
mod draw;
pub(super) use draw::draw;

pub(super) struct Layout {
    pub(super) rows: PixelRows,
    bytes: usize,
    datum: usize,
    format: u32,
    kind: u32,
}

impl Layout {
    pub(super) fn new(
        c: &mut Context,
        format: u32,
        kind: u32,
        w: i32,
        h: i32,
        read: bool,
    ) -> Option<Self> {
        if !c.outside() {
            return None;
        }
        let bytes = match (format, kind) {
            (0x84f9, 0x84fa) => 4,
            (0x84f9, 0x8dad) => 8,
            (0x1908 | 0x80e1, 0x8035 | 0x8367) => 4,
            (_, 0x84fa | 0x8dad | 0x8035 | 0x8367) => return error(c, 0x502),
            (0x1901, _) if !read => return error(c, 0x500),
            (0x1901 | 0x1902, 0x1403) => 2,
            (0x1901 | 0x1902, 0x1405 | 0x1406) => 4,
            (0x1903..=0x1906, 0x1406) if read => 4,
            (0x8227, 0x1406) if read => 8,
            (0x1907 | 0x80e0, 0x1406) if read => 12,
            (0x1908 | 0x80e1, 0x1406) if read => 16,
            (0x1901..=0x1906 | 0x1909, 0x1401) => 1,
            (0x190a | 0x8227, 0x1401) => 2,
            (0x1907 | 0x80e0, 0x1401) => 3,
            (0x1908 | 0x80e1, 0x1401) => 4,
            (0x84f9, _) => return error(c, 0x502),
            _ => return error(c, 0x500),
        };
        // A multi-component FLOAT pixel still has four-byte data.
        let datum = match kind {
            0x1401 => 1,
            0x1406 => 4,
            _ => bytes,
        };
        let rows = c.pixel_rows(read, w, h, bytes)?;
        Some(Self {
            rows,
            bytes,
            datum,
            format,
            kind,
        })
    }

    pub(super) fn unpack(&self, c: &mut Context, ptr: *const u8) -> Option<*const u8> {
        c.pixel_address(false, ptr.cast_mut(), self.rows.extent, self.datum, None)
            .map(|p| p.cast_const())
    }

    pub(super) fn pack(
        &self,
        c: &mut Context,
        ptr: *mut u8,
        capacity: Option<i32>,
    ) -> Option<*mut u8> {
        let p = c.pixel_address(true, ptr, self.rows.extent, self.datum, capacity)?;
        if self.rows.extent == 0 {
            return None;
        }
        if p.is_null() {
            c.error(0x501);
            return None;
        }
        Some(p)
    }

    fn offset(&self, x: usize, y: usize) -> usize {
        self.rows.start + y * self.rows.stride + x * self.bytes
    }

    fn short(&self, n: u16) -> u16 {
        if self.rows.swap { n.swap_bytes() } else { n }
    }

    fn word(&self, n: u32) -> u32 {
        if self.rows.swap { n.swap_bytes() } else { n }
    }

    // All fetch/store routines require coordinates inside the original
    // rectangle and a pointer resolved for this layout. No row padding
    // needs to be initialized. A null full-image source allocates storage.
    pub(super) unsafe fn fetch_depth(&self, p: *const u8, x: usize, y: usize) -> f32 {
        if p.is_null() {
            return 0.;
        }
        unsafe {
            let at = p.add(self.offset(x, y));
            match self.kind {
                0x1401 => *at as f32 / 255.,
                0x1403 => self.short(at.cast::<u16>().read_unaligned()) as f32 / 65535.,
                0x1405 => {
                    (self.word(at.cast::<u32>().read_unaligned()) as f64 / u32::MAX as f64) as f32
                }
                0x1406 => f32::from_bits(self.word(at.cast::<u32>().read_unaligned())),
                _ => unreachable!(),
            }
        }
    }

    pub(super) unsafe fn fetch_packed(&self, p: *const u8, x: usize, y: usize) -> (f32, u8) {
        if p.is_null() {
            return (0., 0);
        }
        unsafe {
            let at = p.add(self.offset(x, y)).cast::<u32>();
            let v = self.word(at.read_unaligned());
            if self.bytes == 4 {
                ((v >> 8) as f32 / 16777215., v as u8)
            } else {
                (
                    f32::from_bits(v),
                    self.word(at.add(1).read_unaligned()) as u8,
                )
            }
        }
    }

    pub(super) unsafe fn store_depth(&self, p: *mut u8, x: usize, y: usize, z: f32) {
        let scaled = |max: u32| (z.clamp(0., 1.) as f64 * max as f64 + 0.5) as u32;
        unsafe {
            let at = p.add(self.offset(x, y));
            match self.kind {
                0x1401 => *at = scaled(255) as u8,
                0x1403 => at
                    .cast::<u16>()
                    .write_unaligned(self.short(scaled(65535) as u16)),
                0x1405 => at
                    .cast::<u32>()
                    .write_unaligned(self.word(scaled(u32::MAX))),
                0x1406 => at.cast::<u32>().write_unaligned(self.word(z.to_bits())),
                _ => unreachable!(),
            }
        }
    }

    pub(super) unsafe fn store_stencil(&self, p: *mut u8, x: usize, y: usize, z: f32, st: u8) {
        unsafe {
            let at = p.add(self.offset(x, y));
            match self.kind {
                0x1401 => *at = st,
                0x1403 => at.cast::<u16>().write_unaligned(self.short(st.into())),
                0x1405 => at.cast::<u32>().write_unaligned(self.word(st.into())),
                0x1406 => at
                    .cast::<u32>()
                    .write_unaligned(self.word((st as f32).to_bits())),
                0x84fa => {
                    let z = (z.clamp(0., 1.) as f64 * 16777215. + 0.5) as u32;
                    at.cast::<u32>()
                        .write_unaligned(self.word((z << 8) | u32::from(st)));
                }
                0x8dad => {
                    at.cast::<u32>().write_unaligned(self.word(z.to_bits()));
                    at.add(4)
                        .cast::<u32>()
                        .write_unaligned(self.word(st.into()));
                }
                _ => unreachable!(),
            }
        }
    }

    // On little-endian hosts 8_8_8_8_REV already has component order
    // in memory. SWAP_BYTES reverses a packed word, never four ubytes.
    fn reverse(&self) -> bool {
        self.kind != 0x1401 && ((self.kind == 0x8035) != self.rows.swap)
    }

    pub(super) unsafe fn fetch(&self, p: *const u8, x: usize, y: usize) -> [u8; 4] {
        if p.is_null() {
            return [0; 4];
        }
        unsafe {
            let p = p.add(self.offset(x, y));
            let r = *p;
            match self.format {
                0x1903 => [r, 0, 0, 255],
                0x1904 => [0, r, 0, 255],
                0x1905 => [0, 0, r, 255],
                0x1906 => [0, 0, 0, r],
                0x1909 => [r, r, r, 255],
                0x190a => [r, r, r, *p.add(1)],
                0x8227 => [r, *p.add(1), 0, 255],
                0x1907 => [r, *p.add(1), *p.add(2), 255],
                0x80e0 => [*p.add(2), *p.add(1), r, 255],
                _ => {
                    let mut v = p.cast::<[u8; 4]>().read_unaligned();
                    if self.reverse() {
                        v.reverse();
                    }
                    if self.format == 0x80e1 {
                        v.swap(0, 2);
                    }
                    v
                }
            }
        }
    }

    pub(super) unsafe fn store_float(&self, p: *mut u8, x: usize, y: usize, mut rgba: [f32; 4]) {
        match self.format {
            0x1904..=0x1906 => rgba[0] = rgba[(self.format - 0x1903) as usize],
            0x80e0 | 0x80e1 => rgba.swap(0, 2),
            _ => {}
        }
        // Swap within each component. The checked row layout covers
        // all components even when the client pointer is unaligned.
        let at = unsafe { p.add(self.offset(x, y)).cast::<u32>() };
        for (i, v) in rgba[..self.bytes / 4].iter().enumerate() {
            unsafe { at.add(i).write_unaligned(self.word(v.to_bits())) }
        }
    }

    pub(super) unsafe fn store(
        &self,
        p: *mut u8,
        x: usize,
        y: usize,
        rgba: [u8; 4],
        texture: bool,
    ) {
        if self.kind == 0x1406 {
            return unsafe { self.store_float(p, x, y, rgba.map(|v| v as f32 / 255.)) };
        }
        let [r, g, b, a] = rgba;
        let mut bytes = match self.format {
            0x1904 => [g, 0, 0, 0],
            0x1905 => [b, 0, 0, 0],
            0x1906 => [a, 0, 0, 0],
            0x1909 | 0x190a => {
                let l = if texture {
                    r
                } else {
                    (u16::from(r) + u16::from(g) + u16::from(b)).min(255) as u8
                };
                [l, a, 0, 0]
            }
            0x80e0 | 0x80e1 => [b, g, r, a],
            _ => rgba,
        };
        if self.reverse() {
            bytes.reverse();
        }
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), p.add(self.offset(x, y)), self.bytes);
        }
    }
}

fn error(c: &mut Context, code: u32) -> Option<Layout> {
    c.error(code);
    None
}
