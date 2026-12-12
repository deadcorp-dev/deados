//! Word and string sorting for the installed Latin collation profile.

use super::{Locale, codepage::decode_byte};
use crate::SetLastError;
use core::{cmp::Ordering, iter::Peekable};

const IGNORE_CASE: u32 = 0x1;
const IGNORE_NONSPACE: u32 = 0x2;
const IGNORE_SYMBOLS: u32 = 0x4;
const DIGITS_AS_NUMBERS: u32 = 0x8;
const LINGUISTIC_IGNORE_CASE: u32 = 0x10;
const LINGUISTIC_IGNORE_DIACRITIC: u32 = 0x20;
const STRING_SORT: u32 = 0x1000;
const IGNORE_KANA_TYPE: u32 = 0x10000;
const IGNORE_WIDTH: u32 = 0x20000;
const LINGUISTIC_CASING: u32 = 0x08000000;
const USE_CP_ACP: u32 = 0x40000000;

const COMMON_FLAGS: u32 = IGNORE_CASE
    | IGNORE_NONSPACE
    | IGNORE_SYMBOLS
    | LINGUISTIC_IGNORE_CASE
    | LINGUISTIC_IGNORE_DIACRITIC
    | STRING_SORT
    | IGNORE_KANA_TYPE
    | IGNORE_WIDTH
    | LINGUISTIC_CASING
    | USE_CP_ACP;

const NOT_SUPPORTED: u32 = 50;
const INVALID_PARAMETER: u32 = 87;
const INVALID_FLAGS: u32 = 1004;

trait CodeUnit: Copy {
    const ANSI: bool;
    fn wide(self) -> u16;
}

impl CodeUnit for u8 {
    const ANSI: bool = true;

    fn wide(self) -> u16 {
        decode_byte(self)
    }
}

impl CodeUnit for u16 {
    const ANSI: bool = false;

    fn wide(self) -> u16 {
        self
    }
}

#[derive(Clone, Copy)]
struct Input<T> {
    next: *const T,
    remaining: Option<usize>,
}

impl<T: CodeUnit> Input<T> {
    // The FFI caller supplies either a readable counted range or a terminated string.
    unsafe fn new(next: *const T, count: i32) -> Self {
        Self {
            next,
            remaining: usize::try_from(count).ok(),
        }
    }
}

impl<T: CodeUnit> Iterator for Input<T> {
    type Item = u16;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == Some(0) {
            return None;
        }
        let value = unsafe { self.next.read_unaligned() }.wide();
        if let Some(remaining) = &mut self.remaining {
            *remaining -= 1;
        } else if value == 0 {
            self.remaining = Some(0);
            return None;
        }
        self.next = unsafe { self.next.add(1) };
        Some(value)
    }
}

// Relative order of the supported symbols, measured in Windows string sort.
// The C0 controls other than tab through carriage return precede this table.
const SYMBOLS: &str = "'-–— \u{a0}\t\n\u{b}\u{c}\r!\"#$%&()*,./:;?@[\\]^_`{|}~¡¦¨¯´¸¿˜‘’‚“”„‹›¢£¤¥€+<=>±«»×÷§©¬®°¶·…†‡•‰";
const ACCENTS: [u16; 13] = [
    0x301, 0x300, 0x307, 0x302, 0x308, 0x30c, 0x306, 0x304, 0x303, 0x30a, 0x328, 0x327, 0x30b,
];

fn symbol(unit: u16) -> Option<u16> {
    match unit {
        48..=57 | 65..=90 | 97..=122 => None,
        1..=8 | 14..=31 | 127 => Some(unit),
        _ => SYMBOLS
            .encode_utf16()
            .position(|value| value == unit)
            .map(|index| 128 + index as u16),
    }
}

fn accent(unit: u16) -> Option<u8> {
    if unit == 0x338 {
        return Some(15);
    }
    ACCENTS
        .iter()
        .position(|&value| value == unit)
        .map(|index| 1 + index as u8)
}

