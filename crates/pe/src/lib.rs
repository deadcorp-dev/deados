//! AMD64 PE decoding and image construction, with no process or VM ownership.
//! Parsed file metadata remains immutable throughout mapping and relocation.
#![no_std]
#![forbid(unsafe_code)]
mod exports;
mod image;
mod imports;
pub mod resources;
pub mod unwind;
pub use exports::Export;
pub use image::Mapped;
pub use imports::{Binding, ResolvedImports, Symbol};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Truncated,
    Signature,
    Machine,
    OptionalHeader,
    Alignment,
    Section,
    Overlap,
    Address,
    Storage,
    Relocation,
    Unsupported,
    MissingRelocations,
    Import,
    Unresolved,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Directory {
    pub rva: u32,
    pub bytes: u32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Section {
    pub name: [u8; 8],
    pub rva: u32,
    pub virtual_bytes: u32,
    pub file_offset: u32,
    pub file_bytes: u32,
    pub flags: u32,
}
impl Section {
    pub fn readable(self) -> bool {
        self.flags & 0x40000000 != 0
    }
    pub fn writable(self) -> bool {
        self.flags & 0x80000000 != 0
    }
    pub fn executable(self) -> bool {
        self.flags & 0x20000000 != 0
    }
    pub fn mapped_bytes(self) -> u32 {
        self.virtual_bytes.max(self.file_bytes)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct File<'a> {
    bytes: &'a [u8],
    table: usize,
    count: usize,
    directories: usize,
    directory_count: usize,
    pub preferred_base: u64,
    pub image_bytes: u32,
    pub header_bytes: u32,
    pub entry_rva: u32,
    pub subsystem: u16,
    pub stack_reserve: u64,
    pub stack_commit: u64,
    pub characteristics: u16,
}
impl<'a> File<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        Self::parse_kind(bytes, false)
    }
    fn parse_kind(bytes: &'a [u8], resource_data: bool) -> Result<Self, Error> {
        if bytes.get(..2) != Some(b"MZ") {
            return Err(Error::Signature);
        }
        let nt = u32_at(bytes, 0x3c)? as usize;
        if nt < 0x40 || bytes.get(span(nt, 4, bytes.len())?) != Some(b"PE\0\0") {
            return Err(Error::Signature);
        }
        let machine = u16_at(bytes, nt + 4)?;
        let pe32 = resource_data && machine == 0x14c;
        if machine != 0x8664 && !pe32 {
            return Err(Error::Machine);
        }
        let count = u16_at(bytes, nt + 6)? as usize;
        let optional_bytes = u16_at(bytes, nt + 20)? as usize;
        let directory_start = if pe32 { 96 } else { 112 };
        if !(1..=96).contains(&count) || optional_bytes < directory_start {
            return Err(Error::OptionalHeader);
        }
        let optional = nt.checked_add(24).ok_or(Error::Truncated)?;
        span(optional, optional_bytes, bytes.len())?;
        if u16_at(bytes, optional)? != if pe32 { 0x10b } else { 0x20b } {
            return Err(Error::OptionalHeader);
        }
        let directory_count = u32_at(bytes, optional + directory_start - 4)? as usize;
        if directory_count > 16 || directory_start + directory_count * 8 > optional_bytes {
            return Err(Error::OptionalHeader);
        }
        let section_align = u32_at(bytes, optional + 32)?;
        let file_align = u32_at(bytes, optional + 36)?;
        if !section_align.is_power_of_two()
            || !file_align.is_power_of_two()
            || section_align < 4096
            || !(512..=65536).contains(&file_align)
            || section_align < file_align
        {
            return Err(Error::Alignment);
        }
        let table = optional + optional_bytes;
        span(table, count * 40, bytes.len())?;
        let image_bytes = u32_at(bytes, optional + 56)?;
        let header_bytes = u32_at(bytes, optional + 60)?;
        if image_bytes == 0
            || image_bytes > 512 * 1024 * 1024
            || image_bytes % section_align != 0
            || (header_bytes as usize) < table + count * 40
            || header_bytes > image_bytes
            || header_bytes % file_align != 0
            || header_bytes as usize > bytes.len()
        {
            return Err(Error::OptionalHeader);
        }
        let result = Self {
            bytes,
            table,
            count,
            directories: optional + directory_start,
            directory_count,
            preferred_base: if pe32 {
                u64::from(u32_at(bytes, optional + 28)?)
            } else {
                u64_at(bytes, optional + 24)?
            },
            image_bytes,
            header_bytes,
            entry_rva: u32_at(bytes, optional + 16)?,
            subsystem: u16_at(bytes, optional + 68)?,
            stack_reserve: if pe32 {
                u64::from(u32_at(bytes, optional + 72)?)
            } else {
                u64_at(bytes, optional + 72)?
            },
            stack_commit: if pe32 {
                u64::from(u32_at(bytes, optional + 76)?)
            } else {
                u64_at(bytes, optional + 80)?
            },
            characteristics: u16_at(bytes, nt + 22)?,
        };
        result
            .preferred_base
            .checked_add(u64::from(image_bytes))
            .ok_or(Error::Address)?;
        for (index, section) in result.sections().enumerate() {
            if section.rva % section_align != 0
                || section.rva < header_bytes
                || section
                    .rva
                    .checked_add(section.mapped_bytes())
                    .is_none_or(|end| end > image_bytes)
                || section.file_bytes % file_align != 0
                || section
                    .file_offset
                    .checked_add(section.file_bytes)
                    .is_none()
                || (section.file_bytes != 0
                    && (section.file_offset < header_bytes
                        || section.file_offset % file_align != 0))
            {
                return Err(Error::Section);
            }
            span(
                section.file_offset as usize,
                section.file_bytes as usize,
                bytes.len(),
            )?;
            for other in result.sections().take(index) {
                if overlap(
                    section.rva,
                    section.mapped_bytes(),
                    other.rva,
                    other.mapped_bytes(),
                ) || (section.file_bytes != 0
                    && other.file_bytes != 0
                    && overlap(
                        section.file_offset,
                        section.file_bytes,
                        other.file_offset,
                        other.file_bytes,
                    ))
                {
                    return Err(Error::Overlap);
                }
            }
        }
        if !resource_data
            && result.entry_rva != 0
            && !result.sections().any(|s| {
                s.executable()
                    && result.entry_rva >= s.rva
                    && result.entry_rva - s.rva < s.file_bytes
            })
        {
            return Err(Error::Address);
        }
        Ok(result)
    }
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
    pub fn sections(&self) -> impl ExactSizeIterator<Item = Section> + '_ {
        (0..self.count).map(|index| {
            let at = self.table + index * 40;
            Section {
                name: self.bytes[at..at + 8]
                    .try_into()
                    .expect("validated section"),
                virtual_bytes: u32_at(self.bytes, at + 8).expect("validated section"),
                rva: u32_at(self.bytes, at + 12).expect("validated section"),
                file_bytes: u32_at(self.bytes, at + 16).expect("validated section"),
                file_offset: u32_at(self.bytes, at + 20).expect("validated section"),
                flags: u32_at(self.bytes, at + 36).expect("validated section"),
            }
        })
    }
    pub fn directory(&self, index: usize) -> Option<Directory> {
        if index >= self.directory_count {
            return None;
        }
        let at = self.directories + index * 8;
        let rva = u32_at(self.bytes, at).expect("validated directory table");
        let bytes = u32_at(self.bytes, at + 4).expect("validated directory table");
        (rva != 0 && bytes != 0).then_some(Directory { rva, bytes })
    }
    /// Translate only initialized file bytes; virtual zero-fill is not metadata.
    pub fn at_rva(&self, rva: u32, length: usize) -> Result<&'a [u8], Error> {
        let length = u32::try_from(length).map_err(|_| Error::Address)?;
        let end = rva.checked_add(length).ok_or(Error::Address)?;
        if end <= self.header_bytes {
            return Ok(&self.bytes[rva as usize..end as usize]);
        }
        let section = self
            .sections()
            .find(|s| rva >= s.rva && end <= s.rva + s.file_bytes)
            .ok_or(Error::Address)?;
        let offset = section.file_offset + (rva - section.rva);
        Ok(&self.bytes[span(offset as usize, length as usize, self.bytes.len())?])
    }
    pub(crate) fn string_at(&self, rva: u32) -> Result<&'a str, Error> {
        let extent = if rva < self.header_bytes {
            self.header_bytes - rva
        } else {
            let section = self
                .sections()
                .find(|s| rva >= s.rva && rva - s.rva < s.file_bytes)
                .ok_or(Error::Address)?;
            section.file_bytes - (rva - section.rva)
        };
        let bytes = self.at_rva(rva, extent.min(4096) as usize)?;
        let length = bytes.iter().position(|v| *v == 0).ok_or(Error::Import)?;
        if length == 0 || bytes[..length].iter().any(|b| !b.is_ascii() || *b < 32) {
            return Err(Error::Import);
        }
        core::str::from_utf8(&bytes[..length]).map_err(|_| Error::Import)
    }
    pub(crate) fn mapped_range(&self, rva: u32, length: u32) -> bool {
        let Some(end) = rva.checked_add(length) else {
            return false;
        };
        end <= self.header_bytes
            || self
                .sections()
                .any(|s| rva >= s.rva && end <= s.rva + s.mapped_bytes())
    }
}

