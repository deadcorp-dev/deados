//! TrueType faces for DeadOS's own text rendering.
//!
//! A [`Face`] reads the tables that GDI-style text needs from a complete font
//! file: character mapping, horizontal metrics, outlines, OS/2 and the family
//! name. A [`Glyph`] scales one outline linearly to a pixel size and renders it
//! as 8-bit coverage with integer arithmetic only, so the same code runs in the
//! kernel without floating-point operations and in host tests. Outlines
//! are not hinted; they are antialiased instead.
//! [`BitmapFace`] reads real monochrome EBLC/EBDT strikes from the same SFNT
//! container, keeping bitmap metrics and glyph bearings separate from outlines.
#![no_std]
#![forbid(unsafe_code)]

mod bitmap;
mod cmap;
mod layout;
mod outline;
mod raster;

pub use bitmap::{BitmapFace, BitmapGlyph};
pub use layout::Smoothing;
pub use outline::Glyph;
pub use raster::Placement;

/// Why a font file or glyph was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// A table or record extends past the end of the file.
    Truncated,
    /// The file or selected font representation is unsupported or invalid.
    Format,
    /// A required table is absent.
    MissingTable([u8; 4]),
    /// A glyph index or glyph record is invalid.
    Glyph,
    /// A composite glyph nests too deeply or uses point matching.
    Composite,
    /// The glyph does not fit the scratch storage or the pixel size is invalid.
    Capacity,
}

/// Face-wide metrics in font units, as the tables state them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags from the font tables"
)]
pub struct Metrics {
    /// Font units per em square (head).
    pub units_per_em: u16,
    /// Typographic ascender, descender and line gap (hhea).
    pub ascender: i16,
    /// See `ascender`.
    pub descender: i16,
    /// See `ascender`.
    pub line_gap: i16,
    /// Largest advance width (hhea).
    pub max_advance: u16,
    /// Clipping ascent and descent, both positive (OS/2 usWinAscent/usWinDescent).
    pub win_ascent: u16,
    /// See `win_ascent`.
    pub win_descent: u16,
    /// Average advance of lowercase letters or all glyphs (OS/2 xAvgCharWidth).
    pub average_width: i16,
    /// Weight class, 100 to 900 (OS/2).
    pub weight: u16,
    /// OS/2 fsSelection bits (italic 0x1, bold 0x20, regular 0x40).
    pub selection: u16,
    /// First and last Unicode values the face maps (OS/2).
    pub first_char: u16,
    /// See `first_char`.
    pub last_char: u16,
    /// Character drawn for unmapped values, and the word-break character (OS/2 v2+).
    pub default_char: u16,
    /// See `default_char`.
    pub break_char: u16,
    /// IBM font family class (OS/2 sFamilyClass) and PANOSE classification.
    pub family_class: i16,
    /// See `family_class`.
    pub panose: [u8; 10],
    /// Code page ranges the face supports (OS/2 v1+), or zero.
    pub code_pages: [u32; 2],
    /// Underline position (negative below the baseline) and thickness (post).
    pub underline_position: i16,
    /// See `underline_position`.
    pub underline_thickness: i16,
    /// Strikeout position above the baseline and thickness (OS/2).
    pub strikeout_position: i16,
    /// See `strikeout_position`.
    pub strikeout_size: i16,
    /// Whether every glyph has the same advance (post isFixedPitch).
    pub fixed_pitch: bool,
}

/// One TrueType face over the borrowed bytes of its file.
#[derive(Clone, Copy, Debug)]
pub struct Face<'a> {
    data: &'a [u8],
    cmap: cmap::Subtable<'a>,
    loca: &'a [u8],
    glyf: &'a [u8],
    hmtx: &'a [u8],
    long_loca: bool,
    long_metrics: u16,
    glyphs: u16,
    names: Option<&'a [u8]>,
    metrics: Metrics,
}

