//! RC Config v1 data layout, specified from original resource inputs produced
//! by the public Windows SDK MUIRCT tool and its human-readable metadata dump.
//! This is resource data parsing, not an implementation-code translation.
use super::{Error, Name};
#[derive(Clone, Copy)]
pub struct Config<'a> {
    bytes: &'a [u8],
}
fn word(bytes: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(
        bytes
            .get(at..at + 4)
            .ok_or(Error::Malformed)?
            .try_into()
            .map_err(|_| Error::Malformed)?,
    ))
}
impl<'a> Config<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < 0x88 || word(bytes, 0)? != 0xfecdfecd || word(bytes, 8)? != 0x10000 {
            return Err(Error::Malformed);
        }
        let length = word(bytes, 4)? as usize;
        let bytes = bytes
            .get(..length)
            .filter(|b| b.len() >= 0x88)
            .ok_or(Error::Malformed)?;
        let result = Self { bytes };
        if !matches!(word(bytes, 16)? & 3, 1 | 2) {
            return Err(Error::Malformed);
        }
        for (pair, alignment) in [(84, 2), (92, 4), (100, 2), (108, 4), (116, 2), (124, 2)] {
            let data = result.range(pair)?;
            if data.len() % alignment != 0 {
                return Err(Error::Malformed);
            }
            if alignment == 2 && !data.is_empty() && data.get(data.len() - 2..) != Some(&[0, 0]) {
                return Err(Error::Malformed);
            }
        }
        Ok(result)
    }
    fn range(self, at: usize) -> Result<&'a [u8], Error> {
        let start = word(self.bytes, at)? as usize;
        let length = word(self.bytes, at + 4)? as usize;
        if length == 0 {
            return Ok(&[]);
        }
        if start < 0x88 {
            return Err(Error::Malformed);
        }
        self.bytes
            .get(start..start.checked_add(length).ok_or(Error::Malformed)?)
            .ok_or(Error::Malformed)
    }
    pub fn is_main(self) -> bool {
        word(self.bytes, 16).is_ok_and(|v| v & 3 == 1)
    }
    pub fn internal_fallback(self) -> bool {
        word(self.bytes, 24) == Ok(1)
    }
    pub fn association(self) -> &'a [u8] {
        &self.bytes[44..60]
    }
    pub fn matches_language(self, language: &[u16]) -> bool {
        let Ok(data) = self.range(116) else {
            return false;
        };
        if data.len() < 2 || data.len() / 2 != language.len() + 1 {
            return false;
        }
        data.chunks_exact(2)
            .take(language.len())
            .zip(language)
            .all(|(a, b)| {
                let a = u16::from_le_bytes([a[0], a[1]]);
                a == *b || a <= 127 && *b <= 127 && (a as u8).eq_ignore_ascii_case(&(*b as u8))
            })
    }
    pub fn redirects(self, kind: Name<'_>) -> bool {
        match kind {
            Name::Id(id) => self.range(108).is_ok_and(|data| {
                data.chunks_exact(4)
                    .any(|v| u32::from_le_bytes(v.try_into().unwrap()) == id)
            }),
            Name::Text(text) | Name::Uppercase(text) => {
                // The loader's RC Config resource always belongs to its own
                // module, even when the SDK lists MUI among localized names.
                if text.len() == 3
                    && text.iter().zip([77u16, 85, 73]).all(|(a, b)| {
                        *a == b || *a <= 127 && (*a as u8).to_ascii_uppercase() == b as u8
                    })
                {
                    return false;
                }
                let Ok(data) = self.range(100) else {
                    return false;
                };
                let mut start = 0;
                for at in (0..data.len()).step_by(2) {
                    if data[at..at + 2] == [0, 0] {
                        if at == start {
                            return false;
                        }
                        if (at - start) / 2 == text.len()
                            && data[start..at].chunks_exact(2).zip(text).all(|(a, b)| {
                                let a = u16::from_le_bytes([a[0], a[1]]);
                                a == *b
                                    || a <= 127
                                        && *b <= 127
                                        && (a as u8).eq_ignore_ascii_case(&(*b as u8))
                            })
                        {
                            return true;
                        }
                        start = at + 2;
                    }
                }
                false
            }
        }
    }
}
#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    fn put(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn fixture() -> std::vec::Vec<u8> {
        let mut b = std::vec![0u8;0xb0];
        put(&mut b, 0, 0xfecdfecd);
        put(&mut b, 4, 0xb0);
        put(&mut b, 8, 0x10000);
        put(&mut b, 16, 0x21);
        put(&mut b, 100, 0x90);
        put(&mut b, 104, 8);
        put(&mut b, 108, 0x88);
        put(&mut b, 112, 8);
        put(&mut b, 0x88, 4);
        put(&mut b, 0x8c, 6);
        b[0x90..0x98].copy_from_slice(&[70, 0, 79, 0, 79, 0, 0, 0]);
        put(&mut b, 116, 0xa0);
        put(&mut b, 120, 12);
        b[0xa0..0xac].copy_from_slice(&[101, 0, 110, 0, 45, 0, 85, 0, 83, 0, 0, 0]);
        b
    }
    #[test]
    fn resource_selection_uses_declared_types_and_exact_language_tag() {
        let b = fixture();
        let c = Config::parse(&b).unwrap();
        assert!(c.is_main() && c.redirects(Name::Id(4)) && c.redirects(Name::Id(6)));
        assert!(!c.redirects(Name::Id(5)));
        assert!(c.redirects(Name::Uppercase(&[102, 111, 111])));
        assert!(c.matches_language(&[101, 110, 45, 117, 115]));
        assert!(!c.matches_language(&[102, 114, 45, 70, 82]));
    }
    #[test]
    fn truncated_and_overlapping_mui_metadata_is_not_interpreted() {
        let b = fixture();
        for n in 0..b.len() {
            assert!(Config::parse(&b[..n]).is_err());
        }
        for (at, value) in [
            (8, 0x20000),
            (100, 0xfffffff0),
            (104, 7),
            (108, 16),
            (112, 0xffffffff),
        ] {
            let mut bad = b.clone();
            put(&mut bad, at, value);
            assert!(Config::parse(&bad).is_err());
        }
    }
}
