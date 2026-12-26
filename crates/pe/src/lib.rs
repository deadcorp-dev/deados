//! PE32/PE32+ decoding and image construction, with no process or VM ownership.
//! Parsed file metadata remains immutable throughout mapping and relocation.
#![no_std]
#![forbid(unsafe_code)]
pub mod assembly;
mod exports;
mod image;
mod imports;
mod metadata;
pub mod resources;
pub mod version;
mod tls;
pub mod unwind;
pub use exports::Export;
pub use image::{ImageLayout, Mapped, PagePlan, PatchOverlay};
pub use imports::{Binding, ResolvedImports, Symbol};
pub use metadata::{DiscoveryError, discover_metadata, pack_discovered_metadata};
pub use tls::StaticTls;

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
/// Machine identifiers from the PE/COFF image header. Recognition of an
/// image does not grant permission to execute it on the current processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum Machine {
    I386 = 0x014c,
    Amd64 = 0x8664,
    Arm64 = 0xaa64,
    Riscv64 = 0x5064,
}

impl Machine {
    fn from_coff(value: u16) -> Result<Self, Error> {
        match value {
            0x014c => Ok(Self::I386),
            0x8664 => Ok(Self::Amd64),
            0xaa64 => Ok(Self::Arm64),
            0x5064 => Ok(Self::Riscv64),
            _ => Err(Error::Machine),
        }
    }
    pub const fn pointer_bytes(self) -> usize {
        match self {
            Self::I386 => 4,
            Self::Amd64 | Self::Arm64 | Self::Riscv64 => 8,
        }
    }
    /// Instructions start at multiples of this. RISC-V has compressed ones.
    const fn instruction_alignment(self) -> u32 {
        match self {
            Self::I386 | Self::Amd64 => 1,
            Self::Riscv64 => 2,
            Self::Arm64 => 4,
        }
    }
    pub const fn ordinal_flag(self) -> u64 {
        1 << (self.pointer_bytes() * 8 - 1)
    }
    pub fn address_range(self, base: u64, bytes: u32) -> bool {
        base.checked_add(u64::from(bytes))
            .is_some_and(|end| self != Self::I386 || end <= 1u64 << 32)
    }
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

/// Format metadata for image-section queries, independent of the mapped
/// view, relocation choice and public NT record layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImageMetadata {
    pub machine: u16,
    pub dll_characteristics: u16,
    pub subsystem_major: u16,
    pub subsystem_minor: u16,
    pub os_major: u16,
    pub os_minor: u16,
    pub code_bytes: u32,
    pub loader_flags: u32,
    pub checksum: u32,
}
#[derive(Clone, Copy, Debug)]
pub struct File<'a> {
    source: metadata::Backing<'a>,
    headers: &'a [u8],
    trace: Option<metadata::Trace<'a>>,
    table: usize,
    count: usize,
    directories: usize,
    directory_count: usize,
    machine: Machine,
    sorted_exports: bool,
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
        Self::parse_backing(metadata::Backing::Full(bytes), resource_data, None)
    }
    fn parse_backing(
        source: metadata::Backing<'a>,
        resource_data: bool,
        trace: Option<metadata::Trace<'a>>,
    ) -> Result<Self, Error> {
        let read = |offset, length| metadata::read_traced(source, trace, offset, length);
        if source.length() < 2 || read(0, 2)? != b"MZ" {
            return Err(Error::Signature);
        }
        let nt = u32_at(read(0x3c, 4)?, 0)? as usize;
        if nt < 0x40 || read(nt, 4)? != b"PE\0\0" {
            return Err(Error::Signature);
        }
        let coff = read(nt, 24)?;
        let machine = Machine::from_coff(u16_at(coff, 4)?)?;
        let pe32 = machine == Machine::I386;
        let count = u16_at(coff, 6)? as usize;
        let optional_bytes = u16_at(coff, 20)? as usize;
        let directory_start = if pe32 { 96 } else { 112 };
        if !(1..=96).contains(&count) || optional_bytes < directory_start {
            return Err(Error::OptionalHeader);
        }
        let optional = nt.checked_add(24).ok_or(Error::Truncated)?;
        let opt = read(optional, optional_bytes)?;
        if u16_at(opt, 0)? != if pe32 { 0x10b } else { 0x20b } {
            return Err(Error::OptionalHeader);
        }
        let directory_count = u32_at(opt, directory_start - 4)? as usize;
        if directory_count > 16 || directory_start + directory_count * 8 > optional_bytes {
            return Err(Error::OptionalHeader);
        }
        let section_align = u32_at(opt, 32)?;
        let file_align = u32_at(opt, 36)?;
        // PE sub-page sections must be at the same offsets in both layouts.
        // Only non-executable resource views can share pages this way.
        let flat = resource_data && section_align < 4096;
        if !section_align.is_power_of_two()
            || !file_align.is_power_of_two()
            || (flat && section_align != file_align)
            || (!flat && (section_align < 4096 || !(512..=65536).contains(&file_align)))
            || section_align < file_align
        {
            return Err(Error::Alignment);
        }
        let table = optional
            .checked_add(optional_bytes)
            .ok_or(Error::Truncated)?;
        let sections = span(table, count * 40, source.length())?;
        let image_bytes = u32_at(opt, 56)?;
        let header_bytes = u32_at(opt, 60)?;
        if image_bytes == 0
            || image_bytes > 512 * 1024 * 1024
            || image_bytes % section_align != 0
            || (header_bytes as usize) < sections.end
            || header_bytes > image_bytes
            || header_bytes % file_align != 0
            || header_bytes as usize > source.length()
        {
            return Err(Error::OptionalHeader);
        }
        let headers = read(0, header_bytes as usize)?;
        let result = Self {
            source,
            headers,
            trace,
            table,
            count,
            directories: optional + directory_start,
            directory_count,
            machine,
            sorted_exports: false,
            preferred_base: if pe32 {
                u64::from(u32_at(opt, 28)?)
            } else {
                u64_at(opt, 24)?
            },
            image_bytes,
            header_bytes,
            entry_rva: u32_at(opt, 16)?,
            subsystem: u16_at(opt, 68)?,
            stack_reserve: if pe32 {
                u64::from(u32_at(opt, 72)?)
            } else {
                u64_at(opt, 72)?
            },
            stack_commit: if pe32 {
                u64::from(u32_at(opt, 76)?)
            } else {
                u64_at(opt, 80)?
            },
            characteristics: u16_at(coff, 22)?,
        };
        if !machine.address_range(result.preferred_base, image_bytes) {
            return Err(Error::Address);
        }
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
                        || (flat && section.file_offset != section.rva)
                        || section.file_offset % file_align != 0))
            {
                return Err(Error::Section);
            }
            span(
                section.file_offset as usize,
                section.file_bytes as usize,
                source.length(),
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
            && (result.entry_rva % machine.instruction_alignment() != 0
                || !result.sections().any(|s| {
                    s.executable()
                        && result.entry_rva >= s.rva
                        && result.entry_rva - s.rva < s.file_bytes
                }))
        {
            return Err(Error::Address);
        }
        Ok(result)
    }
    pub const fn machine(&self) -> Machine {
        self.machine
    }

    /// Only a complete source can construct an image. Compact sources
    /// retain checked loader metadata, never pretend to be a full file.
    pub fn full_bytes(&self) -> Option<&'a [u8]> {
        match self.source {
            metadata::Backing::Full(bytes) => Some(bytes),
            _ => None,
        }
    }
    /// Both complete and compact PE sources retain the validated headers.
    /// Read format fields without a payload read or a fresh image mapping.
    pub fn image_metadata(&self) -> Result<ImageMetadata, Error> {
        let nt = u32_at(self.headers, 0x3c)? as usize;
        let opt = nt.checked_add(24).ok_or(Error::Truncated)?;
        let loader = match u16_at(self.headers, opt)? {
            0x20b => 104,
            0x10b => 88,
            _ => return Err(Error::OptionalHeader),
        };
        Ok(ImageMetadata {
            machine: self.machine as u16,
            dll_characteristics: u16_at(self.headers, opt + 70)?,
            subsystem_major: u16_at(self.headers, opt + 48)?,
            subsystem_minor: u16_at(self.headers, opt + 50)?,
            os_major: u16_at(self.headers, opt + 40)?,
            os_minor: u16_at(self.headers, opt + 42)?,
            code_bytes: u32_at(self.headers, opt + 4)?,
            loader_flags: u32_at(self.headers, opt + loader)?,
            checksum: u32_at(self.headers, opt + 64)?,
        })
    }
    pub fn raw_length(&self) -> usize {
        self.source.length()
    }
    pub fn raw_range(&self, offset: usize, length: usize) -> Result<&'a [u8], Error> {
        metadata::read_traced(self.source, self.trace, offset, length)
    }
    pub fn sections(&self) -> impl ExactSizeIterator<Item = Section> + '_ {
        (0..self.count).map(|index| {
            let at = self.table + index * 40;
            Section {
                name: self.headers[at..at + 8]
                    .try_into()
                    .expect("validated section"),
                virtual_bytes: u32_at(self.headers, at + 8).expect("validated section"),
                rva: u32_at(self.headers, at + 12).expect("validated section"),
                file_bytes: u32_at(self.headers, at + 16).expect("validated section"),
                file_offset: u32_at(self.headers, at + 20).expect("validated section"),
                flags: u32_at(self.headers, at + 36).expect("validated section"),
            }
        })
    }
    pub fn directory(&self, index: usize) -> Option<Directory> {
        if index >= self.directory_count {
            return None;
        }
        let at = self.directories + index * 8;
        let rva = u32_at(self.headers, at).expect("validated directory table");
        let bytes = u32_at(self.headers, at + 4).expect("validated directory table");
        (rva != 0 && bytes != 0).then_some(Directory { rva, bytes })
    }
    /// Translate only initialized file bytes; virtual zero-fill is not metadata.
    pub fn at_rva(&self, rva: u32, length: usize) -> Result<&'a [u8], Error> {
        let length = u32::try_from(length).map_err(|_| Error::Address)?;
        let end = rva.checked_add(length).ok_or(Error::Address)?;
        if end <= self.header_bytes {
            return self.raw_range(rva as usize, length as usize);
        }
        let section = self
            .sections()
            .find(|s| rva >= s.rva && end <= s.rva + s.file_bytes)
            .ok_or(Error::Address)?;
        let offset = section.file_offset + (rva - section.rva);
        self.raw_range(offset as usize, length as usize)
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
/// admission. Resources can be read across the supported PE architectures
/// without resolving imports, applying relocations or calling an entry.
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
        self.0.raw_length()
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
        Ok(data.as_ptr() as usize
            - self
                .0
                .full_bytes()
                .expect("complete resource source")
                .as_ptr() as usize)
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
