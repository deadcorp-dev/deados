//! Optional tables that inform layout and rendering choices: `kern` pairs,
//! `gasp` size ranges and the features listed by `GSUB`.
use super::{Error, Face, i16_at, u16_at, u32_at};
use core::cmp::Ordering;

/// How the font asks to be drawn at one pixel size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Smoothing {
    /// Antialias vertically as well as horizontally.
    pub symmetric: bool,
    /// Fit the outline to the pixel grid.
    pub grid_fit: bool,
}

// A `kern` subtable with horizontal, along-the-line pair adjustments.
struct Pairs<'a> {
    records: &'a [u8],
    replaces: bool,
}

impl<'a> Face<'a> {
    /// Whether the `kern` table adjusts any horizontal glyph pair.
    #[must_use]
    pub fn has_kerning(&self) -> bool {
        self.pairs().any(|pairs| !pairs.records.is_empty())
    }

    /// The `kern` adjustment between two glyphs in font units.
    #[must_use]
    pub fn kerning(&self, left: u16, right: u16) -> i16 {
        let mut total = 0i16;
        for pairs in self.pairs() {
            if let Some(value) = find(pairs.records, left, right) {
                total = if pairs.replaces {
                    value
                } else {
                    total.saturating_add(value)
                };
            }
        }
        total
    }

    fn pairs(&self) -> impl Iterator<Item = Pairs<'a>> + use<'a> {
        let table = self
            .table(b"kern")
            .ok()
            .flatten()
            .filter(|table| u16_at(table, 0) == Ok(0))
            .unwrap_or(&[]);
        let mut left = u16_at(table, 2).unwrap_or(0);
        let mut at = 4;
        core::iter::from_fn(move || {
            while left != 0 {
                left -= 1;
                let subtable = table.get(at..)?;
                let length = usize::from(u16_at(subtable, 2).ok()?);
                let coverage = u16_at(subtable, 4).ok()?;
                at += length.max(6);
                // Format 0 in the high byte. The low bits exclude vertical
                // text, minimum values and cross-stream movement.
                if coverage & 0xff07 != 1 {
                    continue;
                }
                // The pair count is authoritative. A large subtable cannot
                // state its size in the 16-bit length.
                let size = usize::from(u16_at(subtable, 6).ok()?) * 6;
                return Some(Pairs {
                    records: subtable.get(14..14 + size)?,
                    replaces: coverage & 8 != 0,
                });
            }
            None
        })
    }

    /// The `gasp` recommendation for a pixel size, or `None` without a table.
    /// Version 0 predates symmetric smoothing. It has no opinion about it, so
    /// larger text is smoothed in both directions.
    #[must_use]
    pub fn smoothing(&self, ppem: u16) -> Option<Smoothing> {
        let table = self.table(b"gasp").ok().flatten()?;
        if u16_at(table, 0).ok()? == 0 {
            return Some(Smoothing {
                symmetric: ppem > 20,
                grid_fit: true,
            });
        }
        let flags = (0..usize::from(u16_at(table, 2).ok()?))
            .map(|index| 4 + index * 4)
            .find(|&range| u16_at(table, range).is_ok_and(|last| ppem <= last))
            .and_then(|range| u16_at(table, range + 2).ok())
            .unwrap_or(0);
        Some(Smoothing {
            symmetric: flags & 8 != 0,
            grid_fit: flags & 4 != 0,
        })
    }