impl<'a> Face<'a> {
    /// Parse a single-face TrueType file (sfnt version 0x00010000 or 'true').
    ///
    /// # Errors
    /// Refuses files that are truncated, are not TrueType outlines, or lack a
    /// table that text rendering needs.
    pub fn parse(data: &'a [u8]) -> Result<Self, Error> {
        let version = u32_at(data, 0)?;
        if version != 0x0001_0000 && version != u32::from_be_bytes(*b"true") {
            return Err(Error::Format);
        }
        let table = |tag: &[u8; 4]| find_table(data, tag);
        let require = |tag: &[u8; 4]| table(tag)?.ok_or(Error::MissingTable(*tag));
        let head = require(b"head")?;
        let maxp = require(b"maxp")?;
        let hhea = require(b"hhea")?;
        let hmtx = require(b"hmtx")?;
        let loca = require(b"loca")?;
        let glyf = require(b"glyf")?;
        let cmap = cmap::Subtable::find(require(b"cmap")?)?;
        let units_per_em = u16_at(head, 18)?;
        if !(16..=16384).contains(&units_per_em) {
            return Err(Error::Format);
        }
        let long_loca = match i16_at(head, 50)? {
            0 => false,
            1 => true,
            _ => return Err(Error::Format),
        };
        let glyphs = u16_at(maxp, 4)?;
        let long_metrics = u16_at(hhea, 34)?;
        if glyphs == 0 || long_metrics == 0 || long_metrics > glyphs {
            return Err(Error::Format);
        }
        let metric_bytes = usize::from(long_metrics) * 4 + usize::from(glyphs - long_metrics) * 2;
        if hmtx.len() < metric_bytes {
            return Err(Error::Truncated);
        }
        let entry = if long_loca { 4 } else { 2 };
        if loca.len() < (usize::from(glyphs) + 1) * entry {
            return Err(Error::Truncated);
        }

        let mut metrics = Metrics {
            units_per_em,
            ascender: i16_at(hhea, 4)?,
            descender: i16_at(hhea, 6)?,
            line_gap: i16_at(hhea, 8)?,
            max_advance: u16_at(hhea, 10)?,
            ..Metrics::default()
        };
        if let Some(post) = table(b"post")? {
            metrics.underline_position = i16_at(post, 8)?;
            metrics.underline_thickness = i16_at(post, 10)?;
            metrics.fixed_pitch = u32_at(post, 12)? != 0;
        }
        let os2 = require(b"OS/2")?;
        let os2_version = u16_at(os2, 0)?;
        metrics.average_width = i16_at(os2, 2)?;
        metrics.weight = u16_at(os2, 4)?;
        metrics.strikeout_size = i16_at(os2, 26)?;
        metrics.strikeout_position = i16_at(os2, 28)?;
        metrics.family_class = i16_at(os2, 30)?;
        metrics
            .panose
            .copy_from_slice(os2.get(32..42).ok_or(Error::Truncated)?);
        metrics.selection = u16_at(os2, 62)?;
        metrics.first_char = u16_at(os2, 64)?;
        metrics.last_char = u16_at(os2, 66)?;
        metrics.win_ascent = u16_at(os2, 74)?;
        metrics.win_descent = u16_at(os2, 76)?;
        if os2_version >= 1 {
            metrics.code_pages = [u32_at(os2, 78)?, u32_at(os2, 82)?];
        }
        (metrics.default_char, metrics.break_char) = if os2_version >= 2 {
            (u16_at(os2, 90)?, u16_at(os2, 92)?)
        } else {
            (0, 0x20)
        };
        if metrics.win_ascent == 0 && metrics.win_descent == 0 {
            return Err(Error::Format);
        }
        Ok(Self {
            data,
            cmap,
            loca,
            glyf,
            hmtx,
            long_loca,
            long_metrics,
            glyphs,
            names: table(b"name")?,
            metrics,
        })
    }

    /// The face's metrics in font units.
    #[must_use]
    pub const fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// The number of glyphs in the face.
    #[must_use]
    pub const fn glyph_count(&self) -> u16 {
        self.glyphs
    }

