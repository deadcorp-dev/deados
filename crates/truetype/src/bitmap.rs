//! Monochrome OpenType embedded bitmaps (EBLC/EBDT), without allocation.
//! The admitted index/image pairs are 1/2 and 2/5. Every selected-strike
//! glyph is checked before publishing a face; color and other formats fail.
use super::{Error, Face, find_table, u16_at, u32_at};

fn byte(data: &[u8], at: usize) -> Result<u8, Error> {
    data.get(at).copied().ok_or(Error::Truncated)
}
fn table<'a>(data: &'a [u8], tag: &[u8; 4]) -> Result<&'a [u8], Error> {
    find_table(data, tag)?.ok_or(Error::MissingTable(*tag))
}

/// A checked square, one-bit embedded strike and its Unicode character map.
#[derive(Clone, Copy, Debug)]
pub struct BitmapFace<'a> {
    face: Face<'a>,
    indexes: &'a [u8],
    data: &'a [u8],
    count: usize,
    ppem: u8,
    ascent: i8,
    descent: i8,
}
impl<'a> BitmapFace<'a> {
    /// Select one exact embedded pixels-per-em strike from an SFNT file.
    ///
    /// # Errors
    /// Rejects missing strikes, unsupported image/index formats, malformed
    /// ranges/offsets and truncated glyphs. The outline font metadata and cmap
    /// use the common checked reader; empty outline glyphs are permitted.
    pub fn parse(bytes: &'a [u8], ppem: u8) -> Result<Self, Error> {
        if ppem == 0 {
            return Err(Error::Format);
        }
        let face = Face::parse(bytes)?;
        let location = table(bytes, b"EBLC")?;
        let data = table(bytes, b"EBDT")?;
        if u32_at(location, 0)? != 0x20000 || u32_at(data, 0)? != 0x20000 {
            return Err(Error::Format);
        }
        let strikes = u32_at(location, 4)? as usize;
        if strikes == 0 || strikes > location.len().saturating_sub(8) / 48 {
            return Err(Error::Truncated);
        }
        let mut selected = None;
        for index in 0..strikes {
            let size = 8 + index * 48;
            if byte(location, size + 44)? != ppem || byte(location, size + 45)? != ppem {
                continue;
            }
            if selected.is_some()
                || byte(location, size + 46)? != 1
                || byte(location, size + 47)? != 1
            {
                return Err(Error::Format);
            }
            let start = u32_at(location, size)? as usize;
            let length = u32_at(location, size + 4)? as usize;
            let count = u32_at(location, size + 8)? as usize;
            let end = start.checked_add(length).ok_or(Error::Truncated)?;
            let indexes = location.get(start..end).ok_or(Error::Truncated)?;
            if count == 0 || count > indexes.len() / 8 {
                return Err(Error::Format);
            }
            let ascent = byte(location, size + 16)? as i8;
            let descent = byte(location, size + 17)? as i8;
            if ascent <= 0 || descent > 0 || i16::from(ascent) - i16::from(descent) > 255 {
                return Err(Error::Format);
            }
            let first = u16_at(location, size + 40)?;
            let last = u16_at(location, size + 42)?;
            if first > last || last >= face.glyph_count() {
                return Err(Error::Glyph);
            }
            let result = Self {
                face,
                indexes,
                data,
                count,
                ppem,
                ascent,
                descent,
            };
            let mut previous = None;
            for entry in 0..count {
                let at = entry * 8;
                let low = u16_at(indexes, at)?;
                let high = u16_at(indexes, at + 2)?;
                let offset = u32_at(indexes, at + 4)? as usize;
                if low < first
                    || high > last
                    || low > high
                    || previous.is_some_and(|p| p >= low)
                    || offset < count * 8
                {
                    return Err(Error::Glyph);
                }
                previous = Some(high);
                for glyph in low..=high {
                    result.decode_entry(entry, low, glyph)?;
                }
            }
            // A strike may cover only part of its outline face; glyph zero
            // is not mandatory in every EBLC size.
            selected = Some(result);
        }
        selected.ok_or(Error::Glyph)
    }
    /// Font metadata from the same SFNT file, including its family and weight.
    #[must_use]
    pub const fn face(&self) -> Face<'a> {
        self.face
    }
    /// The exact strike size.
    #[must_use]
    pub const fn ppem(&self) -> u8 {
        self.ppem
    }
    /// Full text cell height, from the strike's ascender and descender.
    #[must_use]
    pub const fn cell_height(&self) -> i32 {
        self.ascent as i32 - self.descent as i32
    }
    /// Distance from cell top to baseline.
    #[must_use]
    pub const fn ascent(&self) -> i32 {
        self.ascent as i32
    }
    /// Unicode glyph or the actual embedded missing-glyph bitmap.
    ///
    /// # Errors
    /// Reports an invalid bitmap record; no synthesized glyph is returned.
    pub fn glyph(&self, character: u32) -> Result<BitmapGlyph<'a>, Error> {
        let glyph = self.face.glyph_index(character);
        match self.by_index(glyph) {
            Err(Error::Glyph) if glyph != 0 => self.by_index(0),
            result => result,
        }
    }
    /// Return only the bitmap for the specified glyph index. Missing glyphs
    /// are reported so a mixed outline/bitmap font can use the real outline.
    pub fn glyph_at(&self, glyph: u16) -> Result<BitmapGlyph<'a>, Error> {
        self.by_index(glyph)
    }
    fn by_index(&self, glyph: u16) -> Result<BitmapGlyph<'a>, Error> {
        let mut lo = 0;
        let mut hi = self.count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let at = mid * 8;
            let low = u16_at(self.indexes, at)?;
            let high = u16_at(self.indexes, at + 2)?;
            if glyph < low {
                hi = mid;
            } else if glyph > high {
                lo = mid + 1;
            } else {
                return self.decode_entry(mid, low, glyph);
            }
        }
        Err(Error::Glyph)
    }

    fn decode_entry(&self, entry: usize, low: u16, glyph: u16) -> Result<BitmapGlyph<'a>, Error> {
        let offset = u32_at(self.indexes, entry * 8 + 4)? as usize;
        let sub = self.indexes.get(offset..).ok_or(Error::Truncated)?;
        let image = u16_at(sub, 2)?;
        let base = u32_at(sub, 4)? as usize;
        if base < 4 {
            return Err(Error::Glyph);
        }
        let index = usize::from(glyph - low);
        let (start, end, metrics) = match (u16_at(sub, 0)?, image) {
            (1, 2) => {
                let start = u32_at(sub, 8 + index * 4)? as usize;
                let end = u32_at(sub, 12 + index * 4)? as usize;
                (start, end, None)
            }
            (2, 5) => {
                let size = u32_at(sub, 8)? as usize;
                let start = size.checked_mul(index).ok_or(Error::Truncated)?;
                let end = start.checked_add(size).ok_or(Error::Truncated)?;
                (start, end, Some(sub.get(12..20).ok_or(Error::Truncated)?))
            }
            _ => return Err(Error::Format),
        };
        if end < start {
            return Err(Error::Glyph);
        }
        let start = base.checked_add(start).ok_or(Error::Truncated)?;
        let end = base.checked_add(end).ok_or(Error::Truncated)?;
        let payload = self.data.get(start..end).ok_or(Error::Truncated)?;
        let (metrics, bits) = if let Some(metrics) = metrics {
            (metrics, payload)
        } else {
            (
                payload.get(..5).ok_or(Error::Truncated)?,
                payload.get(5..).ok_or(Error::Truncated)?,
            )
        };
        let height = metrics[0];
        let width = metrics[1];
        let needed = (usize::from(width) * usize::from(height)).div_ceil(8);
        if bits.len() < needed {
            return Err(Error::Truncated);
        }
        Ok(BitmapGlyph {
            width,
            height,
            left: metrics[2] as i8,
            top: metrics[3] as i8,
            advance: metrics[4],
            bits: &bits[..needed],
        })
    }
}

