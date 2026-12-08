#![no_std]
extern crate alloc;
use alloc::{string::String, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnding {
    CrLf,
    Lf,
    Cr,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidText,
    TooLarge,
}

pub const MAX_UNITS: usize = 131072;

pub struct Document {
    pub text: Vec<u16>,
    pub encoding: Encoding,
    pub ending: LineEnding,
}

impl Document {
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let (encoding, units) =
            if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
                let encoding = if bytes[0] == 0xff {
                    Encoding::Utf16Le
                } else {
                    Encoding::Utf16Be
                };
                if bytes.len() % 2 != 0 {
                    return Err(Error::InvalidText);
                }
                let units: Vec<_> = bytes[2..]
                    .chunks_exact(2)
                    .map(|pair| {
                        if encoding == Encoding::Utf16Le {
                            u16::from_le_bytes([pair[0], pair[1]])
                        } else {
                            u16::from_be_bytes([pair[0], pair[1]])
                        }
                    })
                    .collect();
                String::from_utf16(&units).map_err(|_| Error::InvalidText)?;
                (encoding, units)
            } else {
                let (encoding, body) = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
                    (Encoding::Utf8Bom, &bytes[3..])
                } else {
                    (Encoding::Utf8, bytes)
                };
                let text = core::str::from_utf8(body).map_err(|_| Error::InvalidText)?;
                (encoding, text.encode_utf16().collect())
            };
        if units.contains(&0) {
            return Err(Error::InvalidText);
        }
        let mut text = Vec::with_capacity(units.len());
        let mut it = units.iter().copied().peekable();
        let mut ending = None;
        while let Some(unit) = it.next() {
            if matches!(unit, 13 | 10) {
                let style = if unit == 13 && it.peek() == Some(&10) {
                    it.next();
                    LineEnding::CrLf
                } else if unit == 13 {
                    LineEnding::Cr
                } else {
                    LineEnding::Lf
                };
                if ending.is_none() {
                    ending = Some(style);
                }
                text.extend_from_slice(&[13, 10]);
            } else {
                text.push(unit);
            }
            if text.len() > MAX_UNITS {
                return Err(Error::TooLarge);
            }
        }
        Ok(Self {
            text,
            encoding,
            ending: ending.unwrap_or(LineEnding::CrLf),
        })
    }

    pub fn encode(text: &[u16], encoding: Encoding, ending: LineEnding) -> Result<Vec<u8>, Error> {
        if text.contains(&0) || text.len() > MAX_UNITS {
            return Err(Error::InvalidText);
        }
        let mut units = Vec::new();
        let mut it = text.iter().copied().peekable();
        while let Some(unit) = it.next() {
            if matches!(unit, 10 | 13) {
                if unit == 13 && it.peek() == Some(&10) {
                    it.next();
                }
                units.extend_from_slice(match ending {
                    LineEnding::CrLf => &[13, 10],
                    LineEnding::Lf => &[10],
                    LineEnding::Cr => &[13],
                });
            } else {
                units.push(unit);
            }
        }
        let text = String::from_utf16(&units).map_err(|_| Error::InvalidText)?;
        let mut bytes = Vec::new();
        match encoding {
            Encoding::Utf8 | Encoding::Utf8Bom => {
                if encoding == Encoding::Utf8Bom {
                    bytes.extend_from_slice(&[0xef, 0xbb, 0xbf]);
                }
                bytes.extend_from_slice(text.as_bytes());
            }
            Encoding::Utf16Le | Encoding::Utf16Be => {
                bytes.extend_from_slice(if encoding == Encoding::Utf16Le {
                    &[0xff, 0xfe]
                } else {
                    &[0xfe, 0xff]
                });
                for unit in units {
                    let pair = if encoding == Encoding::Utf16Le {
                        unit.to_le_bytes()
                    } else {
                        unit.to_be_bytes()
                    };
                    bytes.extend_from_slice(&pair);
                }
            }
        }
        Ok(bytes)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodings_and_line_endings_roundtrip() {
        let units: Vec<_> = "Unicode \u{1f600}\r\nsecond\r\n".encode_utf16().collect();
        for encoding in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
        ] {
            for ending in [LineEnding::Lf, LineEnding::CrLf, LineEnding::Cr] {
                let bytes = Document::encode(&units, encoding, ending).unwrap();
                let doc = Document::decode(&bytes).unwrap();
                assert_eq!(doc.text, units);
                assert_eq!(doc.encoding, encoding);
                assert_eq!(doc.ending, ending);
            }
        }
    }
    #[test]
    fn rejects_invalid_input() {
        assert_eq!(
            Document::decode(&[0xff, 0xfe, 0]).err(),
            Some(Error::InvalidText)
        );
        assert_eq!(Document::decode(b"abc\0").err(), Some(Error::InvalidText));
        assert_eq!(
            Document::decode(&[0xc0, 0xaf]).err(),
            Some(Error::InvalidText)
        );
        assert_eq!(
            Document::decode(&alloc::vec![b'a';MAX_UNITS+1]).err(),
            Some(Error::TooLarge)
        );
    }
}
