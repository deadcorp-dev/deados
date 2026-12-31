//! Unicode character to glyph mapping (cmap formats 4 and 12).
use super::{Error, u16_at, u32_at};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Subtable<'a> {
    /// Segment mapping to delta values, for the Basic Multilingual Plane.
    Segments(&'a [u8]),
    /// Segmented coverage, for all of Unicode.
    Groups(&'a [u8]),
}

impl<'a> Subtable<'a> {
    /// The best Unicode subtable: full-repertoire format 12 first, then BMP
    /// format 4, from the Windows or Unicode platforms.
    pub(crate) fn find(cmap: &'a [u8]) -> Result<Self, Error> {
        let count = usize::from(u16_at(cmap, 2)?);
        let mut best: Option<(u8, Self)> = None;
        for index in 0..count {
            let record = 4 + index * 8;
            let platform = u16_at(cmap, record)?;
            let encoding = u16_at(cmap, record + 2)?;
            let unicode = matches!((platform, encoding), (3, 1 | 10) | (0, _));
            if !unicode {
                continue;
            }
            let offset = u32_at(cmap, record + 4)? as usize;
            let table = cmap.get(offset..).ok_or(Error::Truncated)?;
            let candidate = match u16_at(table, 0)? {
                4 => {
                    let length = usize::from(u16_at(table, 2)?);
                    (
                        1,
                        Self::Segments(table.get(..length).ok_or(Error::Truncated)?),
                    )
                }
                12 => {
                    let length = u32_at(table, 4)? as usize;
                    (
                        2,
                        Self::Groups(table.get(..length).ok_or(Error::Truncated)?),
                    )
                }
                _ => continue,
            };
            if best.as_ref().is_none_or(|(rank, _)| candidate.0 > *rank) {
                best = Some(candidate);
            }
        }
        best.map(|(_, table)| table)
            .ok_or(Error::MissingTable(*b"cmap"))
    }

    pub(crate) fn lookup(&self, character: u32) -> u16 {
        match self {
            Self::Segments(table) => segments(table, character),
            Self::Groups(table) => groups(table, character),
        }
        .unwrap_or(0)
    }

    /// The first and last character of one stored segment or group. A corrupt
    /// entry can be empty. `None` ends the table.
    fn span(&self, index: usize) -> Option<(u32, u32)> {
        match self {
            Self::Segments(table) => {
                let doubled = usize::from(u16_at(table, 6).ok()?);
                let at = index.checked_mul(2).filter(|&at| at < doubled)?;
                let start = u16_at(table, 16 + doubled + at).ok()?;
                Some((start.into(), u16_at(table, 14 + at).ok()?.into()))
            }
            Self::Groups(table) => {
                if index >= u32_at(table, 12).ok()? as usize {
                    return None;
                }
                let group = 16 + index * 12;
                Some((u32_at(table, group).ok()?, u32_at(table, group + 4).ok()?))
            }
        }
    }

    /// The glyph for a character inside the span at `index`.
    fn glyph(&self, index: usize, character: u32) -> Option<u16> {
        match self {
            Self::Segments(table) => {
                let doubled = usize::from(u16_at(table, 6).ok()?);
                segment_glyph(table, doubled, index * 2, u16::try_from(character).ok()?)
            }
            Self::Groups(table) => group_glyph(table, 16 + index * 12, character),
        }
    }
}

/// Maximal runs of mapped characters in increasing order. Characters whose
/// glyph is missing or outside the face split a run, and adjacent segments
/// join. Each character is examined at most once, whatever the table claims.
pub(crate) struct Ranges<'a> {
    table: Subtable<'a>,
    glyphs: u16,
    index: usize,
    next: u32,
}

impl<'a> Ranges<'a> {
    pub(crate) const fn new(table: Subtable<'a>, glyphs: u16) -> Self {
        Self {
            table,
            glyphs,
            index: 0,
            next: 0,
        }
    }

