//! Flattened devicetree handoff. Format: Devicetree Specification v0.3,
//! chapter 5. [`VirtBoot`] is the initial QEMU virt ARM64 profile. It
//! deliberately rejects additional memory banks, translated buses, reserved
//! memory nodes and initrds rather than treating their resources as free RAM.
//! [`platform`] accepts boards that have them.
use crate::Region;

pub mod platform;

pub const MAX_BYTES: usize = 2 * 1024 * 1024;
pub const HEADER_BYTES: usize = 40;
pub const VIRT_RAM_BASE: u64 = 0x4000_0000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Header,
    Tree,
    Geometry,
    Profile,
}

fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}
fn wide(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_be_bytes(
        bytes.get(offset..offset.checked_add(8)?)?.try_into().ok()?,
    ))
}

pub fn total_bytes(header: &[u8]) -> Result<usize, Error> {
    let len = word(header, 4).ok_or(Error::Header)? as usize;
    if header.len() < HEADER_BYTES
        || word(header, 0) != Some(0xd00d_feed)
        || !(HEADER_BYTES..=MAX_BYTES).contains(&len)
        || word(header, 20).is_none_or(|v| v < 17)
        || word(header, 24).is_none_or(|v| v > 17)
    {
        return Err(Error::Header);
    }
    Ok(len)
}

fn cstring(bytes: &[u8]) -> Option<(&[u8], usize)> {
    let end = bytes.iter().position(|b| *b == 0)?;
    Some((&bytes[..end], end + 1))
}

fn compatible(value: &[u8], name: &[u8]) -> bool {
    value.last() == Some(&0) && value.split(|b| *b == 0).any(|item| item == name)
}

/// The parts of a tree, inside the bounds its header gives.
#[derive(Clone, Copy, Debug)]
struct Blob<'a> {
    tree: &'a [u8],
    strings: &'a [u8],
    reservations: &'a [u8],
}

enum Token<'a> {
    Begin(&'a [u8]),
    End,
    Property(&'a [u8], &'a [u8]),
    /// The end of the tree, which is also the end of its block.
    Finish,
}

impl<'a> Blob<'a> {
    fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if total_bytes(bytes)? != bytes.len() {
            return Err(Error::Header);
        }
        let field = |offset| word(bytes, offset).ok_or(Error::Header).map(|n| n as usize);
        let structure = field(8)?;
        let strings = field(12)?;
        let reserved = field(16)?;
        let strings_end = strings.checked_add(field(32)?).ok_or(Error::Header)?;
        let structure_end = structure.checked_add(field(36)?).ok_or(Error::Header)?;
        if reserved < HEADER_BYTES
            || reserved % 8 != 0
            || structure % 4 != 0
            || structure < reserved
            || structure_end > strings
            || strings_end > bytes.len()
        {
            return Err(Error::Header);
        }
        let mut reservations_end = reserved;
        loop {
            let item = bytes
                .get(reservations_end..reservations_end + 16)
                .ok_or(Error::Header)?;
            reservations_end += 16;
            if reservations_end > structure {
                return Err(Error::Header);
            }
            let base = wide(item, 0).ok_or(Error::Header)?;
            let size = wide(item, 8).ok_or(Error::Header)?;
            if base == 0 && size == 0 {
                break;
            }
            base.checked_add(size).ok_or(Error::Geometry)?;
        }
        Ok(Self {
            tree: &bytes[structure..structure_end],
            strings: &bytes[strings..strings_end],
            reservations: &bytes[reserved..reservations_end - 16],
        })
    }

    /// Read the token at `p` and move past it and any padding.
    fn token(&self, p: &mut usize) -> Result<Token<'a>, Error> {
        loop {
            let token = word(self.tree, *p).ok_or(Error::Tree)?;
            *p += 4;
            match token {
                1 => {
                    let (name, n) =
                        cstring(self.tree.get(*p..).ok_or(Error::Tree)?).ok_or(Error::Tree)?;
                    *p = (*p + n).next_multiple_of(4);
                    return Ok(Token::Begin(name));
                }
                2 => return Ok(Token::End),
                3 => {
                    let len = word(self.tree, *p).ok_or(Error::Tree)? as usize;
                    let name = word(self.tree, *p + 4).ok_or(Error::Tree)? as usize;
                    let (name, _) =
                        cstring(self.strings.get(name..).ok_or(Error::Tree)?).ok_or(Error::Tree)?;
                    *p += 8;
                    let end = p.checked_add(len).ok_or(Error::Tree)?;
                    let value = self.tree.get(*p..end).ok_or(Error::Tree)?;
                    *p = end.next_multiple_of(4);
                    return Ok(Token::Property(name, value));
                }
                4 => {}
                9 if *p == self.tree.len() => return Ok(Token::Finish),
                _ => return Err(Error::Tree),
            }
        }
    }

    fn reserved(self) -> impl Iterator<Item = Region> + 'a {
        self.reservations.chunks_exact(16).map(|r| Region {
            base: wide(r, 0).expect("validated address"),
            length: wide(r, 8).expect("validated extent"),
            kind: 2,
        })
    }
}

