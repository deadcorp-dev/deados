//! Locale data for the installed profile, with no user overrides.

use super::{DAYS, INVARIANT_TIME, Locale, MONTHS, US_TIME, codepage};
use crate::SetLastError;

const NO_USER_OVERRIDE: u32 = 0x80000000;
const USE_CP_ACP: u32 = 0x40000000;
const RETURN_NUMBER: u32 = 0x20000000;
const GENITIVE_NAMES: u32 = 0x10000000;
const FIELD_MASK: u32 = 0xffff;
const SHORT_TIME: u32 = 0x79;
const LOCALIZED_DISPLAY_NAME: u32 = 2;
const INVALID_PARAMETER: u32 = 87;
const INSUFFICIENT_BUFFER: u32 = 122;
const INVALID_FLAGS: u32 = 1004;

struct Field {
    text: &'static str,
    number: Option<u32>,
}

fn text(text: &'static str) -> Field {
    Field { text, number: None }
}

fn number(text: &'static str, number: u32) -> Field {
    Field {
        text,
        number: Some(number),
    }
}

fn field(locale: Locale, field: u32) -> Result<Field, u32> {
    let us = locale == Locale::EnglishUs;
    Ok(match field {
        // Language, country/region and default code pages.
        1 if !us => number("007f", 0x7f),
        1 | 9 => number("0409", 0x409),
        LOCALIZED_DISPLAY_NAME | 0x72 | 0x73 => text(if us {
            "English (United States)"
        } else {
            "Invariant Language (Invariant Country)"
        }),
        3 => text(if us { "ENU" } else { "IVL" }),
        4 | 0x1001 => text(if us { "English" } else { "Invariant Language" }),
        5 | 0x0a => number("1", 1),
        6 | 8 | 0x1002 => text(if us {
            "United States"
        } else {
            "Invariant Country"
        }),
        7 => text(if us { "USA" } else { "" }),
        0x0b => number("437", 437),
        0x59 => text(if us { "en" } else { "iv" }),
        0x5a => text(if us { "US" } else { "IV" }),
        0x5c => text(if us { "en-US" } else { "" }),
        0x1004 => number("1252", codepage::ACP),
        // Numeric and currency formatting.
        0x0c | 0x0f | 0x17 => text(","),
        0x0d if us => number("1", 1),
        0x0d | 0x1b | 0x1c | 0x7d => number("0", 0),
        0x0e | 0x16 => text("."),
        0x10 | 0x18 => text("3;0"),
        0x11 | 0x19 | 0x1a => number("2", 2),
        0x12 => number("1", 1),
        0x13 => text("0123456789"),
        0x14 => text(if us { "$" } else { "¤" }),
        0x15 => text(if us { "USD" } else { "XDR" }),
        0x50 => text(""),
        0x51 => text("-"),
        // Date and time pictures, names and calendar preferences.
        0x1d => text("/"),
        0x1e => text(":"),
        0x1f => text(if us { "M/d/yyyy" } else { "MM/dd/yyyy" }),
        0x20 => text(if us {
            "dddd, MMMM d, yyyy"
        } else {
            "dddd, dd MMMM yyyy"
        }),
        0x23 if us => number("0", 0),
        0x23 | 0x24 => number("1", 1),
        0x28 => text("AM"),
        0x29 => text("PM"),
        0x2a..=0x30 => text(DAYS[((field - 0x2a + 1) % 7) as usize]),
        0x31..=0x37 => text(&DAYS[((field - 0x31 + 1) % 7) as usize][..3]),
        0x38..=0x43 => text(MONTHS[(field - 0x38) as usize]),
        0x44..=0x4f => text(&MONTHS[(field - 0x44) as usize][..3]),
        SHORT_TIME => text(if us { "h:mm tt" } else { "HH:mm" }),
        0x1003 => text(if us { US_TIME } else { INVARIANT_TIME }),
        0x1006 => text(if us { "MMMM yyyy" } else { "yyyy MMMM" }),
        0x1009 => number("1", 1),
        0x100a => number(if us { "1" } else { "9" }, if us { 1 } else { 9 }),
        0x100b if us => number("2", 2),
        0x100b | 0x100d => number("0", 0),
        0x100c => number("6", 6),
        0x100e | 0x100f => text(""),
        _ => return Err(INVALID_FLAGS),
    })
}

enum Value {
    Text(&'static str),
    Number(u32),
}

fn value(lcid: u32, kind: u32, ansi: bool) -> Result<Value, u32> {
    let locale = Locale::resolve(lcid)?;
    let code = kind & FIELD_MASK;
    if kind & !(NO_USER_OVERRIDE | USE_CP_ACP | RETURN_NUMBER | GENITIVE_NAMES | FIELD_MASK) != 0
        || (kind & GENITIVE_NAMES != 0 && !matches!(code, 0x38..=0x4f | 0x100e | 0x100f))
        || (ansi && code == SHORT_TIME)
    {
        return Err(INVALID_FLAGS);
    }
    let field = field(locale, code)?;
    if kind & RETURN_NUMBER != 0 {
        field.number.map(Value::Number).ok_or(INVALID_FLAGS)
    } else {
        Ok(Value::Text(field.text))
    }
}

fn finish(result: Result<i32, u32>) -> i32 {
    match result {
        Ok(count) => count,
        Err(error) => {
            unsafe { SetLastError(error) };
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoW(
    locale: u32,
    kind: u32,
    buffer: *mut u16,
    capacity: i32,
) -> i32 {
    if capacity < 0 || (capacity > 0 && buffer.is_null()) {
        return finish(Err(INVALID_PARAMETER));
    }
    finish(value(locale, kind, false).and_then(|value| {
        let required = match value {
            Value::Text(text) => text.encode_utf16().count() as i32 + 1,
            Value::Number(_) => 2,
        };
        if capacity == 0 {
            return Ok(required);
        }
        if capacity < required {
            return Err(INSUFFICIENT_BUFFER);
        }
        match value {
            Value::Text(text) => {
                for (index, unit) in text.encode_utf16().chain(core::iter::once(0)).enumerate() {
                    unsafe { buffer.add(index).write_unaligned(unit) };
                }
            }
            Value::Number(number) => unsafe { buffer.cast::<u32>().write_unaligned(number) },
        }
        Ok(required)
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocaleInfoA(
    locale: u32,
    kind: u32,
    buffer: *mut u8,
    capacity: i32,
) -> i32 {
    if capacity < 0 || (capacity > 0 && buffer.is_null()) {
        return finish(Err(INVALID_PARAMETER));
    }
    finish(value(locale, kind, true).and_then(|value| {
        let required = match value {
            Value::Text(text) => text.chars().count() as i32 + 1,
            Value::Number(_) => 4,
        };
        if capacity == 0 {
            return Ok(required);
        }
        match value {
            Value::Text(text) => {
                let bytes = text
                    .chars()
                    .map(codepage::encode_scalar)
                    .chain(core::iter::once(0));
                for (index, byte) in bytes.take(capacity as usize).enumerate() {
                    unsafe { buffer.add(index).write(byte) };
                }
            }
            Value::Number(number) if capacity >= required => unsafe {
                buffer.cast::<u32>().write_unaligned(number)
            },
            Value::Number(_) => {}
        }
        if capacity < required {
            return Err(INSUFFICIENT_BUFFER);
        }
        if locale != 0x7f && kind == LOCALIZED_DISPLAY_NAME {
            unsafe { SetLastError(0) };
        }
        Ok(required)
    }))
}
