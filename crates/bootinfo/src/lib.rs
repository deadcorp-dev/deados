//! Borrowed, allocation-free firmware handoff decoding. Payload ownership stays with
//! the boot owner; a module descriptor never grants access to its address.
#![no_std]
#![forbid(unsafe_code)]

pub mod fdt;

/// Native DeadBoot v1 keeps the existing bounded, little-endian tag layout.
/// The entry magic and header version distinguish it from Multiboot2.
pub const DEADBOOT: u32 = u32::from_le_bytes(*b"DEAD");
pub const VERSION: u32 = 1;
/// Optional native desktop source. This never describes mapped memory.
pub const DESKTOP_TAG: u32 = u32::from_le_bytes(*b"DBDS");
pub const FIRMWARE_TAG: u32 = u32::from_le_bytes(*b"DBFW");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Firmware {
    Bios = 1,
    Uefi = 2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Header,
    Tag,
    End,
    Duplicate,
    String,
    Memory,
    Framebuffer,
    Module,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Region {
    pub base: u64,
    pub length: u64,
    pub kind: u32,
}
impl Region {
    pub fn end(self) -> u64 {
        self.base + self.length
    }
    pub fn usable(self) -> bool {
        self.kind == 1
    }
    pub fn overlaps(self, start: u64, end: u64) -> bool {
        self.length != 0 && start < end && self.base < end && start < self.end()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Module<'a> {
    pub start: u64,
    pub end: u64,
    pub command: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Framebuffer {
    /// RGBX wire order. Software composition always uses BGRX.
    pub rgb: bool,
    pub address: u64,
    pub pitch: u32,
    pub width: u32,
    pub height: u32,
}
impl Framebuffer {
    /// Swap red and blue at scanout boundaries. The inverse is identical.
    pub fn convert(self, color: u32) -> u32 {
        if self.rgb {
            color.swap_bytes().rotate_right(8)
        } else {
            color
        }
    }
    pub fn valid_extent(self) -> bool {
        self.address != 0
            && self.address & 3 == 0
            && self
                .address
                .checked_add(self.bytes())
                .is_some_and(|end| end <= 1 << 32 || (self.address >= 1 << 32 && end <= 1 << 47))
    }

    pub fn bytes(self) -> u64 {
        u64::from(self.pitch) * u64::from(self.height)
    }
    pub fn end(self) -> u64 {
        self.address + self.bytes()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BootInfo<'a> {
    tags: &'a [u8],
    memory: &'a [u8],
    stride: usize,
    command: &'a str,
    framebuffer: Option<Framebuffer>,
    desktop: Option<(u32, u32)>,
    firmware: Firmware,
}

impl<'a> BootInfo<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        Self::decode(bytes, 0)
    }
    pub fn native(bytes: &'a [u8]) -> Result<Self, Error> {
        Self::decode(bytes, VERSION)
    }
    fn decode(bytes: &'a [u8], version: u32) -> Result<Self, Error> {
        if bytes.len() < 16
            || bytes.len() > 1 << 20
            || bytes.len() & 7 != 0
            || u32_at(bytes, 0)? as usize != bytes.len()
            || u32_at(bytes, 4)? != version
        {
            return Err(Error::Header);
        }
        let mut memory = None;
        let mut command = None;
        let mut framebuffer = None;
        let mut firmware = None;
        let mut desktop = None;
        let mut offset = 8;
        let mut ended = false;
        while offset < bytes.len() {
            let kind = u32_at(bytes, offset)?;
            let size = u32_at(bytes, offset + 4)? as usize;
            if size < 8 {
                return Err(Error::Tag);
            }
            let end = offset.checked_add(size).ok_or(Error::Tag)?;
            let tag = bytes.get(offset..end).ok_or(Error::Tag)?;
            offset = end.checked_add(7).ok_or(Error::Tag)? & !7;
            if offset > bytes.len() {
                return Err(Error::Tag);
            }
            match kind {
                DESKTOP_TAG if version == VERSION => {
                    if desktop.is_some() || size != 16 {
                        return Err(Error::Tag);
                    }
                    let (w, h) = (u32_at(tag, 8)?, u32_at(tag, 12)?);
                    if !(640..=8192).contains(&w) || !(480..=8192).contains(&h) {
                        return Err(Error::Tag);
                    }
                    desktop = Some((w, h));
                }
                FIRMWARE_TAG if version == VERSION => {
                    if firmware.is_some() || size != 12 {
                        return Err(Error::Tag);
                    }
                    firmware = Some(match u32_at(tag, 8)? {
                        1 => Firmware::Bios,
                        2 => Firmware::Uefi,
                        _ => return Err(Error::Tag),
                    });
                }
                0 => {
                    if size != 8 || offset != bytes.len() {
                        return Err(Error::End);
                    }
                    ended = true;
                }
                1 => {
                    if command.is_some() {
                        return Err(Error::Duplicate);
                    }
                    command = Some(string(&tag[8..])?);
                }
                3 => {
                    module(tag)?;
                }
                6 => {
                    if memory.is_some() {
                        return Err(Error::Duplicate);
                    }
                    if size < 16 || u32_at(tag, 12)? != 0 {
                        return Err(Error::Memory);
                    }
                    let stride = u32_at(tag, 8)? as usize;
                    if stride < 24 || (size - 16) % stride != 0 || size == 16 {
                        return Err(Error::Memory);
                    }
                    for entry in tag[16..].chunks_exact(stride) {
                        let base = u64_at(entry, 0)?;
                        let length = u64_at(entry, 8)?;
                        base.checked_add(length).ok_or(Error::Memory)?;
                    }
                    memory = Some((&tag[16..], stride));
                }
                8 => {
                    if framebuffer.is_some() {
                        return Err(Error::Duplicate);
                    }
                    framebuffer = Some(parse_framebuffer(tag)?);
                }
                _ => {}
            }
        }
        if !ended {
            return Err(Error::End);
        }
        let (memory, stride) = memory.ok_or(Error::Memory)?;
        Ok(Self {
            tags: &bytes[8..],
            memory,
            stride,
            command: command.unwrap_or(""),
            framebuffer,
            desktop,
            firmware: if version == VERSION {
                firmware.ok_or(Error::Tag)?
            } else {
                // The optional Multiboot comparison image is BIOS-only.
                Firmware::Bios
            },
        })
    }
    pub fn desktop(&self) -> Option<(u32, u32)> {
        self.desktop
    }
    pub fn firmware(&self) -> Firmware {
        self.firmware
    }
    pub fn command(&self) -> &'a str {
        self.command
    }
    /// Firmware handoff only. The ACPI owner validates checksums and follows
    /// physical pointers through its separately admitted read interface.
    pub fn acpi_rsdp(&self) -> Option<&'a [u8]> {
        Tags(self.tags)
            .find(|(kind, _)| *kind == 15)
            .or_else(|| Tags(self.tags).find(|(kind, _)| *kind == 14))
            .map(|(_, tag)| &tag[8..])
    }
    pub fn framebuffer(&self) -> Option<Framebuffer> {
        self.framebuffer
    }
    pub fn regions(&self) -> impl Iterator<Item = Region> + '_ {
        self.memory.chunks_exact(self.stride).map(|p| Region {
            base: u64_at(p, 0).expect("validated region"),
            length: u64_at(p, 8).expect("validated region"),
            kind: u32_at(p, 16).expect("validated region"),
        })
    }
    pub fn modules(&self) -> impl Iterator<Item = Module<'a>> + '_ {
        Tags(self.tags).filter_map(|(kind, bytes)| {
            (kind == 3).then(|| module(bytes).expect("validated module"))
        })
    }
    /// Full usable coverage with no conflicting firmware reservation. Adjacent
    /// usable records can jointly cover the interval; holes never become RAM.
    pub fn usable_range(&self, start: u64, bytes: u64) -> bool {
        let Some(end) = start.checked_add(bytes) else {
            return false;
        };
        if bytes == 0
            || self
                .regions()
                .any(|r| !r.usable() && r.overlaps(start, end))
        {
            return false;
        }
        let mut cursor = start;
        loop {
            let next = self
                .regions()
                .filter(|r| r.usable() && r.base <= cursor && r.end() > cursor)
                .map(Region::end)
                .max()
                .unwrap_or(cursor);
            if next >= end {
                return true;
            }
            if next == cursor {
                return false;
            }
            cursor = next;
        }
    }
}