/// A checked resource-file layout, deliberately separate from executable PE
/// admission. PE32 resources can be read by an AMD64 process without admitting
/// x86 execution, resolving imports, applying relocations or calling an entry.
#[derive(Clone, Copy, Debug)]
pub struct ResourceFile<'a>(File<'a>);
impl<'a> ResourceFile<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        File::parse_kind(bytes, true).map(Self)
    }
    pub fn image_bytes(&self) -> u32 {
        self.0.image_bytes
    }
    pub fn header_bytes(&self) -> u32 {
        self.0.header_bytes
    }
    pub fn file_bytes(&self) -> usize {
        self.0.bytes.len()
    }
    pub fn sections(&self) -> impl ExactSizeIterator<Item = Section> + '_ {
        self.0.sections()
    }
    pub fn directory(&self, index: usize) -> Option<Directory> {
        self.0.directory(index)
    }
    pub fn at_rva(&self, rva: u32, length: usize) -> Result<&'a [u8], Error> {
        self.0.at_rva(rva, length)
    }
    pub fn file_offset(&self, rva: u32, length: usize) -> Result<usize, Error> {
        let data = self.at_rva(rva, length)?;
        Ok(data.as_ptr() as usize - self.0.bytes.as_ptr() as usize)
    }
}
fn overlap(a: u32, length: u32, b: u32, other: u32) -> bool {
    length != 0
        && other != 0
        && u64::from(a) < u64::from(b) + u64::from(other)
        && u64::from(b) < u64::from(a) + u64::from(length)
}
pub(crate) fn span(
    start: usize,
    length: usize,
    limit: usize,
) -> Result<core::ops::Range<usize>, Error> {
    let end = start.checked_add(length).ok_or(Error::Truncated)?;
    if end > limit {
        return Err(Error::Truncated);
    }
    Ok(start..end)
}
pub(crate) fn u16_at(bytes: &[u8], at: usize) -> Result<u16, Error> {
    Ok(u16::from_le_bytes(
        bytes[span(at, 2, bytes.len())?]
            .try_into()
            .map_err(|_| Error::Truncated)?,
    ))
}
pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(
        bytes[span(at, 4, bytes.len())?]
            .try_into()
            .map_err(|_| Error::Truncated)?,
    ))
}
pub(crate) fn u64_at(bytes: &[u8], at: usize) -> Result<u64, Error> {
    Ok(u64::from_le_bytes(
        bytes[span(at, 8, bytes.len())?]
            .try_into()
            .map_err(|_| Error::Truncated)?,
    ))
}

#[cfg(test)]
mod tests;
