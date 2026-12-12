//! Logical fonts resolve against retained files and boot registry substitutions.
use deados_abi::LogicalFont;
use deados_truetype::{BitmapFace, Error, Face};
pub(super) const SYSTEM: u32 = (7 << 16) | 16;
pub(super) const FACES: [(&str, u16, u16); 7] = [
    ("Selawik", 400, 400),
    ("Selawik", 700, 700),
    ("Selawik Light", 300, 300),
    ("Selawik Semilight", 350, 300),
    ("Selawik Semibold", 600, 600),
    ("Tahoma", 400, 400),
    ("Tahoma", 700, 700),
];
#[derive(Clone, Copy)]
struct Substitution {
    from: [u16; 32],
    to: [u16; 32],
}
pub(super) struct Catalog<'a> {
    faces: [Option<Face<'a>>; 7],
    system: Option<BitmapFace<'a>>,
    classic: [[Option<BitmapFace<'a>>; 9]; 2],
    substitutes: [Option<Substitution>; 16],
}
fn counted(name: &[u16]) -> &[u16] {
    &name[..name.iter().position(|u| *u == 0).unwrap_or(name.len())]
}
fn same(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a == b || (*a <= 127 && *b <= 127 && (*a as u8).eq_ignore_ascii_case(&(*b as u8)))
        })
}
fn named(a: &[u16], b: &str) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.bytes())
            .all(|(a, b)| *a <= 127 && (*a as u8).eq_ignore_ascii_case(&b))
}
impl<'a> Catalog<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        let mut faces = [None; 7];
        faces[0] = Some(Face::parse(bytes)?);
        Ok(Self {
            faces,
            system: None,
            classic: [[None; 9]; 2],
            substitutes: [None; 16],
        })
    }
    pub fn from_files(files: [&'a [u8]; 8]) -> Result<Self, Error> {
        let mut catalog = Self::new(files[0])?;
        for (index, bytes) in files.into_iter().take(7).enumerate() {
            let face = Face::parse(bytes)?;
            let mut expected = [0; 32];
            for (unit, byte) in expected.iter_mut().zip(FACES[index].0.bytes()) {
                *unit = byte as u16;
            }
            if !face
                .family_name()
                .is_some_and(|name| name.matches(&expected))
                || face.metrics().weight != FACES[index].2
            {
                return Err(Error::Format);
            }
            catalog.faces[index] = Some(face);
        }
        let system = BitmapFace::parse(files[7], 16)?;
        if system.cell_height() != 16
            || system.ascent() != 13
            || system.face().metrics().weight != 700
            || !system
                .face()
                .family_name()
                .is_some_and(|name| name.matches(&[83, 121, 115, 116, 101, 109]))
        {
            return Err(Error::Format);
        }
        // The shipped ReactOS Tahoma files already contain real one-bit
        // small-size strikes. Retain their original per-glyph ink and advance.
        // They are partial strikes; other glyphs/sizes remain outline-backed.
        for (style, range) in [(0, 8..=16), (1, 9..=13)] {
            for ppem in range {
                catalog.classic[style][ppem - 8] =
                    Some(BitmapFace::parse(files[5 + style], ppem as u8)?);
            }
        }
        system.glyph_at(0)?;
        catalog.system = Some(system);
        Ok(catalog)
    }
    pub fn substitute(&mut self, from: &[u16], to: &[u16]) -> Result<(), Error> {
        if from.is_empty()
            || to.is_empty()
            || from.len() > 31
            || to.len() > 31
            || from.contains(&0)
            || to.contains(&0)
        {
            return Err(Error::Format);
        }
        if self
            .substitutes
            .iter()
            .flatten()
            .any(|row| same(counted(&row.from), from))
        {
            return Err(Error::Format);
        }
        let row = self
            .substitutes
            .iter_mut()
            .find(|row| row.is_none())
            .ok_or(Error::Capacity)?;
        let mut substitution = Substitution {
            from: [0; 32],
            to: [0; 32],
        };
        substitution.from[..from.len()].copy_from_slice(from);
        substitution.to[..to.len()].copy_from_slice(to);
        *row = Some(substitution);
        Ok(())
    }
    /// A selection packs the private face index and admitted pixels per em.
    pub fn resolve(&self, logical: &LogicalFont) -> Result<u32, Error> {
        if logical.width != 0
            || logical.escapement != 0
            || logical.orientation != 0
            || logical.italic != 0
            || logical.underline != 0
            || logical.strikeout != 0
            || !matches!(logical.charset, 0 | 1)
            || logical.output_precision != 0
            || logical.clip_precision != 0
            || logical.quality != 0
            || logical.pitch_family != 0
            || !(0..=1000).contains(&logical.weight)
        {
            return Err(Error::Format);
        }
        let mut requested = logical.face;
        let mut hops = 0;
        loop {
            let Some(row) = self
                .substitutes
                .iter()
                .flatten()
                .find(|row| same(counted(&requested), counted(&row.from)))
            else {
                break;
            };
            hops += 1;
            if hops > self.substitutes.len() {
                return Err(Error::Format);
            }
            requested = row.to;
        }
        let name = counted(&requested);
        // Retain the original unscaled System fallback for unnamed or absent
        // families; known outline families keep their own actual files.
        if !FACES.iter().any(|row| named(name, row.0)) {
            if self.system.is_none() || logical.height.unsigned_abs() > 1024 {
                return Err(Error::Format);
            }
            return Ok(SYSTEM);
        }
        let weight = if logical.weight == 0 {
            400
        } else {
            logical.weight as u32
        };
        let family = u8::from(named(name, "Tahoma"));
        let style = FACES
            .iter()
            .enumerate()
            .find(|(i, row)| matches!(*i, 2..=4) && named(name, row.0))
            .map(|(i, _)| i);
        let file = if let Some(index) = style {
            index
        } else {
            (0..7)
                .filter(|index| self.faces[*index].is_some() && u8::from(*index >= 5) == family)
                .min_by_key(|index| u32::from(FACES[*index].1).abs_diff(weight))
                .ok_or(Error::Format)?
        };
        let face = self.faces[file].ok_or(Error::Format)?;
        let metrics = face.metrics();
        let units = i64::from(metrics.units_per_em);
        let cell = i64::from(metrics.win_ascent) + i64::from(metrics.win_descent);
        if cell == 0 {
            return Err(Error::Format);
        }
        let height = i64::from(logical.height);
        let pixels = if height == 0 {
            16
        } else if height < 0 {
            -height
        } else {
            (height * units + cell / 2) / cell
        };
        if !(1..=48).contains(&pixels) {
            return Err(Error::Capacity);
        }
        Ok(((file as u32) << 16) | pixels as u32)
    }
    pub fn face(&self, selection: u32) -> Option<Face<'a>> {
        self.faces
            .get((selection >> 16) as usize)
            .copied()
            .flatten()
    }
    pub fn classic(&self, selection: u32) -> Option<BitmapFace<'a>> {
        let style = (selection >> 16).checked_sub(5)? as usize;
        let ppem = (selection & 0xffff).checked_sub(8)? as usize;
        self.classic.get(style)?.get(ppem).copied().flatten()
    }
    pub fn bitmap(&self, selection: u32) -> Option<BitmapFace<'a>> {
        if selection == SYSTEM {
            self.system
        } else {
            None
        }
    }
}
#[cfg(test)]
pub(in crate::win32k) fn files() -> [&'static [u8]; 8] {
    [
        include_bytes!("../../../../fonts/selawik/selawk.ttf"),
        include_bytes!("../../../../fonts/selawik/selawkb.ttf"),
        include_bytes!("../../../../fonts/selawik/selawkl.ttf"),
        include_bytes!("../../../../fonts/selawik/selawksl.ttf"),
        include_bytes!("../../../../fonts/selawik/selawksb.ttf"),
        include_bytes!("../../../../fonts/reactos-tahoma/tahoma.ttf"),
        include_bytes!("../../../../fonts/reactos-tahoma/tahomabd.ttf"),
        include_bytes!("../../../../fonts/wine-system/system.ttf"),
    ]
}
#[cfg(test)]
pub(super) fn logical(name: &str, height: i32, weight: i32) -> LogicalFont {
    let mut logical = LogicalFont {
        height,
        weight,
        ..LogicalFont::default()
    };
    for (unit, byte) in logical.face.iter_mut().zip(name.bytes()) {
        *unit = byte as u16;
    }
    logical
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_faces_weights_substitutions_height_and_cycle_refusal() {
        let mut catalog = Catalog::from_files(files()).unwrap();
        catalog
            .substitute(
                &deados_abi::ascii_wide::<8>("Segoe UI"),
                &deados_abi::ascii_wide::<7>("Selawik"),
            )
            .unwrap();
        catalog
            .substitute(
                &deados_abi::ascii_wide::<12>("MS Shell Dlg"),
                &deados_abi::ascii_wide::<6>("Tahoma"),
            )
            .unwrap();
        for (name, weight, expected) in [
            ("segoe ui", 0, 0),
            ("Selawik", 300, 2),
            ("Selawik", 350, 3),
            ("Selawik", 600, 4),
            ("Selawik", 700, 1),
            ("MS Shell Dlg", 400, 5),
            ("Tahoma", 700, 6),
        ] {
            assert_eq!(
                catalog.resolve(&logical(name, -16, weight)).unwrap(),
                (expected << 16) | 16
            );
        }
        assert!(catalog.resolve(&logical("Selawik", 16, 400)).unwrap() < 16);
        assert_eq!(
            catalog.resolve(&logical("System", 16, 700)).unwrap(),
            SYSTEM
        );
        assert_eq!(
            catalog.resolve(&logical("Absent face", -12, 400)).unwrap(),
            SYSTEM
        );
        let mut bad = logical("Selawik", -16, 400);
        bad.italic = 1;
        assert!(catalog.resolve(&bad).is_err());
        catalog.substitute(&[65], &[66]).unwrap();
        catalog.substitute(&[66], &[65]).unwrap();
        assert!(catalog.resolve(&logical("A", -16, 400)).is_err());
    }
}
