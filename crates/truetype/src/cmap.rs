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
}

fn segments(table: &[u8], character: u32) -> Option<u16> {
    let character = u16::try_from(character).ok()?;
    let doubled = usize::from(u16_at(table, 6).ok()?);
    let (ends, starts, deltas, ranges) = (14, 16 + doubled, 16 + doubled * 2, 16 + doubled * 3);
    for at in (0..doubled).step_by(2) {
        if character > u16_at(table, ends + at).ok()? {
            continue;
        }
        let start = u16_at(table, starts + at).ok()?;
        if character < start {
            return None;
        }
        let delta = u16_at(table, deltas + at).ok()?;
        let range = usize::from(u16_at(table, ranges + at).ok()?);
        if range == 0 {
            return Some(character.wrapping_add(delta));
        }
        let glyph = u16_at(
            table,
            ranges + at + range + usize::from(character - start) * 2,
        )
        .ok()?;
        return (glyph != 0).then(|| glyph.wrapping_add(delta));
    }
    None
}

fn groups(table: &[u8], character: u32) -> Option<u16> {
    let count = u32_at(table, 12).ok()? as usize;
    for index in 0..count {
        let group = 16 + index * 12;
        let (start, end) = (u32_at(table, group).ok()?, u32_at(table, group + 4).ok()?);
        if character > end {
            continue;
        }
        if character < start {
            return None;
        }
        return u16::try_from(
            u32_at(table, group + 8)
                .ok()?
                .checked_add(character - start)?,
        )
        .ok();
    }
    None
}
