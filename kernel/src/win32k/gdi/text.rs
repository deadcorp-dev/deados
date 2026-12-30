//! GDI's bounded font owner over the reusable integer TrueType mechanism.
use super::Pixels;
use super::font::Catalog;
use deados_truetype::Glyph;
// Private selection flag. Decoration does not change the face or advances.
const UNDERLINE: u32 = 1 << 31;
// Match the original GDI outline owner's whole-pixel metric policy.
fn rounded(value: i64, divisor: i64) -> i64 {
    if value < 0 {
        (value - divisor / 2) / divisor
    } else {
        (value + divisor / 2) / divisor
    }
}
pub struct Font<'a> {
    catalog: Catalog<'a>,
    scratch: &'a mut [i32],
}
impl<'a> Font<'a> {
    pub fn new(bytes: &'a [u8], scratch: &'a mut [i32]) -> Result<Self, deados_truetype::Error> {
        Ok(Self {
            catalog: Catalog::new(bytes)?,
            scratch,
        })
    }
    pub fn from_files(
        files: [&'a [u8]; 8],
        scratch: &'a mut [i32],
    ) -> Result<Self, deados_truetype::Error> {
        Ok(Self {
            catalog: Catalog::from_files(files)?,
            scratch,
        })
    }
    pub fn substitute(&mut self, from: &[u16], to: &[u16]) -> Result<(), deados_truetype::Error> {
        self.catalog.substitute(from, to)
    }
    pub fn resolve(
        &self,
        logical: &deados_abi::LogicalFont,
    ) -> Result<u32, deados_truetype::Error> {
        self.resolve_for(0, logical)
    }
    pub(crate) fn add_file(&mut self, owner: u32, flags: u32, data: &'a [u8]) -> bool {
        self.catalog.add(owner, flags, data).is_ok()
    }
    pub(crate) fn release_files(&mut self, owner: u32) { self.catalog.release(owner); }
    pub(crate) fn resolve_for(&self, owner: u32, logical: &deados_abi::LogicalFont) -> Result<u32, deados_truetype::Error> {
        let mut face = *logical;
        face.underline = 0;
        let selection = self.catalog.resolve_for(owner, &face)?;
        Ok(if logical.underline == 0 { selection } else { selection | UNDERLINE })
    }
    pub(crate) fn enumerate_added(&self, owner: u32, index: u32) -> Option<deados_abi::FontDetails> {
        self.details(self.catalog.enumerated(owner, index as usize)?)
    }
    pub fn extent(&self, text: &[u16], selection: u32) -> Option<deados_abi::Size> {
        let selection = selection & !UNDERLINE;
        if let Some(bitmap) = self.catalog.bitmap(selection) {
            let mut width = 0i32;
            for character in char::decode_utf16(text.iter().copied()) {
                let glyph = bitmap
                    .glyph(character.unwrap_or(char::REPLACEMENT_CHARACTER) as u32)
                    .ok()?;
                width = width.checked_add(i32::from(glyph.advance))?;
            }
            return Some(deados_abi::Size {
                width,
                height: if text.is_empty() {
                    0
                } else {
                    bitmap.cell_height()
                },
            });
        }
        let face = self.catalog.face(selection)?;
        let height = selection & 0xffff;
        if !(1..=48).contains(&height) {
            return None;
        }
        let metrics = face.metrics();
        let units = i64::from(metrics.units_per_em);
        let classic = self.catalog.classic(selection);
        let mut advance = 0i64;
        for character in char::decode_utf16(text.iter().copied()) {
            let glyph = face.glyph_index(character.unwrap_or(char::REPLACEMENT_CHARACTER) as u32);
            advance += classic
                .and_then(|strike| strike.glyph_at(glyph).ok())
                .map_or_else(
                    || rounded(i64::from(face.advance(glyph)) * i64::from(height), units),
                    |bitmap| i64::from(bitmap.advance),
                );
        }
        Some(deados_abi::Size {
            width: i32::try_from(advance).ok()?,
            height: if text.is_empty() {
                0
            } else {
                self.cell_height(selection)?
            },
        })
    }
    pub fn details(&self, selection: u32) -> Option<deados_abi::FontDetails> {
        let selection = selection & !UNDERLINE;
        let strike = self.catalog.bitmap(selection);
        let (face, family) = if let Some(bitmap) = strike {
            (bitmap.face(), "System")
        } else {
            let item = super::font::FACES.get((selection >> 16) as usize);
            (self.catalog.face(selection)?, item.map_or("", |row| row.0))
        };
        let mut name = [0; 32];
        for (out, unit) in name.iter_mut().zip(family.encode_utf16()) {
            *out = unit;
        }
        if family.is_empty() {
            for (out, unit) in name.iter_mut().zip(face.family_name()?.units()) {
                *out = unit;
            }
        }
        let m = face.metrics();
        let pixels = (selection & 65535) as i32;
        let scale = |n: i32| {
            rounded(i64::from(n) * i64::from(pixels), i64::from(m.units_per_em)) as i32
        };
        let height = self.cell_height(selection)?;
        let ascent = strike.map_or_else(|| scale(i32::from(m.win_ascent)), |s| s.ascent());
        let line = scale(i32::from(m.ascender) - i32::from(m.descender) + i32::from(m.line_gap));
        Some(deados_abi::FontDetails {
            name,
            height,
            ascent,
            pixels,
            line_gap: (line - height).max(0),
            average: scale(i32::from(m.average_width)).max(1),
            maximum: scale(i32::from(m.max_advance)).max(1),
            weight: i32::from(m.weight),
            first: m.first_char,
            last: m.last_char,
            default_char: m.default_char,
            break_char: m.break_char,
            pitch: if (selection >> 16) as usize == super::font::FIXED {
                // UniVGA's post table omits isFixedPitch. Its cell advances
                // are uniform. TMPF_FIXED_PITCH is set for variable fonts.
                0x30 | 6
            } else {
                u8::from(!m.fixed_pitch) | if strike.is_some() { 0 } else { 6 }
            },
            bitmap: u8::from(strike.is_some()),
            glyphs: face.glyph_count(),
        })
    }

    /// Only expose the checked outlines from the session catalog.
    pub fn outline_data(&self, index: u32) -> Option<&'a [u8]> {
        if index >= 7 {
            return None;
        }
        Some(self.catalog.face(index << 16)?.data())
    }

