//! Code page conversion for Windows-1252, OEM 437 and UTF-8.
//!
//! Contract: Microsoft `MultiByteToWideChar` and `WideCharToMultiByte`
//! documentation. Mapping data and the behavior the documentation leaves
//! open follow black-box results from Windows 11 24H2 build 26100 for PE32
//! under WOW64 and PE32+.

mod tables;
#[cfg(test)]
mod tests;

use crate::ctype::is_composable_mark as is_mark;
use tables::{
    COMPOSE, CP437_DECODE, CP437_ENCODE, CP437_GLYPHS, CP1252_DECODE, CP1252_ENCODE, DECOMPOSE,
};

pub const MB_PRECOMPOSED: u32 = 0x1;
pub const MB_COMPOSITE: u32 = 0x2;
pub const MB_USEGLYPHCHARS: u32 = 0x4;
pub const MB_ERR_INVALID_CHARS: u32 = 0x8;
pub const WC_DISCARDNS: u32 = 0x10;
pub const WC_SEPCHARS: u32 = 0x20;
pub const WC_DEFAULTCHAR: u32 = 0x40;
pub const WC_ERR_INVALID_CHARS: u32 = 0x80;
pub const WC_COMPOSITECHECK: u32 = 0x200;
pub const WC_NO_BEST_FIT_CHARS: u32 = 0x400;

const REPLACEMENT: u16 = 0xfffd;

/// Conversion failures, reported through the matching Win32 error codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidFlags,
    NoUnicodeTranslation,
    InsufficientBuffer,
}

impl Error {
    pub const fn code(self) -> u32 {
        match self {
            Self::InvalidFlags => 1004,
            Self::NoUnicodeTranslation => 1113,
            Self::InsufficientBuffer => 122,
        }
    }
}

/// A single-byte code page in which every byte has a mapping.
pub struct SingleByte {
    id: u32,
    decode: &'static [u16; 256],
    glyphs: &'static [u16; 256],
    /// Units from U+0080 upward with an exact or best-fit byte, sorted.
    encode: &'static [(u16, u8)],
}

pub static WINDOWS_1252: SingleByte = SingleByte {
    id: 1252,
    decode: &CP1252_DECODE,
    glyphs: &CP1252_DECODE,
    encode: &CP1252_ENCODE,
};

pub static OEM_437: SingleByte = SingleByte {
    id: 437,
    decode: &CP437_DECODE,
    glyphs: &CP437_GLYPHS,
    encode: &CP437_ENCODE,
};

impl SingleByte {
    pub fn decode(&self, byte: u8) -> u16 {
        self.decode[usize::from(byte)]
    }

    /// The display character for an OEM cell, including the graphic
    /// representations of control bytes under MB_USEGLYPHCHARS.
    pub fn decode_glyph(&self, byte: u8) -> u16 {
        self.glyphs[usize::from(byte)]
    }

    /// The byte that decodes to `unit`, without best-fit substitution.
    pub fn encode_exact(&self, unit: u16) -> Option<u8> {
        self.encode(unit, false)
    }

    fn encode(&self, unit: u16, best_fit: bool) -> Option<u8> {
        // Both tables decode ASCII bytes to the same units.
        if unit < 0x80 {
            return Some(unit as u8);
        }
        let index = self
            .encode
            .binary_search_by_key(&unit, |&(key, _)| key)
            .ok()?;
        let byte = self.encode[index].1;
        (best_fit || self.decode(byte) == unit).then_some(byte)
    }
}

#[derive(Clone, Copy)]
pub enum Page {
    Single(&'static SingleByte),
    Utf8,
}

impl Page {
    /// Resolves an installed code page identifier. `CP_ACP`, `CP_OEMCP` and
    /// `CP_THREAD_ACP` are locale state and must be resolved by the caller.
    pub fn from_id(id: u32) -> Option<Self> {
        match id {
            1252 => Some(Self::Single(&WINDOWS_1252)),
            437 => Some(Self::Single(&OEM_437)),
            65001 => Some(Self::Utf8),
            _ => None,
        }
    }

