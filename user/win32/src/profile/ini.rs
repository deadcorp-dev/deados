//! File-backed Windows profile text with edits confined to the selected lines.
use crate::nls::codepage::{decode_byte, encode_scalar};
use alloc::vec::Vec;
use core::ops::Range;

pub(super) const FILE_LIMIT: usize = 1024 * 1024;
const FILE_TOO_LARGE: u32 = 223;
const NO_MEMORY: u32 = 8;
const INVALID_DATA: u32 = 13;
const NEWLINE: &[u16] = &[13, 10];
const NUL: u16 = 0;
const EQUAL: u16 = b'=' as u16;

pub(super) fn buffer<T>(size: usize) -> Result<Vec<T>, u32> {
    let mut result = Vec::new();
    result.try_reserve_exact(size).map_err(|_| NO_MEMORY)?;
    Ok(result)
}

pub(super) fn decode_ansi(bytes: &[u8]) -> Result<Vec<u16>, u32> {
    let mut text = buffer(bytes.len())?;
    text.extend(bytes.iter().copied().map(decode_byte));
    Ok(text)
}

pub(super) fn encode_ansi_into(text: &[u16], bytes: &mut Vec<u8>) {
    bytes.extend(
        char::decode_utf16(text.iter().copied()).map(|value| value.map_or(b'?', encode_scalar)),
    );
}

fn whitespace(unit: u16) -> bool {
    matches!(unit, 9 | 11 | 12 | 32)
}

pub(super) fn trim(mut text: &[u16]) -> &[u16] {
    while text.first().is_some_and(|&unit| whitespace(unit)) {
        text = &text[1..];
    }
    while text.last().is_some_and(|&unit| whitespace(unit)) {
        text = &text[..text.len() - 1];
    }
    text
}

pub(super) fn unquote(text: &[u16]) -> &[u16] {
    let text = trim(text);
    if text.len() >= 2 && matches!(text[0], 34 | 39) && text.last() == text.first() {
        &text[1..text.len() - 1]
    } else {
        text
    }
}

fn upper(unit: u16) -> u16 {
    let Some(value) = char::from_u32(u32::from(unit)) else {
        return unit;
    };
    let mut uppercase = value.to_uppercase();
    let one = uppercase.next().unwrap();
    if uppercase.next().is_none() {
        u16::try_from(u32::from(one)).unwrap_or(unit)
    } else {
        unit
    }
}

fn equal(left: &[u16], right: &[u16]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(&a, &b)| a == b || upper(a) == upper(b))
}

struct Line<'a> {
    text: &'a [u16],
    start: usize,
    end: usize,
}

impl<'a> Line<'a> {
    fn section(&self) -> Option<&'a [u16]> {
        let text = trim(self.text).strip_prefix(&[b'[' as u16])?;
        let end = text.iter().position(|&unit| unit == b']' as u16)?;
        Some(trim(&text[..end]))
    }

    fn entry(&self) -> Option<Entry<'a>> {
        let text = trim(self.text);
        if matches!(text.first(), Some(59 | 91)) {
            return None;
        }
        let equals = self.text.iter().position(|&unit| unit == EQUAL)?;
        Some(Entry {
            name: trim(&self.text[..equals]),
            value: &self.text[equals + 1..],
            equals: self.start + equals,
        })
    }
}

struct Entry<'a> {
    name: &'a [u16],
    value: &'a [u16],
    equals: usize,
}

fn lines(text: &[u16], at: usize) -> impl Iterator<Item = Line<'_>> {
    let mut at = at;
    core::iter::from_fn(move || {
        let rest = text.get(at..)?.split_first()?.1;
        let start = at;
        let len = if matches!(text[at], 10 | 13) {
            0
        } else {
            rest.iter()
                .position(|&unit| matches!(unit, 10 | 13))
                .map_or(rest.len() + 1, |index| index + 1)
        };
        at += len;
        if text.get(at..at + 2) == Some(NEWLINE) {
            at += 2;
        } else if at < text.len() {
            at += 1;
        }
        Some(Line {
            text: &text[start..start + len],
            start,
            end: at,
        })
    })
}

#[derive(Clone, Copy)]
struct Section {
    start: usize,
    body: usize,
    end: usize,
}

#[derive(Default)]
pub(super) struct Ini {
    text: Vec<u16>,
    wide: bool,
}

impl Ini {
    pub(super) fn decode(bytes: &[u8]) -> Result<Self, u32> {
        if let Some(raw) = bytes.strip_prefix(&[0xff, 0xfe]) {
            if raw.len() % 2 != 0 {
                return Err(INVALID_DATA);
            }
            let mut text = buffer(raw.len() / 2)?;
            text.extend(
                raw.chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
            );
            Ok(Self { text, wide: true })
        } else {
            Ok(Self {
                text: decode_ansi(bytes)?,
                wide: false,
            })
        }
    }

