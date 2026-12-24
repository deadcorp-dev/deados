//! The cursor is part of scanout only. A single point list covers the
//! opaque pixels after the client blit, before that frame's flush.
use super::{
    B8G8R8X8_UNORM, CursorMask, ONE, RESOURCE, Region, Resource::CursorVertices, SIDE, STRIDE,
    Stream,
};

const SURFACE: u32 = 68;
const NO_DEPTH: u32 = 69;
pub(super) const BYTES: u32 = (CursorMask::SIDE * CursorMask::SIDE) as u32 * STRIDE;
const VIEW: u32 = 8192;

/// The point coordinates include the client origin and inverted screen Y.
/// Compare the full key, including clipped ink and both colors.
#[derive(Clone, Copy, Default)]
pub struct CursorCache {
    resident: Option<(Region, Region, CursorMask)>,
    pub uploads: u64,
    pub bytes: u64,
}

/// Erase from the latest clean color plane, then draw the new clipped
/// glyph. Only the scanout changes. The flush uses screen coordinates.
#[derive(Clone, Copy)]
pub struct CursorMove<'a> {
    client: Region,
    screen: Region,
    erase: Option<Region>,
    mask: Option<&'a CursorMask>,
    damage: Region,
}

impl<'a> CursorMove<'a> {
    pub fn new(
        client: Region,
        screen: Region,
        old: Option<&CursorMask>,
        mask: Option<&'a CursorMask>,
    ) -> Option<Self> {
        Stream::check_client(client, screen)?;
        let bounds = |ink: &CursorMask| {
            let bits = ink.rows.iter().fold(0u32, |a, b| a | b);
            let width = 32 - bits.leading_zeros();
            let height = ink.rows.iter().rposition(|&row| row != 0)? as u32 + 1;
            (width <= CursorMask::SIDE as u32
                && ink.x.checked_add(width)? <= client.width
                && ink.y.checked_add(height)? <= client.height)
                .then_some(Region {
                    x: ink.x,
                    y: ink.y,
                    width,
                    height,
                })
        };
        let erase = match old {
            Some(m) => Some(bounds(m)?),
            None => None,
        };
        let mut damage = match mask {
            Some(m) => {
                let area = bounds(m)?;
                erase.map_or(area, |r| r.include(area))
            }
            None => erase?,
        };
        damage.x += client.x;
        damage.y += client.y;
        Some(Self {
            client,
            screen,
            erase,
            mask,
            damage,
        })
    }

    pub fn damage(self) -> Region {
        self.damage
    }

    /// The secondary slot holds either a fixed draw or a retained copy.
    pub fn secondary_color(self) -> super::Resource {
        super::Snapshot::resource(self.client)
    }

    pub fn erased_pixels(self) -> u32 {
        self.erase.map_or(0, |r| r.width * r.height)
    }

    pub(super) fn encode(self, stream: &mut Stream<'_>, src: super::Resource) -> Option<()> {
        if let Some(part) = self.erase {
            stream.copy_color(src, self.client, self.screen, part)?;
        }
        if let Some(mask) = self.mask {
            stream.cursor(self.client, self.screen, mask)?;
        }
        Some(())
    }
}

// Exact binary32 for (pixel + 0.5) / (VIEW / 2) - 1. The numerator
// is odd, so it never needs a zero case or floating-point state.
fn center(pixel: u32) -> u32 {
    let n = 2 * pixel + 1;
    let magnitude = n.abs_diff(VIEW);
    let exponent = magnitude.ilog2();
    let sign = u32::from(n < VIEW) << 31;
    sign | ((127 + exponent - VIEW.ilog2()) << 23) | ((magnitude << (23 - exponent)) & 0x7fffff)
}