    pub fn id(self) -> u32 {
        match self {
            Self::Single(page) => page.id,
            Self::Utf8 => 65001,
        }
    }
}

/// Text a conversion reads one element at a time. Windows converts between
/// overlapping buffers as a forward stream: each element is read after every
/// earlier result has been written.
pub trait Source<T> {
    fn len(&self) -> usize;
    fn at(&self, index: usize) -> T;
}

/// Storage a conversion writes as it goes.
pub trait Target<T> {
    fn capacity(&self) -> usize;
    fn put(&mut self, index: usize, value: T);
}

impl<T: Copy> Source<T> for [T] {
    fn len(&self) -> usize {
        <[T]>::len(self)
    }
    fn at(&self, index: usize) -> T {
        self[index]
    }
}

impl<T: Copy> Target<T> for [T] {
    fn capacity(&self) -> usize {
        <[T]>::len(self)
    }
    fn put(&mut self, index: usize, value: T) {
        self[index] = value;
    }
}

/// Measures the output without storing it; counts must fit the `int`
/// results of the conversion functions.
pub struct Count;

impl<T> Target<T> for Count {
    fn capacity(&self) -> usize {
        i32::MAX as usize
    }
    fn put(&mut self, _: usize, _: T) {}
}

fn element<T, S: Source<T> + ?Sized>(input: &S, index: usize) -> Option<T> {
    (index < input.len()).then(|| input.at(index))
}

struct Output<'a, O: ?Sized> {
    target: &'a mut O,
    length: usize,
}

impl<'a, O: ?Sized> Output<'a, O> {
    fn new(target: &'a mut O) -> Self {
        Self { target, length: 0 }
    }

    fn push<T: Copy>(&mut self, value: T) -> Result<(), Error>
    where
        O: Target<T>,
    {
        self.push_all(&[value])
    }

    /// Writes a whole sequence or nothing, as UTF-8 output does on Windows.
    fn push_all<T: Copy>(&mut self, values: &[T]) -> Result<(), Error>
    where
        O: Target<T>,
    {
        let end = self.length + values.len();
        if end > self.target.capacity() {
            return Err(Error::InsufficientBuffer);
        }
        for (offset, &value) in values.iter().enumerate() {
            self.target.put(self.length + offset, value);
        }
        self.length = end;
        Ok(())
    }
}

/// `MultiByteToWideChar` after parameter validation. With [`Count`] the
/// result is the required number of UTF-16 units. A short buffer keeps the
/// units that fit.
pub fn to_wide<S: Source<u8> + ?Sized, O: Target<u16> + ?Sized>(
    page: Page,
    flags: u32,
    input: &S,
    output: &mut O,
) -> Result<usize, Error> {
    let mut output = Output::new(output);
    match page {
        Page::Single(page) => {
            if flags & !0xf != 0 || flags & (MB_PRECOMPOSED | MB_COMPOSITE) == 0x3 {
                return Err(Error::InvalidFlags);
            }
            let glyphs = flags & MB_USEGLYPHCHARS != 0;
            for index in 0..input.len() {
                let byte = input.at(index);
                let unit = page.decode(byte);
                let glyph = page.decode_glyph(byte);
                if glyphs && glyph != unit {
                    output.push(glyph)?;
                } else if flags & MB_COMPOSITE != 0 {
                    decompose(unit, &mut output)?;
                } else {
                    output.push(unit)?;
                }
            }
        }
        Page::Utf8 => {
            if flags & !0xf != 0 {
                return Err(Error::InvalidFlags);
            }
            if utf8_to_wide(input, &mut output)? && flags & MB_ERR_INVALID_CHARS != 0 {
                return Err(Error::NoUnicodeTranslation);
            }
        }
    }
    Ok(output.length)
}

/// One step of canonical decomposition. The base may itself be composed.
pub fn decomposition(unit: u16) -> Option<(u16, u16)> {
    DECOMPOSE.binary_search_by_key(&unit, |v| v.0).ok().map(|i| (DECOMPOSE[i].1, DECOMPOSE[i].2))
}

fn decompose<O: Target<u16> + ?Sized>(unit: u16, output: &mut Output<O>) -> Result<(), Error> {
    if let Some((base, mark)) = decomposition(unit) {
        decompose(base, output)?;
        output.push(mark)
    } else {
        output.push(unit)
    }
}