fn register(value: Option<&[u8]>) -> Result<Region, Error> {
    let value = value.ok_or(Error::Geometry)?;
    if value.len() != 16 {
        return Err(Error::Profile);
    }
    let base = wide(value, 0).ok_or(Error::Geometry)?;
    let length = wide(value, 8).ok_or(Error::Geometry)?;
    if length == 0 || base.checked_add(length).is_none() {
        return Err(Error::Geometry);
    }
    Ok(Region {
        base,
        length,
        kind: 1,
    })
}

#[derive(Default)]
struct Node<'a> {
    name: &'a [u8],
    reg: Option<&'a [u8]>,
    compatible: Option<&'a [u8]>,
    device_type: Option<&'a [u8]>,
    status: Option<&'a [u8]>,
    clocks: Option<&'a [u8]>,
    clock_names: Option<&'a [u8]>,
    phandle: Option<&'a [u8]>,
    frequency: Option<&'a [u8]>,
    clock_cells: Option<&'a [u8]>,
}
impl Node<'_> {
    fn enabled(&self) -> bool {
        self.status.is_none_or(|s| s == b"okay\0" || s == b"ok\0")
    }
}

#[derive(Clone, Copy, Debug)]
pub struct VirtBoot<'a> {
    pub ram: Region,
    pub uart: Region,
    pub uart_hz: u32,
    blob: Blob<'a>,
}