    pub(super) fn encode(&self) -> Result<Vec<u8>, u32> {
        let len = if self.wide {
            (self.text.len() + 1) * 2
        } else {
            self.text.len()
        };
        if len > FILE_LIMIT {
            return Err(FILE_TOO_LARGE);
        }
        let mut bytes = buffer(len)?;
        if self.wide {
            bytes.extend_from_slice(&[0xff, 0xfe]);
            for unit in &self.text {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
        } else {
            encode_ansi_into(&self.text, &mut bytes);
        }
        Ok(bytes)
    }

    fn find(&self, name: &[u16]) -> Option<Section> {
        let mut all = lines(&self.text, 0);
        let head = all.find(|line| line.section().is_some_and(|other| equal(other, name)))?;
        let end = all
            .find(|line| line.section().is_some())
            .map_or(self.text.len(), |line| line.start);
        Some(Section {
            start: head.start,
            body: head.end,
            end,
        })
    }

    fn entries(&self, section: Section) -> impl Iterator<Item = (Line<'_>, Entry<'_>)> {
        lines(&self.text[..section.end], section.body)
            .filter_map(|line| line.entry().map(|entry| (line, entry)))
    }

    pub(super) fn value(&self, section: &[u16], key: &[u16]) -> Option<&[u16]> {
        self.entries(self.find(section)?)
            .find_map(|(_, entry)| equal(entry.name, key).then(|| unquote(entry.value)))
    }

    pub(super) fn section_values(&self, name: &[u16]) -> Result<Option<Vec<u16>>, u32> {
        let Some(section) = self.find(name) else {
            return Ok(None);
        };
        let mut values = buffer(section.end - section.body + 1)?;
        for (_, entry) in self.entries(section) {
            values.extend_from_slice(entry.name);
            values.push(EQUAL);
            values.extend_from_slice(entry.value);
            values.push(NUL);
        }
        Ok(Some(values))
    }

    pub(super) fn names(&self, section: Option<&[u16]>) -> Result<Option<Vec<u16>>, u32> {
        let section = if let Some(name) = section {
            let Some(section) = self.find(name) else {
                return Ok(None);
            };
            Some(section)
        } else {
            None
        };
        let mut names =
            buffer(section.map_or(self.text.len(), |section| section.end - section.body))?;
        let mut append = |name: &[u16]| {
            names.extend_from_slice(name);
            names.push(NUL);
        };
        if let Some(section) = section {
            for (_, entry) in self.entries(section) {
                append(entry.name);
            }
        } else {
            for name in lines(&self.text, 0).filter_map(|line| line.section()) {
                append(name);
            }
        }
        Ok(Some(names))
    }

    fn replace(&mut self, range: Range<usize>, text: &[u16]) -> Result<bool, u32> {
        if self.text[range.clone()] == *text {
            return Ok(false);
        }
        let count = self.text.len() - range.len() + text.len();
        if count > FILE_LIMIT {
            return Err(FILE_TOO_LARGE);
        }
        let mut result = buffer(count)?;
        result.extend_from_slice(&self.text[..range.start]);
        result.extend_from_slice(text);
        result.extend_from_slice(&self.text[range.end..]);
        self.text = result;
        Ok(true)
    }

    fn insert(&mut self, at: usize, section: Option<&[u16]>, text: &[u16]) -> Result<bool, u32> {
        let mut add = buffer(2 + section.map_or(0, |name| name.len() + 4) + text.len())?;
        if at != 0 && !matches!(self.text[at - 1], 10 | 13) {
            add.extend_from_slice(NEWLINE);
        }
        if let Some(name) = section {
            add.push(b'[' as u16);
            add.extend_from_slice(name);
            add.push(b']' as u16);
            add.extend_from_slice(NEWLINE);
        }
        add.extend_from_slice(text);
        self.replace(at..at, &add)
    }

    pub(super) fn set_key(
        &mut self,
        name: &[u16],
        key: &[u16],
        value: Option<&[u16]>,
    ) -> Result<bool, u32> {
        let section = self.find(name);
        if let Some(section) = section {
            let found = self
                .entries(section)
                .find(|(_, entry)| equal(entry.name, key));
            if let Some((line, entry)) = found {
                let start = entry.equals + 1;
                let end = line.start + line.text.len();
                let whole = line.start..line.end;
                return match value {
                    Some(value) => self.replace(start..end, value),
                    None => self.replace(whole, &[]),
                };
            }
        }
        let Some(value) = value else { return Ok(false) };
        let mut line = buffer(key.len() + value.len() + 3)?;
        line.extend_from_slice(key);
        line.push(EQUAL);
        line.extend_from_slice(value);
        line.extend_from_slice(NEWLINE);
        let at = section.map_or(self.text.len(), |section| section.end);
        self.insert(at, section.is_none().then_some(name), &line)
    }

    pub(super) fn set_section(&mut self, name: &[u16], body: Option<&[u16]>) -> Result<bool, u32> {
        match (self.find(name), body) {
            (Some(section), Some(body)) if section.body == section.end && !body.is_empty() => {
                self.insert(section.body, None, body)
            }
            (Some(section), Some(body)) => self.replace(section.body..section.end, body),
            (Some(section), None) => self.replace(section.start..section.end, &[]),
            (None, Some(body)) => self.insert(self.text.len(), Some(name), body),
            (None, None) => Ok(false),
        }
    }
}