/// Decodes UTF-8 and reports whether any input was replaced. A lead byte
/// with a continuation byte outside its well-formed range is replaced
/// together with that byte; a truncated well-formed prefix becomes one
/// replacement; every other ill-formed byte is replaced alone.
fn utf8_to_wide<S: Source<u8> + ?Sized, O: Target<u16> + ?Sized>(
    input: &S,
    output: &mut Output<O>,
) -> Result<bool, Error> {
    let continuation = |index| element(input, index).filter(|byte| byte & 0xc0 == 0x80);
    let mut invalid = false;
    let mut index = 0;
    while let Some(lead) = element(input, index) {
        if lead < 0x80 {
            output.push(u16::from(lead))?;
            index += 1;
            continue;
        }
        let (length, low, high, bits) = match lead {
            0xc2..=0xdf => (2, 0x80, 0xbf, lead & 0x1f),
            0xe0 => (3, 0xa0, 0xbf, 0),
            0xe1..=0xec | 0xee..=0xef => (3, 0x80, 0xbf, lead & 0xf),
            0xed => (3, 0x80, 0x9f, 0xd),
            0xf0 => (4, 0x90, 0xbf, 0),
            0xf1..=0xf3 => (4, 0x80, 0xbf, lead & 0x7),
            0xf4 => (4, 0x80, 0x8f, 0x4),
            _ => (0, 0, 0, 0),
        };
        let consumed = match continuation(index + 1) {
            _ if length == 0 => Err(1),
            None => Err(1),
            Some(second) if !(low..=high).contains(&second) => Err(2),
            Some(second) => {
                let mut value = u32::from(bits) << 6 | u32::from(second & 0x3f);
                let mut end = index + 2;
                while end < index + length {
                    match continuation(end) {
                        Some(byte) => value = value << 6 | u32::from(byte & 0x3f),
                        None => break,
                    }
                    end += 1;
                }
                if end == index + length {
                    Ok((value, length))
                } else {
                    Err(end - index)
                }
            }
        };
        match consumed {
            Ok((value, length)) => {
                if let Ok(unit) = u16::try_from(value) {
                    output.push(unit)?;
                } else {
                    let value = value - 0x10000;
                    output.push(0xd800 | (value >> 10) as u16)?;
                    output.push(0xdc00 | (value & 0x3ff) as u16)?;
                }
                index += length;
            }
            Err(length) => {
                output.push(REPLACEMENT)?;
                invalid = true;
                index += length;
            }
        }
    }
    Ok(invalid)
}

/// The result of `WideCharToMultiByte` and the value it stores through
/// `lpUsedDefaultChar`, when it stores one.
pub struct Encoded {
    pub result: Result<usize, Error>,
    pub used_default: Option<bool>,
}

/// `WideCharToMultiByte` after parameter validation. `default` is the first
/// byte of `lpDefaultChar` and applies to single-byte code pages only. With
/// [`Count`] the result is the required number of bytes. A short buffer keeps
/// the bytes that fit; UTF-8 keeps whole sequences only.
pub fn to_multibyte<S: Source<u16> + ?Sized, O: Target<u8> + ?Sized>(
    page: Page,
    flags: u32,
    input: &S,
    output: &mut O,
    default: Option<u8>,
) -> Encoded {
    let mut output = Output::new(output);
    match page {
        Page::Single(page) => {
            let options = WC_DISCARDNS | WC_SEPCHARS | WC_DEFAULTCHAR;
            if flags & !(options | WC_COMPOSITECHECK | WC_NO_BEST_FIT_CHARS) != 0
                || flags & options != 0 && flags & WC_COMPOSITECHECK == 0
            {
                return Encoded {
                    result: Err(Error::InvalidFlags),
                    used_default: None,
                };
            }
            let mut encoder = SingleByteEncoder {
                page,
                best_fit: flags & WC_NO_BEST_FIT_CHARS == 0,
                default: default.unwrap_or(b'?'),
                used: false,
                output,
            };
            let result = if flags & WC_COMPOSITECHECK == 0 {
                (0..input.len()).try_for_each(|index| encoder.unit(input.at(index)))
            } else {
                encoder.composite(flags, input)
            };
            // Single-byte conversions store the flag even when the buffer is short.
            Encoded {
                result: result.map(|()| encoder.output.length),
                used_default: Some(encoder.used),
            }
        }
        Page::Utf8 => {
            let allowed = WC_DISCARDNS
                | WC_SEPCHARS
                | WC_DEFAULTCHAR
                | WC_ERR_INVALID_CHARS
                | WC_COMPOSITECHECK
                | WC_NO_BEST_FIT_CHARS;
            if flags & !allowed != 0 {
                return Encoded {
                    result: Err(Error::InvalidFlags),
                    used_default: None,
                };
            }
            match wide_to_utf8(input, &mut output) {
                Err(error) => Encoded {
                    result: Err(error),
                    used_default: None,
                },
                Ok(invalid) => Encoded {
                    result: if invalid && flags & WC_ERR_INVALID_CHARS != 0 {
                        Err(Error::NoUnicodeTranslation)
                    } else {
                        Ok(output.length)
                    },
                    used_default: Some(invalid),
                },
            }
        }
    }
}

