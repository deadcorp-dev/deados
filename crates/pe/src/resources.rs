//! PE resource directories from Microsoft's published PE/COFF format.
//! The reader supplies checked RVA ranges, either from a file or mapped image.
//! Metadata offsets are relative to the resource root; payload RVAs are not.
use crate::{Directory, File};
use core::marker::PhantomData;
pub mod mui;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Malformed,
    TypeNotFound,
    NameNotFound,
    LanguageNotFound,
}
#[derive(Clone, Copy, Debug)]
pub enum ResourceName<'a> {
    Id(u16),
    Utf16Le(&'a [u8]),
}
#[derive(Clone, Copy, Debug)]
pub enum Name<'a> {
    Id(u32),
    Text(&'a [u16]),
    /// Win32 lookup normalizes a caller's name to the compiler's uppercase
    /// resource identifier; the PE tree itself remains case-sensitive.
    Uppercase(&'a [u16]),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resource {
    pub entry_rva: u32,
    pub data_rva: u32,
    pub bytes: u32,
    pub code_page: u32,
}

pub struct Resources<'a, R: Fn(u32, usize) -> Option<&'a [u8]>> {
    directory: Directory,
    read: R,
    lifetime: PhantomData<&'a [u8]>,
}

impl<'a, R: Fn(u32, usize) -> Option<&'a [u8]>> Resources<'a, R> {
    pub fn new(directory: Directory, read: R) -> Result<Self, Error> {
        if directory.bytes < 16 || directory.rva.checked_add(directory.bytes).is_none() {
            return Err(Error::Malformed);
        }
        let result = Self {
            directory,
            read,
            lifetime: PhantomData,
        };
        result.meta(0, 16)?;
        Ok(result)
    }

    fn meta(&self, offset: u32, length: usize) -> Result<&'a [u8], Error> {
        let length32 = u32::try_from(length).map_err(|_| Error::Malformed)?;
        let end = offset.checked_add(length32).ok_or(Error::Malformed)?;
        if end > self.directory.bytes {
            return Err(Error::Malformed);
        }
        (self.read)(self.directory.rva + offset, length)
            .filter(|b| b.len() == length)
            .ok_or(Error::Malformed)
    }

    fn entries(&self, table: u32) -> Result<(u32, u32), Error> {
        // Alignment is part of the directory format, not a pointer assumption.
        if table & 3 != 0 {
            return Err(Error::Malformed);
        }
        let header = self.meta(table, 16)?;
        let count = u32::from(word(header, 12)) + u32::from(word(header, 14));
        let start = table.checked_add(16).ok_or(Error::Malformed)?;
        self.meta(start, count as usize * 8)?;
        Ok((start, count))
    }

    fn matches(&self, value: u32, name: Name<'_>) -> Result<bool, Error> {
        if value >> 31 == 0 {
            return Ok(matches!(name, Name::Id(id) if id == value));
        }
        let offset = value & 0x7fff_ffff;
        if offset & 1 != 0 {
            return Err(Error::Malformed);
        }
        let length = usize::from(word(self.meta(offset, 2)?, 0));
        let text = self.meta(offset.checked_add(2).ok_or(Error::Malformed)?, length * 2)?;
        Ok(match name {
            Name::Text(expected) if expected.len() == length => expected
                .iter()
                .enumerate()
                .all(|(i, unit)| *unit == word(text, i * 2)),
            Name::Uppercase(expected) if expected.len() == length => expected
                .iter()
                .enumerate()
                .all(|(i, unit)| uppercase(*unit) == word(text, i * 2)),
            _ => false,
        })
    }

    fn select(&self, table: u32, name: Name<'_>) -> Result<Option<u32>, Error> {
        let (start, count) = self.entries(table)?;
        for i in 0..count {
            let entry = self.meta(start + i * 8, 8)?;
            if self.matches(dword(entry, 0), name)? {
                return Ok(Some(dword(entry, 4)));
            }
        }
        Ok(None)
    }

    fn branch(&self, table: u32, name: Name<'_>, missing: Error) -> Result<u32, Error> {
        let value = self.select(table, name)?.ok_or(missing)?;
        if value >> 31 == 0 {
            return Err(Error::Malformed);
        }
        Ok(value & 0x7fff_ffff)
    }

    /// Visit each name once, independent of the language leaves. A string
    /// stays byte-addressed because a PE reader need not return aligned data.
    pub fn names(
        &self,
        kind: Name<'_>,
        visit: impl FnMut(ResourceName<'_>) -> bool,
    ) -> Result<bool, Error> {
        self.visit_names(self.branch(0, kind, Error::TypeNotFound)?, visit)
    }

    pub fn types(&self, visit: impl FnMut(ResourceName<'_>) -> bool) -> Result<bool, Error> {
        self.visit_names(0, visit)
    }

    pub fn languages(
        &self,
        kind: Name<'_>,
        name: Name<'_>,
        mut visit: impl FnMut(u16) -> bool,
    ) -> Result<bool, Error> {
        let kind = self.branch(0, kind, Error::TypeNotFound)?;
        let table = self.branch(kind, name, Error::NameNotFound)?;
        let (start, count) = self.entries(table)?;
        for i in 0..count {
            let item = self.meta(start + i * 8, 8)?;
            let id = u16::try_from(dword(item, 0)).map_err(|_| Error::Malformed)?;
            self.leaf(dword(item, 4))?;
            if !visit(id) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn visit_names(
        &self,
        table: u32,
        mut visit: impl FnMut(ResourceName<'_>) -> bool,
    ) -> Result<bool, Error> {
        let (start, count) = self.entries(table)?;
        for i in 0..count {
            let item = self.meta(start + i * 8, 8)?;
            if dword(item, 4) >> 31 == 0 {
                return Err(Error::Malformed);
            }
            let raw = dword(item, 0);
            let name = if raw >> 31 == 0 {
                ResourceName::Id(u16::try_from(raw).map_err(|_| Error::Malformed)?)
            } else {
                let at = raw & 0x7fff_ffff;
                if at & 1 != 0 { return Err(Error::Malformed); }
                let length = usize::from(word(self.meta(at, 2)?, 0));
                ResourceName::Utf16Le(self.meta(at + 2, length * 2)?)
            };
            if !visit(name) { return Ok(false); }
        }
        Ok(true)
    }

    /// Language preference is a caller policy. `any_language` permits the first
    /// numeric language only after every requested language has been tried.
    /// Exactly three levels are traversed, so malformed cycles cannot recurse.
    pub fn find(
        &self,
        kind: Name<'_>,
        name: Name<'_>,
        languages: &[u16],
        any_language: bool,
    ) -> Result<Resource, Error> {
        let kind = self.branch(0, kind, Error::TypeNotFound)?;
        let table = self.branch(kind, name, Error::NameNotFound)?;
        for language in languages {
            if let Some(value) = self.select(table, Name::Id(u32::from(*language)))? {
                return self.leaf(value);
            }
        }
        if any_language {
            let (start, count) = self.entries(table)?;
            for i in 0..count {
                let entry = self.meta(start + i * 8, 8)?;
                if dword(entry, 0) <= 65535 {
                    return self.leaf(dword(entry, 4));
                }
            }
        }
        Err(Error::LanguageNotFound)
    }

    fn leaf(&self, value: u32) -> Result<Resource, Error> {
        if value >> 31 != 0 || value & 3 != 0 {
            return Err(Error::Malformed);
        }
        let entry_rva = self
            .directory
            .rva
            .checked_add(value)
            .ok_or(Error::Malformed)?;
        self.entry(entry_rva)
    }

    /// Decode a resource information block within this module's directory.
    pub fn entry(&self, entry_rva: u32) -> Result<Resource, Error> {
        let offset = entry_rva
            .checked_sub(self.directory.rva)
            .ok_or(Error::Malformed)?;
        if offset & 3 != 0 {
            return Err(Error::Malformed);
        }
        let entry = self.meta(offset, 16)?;
        let resource = Resource {
            entry_rva,
            data_rva: dword(entry, 0),
            bytes: dword(entry, 4),
            code_page: dword(entry, 8),
        };
        resource
            .data_rva
            .checked_add(resource.bytes)
            .ok_or(Error::Malformed)?;
        self.data(resource)?;
        Ok(resource)
    }

    pub fn data(&self, resource: Resource) -> Result<&'a [u8], Error> {
        (self.read)(resource.data_rva, resource.bytes as usize)
            .filter(|b| b.len() == resource.bytes as usize)
            .ok_or(Error::Malformed)
    }
}

impl<'a> File<'a> {
    pub fn resources(
        &self,
    ) -> Result<Resources<'a, impl Fn(u32, usize) -> Option<&'a [u8]>>, Error> {
        let directory = self.directory(2).ok_or(Error::TypeNotFound)?;
        let file = *self;
        Resources::new(directory, move |rva, length| file.at_rva(rva, length).ok())
    }
}

/// A counted string-table entry. Embedded NULs remain part of the resource.
pub fn string_entry(block: &[u8], index: usize) -> Result<&[u8], Error> {
    if index >= 16 {
        return Err(Error::Malformed);
    }
    let mut at = 0usize;
    for current in 0..=index {
        let header = block
            .get(at..at.checked_add(2).ok_or(Error::Malformed)?)
            .ok_or(Error::Malformed)?;
        let length = usize::from(word(header, 0)) * 2;
        at += 2;
        let end = at.checked_add(length).ok_or(Error::Malformed)?;
        let text = block.get(at..end).ok_or(Error::Malformed)?;
        if current == index {
            return Ok(text);
        }
        at = end;
    }
    Err(Error::Malformed)
}

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}
fn uppercase(unit: u16) -> u16 {
    let Some(character) = char::from_u32(u32::from(unit)) else {
        return unit;
    };
    let mut result = character.to_uppercase();
    let upper = result.next().unwrap();
    if result.next().is_none() && upper as u32 <= 65535 {
        upper as u16
    } else {
        unit
    }
}
fn dword(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> [u8; 1024] {
        let mut b = [0; 1024];
        // Directory root is at RVA 0x100; payload is outside the directory.
        for (at, value) in [
            (0x10c, 1u32 << 16),
            (0x110, 6),
            (0x114, 0x80000020),
            (0x12c, 1 << 16),
            (0x130, 1),
            (0x134, 0x80000040),
            (0x14c, 2 << 16),
            (0x150, 0x409),
            (0x154, 0x60),
            (0x158, 0x40c),
            (0x15c, 0x70),
            (0x160, 0x300),
            (0x164, 4),
            (0x170, 0x304),
            (0x174, 4),
        ] {
            b[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        b[0x300..0x308].copy_from_slice(b"EN!!FR!!");
        b
    }
    fn read(b: &[u8], rva: u32, count: usize) -> Option<&[u8]> {
        let at = rva as usize;
        b.get(at..at.checked_add(count)?)
    }
    #[test]
    fn resource_rvas_language_selection_and_missing_levels() {
        let b = fixture();
        let r = Resources::new(
            Directory {
                rva: 0x100,
                bytes: 0x100,
            },
            |a, n| read(&b, a, n),
        )
        .unwrap();
        let french = r.find(Name::Id(6), Name::Id(1), &[0x40c], false).unwrap();
        assert_eq!(r.data(french).unwrap(), b"FR!!");
        assert_eq!(french.entry_rva, 0x170);
        assert_eq!(
            r.find(Name::Id(5), Name::Id(1), &[0x409], true),
            Err(Error::TypeNotFound)
        );
        assert_eq!(
            r.find(Name::Id(6), Name::Id(2), &[0x409], true),
            Err(Error::NameNotFound)
        );
        assert_eq!(
            r.find(Name::Id(6), Name::Id(1), &[0x411], false),
            Err(Error::LanguageNotFound)
        );
        assert_eq!(
            r.data(r.find(Name::Id(6), Name::Id(1), &[0x411], true).unwrap())
                .unwrap(),
            b"EN!!"
        );
    }
    #[test]
    fn truncated_tables_payload_overflows_and_cycles_fail() {
        let base = fixture();
        for (at, value) in [
            (0x114, 0x8000fff0u32),
            (0x154, 0x80000000),
            (0x160, 0xfffffff0),
            (0x164, 0xffffffff),
        ] {
            let mut b = base;
            b[at..at + 4].copy_from_slice(&value.to_le_bytes());
            let r = Resources::new(
                Directory {
                    rva: 0x100,
                    bytes: 0x100,
                },
                |a, n| read(&b, a, n),
            )
            .unwrap();
            assert_eq!(
                r.find(Name::Id(6), Name::Id(1), &[0x409], false),
                Err(Error::Malformed)
            );
        }
        for end in 0x100..0x180 {
            let r = Resources::new(
                Directory {
                    rva: 0x100,
                    bytes: 0x100,
                },
                |a, n| read(&base[..end], a, n),
            );
            if let Ok(r) = r {
                assert!(r.find(Name::Id(6), Name::Id(1), &[0x409], false).is_err());
            }
        }
    }
    #[test]
    fn named_resources_use_length_prefixed_utf16_and_validate_strings() {
        let mut b = fixture();
        b[0x10c..0x110].copy_from_slice(&1u32.to_le_bytes());
        b[0x110..0x114].copy_from_slice(&0x80000080u32.to_le_bytes());
        b[0x180..0x18a].copy_from_slice(&[4, 0, b'M', 0, b'e', 0, b'n', 0, b'u', 0]);
        let r = Resources::new(
            Directory {
                rva: 0x100,
                bytes: 0x100,
            },
            |a, n| read(&b, a, n),
        )
        .unwrap();
        let name = [77, 101, 110, 117];
        assert!(
            r.find(Name::Text(&name), Name::Id(1), &[0x409], false)
                .is_ok()
        );
        assert_eq!(
            r.find(Name::Text(&[77]), Name::Id(1), &[0x409], false),
            Err(Error::TypeNotFound)
        );
        b[0x180..0x182].copy_from_slice(&65535u16.to_le_bytes());
        let r = Resources::new(
            Directory {
                rva: 0x100,
                bytes: 0x100,
            },
            |a, n| read(&b, a, n),
        )
        .unwrap();
        assert_eq!(
            r.find(Name::Text(&name), Name::Id(1), &[0x409], false),
            Err(Error::Malformed)
        );
    }
    #[test]
    fn counted_string_entries_keep_embedded_nuls_and_reject_truncation() {
        let b = [0, 0, 3, 0, b'A', 0, 0, 0, b'B', 0, 1, 0, b'C', 0];
        assert_eq!(string_entry(&b, 0), Ok(&b[2..2]));
        assert_eq!(string_entry(&b, 1), Ok(&b[4..10]));
        assert_eq!(string_entry(&b, 2), Ok(&b[12..14]));
        assert_eq!(string_entry(&b[..13], 2), Err(Error::Malformed));
        assert_eq!(string_entry(&b, 16), Err(Error::Malformed));
    }
}