    /// The complete file this face was parsed from.
    #[must_use]
    pub const fn data(&self) -> &'a [u8] {
        self.data
    }

    /// The glyph for a Unicode scalar value, or 0 (the missing glyph).
    #[must_use]
    pub fn glyph_index(&self, character: u32) -> u16 {
        let glyph = self.cmap.lookup(character);
        if glyph < self.glyphs { glyph } else { 0 }
    }

    /// The first and last character of each run of consecutive characters that
    /// have a glyph, in increasing order.
    pub fn character_ranges(&self) -> impl Iterator<Item = (u32, u32)> + use<'a> {
        cmap::Ranges::new(self.cmap, self.glyphs)
    }

    /// A glyph's advance width in font units.
    #[must_use]
    pub fn advance(&self, glyph: u16) -> u16 {
        let index = usize::from(glyph.min(self.long_metrics - 1));
        u16_at(self.hmtx, index * 4).unwrap_or(0)
    }

    /// A glyph's left side bearing in font units.
    #[must_use]
    pub fn left_bearing(&self, glyph: u16) -> i16 {
        if glyph < self.long_metrics {
            i16_at(self.hmtx, usize::from(glyph) * 4 + 2).unwrap_or(0)
        } else {
            let at =
                usize::from(self.long_metrics) * 4 + usize::from(glyph - self.long_metrics) * 2;
            i16_at(self.hmtx, at).unwrap_or(0)
        }
    }

    /// The face's family name (name ID 1) in the Windows platform's
    /// UTF-16BE, preferring US English.
    #[must_use]
    pub fn family_name(&self) -> Option<Name<'a>> {
        self.name(1)
    }

    /// The face's subfamily name (name ID 2), such as "Regular" or "Bold".
    #[must_use]
    pub fn subfamily_name(&self) -> Option<Name<'a>> {
        self.name(2)
    }

    /// The string with an OpenType name ID, preferring US English among the
    /// Windows platform's records.
    #[must_use]
    pub fn name(&self, identifier: u16) -> Option<Name<'a>> {
        let table = self.names?;
        let count = usize::from(u16_at(table, 2).ok()?);
        let strings = usize::from(u16_at(table, 4).ok()?);
        let mut found = None;
        for index in 0..count {
            let record = 6 + index * 12;
            let field = |offset| u16_at(table, record + offset).ok();
            if field(0)? != 3 || !matches!(field(2)?, 0 | 1 | 10) || field(6)? != identifier {
                continue;
            }
            let start = strings + usize::from(field(10)?);
            let bytes = table.get(start..start + usize::from(field(8)?))?;
            if bytes.len() % 2 != 0 {
                continue;
            }
            let english = field(4)? == 0x409;
            if english || found.is_none() {
                found = Some(Name(bytes));
            }
            if english {
                break;
            }
        }
        found
    }

    /// Return the original OpenType table bytes using the on-disk tag order.
    /// A missing table and a malformed table directory are distinct results.
    pub fn table(&self, tag: &[u8; 4]) -> Result<Option<&'a [u8]>, Error> {
        find_table(self.data, tag)
    }

    /// Glyph header bounds in design units, ordered xMin, yMin, xMax, yMax.
    /// A contourless glyph can have an empty entry in the loca table.
    pub fn design_bounds(&self, glyph: u16) -> Result<[i16; 4], Error> {
        let bytes = self.glyph_data(glyph)?;
        if bytes.is_empty() {
            return Ok([0; 4]);
        }
        Ok([i16_at(bytes, 2)?, i16_at(bytes, 4)?, i16_at(bytes, 6)?, i16_at(bytes, 8)?])
    }

    fn glyph_data(&self, glyph: u16) -> Result<&'a [u8], Error> {
        if glyph >= self.glyphs {
            return Err(Error::Glyph);
        }
        let index = usize::from(glyph);
        let (start, end) = if self.long_loca {
            (
                u32_at(self.loca, index * 4)? as usize,
                u32_at(self.loca, index * 4 + 4)? as usize,
            )
        } else {
            (
                usize::from(u16_at(self.loca, index * 2)?) * 2,
                usize::from(u16_at(self.loca, index * 2 + 2)?) * 2,
            )
        };
        if start > end {
            return Err(Error::Glyph);
        }
        self.glyf.get(start..end).ok_or(Error::Truncated)
    }
}

/// A name string from the name table, in UTF-16BE.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Name<'a>(&'a [u8]);

impl Name<'_> {
    /// The name's UTF-16 code units.
    pub fn units(&self) -> impl Iterator<Item = u16> + '_ {
        self.0
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
    }

    /// Whether the name equals `other` (UTF-16 code units, which may end in
    /// NULs) ignoring ASCII case, as GDI compares face names.
    #[must_use]
    pub fn matches(&self, other: &[u16]) -> bool {
        let other = other
            .iter()
            .position(|&unit| unit == 0)
            .map_or(other, |end| &other[..end]);
        self.0.len() == other.len() * 2
            && self
                .units()
                .zip(other)
                .all(|(left, &right)| fold(left) == fold(right))
    }
}

const fn fold(unit: u16) -> u16 {
    if unit >= b'A' as u16 && unit <= b'Z' as u16 {
        unit + 32
    } else {
        unit
    }
}

fn find_table<'a>(data: &'a [u8], tag: &[u8; 4]) -> Result<Option<&'a [u8]>, Error> {
    let count = usize::from(u16_at(data, 4)?);
    for index in 0..count {
        let record = 12 + index * 16;
        if data.get(record..record + 4).ok_or(Error::Truncated)? != tag {
            continue;
        }
        let offset = u32_at(data, record + 8)? as usize;
        let length = u32_at(data, record + 12)? as usize;
        let end = offset.checked_add(length).ok_or(Error::Truncated)?;
        return data.get(offset..end).map(Some).ok_or(Error::Truncated);
    }
    Ok(None)
}

pub(crate) fn u16_at(data: &[u8], offset: usize) -> Result<u16, Error> {
    let bytes = data
        .get(offset..offset.checked_add(2).ok_or(Error::Truncated)?)
        .ok_or(Error::Truncated)?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

pub(crate) fn i16_at(data: &[u8], offset: usize) -> Result<i16, Error> {
    u16_at(data, offset).map(|value| value.cast_signed())
}

pub(crate) fn u32_at(data: &[u8], offset: usize) -> Result<u32, Error> {
    let bytes = data
        .get(offset..offset.checked_add(4).ok_or(Error::Truncated)?)
        .ok_or(Error::Truncated)?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}