struct Tags<'a>(&'a [u8]);
impl<'a> Iterator for Tags<'a> {
    type Item = (u32, &'a [u8]);
    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let kind = u32_at(self.0, 0).ok()?;
        let size = u32_at(self.0, 4).ok()? as usize;
        let tag = &self.0[..size];
        self.0 = &self.0[(size + 7) & !7..];
        Some((kind, tag))
    }
}
fn module(tag: &[u8]) -> Result<Module<'_>, Error> {
    if tag.len() < 17 {
        return Err(Error::Module);
    }
    let start = u32_at(tag, 8)? as u64;
    let end = u32_at(tag, 12)? as u64;
    if start >= end {
        return Err(Error::Module);
    }
    Ok(Module {
        start,
        end,
        command: string(&tag[16..])?,
    })
}
fn string(bytes: &[u8]) -> Result<&str, Error> {
    let end = bytes.iter().position(|b| *b == 0).ok_or(Error::String)?;
    core::str::from_utf8(&bytes[..end]).map_err(|_| Error::String)
}
fn parse_framebuffer(tag: &[u8]) -> Result<Framebuffer, Error> {
    if tag.len() < 38 || tag[28] != 32 || tag[29] != 1 {
        return Err(Error::Framebuffer);
    }
    let rgb = match tag[32..38] {
        [16, 8, 8, 8, 0, 8] => false,
        [0, 8, 8, 8, 16, 8] => true,
        _ => return Err(Error::Framebuffer),
    };
    let value = Framebuffer {
        rgb,
        address: u64_at(tag, 8)?,
        pitch: u32_at(tag, 16)?,
        width: u32_at(tag, 20)?,
        height: u32_at(tag, 24)?,
    };
    if !value.valid_extent()
        || value.width == 0
        || value.height == 0
        || value.width > 8192
        || value.height > 8192
        || value.pitch & 3 != 0
        || value.pitch < value.width.checked_mul(4).ok_or(Error::Framebuffer)?
    {
        return Err(Error::Framebuffer);
    }
    Ok(value)
}
fn u32_at(bytes: &[u8], offset: usize) -> Result<u32, Error> {
    Ok(u32::from_le_bytes(
        bytes
            .get(offset..offset + 4)
            .ok_or(Error::Tag)?
            .try_into()
            .map_err(|_| Error::Tag)?,
    ))
}
fn u64_at(bytes: &[u8], offset: usize) -> Result<u64, Error> {
    Ok(u64::from_le_bytes(
        bytes
            .get(offset..offset + 8)
            .ok_or(Error::Tag)?
            .try_into()
            .map_err(|_| Error::Tag)?,
    ))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};
    fn tag(out: &mut Vec<u8>, kind: u32, data: &[u8]) {
        out.extend(kind.to_le_bytes());
        out.extend(((data.len() + 8) as u32).to_le_bytes());
        out.extend(data);
        out.resize(out.len().next_multiple_of(8), 0);
    }
    fn input(entries: &[(u64, u64, u32)]) -> Vec<u8> {
        let mut out = vec![0; 8];
        let mut map = vec![];
        map.extend(24u32.to_le_bytes());
        map.extend(0u32.to_le_bytes());
        for &(base, length, kind) in entries {
            map.extend(base.to_le_bytes());
            map.extend(length.to_le_bytes());
            map.extend(kind.to_le_bytes());
            map.extend([0; 4]);
        }
        tag(&mut out, 6, &map);
        tag(&mut out, 0, &[]);
        let length = out.len() as u32;
        out[..4].copy_from_slice(&length.to_le_bytes());
        out
    }
    #[test]
    fn framebuffer_requires_owned_address_and_complete_bgrx_rows() {
        let mut tag = [0; 38];
        tag[8..16].copy_from_slice(&0xe0000000u64.to_le_bytes());
        tag[16..20].copy_from_slice(&4096u32.to_le_bytes());
        tag[20..24].copy_from_slice(&800u32.to_le_bytes());
        tag[24..28].copy_from_slice(&600u32.to_le_bytes());
        tag[28..].copy_from_slice(&[32, 1, 0, 0, 16, 8, 8, 8, 0, 8]);
        assert_eq!(parse_framebuffer(&tag).unwrap().bytes(), 4096 * 600);
        for address in [0, 0xe0000002, 0xfffff000, u64::MAX - 3] {
            let mut bad = tag;
            bad[8..16].copy_from_slice(&address.to_le_bytes());
            assert_eq!(parse_framebuffer(&bad), Err(Error::Framebuffer));
        }
        for (index, value) in [(16, 1), (17, 12), (28, 24), (29, 0), (32, 0)] {
            let mut bad = tag;
            bad[index] = value;
            assert_eq!(parse_framebuffer(&bad), Err(Error::Framebuffer));
        }
    }

    #[test]
    fn rgbx_and_high_framebuffer_keep_pitch_and_color_order() {
        let mut tag = [0; 38];
        tag[8..16].copy_from_slice(&(1u64 << 33).to_le_bytes());
        tag[16..20].copy_from_slice(&5632u32.to_le_bytes());
        tag[20..24].copy_from_slice(&1366u32.to_le_bytes());
        tag[24..28].copy_from_slice(&768u32.to_le_bytes());
        tag[28..].copy_from_slice(&[32, 1, 0, 0, 0, 8, 8, 8, 16, 8]);
        let frame = parse_framebuffer(&tag).unwrap();
        assert_eq!(frame.bytes(), 5632 * 768);
        assert_eq!(frame.convert(0x00123456), 0x00563412);
        assert_eq!(frame.convert(frame.convert(0x7fabcdef)), 0x7fabcdef);
        tag[8..16].copy_from_slice(&(1u64 << 47).to_le_bytes());
        assert_eq!(parse_framebuffer(&tag), Err(Error::Framebuffer));
    }

    #[test]
    fn usable_coverage_preserves_holes_and_reserved_overlaps() {
        let bytes = input(&[(0x1000, 0x2000, 1), (0x3000, 0x1000, 1), (0x2800, 0x100, 2)]);
        let boot = BootInfo::parse(&bytes).unwrap();
        assert!(boot.usable_range(0x3000, 0x1000));
        assert!(!boot.usable_range(0x2000, 0x2000));
        assert!(!boot.usable_range(0x4000, 1));
        assert!(!boot.usable_range(u64::MAX, 2));
    }
    #[test]
    fn empty_regions_do_not_block_usable_ram_or_overlap_queries() {
        let bytes = input(&[(0x1000, 0x3000, 1), (0x2000, 0, 2)]);
        let boot = BootInfo::parse(&bytes).unwrap();
        assert!(boot.usable_range(0x1000, 0x3000));
        let empty = boot.regions().find(|region| !region.usable()).unwrap();
        assert!(!empty.overlaps(0x1000, 0x4000));
        let ram = boot.regions().find(|region| region.usable()).unwrap();
        assert!(!ram.overlaps(0x2000, 0x2000));
        assert!(!ram.overlaps(0x3000, 0x2000));
        assert!(!ram.overlaps(0x4000, 0x5000));
        assert!(ram.overlaps(0x3fff, 0x4001));
        let bytes = input(&[(0x1000, 0x3000, 1), (0x2000, 1, 2)]);
        assert!(
            !BootInfo::parse(&bytes)
                .unwrap()
                .usable_range(0x1000, 0x3000)
        );
    }
    #[test]
    fn truncation_and_forged_lengths_never_panic() {
        let bytes = input(&[(0, 1 << 30, 1)]);
        for end in 0..bytes.len() {
            assert!(BootInfo::parse(&bytes[..end]).is_err());
        }
        for at in (0..bytes.len()).step_by(4) {
            let mut changed = bytes.clone();
            changed[at..at + 4].fill(0xff);
            let _ = BootInfo::parse(&changed);
        }
    }
    #[test]
    fn region_overflow_and_missing_end_are_rejected() {
        assert_eq!(
            BootInfo::parse(&input(&[(u64::MAX, 2, 1)])).unwrap_err(),
            Error::Memory
        );
        let mut bytes = input(&[(0, 4096, 1)]);
        let at = bytes.len() - 8;
        bytes[at..at + 4].copy_from_slice(&42u32.to_le_bytes());
        assert_eq!(BootInfo::parse(&bytes).unwrap_err(), Error::End);
    }
}