    /// The catalog includes seven outlines followed by the System strike.
    pub fn catalog_details(&self, index: u32) -> Option<deados_abi::FontDetails> {
        let selection = match index {
            0..=6 => (index << 16) | 16,
            7 => Self::system_selection(),
            _ => return None,
        };
        self.details(selection)
    }

    pub fn cell_height(&self, selection: u32) -> Option<i32> {
        let selection = selection & !UNDERLINE;
        if let Some(bitmap) = self.catalog.bitmap(selection) {
            return Some(bitmap.cell_height());
        }
        let metrics = *self.catalog.face(selection)?.metrics();
        let height = i64::from(selection & 0xffff);
        if !(1..=48).contains(&height) {
            return None;
        }
        let units = i64::from(metrics.units_per_em);
        i32::try_from(
            rounded(i64::from(metrics.win_ascent) * height, units)
                + rounded(i64::from(metrics.win_descent) * height, units),
        )
        .ok()
    }
    pub fn underline(&self, selection: u32) -> Option<(i32, i32)> {
        let selection = selection & !UNDERLINE;
        if let Some(bitmap) = self.catalog.bitmap(selection) {
            return Some((bitmap.ascent() + 1, 1));
        }
        let face = self.catalog.face(selection)?;
        let metrics = face.metrics();
        let height = i64::from(selection & 0xffff);
        if !(1..=48).contains(&height) {
            return None;
        }
        let units = i64::from(metrics.units_per_em);
        let baseline = rounded(i64::from(metrics.win_ascent) * height, units);
        Some((
            i32::try_from(
                baseline - rounded(i64::from(metrics.underline_position) * height, units),
            )
            .ok()?,
            i32::try_from(rounded(i64::from(metrics.underline_thickness) * height, units).max(1))
                .ok()?,
        ))
    }
    pub fn draw(
        &mut self,
        surface: &mut impl Pixels,
        text: &[u16],
        x: i32,
        y: i32,
        height: u32,
        color: u32,
    ) {
        self.draw_selected(surface, text, x, y, height, color);
    }
    pub fn draw_selected(
        &mut self,
        surface: &mut impl Pixels,
        text: &[u16],
        x: i32,
        y: i32,
        selection: u32,
        color: u32,
    ) {
        let decorated = selection & UNDERLINE != 0;
        let selection = selection & !UNDERLINE;
        if decorated && let Some((offset, thickness)) = self.underline(selection)
            && let Some(extent) = self.extent(text, selection)
        {
            let (width, height) = surface.dimensions();
            let top = y.saturating_add(offset);
            let bottom = top.saturating_add(thickness).min(height as i32);
            let right = x.saturating_add(extent.width).min(width as i32);
            for row in top.max(0)..bottom {
                for col in x.max(0)..right {
                    surface.write(col as u32, row as u32, color);
                }
            }
        }
        if let Some(bitmap) = self.catalog.bitmap(selection) {
            let mut pen = x;
            for character in char::decode_utf16(text.iter().copied()) {
                let Ok(glyph) =
                    bitmap.glyph(character.unwrap_or(char::REPLACEMENT_CHARACTER) as u32)
                else {
                    return;
                };
                let left = pen + i32::from(glyph.left);
                let top = y + bitmap.ascent() - i32::from(glyph.top);
                for row in 0..u32::from(glyph.height) {
                    let py = top + row as i32;
                    if py < 0 {
                        continue;
                    }
                    for column in 0..u32::from(glyph.width) {
                        let px = left + column as i32;
                        if px >= 0 && glyph.ink(column, row) {
                            surface.write(px as u32, py as u32, color);
                        }
                    }
                }
                pen += i32::from(glyph.advance);
            }
            return;
        }
        let Some(face) = self.catalog.face(selection) else {
            return;
        };
        let height = selection & 0xffff;
        if !(1..=48).contains(&height) {
            return;
        }
        let metrics = face.metrics();
        let units = i64::from(metrics.units_per_em);
        let baseline =
            y + ((i64::from(metrics.win_ascent) * i64::from(height) + units / 2) / units) as i32;
        let classic = self.catalog.classic(selection);
        let (surface_w, surface_h) = surface.dimensions();
        let mut pen = 0i64;
        for character in char::decode_utf16(text.iter().copied()) {
            let character = character.unwrap_or(char::REPLACEMENT_CHARACTER);
            let index = face.glyph_index(character as u32);
            if let Some(bitmap) = classic.and_then(|strike| strike.glyph_at(index).ok()) {
                let left = x + pen as i32 + i32::from(bitmap.left);
                let top = baseline - i32::from(bitmap.top);
                for row in 0..u32::from(bitmap.height) {
                    let py = top + row as i32;
                    if py < 0 {
                        continue;
                    }
                    for column in 0..u32::from(bitmap.width) {
                        let px = left + column as i32;
                        if px >= 0 && bitmap.ink(column, row) {
                            surface.write(px as u32, py as u32, color);
                        }
                    }
                }
                pen += i64::from(bitmap.advance);
                continue;
            }
            if let Ok(glyph) = Glyph::new(&face, index, height, 0) {
                if let Ok(Some(placement)) = glyph.placement() {
                    let origin = x + pen as i32;
                    let glyph_left = i64::from(origin) + i64::from(placement.left);
                    let glyph_top = i64::from(baseline) + i64::from(placement.top);
                    if glyph_left < i64::from(surface_w)
                        && glyph_top < i64::from(surface_h)
                        && glyph_left + i64::from(placement.width) > 0
                        && glyph_top + i64::from(placement.height) > 0
                    {
                        let _ = glyph.render(&placement, self.scratch, |gx, gy, coverage| {
                            let px = origin + gx;
                            let py = baseline + gy;
                            if px >= 0 && py >= 0 {
                                surface.blend(px as u32, py as u32, color, coverage);
                            }
                        });
                    }
                }
            }
            pen += rounded(i64::from(face.advance(index)) * i64::from(height), units);
        }
    }
    pub const fn gui_selection() -> u32 {
        (5 << 16) | 11
    }
    pub const fn system_selection() -> u32 {
        super::font::SYSTEM
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32k::gdi::{
        Surface,
        font::{files, logical},
    };
    #[test]
    fn fixed_pitch_measures_a_terminal_row_in_equal_cells() {
        let mut scratch = [0; 8192];
        let font = Font::from_files(files(), &mut scratch).unwrap();
        let mut request = logical("Courier New", -16, 400);
        request.pitch_family = 0x31;
        let selected = font.resolve(&request).unwrap();
        let details = font.details(selected).unwrap();
        assert_eq!((details.average, details.maximum, details.height), (8, 8, 16));
        assert_eq!(details.pitch & 1, 0);
        for ch in 32..=126 {
            assert_eq!(font.extent(&[ch; 80], selected).unwrap().width, 640);
        }
    }

    #[test]
    fn original_nine_point_metrics_keep_cell_height_and_whole_glyph_advances() {
        let mut scratch = [0; 8192];
        let font = Font::from_files(files(), &mut scratch).unwrap();
        let selection = font.resolve(&logical("Selawik", -12, 400)).unwrap();
        assert_eq!(font.cell_height(selection), Some(16));
        let text = deados_abi::ascii_wide::<6>("DeadOS");
        let extent = font.extent(&text, selection).unwrap();
        assert_eq!(extent.height, 16);
        assert_eq!(
            extent.width,
            text.iter()
                .map(|unit| font.extent(&[*unit], selection).unwrap().width)
                .sum::<i32>()
        );
        let empty = font.extent(&[], selection).unwrap();
        assert_eq!((empty.width, empty.height), (0, 0));
        let positive = font.resolve(&logical("Selawik", 16, 400)).unwrap();
        assert_eq!(font.cell_height(positive), Some(16));
    }
    #[test]
    fn nonzero_underline_draws_across_spaces_without_changing_advances() {
        let mut scratch = [0; 8192];
        let mut font = Font::from_files(files(), &mut scratch).unwrap();
        let mut request = logical("Tahoma", 13, 800);
        let plain = font.resolve(&request).unwrap();
        request.underline = 2;
        let selected = font.resolve(&request).unwrap();
        let text = [32; 4];
        let extent = font.extent(&text, selected).unwrap();
        assert_eq!(extent.width, font.extent(&text, plain).unwrap().width);
        assert_eq!(font.details(selected).unwrap().height, extent.height);
        let (y, thickness) = font.underline(selected).unwrap();
        let mut image = [255u8; 64 * 24 * 4];
        let mut surface = Surface::new(&mut image, 64, 24, 64 * 4).unwrap();
        font.draw_selected(&mut surface, &text, -1, 0, selected, 0);
        for row in 0..24 {
            for col in 0..64 {
                let ink = (y..y + thickness).contains(&row) && col < extent.width - 1;
                assert_eq!(surface.read(col as u32, row as u32) == Some(0), ink);
            }
        }
    }

    #[test]
    fn classic_tahoma_draws_embedded_ink_and_advance_in_the_logical_cell() {
        let mut scratch = [0; 8192];
        let mut font = Font::from_files(files(), &mut scratch).unwrap();
        for weight in [400, 700] {
            let selection = font.resolve(&logical("Tahoma", -11, weight)).unwrap();
            let strike = font.catalog.classic(selection).unwrap();
            let face = strike.face();
            let glyph = strike.glyph_at(face.glyph_index('A' as u32)).unwrap();
            assert_eq!(font.cell_height(selection), Some(13));
            assert_eq!(
                font.extent(&[65], selection).unwrap().width,
                i32::from(glyph.advance)
            );
            let mut image = [255u8; 32 * 24 * 4];
            let mut surface = Surface::new(&mut image, 32, 24, 32 * 4).unwrap();
            font.draw_selected(&mut surface, &[65], 4, 2, selection, 0);
            for y in 0..24 {
                for x in 0..32 {
                    let gx = x as i32 - 4 - i32::from(glyph.left);
                    let gy = y as i32 - 13 + i32::from(glyph.top);
                    let expected = if gx >= 0 && gy >= 0 && glyph.ink(gx as u32, gy as u32) {
                        0
                    } else {
                        0xffffff
                    };
                    assert_eq!(
                        surface.read(x, y),
                        Some(expected),
                        "weight={weight} x={x} y={y}"
                    );
                }
            }
            // Most strikes do not have .notdef; retain a real outline and
            // metric for a mapped character not covered by this strike.
            let missing = (33..=0xfffd)
                .find_map(|u| {
                    let index = face.glyph_index(u);
                    (index > 0 && strike.glyph_at(index).is_err()).then_some((u, index))
                })
                .unwrap();
            assert_eq!(
                font.extent(&[missing.0 as u16], selection).unwrap().width,
                rounded(
                    i64::from(face.advance(missing.1)) * 11,
                    i64::from(face.metrics().units_per_em)
                ) as i32
            );
        }
        let alphabet =
            deados_abi::ascii_wide::<52>("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz");
        let metrics = font.extent(&alphabet, Font::gui_selection()).unwrap();
        assert_eq!(((metrics.width / 26 + 1) / 2, metrics.height), (6, 13));
    }
    #[test]
    fn selected_physical_faces_change_the_actual_glyph_pixels() {
        let mut scratch = [0; 8192];
        let mut font = Font::from_files(files(), &mut scratch).unwrap();
        let mut images = [[255u8; 128 * 40 * 4]; 4];
        for (index, (name, weight)) in [
            ("Selawik", 400),
            ("Selawik", 700),
            ("Tahoma", 400),
            ("System", 700),
        ]
        .into_iter()
        .enumerate()
        {
            let selection = font.resolve(&logical(name, -18, weight)).unwrap();
            let mut surface = Surface::new(&mut images[index], 128, 40, 128 * 4).unwrap();
            font.draw_selected(
                &mut surface,
                &deados_abi::ascii_wide::<7>("Welcome"),
                0,
                0,
                selection,
                0,
            );
            assert!(images[index].iter().any(|b| *b == 0));
        }
        assert_ne!(images[0], images[1]);
        assert_ne!(images[0], images[2]);
        assert_ne!(images[0], images[3]);
        assert!(
            images[3].iter().all(|byte| matches!(*byte, 0 | 255)),
            "System uses actual monochrome glyph ink"
        );
        let alphabet =
            deados_abi::ascii_wide::<52>("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz");
        let extent = font.extent(&alphabet, Font::system_selection()).unwrap();
        assert_eq!((extent.width, extent.height), (429, 16));
    }
}