impl Stream<'_> {
    pub(super) fn cursor_surface(&mut self, create: bool) -> Option<()> {
        self.cursor.resident = None;
        if create {
            self.packet(1, 8, &[SURFACE, RESOURCE, B8G8R8X8_UNORM, 0, 0])?;
            self.packet(1, 3, &[NO_DEPTH, 0, 0, 0, 0])
        } else {
            self.packet(3, 3, &[NO_DEPTH])?;
            self.packet(3, 8, &[SURFACE])
        }
    }

    pub(super) fn cursor(&mut self, dst: Region, screen: Region, mask: &CursorMask) -> Option<()> {
        if mask.x >= dst.width
            || mask.y >= dst.height
            || screen.width > VIEW
            || screen.height > VIEW
        {
            return None;
        }
        let count = mask.rows.iter().map(|r| r.count_ones()).sum::<u32>();
        if count == 0 {
            return None;
        }
        let buffer = CursorVertices as u32;
        let key = (dst, screen, *mask);
        if self.cursor.resident != Some(key) {
            self.upload_cursor(dst, screen, mask, count)?;
            self.cursor.resident = Some(key);
            self.cursor.uploads += 1;
            self.cursor.bytes += u64::from(count * STRIDE);
        }
        // The plain shaders and one-pixel rasterizer are already bound.
        // Restore the standard viewport, depth state and framebuffer
        // before any draw can use the private targets again.
        self.packet(5, 0, &[1, 0, SURFACE])?;
        self.packet(2, 3, &[NO_DEPTH])?;
        self.viewport(VIEW, VIEW)?;
        self.packet(6, 0, &[STRIDE, 0, buffer])?;
        self.packet(8, 0, &[0, count, 0, 0, 1, 0, 0, 0, 0, 0, count - 1, 0])?;
        self.viewport(SIDE, SIDE)?;
        self.packet(2, 3, &[5])?;
        self.packet(5, 0, &[1, 2, 1])
    }
    fn upload_cursor(
        &mut self,
        dst: Region,
        screen: Region,
        mask: &CursorMask,
        count: u32,
    ) -> Option<()> {
        // Only the oldest frame can issue a blit, so no outstanding
        // overlay can still be reading this private vertex buffer.
        let buffer = CursorVertices as u32;
        self.put(&[
            9 | ((11 + count * 8) << 16),
            buffer,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            count * STRIDE,
            1,
            1,
        ])?;
        for (row, (&opaque, &white)) in mask.rows.iter().zip(&mask.white).enumerate() {
            if white & !opaque != 0 {
                return None;
            }
            if opaque == 0 {
                continue;
            }
            let y = mask.y + row as u32;
            if y >= dst.height
                || opaque >> CursorMask::SIDE != 0
                || mask.x + (32 - opaque.leading_zeros()) > dst.width
            {
                return None;
            }
            let py = center(screen.height - 1 - dst.y - y);
            let mut bits = opaque;
            while bits != 0 {
                let x = bits.trailing_zeros();
                let color = if white & (1 << x) != 0 { ONE } else { 0 };
                self.put(&[
                    center(dst.x + mask.x + x),
                    py,
                    0,
                    ONE,
                    color,
                    color,
                    color,
                    ONE,
                ])?;
                bits &= bits - 1;
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_published_matching_glyph_can_reuse_the_vertices() {
        use super::super::{Op, Resource};
        let mut cache = CursorCache::default();
        let mut screen = Region::full(1024, 768);
        let mut client = Region::full(300, 300);
        let mut mask = CursorMask::default();
        mask.rows[0] = 0b101;
        let mut packet = [0; 256];
        let mut emit = |cache: &mut CursorCache, client, screen, mask: &CursorMask, limit| {
            let mut candidate = *cache;
            let n = Op::Blit(Resource::Color, client, screen, Some(mask)).encode_cached(
                1,
                &mut packet[..limit],
                &mut candidate,
            )?;
            *cache = candidate;
            Some(n)
        };
        let full = emit(&mut cache, client, screen, &mask, 256).unwrap();
        let hit = emit(&mut cache, client, screen, &mask, 256).unwrap();
        assert_eq!(full - hit, 12 + 2 * 8);
        assert_eq!((cache.uploads, cache.bytes), (1, 64));
        mask.white[0] = 1;
        assert_eq!(emit(&mut cache, client, screen, &mask, full - 1), None);
        assert_eq!((cache.uploads, cache.bytes), (1, 64));
        assert_eq!(emit(&mut cache, client, screen, &mask, 256), Some(full));
        client.x += 1;
        assert_eq!(emit(&mut cache, client, screen, &mask, 256), Some(full));
        screen.height += 1;
        assert_eq!(emit(&mut cache, client, screen, &mask, 256), Some(full));
        mask.rows[0] = 3;
        assert_eq!(emit(&mut cache, client, screen, &mask, 256), Some(full));
        mask.y += 1;
        assert_eq!(emit(&mut cache, client, screen, &mask, 256), Some(full));
        assert_eq!((cache.uploads, cache.bytes), (6, 384));
        Op::CursorSurface(false)
            .encode_cached(2, &mut [0; 64], &mut cache)
            .unwrap();
        assert_eq!(emit(&mut cache, client, screen, &mask, 256), Some(full));
    }

    #[test]
    fn all_screen_positions_land_at_exact_pixel_centers() {
        for p in 0..VIEW {
            let mapped = (1.0 + f32::from_bits(center(p))) * (VIEW / 2) as f32;
            assert_eq!(mapped, p as f32 + 0.5);
        }
    }
}