// Values are a base letter, optional second letter, and an optional accent.
fn latin(lower: char) -> Option<(char, char, u16)> {
    Some(match lower {
        'a'..='z' => (lower, '\0', 0),
        'æ' => ('a', 'e', 0),
        'œ' => ('o', 'e', 0),
        'ß' => ('s', 's', 0),
        'þ' => ('t', 'h', 0),
        'á' => ('a', '\0', 0x301),
        'à' => ('a', '\0', 0x300),
        'â' => ('a', '\0', 0x302),
        'ä' => ('a', '\0', 0x308),
        'ă' => ('a', '\0', 0x306),
        'ā' => ('a', '\0', 0x304),
        'ã' => ('a', '\0', 0x303),
        'å' => ('a', '\0', 0x30a),
        'ą' => ('a', '\0', 0x328),
        'ç' => ('c', '\0', 0x327),
        'ð' => ('d', '\0', 0xf0),
        'é' => ('e', '\0', 0x301),
        'è' => ('e', '\0', 0x300),
        'ê' => ('e', '\0', 0x302),
        'ë' => ('e', '\0', 0x308),
        'í' => ('i', '\0', 0x301),
        'ì' => ('i', '\0', 0x300),
        'î' => ('i', '\0', 0x302),
        'ï' => ('i', '\0', 0x308),
        'ł' => ('l', '\0', 0x142),
        'ñ' => ('n', '\0', 0x303),
        'ó' => ('o', '\0', 0x301),
        'ò' => ('o', '\0', 0x300),
        'ô' => ('o', '\0', 0x302),
        'ö' => ('o', '\0', 0x308),
        'õ' => ('o', '\0', 0x303),
        'ø' => ('o', '\0', 0xf8),
        'š' => ('s', '\0', 0x30c),
        'ú' => ('u', '\0', 0x301),
        'ù' => ('u', '\0', 0x300),
        'û' => ('u', '\0', 0x302),
        'ü' => ('u', '\0', 0x308),
        'ý' => ('y', '\0', 0x301),
        'ÿ' => ('y', '\0', 0x308),
        'ž' => ('z', '\0', 0x30c),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
struct Weight {
    primary: u16,
    accent: u8,
    upper: bool,
    wide: bool,
    word_punctuation: bool,
}

struct Weights<T: CodeUnit> {
    input: Peekable<Input<T>>,
    flags: u32,
    expansion: Option<Weight>,
}

impl<T: CodeUnit> Weights<T> {
    fn new(input: Input<T>, flags: u32) -> Self {
        Self {
            input: input.peekable(),
            flags,
            expansion: None,
        }
    }

    fn next(&mut self) -> Result<Option<Weight>, u32> {
        if let Some(weight) = self.expansion.take() {
            return Ok(Some(weight));
        }
        while let Some(mut unit) = self.input.next() {
            if matches!(unit, 0 | 0xad) {
                continue;
            }
            let fullwidth = matches!(unit, 0xff10..=0xff19 | 0xff21..=0xff3a | 0xff41..=0xff5a);
            if fullwidth {
                unit -= 0xfee0;
            } else if unit == 0x02c6 {
                unit = u16::from(b'^');
            }
            let mut weight = Weight {
                primary: 0,
                accent: 0,
                upper: false,
                wide: fullwidth && self.flags & IGNORE_WIDTH == 0,
                word_punctuation: false,
            };
            if let Some(primary) = symbol(unit) {
                if self.flags & IGNORE_SYMBOLS != 0 {
                    continue;
                }
                weight.primary = primary;
                weight.word_punctuation = self.flags & STRING_SORT == 0
                    && matches!(unit, 1..=8 | 14..=31 | 39 | 45 | 127 | 0x2013 | 0x2014);
            } else if matches!(unit, 48..=57) {
                weight.primary = 256 + unit;
            } else {
                let letter = char::from_u32(u32::from(unit)).ok_or(NOT_SUPPORTED)?;
                let lower = letter.to_lowercase().next().unwrap_or(letter);
                let (base, second, mark) = latin(lower).ok_or(NOT_SUPPORTED)?;
                if letter == '\u{130}' {
                    return Err(NOT_SUPPORTED);
                }
                weight.primary = 256 + base as u16;
                weight.upper = self.flags & (IGNORE_CASE | LINGUISTIC_IGNORE_CASE) == 0
                    && letter.is_uppercase();
                // Stroke letters and the combining overlay use different weights.
                let mut secondary = match mark {
                    0x142 => Some(14),
                    0xf0 | 0xf8 => Some(16),
                    _ => accent(mark),
                };
                while matches!(self.input.peek(), Some(0 | 0xad)) {
                    self.input.next();
                }
                if let Some(following) = self.input.peek().copied().and_then(accent) {
                    if secondary.is_some() || second != '\0' {
                        return Err(NOT_SUPPORTED);
                    }
                    self.input.next();
                    secondary = Some(following);
                }
                if self.flags & (IGNORE_NONSPACE | LINGUISTIC_IGNORE_DIACRITIC) == 0 {
                    weight.accent = secondary.unwrap_or(0);
                }
                if second != '\0' {
                    self.expansion = Some(Weight {
                        primary: 256 + second as u16,
                        ..weight
                    });
                }
            }
            return Ok(Some(weight));
        }
        Ok(None)
    }

    fn next_primary(&mut self) -> Result<Option<Weight>, u32> {
        while let Some(weight) = self.next()? {
            if !weight.word_punctuation {
                return Ok(Some(weight));
            }
        }
        Ok(None)
    }

    fn next_punctuation(&mut self, position: &mut usize) -> Result<Option<(usize, u16)>, u32> {
        while let Some(weight) = self.next()? {
            if weight.word_punctuation {
                // At a primary tie, punctuation closer to the start sorts later.
                return Ok(Some((usize::MAX - *position, weight.primary)));
            }
            *position += 1;
        }
        Ok(None)
    }
}

fn order<T: CodeUnit>(left: Input<T>, right: Input<T>, flags: u32) -> Result<Ordering, u32> {
    let mut left_weights = Weights::new(left, flags);
    let mut right_weights = Weights::new(right, flags);
    let (mut primary, mut secondary, mut tertiary) =
        (Ordering::Equal, Ordering::Equal, Ordering::Equal);
    loop {
        match (left_weights.next_primary()?, right_weights.next_primary()?) {
            (Some(left), Some(right)) => {
                primary = primary.then_with(|| left.primary.cmp(&right.primary));
                secondary = secondary.then_with(|| left.accent.cmp(&right.accent));
                tertiary =
                    tertiary.then_with(|| (left.upper, left.wide).cmp(&(right.upper, right.wide)));
            }
            (Some(_), None) => primary = primary.then(Ordering::Greater),
            (None, Some(_)) => primary = primary.then(Ordering::Less),
            (None, None) => break,
        }
    }
    let result = primary.then(secondary).then(tertiary);
    if result != Ordering::Equal || flags & (STRING_SORT | IGNORE_SYMBOLS) != 0 {
        return Ok(result);
    }

    let mut left_weights = Weights::new(left, flags);
    let mut right_weights = Weights::new(right, flags);
    let (mut left_position, mut right_position) = (0, 0);
    loop {
        let left = left_weights.next_punctuation(&mut left_position)?;
        let right = right_weights.next_punctuation(&mut right_position)?;
        if left.is_none() || left != right {
            return Ok(left.cmp(&right));
        }
    }
}

unsafe fn compare<T: CodeUnit>(
    locale: u32,
    flags: u32,
    left: *const T,
    left_count: i32,
    right: *const T,
    right_count: i32,
) -> i32 {
    let result = Locale::resolve(locale).and_then(|_| {
        if left.is_null() || right.is_null() {
            return Err(INVALID_PARAMETER);
        }
        let allowed = COMMON_FLAGS | if T::ANSI { 0 } else { DIGITS_AS_NUMBERS };
        if flags & !allowed != 0 {
            return Err(INVALID_FLAGS);
        }
        if flags & DIGITS_AS_NUMBERS != 0 {
            return Err(NOT_SUPPORTED);
        }
        unsafe {
            order(
                Input::new(left, left_count),
                Input::new(right, right_count),
                flags,
            )
        }
    });
    match result {
        Ok(order) => 2 + order as i32,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

unsafe fn legacy<T: CodeUnit>(flags: u32, left: *const T, right: *const T) -> i32 {
    if left.is_null() || right.is_null() {
        unsafe { SetLastError(INVALID_PARAMETER) };
        return right.is_null().cmp(&left.is_null()) as i32;
    }
    unsafe { compare(0x400, flags, left, -1, right, -1) - 2 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringW(
    locale: u32,
    flags: u32,
    left: *const u16,
    left_count: i32,
    right: *const u16,
    right_count: i32,
) -> i32 {
    unsafe { compare(locale, flags, left, left_count, right, right_count) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CompareStringA(
    locale: u32,
    flags: u32,
    left: *const u8,
    left_count: i32,
    right: *const u8,
    right_count: i32,
) -> i32 {
    unsafe { compare(locale, flags, left, left_count, right, right_count) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpW(left: *const u16, right: *const u16) -> i32 {
    unsafe { legacy(0, left, right) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpA(left: *const u8, right: *const u8) -> i32 {
    unsafe { legacy(0, left, right) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpiW(left: *const u16, right: *const u16) -> i32 {
    unsafe { legacy(IGNORE_CASE, left, right) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn lstrcmpiA(left: *const u8, right: *const u8) -> i32 {
    unsafe { legacy(IGNORE_CASE, left, right) }
}