impl<'a> VirtBoot<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let blob = Blob::parse(bytes)?;
        let mut p = 0;
        let mut depth = 0usize;
        let mut root_seen = false;
        let mut root_closed = false;
        let mut root_children = false;
        let mut node_children = false;
        let (mut root_address, mut root_size, mut root_compatible) = (None, None, None);
        let mut node = Node::default();
        let (mut ram, mut uart, mut clock, mut uart_clock) = (None, None, None, None);
        loop {
            match blob.token(&mut p)? {
                Token::Begin(name) => {
                    if depth == 0 {
                        if root_seen || !name.is_empty() {
                            return Err(Error::Tree);
                        }
                        root_seen = true;
                    } else if depth == 1 {
                        root_children = true;
                        node_children = false;
                        if name.is_empty()
                            || root_address != Some(2)
                            || root_size != Some(2)
                            || !root_compatible.is_some_and(|v| compatible(v, b"linux,dummy-virt"))
                        {
                            return Err(Error::Profile);
                        }
                        if name.split(|b| *b == b'@').next() == Some(b"reserved-memory") {
                            return Err(Error::Profile);
                        }
                        node = Node {
                            name,
                            ..Node::default()
                        };
                    } else if depth == 2 {
                        node_children = true;
                    }
                    depth += 1;
                }
                Token::End => {
                    depth = depth.checked_sub(1).ok_or(Error::Tree)?;
                    if depth == 0 {
                        root_closed = true;
                    } else if depth == 1 && node.enabled() {
                        if node.device_type == Some(b"memory\0") {
                            if ram.replace(register(node.reg)?).is_some() {
                                return Err(Error::Profile);
                            }
                        }
                        if node.compatible.is_some_and(|v| compatible(v, b"arm,pl011")) {
                            if uart.replace(register(node.reg)?).is_some() {
                                return Err(Error::Profile);
                            }
                            let clocks = node.clocks.ok_or(Error::Profile)?;
                            if clocks.len() != 8
                                || word(clocks, 0) != word(clocks, 4)
                                || node.clock_names != Some(b"uartclk\0apb_pclk\0")
                            {
                                return Err(Error::Profile);
                            }
                            uart_clock = word(clocks, 0);
                        }
                        if node
                            .compatible
                            .is_some_and(|v| compatible(v, b"fixed-clock"))
                        {
                            if node.clock_cells != Some(&[0; 4])
                                || clock.is_some()
                                || node.phandle.is_none_or(|v| v.len() != 4)
                                || node.frequency.is_none_or(|v| v.len() != 4)
                            {
                                return Err(Error::Profile);
                            }
                            clock = Some((
                                node.phandle
                                    .and_then(|v| word(v, 0))
                                    .ok_or(Error::Profile)?,
                                node.frequency
                                    .and_then(|v| word(v, 0))
                                    .ok_or(Error::Profile)?,
                            ));
                        }
                    }
                }
                Token::Property(name, value) => {
                    if depth == 0 {
                        return Err(Error::Tree);
                    }
                    if depth == 1 {
                        if root_children {
                            return Err(Error::Tree);
                        }
                        match name {
                            b"#address-cells" => {
                                if value.len() != 4 || root_address.is_some() {
                                    return Err(Error::Tree);
                                }
                                root_address = word(value, 0);
                            }
                            b"#size-cells" => {
                                if value.len() != 4 || root_size.is_some() {
                                    return Err(Error::Tree);
                                }
                                root_size = word(value, 0);
                            }
                            b"compatible" => {
                                if root_compatible.replace(value).is_some() {
                                    return Err(Error::Tree);
                                }
                            }
                            _ => {}
                        }
                    } else if depth == 2 {
                        if node_children {
                            return Err(Error::Tree);
                        }
                        if node.name == b"chosen"
                            && matches!(name, b"linux,initrd-start" | b"linux,initrd-end")
                        {
                            return Err(Error::Profile);
                        }
                        let field = match name {
                            b"reg" => &mut node.reg,
                            b"device_type" => &mut node.device_type,
                            b"compatible" => &mut node.compatible,
                            b"status" => &mut node.status,
                            b"clocks" => &mut node.clocks,
                            b"clock-names" => &mut node.clock_names,
                            b"phandle" => &mut node.phandle,
                            b"clock-frequency" => &mut node.frequency,
                            b"#clock-cells" => &mut node.clock_cells,
                            _ => continue,
                        };
                        if field.replace(value).is_some() {
                            return Err(Error::Tree);
                        }
                    } else if name == b"device_type" && value == b"memory\0" {
                        return Err(Error::Profile);
                    }
                }
                Token::Finish if root_closed && depth == 0 => break,
                Token::Finish => return Err(Error::Tree),
            }
        }
        let ram = ram.ok_or(Error::Profile)?;
        let mut uart = uart.ok_or(Error::Profile)?;
        let (clock_id, uart_hz) = clock.ok_or(Error::Profile)?;
        if clock_id == 0
            || uart_clock != Some(clock_id)
            || uart_hz == 0
            || ram.base != VIRT_RAM_BASE
            || ram.end() > 1u64 << 32
            || ram.length % 4096 != 0
            || ram.length < MAX_BYTES as u64
            || uart.base == 0
            || uart.base % 4096 != 0
            || uart.length < 4096
            || uart.end() > VIRT_RAM_BASE
        {
            return Err(Error::Profile);
        }
        uart.kind = 2;
        Ok(Self {
            ram,
            uart,
            uart_hz,
            blob,
        })
    }

    pub fn regions(&self) -> impl Iterator<Item = Region> + '_ {
        core::iter::once(self.ram).chain(self.blob.reserved())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};

    #[derive(Default)]
    pub(super) struct Tree {
        structure: Vec<u8>,
        strings: Vec<u8>,
    }

    impl Tree {
        fn word(&mut self, value: u32) {
            self.structure.extend(value.to_be_bytes());
        }
        fn pad(&mut self) {
            self.structure
                .resize(self.structure.len().next_multiple_of(4), 0);
        }
        pub(in crate::fdt) fn begin(&mut self, name: &[u8]) {
            self.word(1);
            self.structure.extend(name);
            self.structure.push(0);
            self.pad();
        }
        pub(in crate::fdt) fn end(&mut self) {
            self.word(2);
        }
        pub(in crate::fdt) fn prop(&mut self, name: &[u8], value: &[u8]) {
            let offset = self.strings.len() as u32;
            self.strings.extend(name);
            self.strings.push(0);
            self.word(3);
            self.word(value.len() as u32);
            self.word(offset);
            self.structure.extend(value);
            self.pad();
        }
        fn reg(&mut self, base: u64, length: u64) {
            let mut pair = [0; 16];
            pair[..8].copy_from_slice(&base.to_be_bytes());
            pair[8..].copy_from_slice(&length.to_be_bytes());
            self.prop(b"reg", &pair);
        }
        fn finish(self) -> Vec<u8> {
            self.finish_with(0x4010_0000, 0x1000)
        }
        pub(in crate::fdt) fn finish_with(mut self, base: u64, length: u64) -> Vec<u8> {
            self.end();
            self.word(9);
            let mut bytes = vec![0; 40];
            // One reserved extent, then the required zero terminator.
            bytes.extend(base.to_be_bytes());
            bytes.extend(length.to_be_bytes());
            bytes.extend([0; 16]);
            let structure = bytes.len() as u32;
            bytes.extend(&self.structure);
            let strings = bytes.len() as u32;
            bytes.extend(&self.strings);
            let fields = [
                0xd00d_feed,
                bytes.len() as u32,
                structure,
                strings,
                40,
                17,
                16,
                0,
                self.strings.len() as u32,
                self.structure.len() as u32,
            ];
            for (i, value) in fields.into_iter().enumerate() {
                bytes[i * 4..i * 4 + 4].copy_from_slice(&value.to_be_bytes());
            }
            bytes
        }
    }

    fn tree() -> Tree {
        let mut t = Tree::default();
        t.begin(b"");
        t.prop(b"compatible", b"linux,dummy-virt\0");
        t.prop(b"#address-cells", &2u32.to_be_bytes());
        t.prop(b"#size-cells", &2u32.to_be_bytes());
        t.begin(b"memory@40000000");
        t.reg(VIRT_RAM_BASE, 0x1000_0000);
        t.prop(b"device_type", b"memory\0");
        t.end();
        t.begin(b"uart@9000000");
        t.prop(b"compatible", b"arm,pl011\0arm,primecell\0");
        t.reg(0x0900_0000, 0x1000);
        t.prop(b"clock-names", b"uartclk\0apb_pclk\0");
        t.prop(b"clocks", &[0, 0, 0, 1, 0, 0, 0, 1]);
        t.end();
        t.begin(b"clock");
        t.prop(b"compatible", b"fixed-clock\0");
        t.prop(b"phandle", &1u32.to_be_bytes());
        t.prop(b"#clock-cells", &[0; 4]);
        t.prop(b"clock-frequency", &24_000_000u32.to_be_bytes());
        t.end();
        t
    }

    #[test]
    fn reads_ram_uart_and_firmware_reservation() {
        let bytes = tree().finish();
        let boot = VirtBoot::parse(&bytes).unwrap();
        assert_eq!(
            boot.ram,
            Region {
                base: VIRT_RAM_BASE,
                length: 0x1000_0000,
                kind: 1
            }
        );
        assert_eq!(
            boot.uart,
            Region {
                base: 0x0900_0000,
                length: 0x1000,
                kind: 2
            }
        );
        assert_eq!(boot.uart_hz, 24_000_000);
        assert_eq!(
            boot.regions().collect::<Vec<_>>(),
            vec![
                boot.ram,
                Region {
                    base: 0x4010_0000,
                    length: 0x1000,
                    kind: 2
                }
            ]
        );
    }

    #[test]
    fn refuses_truncation_overflow_and_malformed_reservation() {
        let bytes = tree().finish();
        for end in 0..bytes.len() {
            assert!(VirtBoot::parse(&bytes[..end]).is_err());
        }
        let mut bad = bytes.clone();
        bad[40..48].copy_from_slice(&u64::MAX.to_be_bytes());
        assert!(matches!(VirtBoot::parse(&bad), Err(Error::Geometry)));
        let mut bad = bytes.clone();
        bad[56..64].copy_from_slice(&1u64.to_be_bytes());
        assert!(matches!(VirtBoot::parse(&bad), Err(Error::Header)));
        let mut bad = bytes;
        bad[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(VirtBoot::parse(&bad), Err(Error::Header)));
    }

    #[test]
    fn refuses_unknown_profile_residents_and_ambiguous_ram() {
        let mut t = tree();
        t.begin(b"reserved-memory");
        t.end();
        assert!(matches!(VirtBoot::parse(&t.finish()), Err(Error::Profile)));
        let mut t = tree();
        t.begin(b"chosen");
        t.prop(b"linux,initrd-start", &0x4100_0000u64.to_be_bytes());
        t.end();
        assert!(matches!(VirtBoot::parse(&t.finish()), Err(Error::Profile)));
        let mut t = tree();
        t.begin(b"memory@60000000");
        t.reg(0x6000_0000, 4096);
        t.prop(b"device_type", b"memory\0");
        t.end();
        assert!(matches!(VirtBoot::parse(&t.finish()), Err(Error::Profile)));
    }
}