/// Encodes UTF-16 as UTF-8 and reports whether a lone surrogate was replaced.
fn wide_to_utf8<S: Source<u16> + ?Sized, O: Target<u8> + ?Sized>(
    input: &S,
    output: &mut Output<O>,
) -> Result<bool, Error> {
    let mut invalid = false;
    for result in char::decode_utf16((0..input.len()).map(|index| input.at(index))) {
        let value = result.unwrap_or_else(|_| {
            invalid = true;
            char::REPLACEMENT_CHARACTER
        });
        output.push_all(value.encode_utf8(&mut [0; 4]).as_bytes())?;
    }
    Ok(invalid)
}

struct SingleByteEncoder<'a, O: ?Sized> {
    page: &'static SingleByte,
    best_fit: bool,
    default: u8,
    used: bool,
    output: Output<'a, O>,
}

impl<O: Target<u8> + ?Sized> SingleByteEncoder<'_, O> {
    fn unit(&mut self, unit: u16) -> Result<(), Error> {
        let byte = match self.page.encode(unit, self.best_fit) {
            Some(byte) => byte,
            None => self.substitute(),
        };
        self.output.push(byte)
    }

    fn substitute(&mut self) -> u8 {
        self.used = true;
        self.default
    }

    /// `WC_COMPOSITECHECK`: a unit and the marks after it form a cluster. Only
    /// the first mark can compose with the unit; a composed result does not
    /// compose again. `WC_DISCARDNS` drops the other marks, `WC_DEFAULTCHAR`
    /// replaces a cluster that did not reduce to one unit with one default
    /// byte, and otherwise each remaining unit is converted separately.
    fn composite<S: Source<u16> + ?Sized>(&mut self, flags: u32, input: &S) -> Result<(), Error> {
        let mut index = 0;
        while let Some(base) = element(input, index) {
            let mut end = index + 1;
            while element(input, end).is_some_and(is_mark) {
                end += 1;
            }
            let marks = end - index - 1;
            // Only the first cluster can start with a mark.
            let leading_mark = is_mark(base);
            let composed = match marks {
                0 => None,
                _ if leading_mark => None,
                _ => compose(base, input.at(index + 1)),
            };
            if flags & WC_DISCARDNS != 0 {
                match composed {
                    Some(unit) => self.unit(unit)?,
                    None if !leading_mark => self.unit(base)?,
                    None => {}
                }
            } else if flags & WC_DEFAULTCHAR != 0 {
                match composed {
                    _ if marks == 0 && !leading_mark => self.unit(base)?,
                    Some(unit) if marks == 1 => self.unit(unit)?,
                    _ => {
                        let byte = self.substitute();
                        self.output.push(byte)?;
                    }
                }
            } else {
                let rest = match composed {
                    Some(unit) => {
                        self.unit(unit)?;
                        index + 2
                    }
                    None => {
                        self.unit(base)?;
                        index + 1
                    }
                };
                for mark in rest..end {
                    self.unit(input.at(mark))?;
                }
            }
            index = end;
        }
        Ok(())
    }
}

/// Canonical pair from the installed composition table.
pub fn compose(base: u16, mark: u16) -> Option<u16> {
    COMPOSE
        .binary_search_by_key(&(base, mark), |&(base, mark, _)| (base, mark))
        .ok()
        .map(|index| COMPOSE[index].2)
}