    /// Whether `GSUB` lists a glyph substitution feature.
    ///
    /// # Errors
    /// Refuses a feature list that extends past its table.
    pub fn substitutes(&self, feature: &[u8; 4]) -> Result<bool, Error> {
        let Some(table) = self.table(b"GSUB")? else {
            return Ok(false);
        };
        let list = usize::from(u16_at(table, 6)?);
        for index in 0..usize::from(u16_at(table, list)?) {
            if u32_at(table, list + 2 + index * 6)? == u32::from_be_bytes(*feature) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

// Pair records are sorted by the left glyph, then the right glyph.
fn find(records: &[u8], left: u16, right: u16) -> Option<i16> {
    let (mut low, mut high) = (0, records.len() / 6);
    while low < high {
        let middle = usize::midpoint(low, high);
        let at = middle * 6;
        let pair = (u16_at(records, at).ok()?, u16_at(records, at + 2).ok()?);
        match pair.cmp(&(left, right)) {
            Ordering::Less => low = middle + 1,
            Ordering::Greater => high = middle,
            Ordering::Equal => return i16_at(records, at + 4).ok(),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find_table;
    extern crate std;
    use std::vec::Vec;

    const SELAWIK: &[u8] = include_bytes!("../../../fonts/selawik/selawk.ttf");
    const TAHOMA: &[u8] = include_bytes!("../../../fonts/reactos-tahoma/tahoma.ttf");

    fn offset(font: &[u8], tag: &[u8; 4]) -> usize {
        let table = find_table(font, tag).unwrap().unwrap();
        table.as_ptr() as usize - font.as_ptr() as usize
    }

    // Expected values in these tests come from DirectWrite on Windows 11
    // build 26300 (AMD64), loading the same files or the same changed bytes.
    #[test]
    fn character_ranges_match_the_windows_coverage() {
        for (font, count, hash) in [(SELAWIK, 40, 0x93ab_f34e_u32), (TAHOMA, 89, 0x4355_9a5a)] {
            let face = Face::parse(font).unwrap();
            let ranges: Vec<_> = face.character_ranges().collect();
            assert_eq!(ranges.len(), count);
            let bytes = ranges
                .iter()
                .flat_map(|&(first, last)| [first, last])
                .flat_map(u32::to_le_bytes);
            let digest = bytes.fold(0x811c_9dc5_u32, |hash, byte| {
                (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
            });
            assert_eq!(digest, hash);
        }
    }

    #[test]
    fn kerning_reads_only_pairs_in_the_kern_table() {
        let tahoma = Face::parse(TAHOMA).unwrap();
        assert!(tahoma.has_kerning());
        let glyphs = [4, 747, 10, 36, 4, 750, 20000, 4];
        let values: Vec<_> = glyphs
            .windows(2)
            .map(|pair| tahoma.kerning(pair[0], pair[1]))
            .collect();
        assert_eq!(values, [-94, 0, -94, 0, -94, 0, 0]);
        let selawik = Face::parse(SELAWIK).unwrap();
        assert!(!selawik.has_kerning());
        assert_eq!(selawik.kerning(36, 57), 0);
    }

    #[test]
    fn unusable_kern_subtables_adjust_nothing() {
        let kern = offset(TAHOMA, b"kern");
        // Vertical text, minimum values, cross-stream values and format 2,
        // then a pair count that extends past the table.
        for (at, bytes) in [
            (8, [0, 0]),
            (8, [0, 3]),
            (8, [0, 5]),
            (8, [2, 1]),
            (10, [0xff, 0xff]),
        ] {
            let mut font = Vec::from(TAHOMA);
            font[kern + at..kern + at + 2].copy_from_slice(&bytes);
            let face = Face::parse(&font).unwrap();
            assert!(!face.has_kerning());
            assert_eq!(face.kerning(4, 747), 0);
        }
    }

    #[test]
    fn smoothing_follows_the_gasp_version_and_size_range() {
        let choice = |font: &[u8], ppem| {
            Face::parse(font)
                .unwrap()
                .smoothing(ppem)
                .map(|s| (s.symmetric, s.grid_fit))
        };
        assert_eq!(choice(SELAWIK, 1), Some((false, false)));
        assert_eq!(choice(SELAWIK, 2), Some((true, false)));
        assert_eq!(choice(TAHOMA, 20), Some((false, true)));
        assert_eq!(choice(TAHOMA, 21), Some((true, true)));
        let mut font = Vec::from(SELAWIK);
        let gasp = offset(SELAWIK, b"gasp");
        font[gasp + 11] = 12;
        assert_eq!(choice(&font, 10), Some((true, true)));
        let record = SELAWIK.windows(4).position(|tag| tag == b"gasp").unwrap();
        font[record + 3] = b'q';
        assert_eq!(choice(&font, 10), None);
    }

    #[test]
    fn substitution_features_are_found_by_tag() {
        let mut font = Vec::from(SELAWIK);
        assert_eq!(Face::parse(&font).unwrap().substitutes(b"vert"), Ok(false));
        let gsub = offset(SELAWIK, b"GSUB");
        let list = gsub + usize::from(u16_at(SELAWIK, gsub + 6).unwrap());
        font[list + 2..list + 6].copy_from_slice(b"vert");
        assert_eq!(Face::parse(&font).unwrap().substitutes(b"vert"), Ok(true));
        font[list..list + 2].copy_from_slice(&[0xff, 0xff]);
        let face = Face::parse(&font).unwrap();
        assert!(matches!(face.substitutes(b"zzzz"), Err(Error::Truncated)));
        assert_eq!(Face::parse(TAHOMA).unwrap().substitutes(b"vert"), Ok(false));
    }
}