    /// Move to the first mapped character that has not been examined yet.
    fn seek(&mut self) -> Option<u32> {
        loop {
            let (start, end) = self.table.span(self.index)?;
            let character = self.next.max(start);
            if character > end.min(0x0010_ffff) {
                self.index += 1;
                continue;
            }
            self.next = character;
            if self
                .table
                .glyph(self.index, character)
                .is_some_and(|glyph| glyph != 0 && glyph < self.glyphs)
            {
                return Some(character);
            }
            self.next += 1;
        }
    }
}

impl Iterator for Ranges<'_> {
    type Item = (u32, u32);

    fn next(&mut self) -> Option<Self::Item> {
        let first = self.seek()?;
        let mut last = first;
        loop {
            self.next = last + 1;
            if self.seek() != Some(last + 1) {
                return Some((first, last));
            }
            last += 1;
        }
    }
}

fn segments(table: &[u8], character: u32) -> Option<u16> {
    let character = u16::try_from(character).ok()?;
    let doubled = usize::from(u16_at(table, 6).ok()?);
    for at in (0..doubled).step_by(2) {
        if character <= u16_at(table, 14 + at).ok()? {
            return segment_glyph(table, doubled, at, character);
        }
    }
    None
}

// `at` is twice the segment index and `doubled` twice the segment count.
fn segment_glyph(table: &[u8], doubled: usize, at: usize, character: u16) -> Option<u16> {
    let (starts, deltas, ranges) = (16 + doubled, 16 + doubled * 2, 16 + doubled * 3);
    let offset = character.checked_sub(u16_at(table, starts + at).ok()?)?;
    let delta = u16_at(table, deltas + at).ok()?;
    let range = usize::from(u16_at(table, ranges + at).ok()?);
    if range == 0 {
        return Some(character.wrapping_add(delta));
    }
    let glyph = u16_at(table, ranges + at + range + usize::from(offset) * 2).ok()?;
    (glyph != 0).then(|| glyph.wrapping_add(delta))
}

fn groups(table: &[u8], character: u32) -> Option<u16> {
    let count = u32_at(table, 12).ok()? as usize;
    for index in 0..count {
        let group = 16 + index * 12;
        if character <= u32_at(table, group + 4).ok()? {
            return group_glyph(table, group, character);
        }
    }
    None
}

fn group_glyph(table: &[u8], group: usize, character: u32) -> Option<u16> {
    let offset = character.checked_sub(u32_at(table, group).ok()?)?;
    u16::try_from(u32_at(table, group + 8).ok()?.checked_add(offset)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;

    fn groups(entries: &[[u32; 3]]) -> Vec<u8> {
        let mut table = Vec::from([0, 12, 0, 0]);
        let length = 16 + entries.len() as u32 * 12;
        for word in [length, 0, entries.len() as u32]
            .into_iter()
            .chain(entries.iter().flatten().copied())
        {
            table.extend(word.to_be_bytes());
        }
        table
    }

    #[test]
    fn ranges_join_neighbours_and_split_on_missing_glyphs() {
        // The third group starts at glyph zero, and the last one leaves the
        // face's ten glyphs after two characters.
        let table = groups(&[[65, 67, 1], [68, 69, 4], [80, 82, 0], [0x1f600, 0x1f6ff, 8]]);
        let ranges: Vec<_> = Ranges::new(Subtable::Groups(&table), 10).collect();
        assert_eq!(ranges, [(65, 69), (81, 82), (0x1f600, 0x1f601)]);
    }

    #[test]
    fn corrupt_groups_end_and_never_repeat_characters() {
        let table = groups(&[
            [70, 60, 1],
            [65, 66, 1],
            [60, 67, 1],
            [0x0010_fffe, u32::MAX, 1],
            [0, u32::MAX, 1],
        ]);
        for length in 0..=table.len() {
            let ranges = Ranges::new(Subtable::Groups(&table[..length]), 1000);
            assert!(ranges.count() <= 2);
        }
        let ranges: Vec<_> = Ranges::new(Subtable::Groups(&table), 1000).collect();
        assert_eq!(ranges, [(65, 67), (0x0010_fffe, 0x0010_ffff)]);
    }
}