/// One unscaled embedded glyph with its measured advance and baseline bearings.
#[derive(Clone, Copy, Debug)]
pub struct BitmapGlyph<'a> {
    /// Bitmap columns.
    pub width: u8,
    /// Bitmap rows.
    pub height: u8,
    /// Horizontal bearing from the pen.
    pub left: i8,
    /// Vertical bearing above baseline.
    pub top: i8,
    /// Pen advance in pixels.
    pub advance: u8,
    bits: &'a [u8],
}
impl BitmapGlyph<'_> {
    /// Whether a pixel inside this glyph's bitmap is foreground ink.
    #[must_use]
    pub fn ink(&self, x: u32, y: u32) -> bool {
        if x >= u32::from(self.width) || y >= u32::from(self.height) {
            return false;
        }
        let bit = y as usize * usize::from(self.width) + x as usize;
        self.bits[bit / 8] & (0x80 >> (bit % 8)) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FILE: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fonts/wine-system/system.ttf"
    ));
    #[test]
    fn system_strike_retains_reference_advances_cell_and_monochrome_glyphs() {
        let face = BitmapFace::parse(FILE, 16).unwrap();
        assert_eq!(
            (face.ppem(), face.ascent(), face.cell_height()),
            (16, 13, 16)
        );
        assert!(
            face.face()
                .family_name()
                .unwrap()
                .matches(&[83, 121, 115, 116, 101, 109])
        );
        let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        assert_eq!(
            alphabet
                .chars()
                .map(|c| u32::from(face.glyph(c as u32).unwrap().advance))
                .sum::<u32>(),
            429
        );
        let glyph = face.glyph('M' as u32).unwrap();
        assert!(
            (0..u32::from(glyph.height))
                .any(|y| (0..u32::from(glyph.width)).any(|x| glyph.ink(x, y)))
        );
        assert!(!glyph.ink(u32::from(glyph.width), 0));
        assert!(BitmapFace::parse(FILE, 15).is_err());
    }
    #[test]
    fn incomplete_tables_and_unsupported_bitmap_depth_do_not_publish_faces() {
        let location = find_table(FILE, b"EBLC").unwrap().unwrap();
        let end = location.as_ptr() as usize - FILE.as_ptr() as usize + location.len();
        for length in [0, 4, 12, 283, FILE.len() / 2, end - 1] {
            assert!(BitmapFace::parse(&FILE[..length], 16).is_err());
        }
        extern crate std;
        let mut bytes = std::vec::Vec::from(FILE);
        let location = find_table(FILE, b"EBLC").unwrap().unwrap();
        let offset = location.as_ptr() as usize - FILE.as_ptr() as usize;
        bytes[offset + 8 + 46] = 8;
        assert!(BitmapFace::parse(&bytes, 16).is_err());
    }
}
