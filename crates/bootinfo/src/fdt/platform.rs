//! Discovery for boards described only by a device tree: memory, the console,
//! processors and the PCI host bridge. Follows the Devicetree Specification:
//! several RAM banks, reserved memory and buses with translated addresses.
//! Other devices are left to their drivers.
use super::{Blob, Error, Region, Token, compatible, wide, word};

pub const MAX_REGIONS: usize = 64;
/// More processors than this are ignored.
pub const MAX_HARTS: usize = 64;
const MAX_DEPTH: usize = 16;

/// A 16550-compatible console that the firmware has already configured.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Serial {
    pub base: u64,
    /// Registers are `1 << shift` bytes apart and accessed `width` bytes wide.
    pub shift: u32,
    pub width: u32,
}

/// Bus addresses that a PCI host bridge passes on, and where the processor
/// sees them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Window {
    pub bus: u64,
    pub physical: u64,
    pub length: u64,
}

/// A generic PCI Express host bridge. Its configuration space is mapped in
/// memory (ECAM), with one mebibyte for each bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciHost {
    pub configuration: u64,
    pub first_bus: u8,
    pub last_bus: u8,
    pub ports: Option<Window>,
    /// Memory with 32-bit bus addresses.
    pub memory: Option<Window>,
}

#[derive(Clone, Debug)]
pub struct Platform<'a> {
    pub model: &'a str,
    /// The boot loader's options for the kernel.
    pub command: &'a str,
    /// The console named by `/chosen`, or the first supported one if none is.
    pub serial: Option<Serial>,
    /// Counts per second of the processors' time counter, if `/cpus` gives it.
    pub timebase: Option<u64>,
    /// The first supported PCI host bridge.
    pub pci: Option<PciHost>,
    harts: [u64; MAX_HARTS],
    hart_count: usize,
    regions: [Region; MAX_REGIONS],
    count: usize,
}

#[derive(Clone, Copy, Default)]
struct Node<'a> {
    name: &'a [u8],
    /// The node's properties, as offsets into the structure block.
    start: usize,
    end: usize,
    children: bool,
}

/// Visits nodes as they close, when all their properties have been read.
/// `nodes[..depth]` are then the open ancestors, starting with the root.
struct Walk<'a> {
    blob: Blob<'a>,
    at: usize,
    nodes: [Node<'a>; MAX_DEPTH],
    depth: usize,
    started: bool,
}

/// Address and size pairs of a `reg` property.
fn extents(value: &[u8], cells: (usize, usize)) -> Result<impl Iterator<Item = (u64, u64)>, Error> {
    let entry = (cells.0 + cells.1) * 4;
    if value.is_empty() || value.len() % entry != 0 {
        return Err(Error::Geometry);
    }
    let pair = move |v: &[u8]| (number(v, cells.0), number(&v[cells.0 * 4..], cells.1));
    if value
        .chunks_exact(entry)
        .map(pair)
        .any(|(base, length)| base.checked_add(length).is_none())
    {
        return Err(Error::Geometry);
    }
    Ok(value.chunks_exact(entry).map(pair))
}

/// A one or two cell number at the start of a slice already long enough.
fn number(value: &[u8], cells: usize) -> u64 {
    if cells == 1 {
        word(value, 0).map(u64::from)
    } else {
        wide(value, 0)
    }
    .expect("validated cells")
}

impl<'a> Walk<'a> {
    fn new(blob: Blob<'a>) -> Self {
        Self {
            blob,
            at: 0,
            nodes: [Node::default(); MAX_DEPTH],
            depth: 0,
            started: false,
        }
    }

    /// The level of the next node to close, or `None` after the whole tree.
    fn next(&mut self) -> Result<Option<usize>, Error> {
        loop {
            match self.blob.token(&mut self.at)? {
                Token::Begin(name) => {
                    // Only the root is unnamed, and it has no sibling.
                    if (self.depth == 0) != name.is_empty() || (self.depth == 0 && self.started) {
                        return Err(Error::Tree);
                    }
                    if self.depth == MAX_DEPTH {
                        return Err(Error::Profile);
                    }
                    if let Some(parent) = self.depth.checked_sub(1) {
                        self.nodes[parent].children = true;
                    }
                    self.nodes[self.depth] = Node {
                        name,
                        start: self.at,
                        end: self.at,
                        children: false,
                    };
                    self.started = true;
                    self.depth += 1;
                }
                Token::Property(..) => {
                    let open = self.depth.checked_sub(1).ok_or(Error::Tree)?;
                    // Properties precede child nodes.
                    if self.nodes[open].children {
                        return Err(Error::Tree);
                    }
                    self.nodes[open].end = self.at;
                }
                Token::End => {
                    self.depth = self.depth.checked_sub(1).ok_or(Error::Tree)?;
                    return Ok(Some(self.depth));
                }
                Token::Finish if self.started && self.depth == 0 => return Ok(None),
                Token::Finish => return Err(Error::Tree),
            }
        }
    }

    fn get(&self, level: usize, name: &[u8]) -> Option<&'a [u8]> {
        let node = &self.nodes[level];
        let mut at = node.start;
        while at < node.end {
            match self.blob.token(&mut at) {
                Ok(Token::Property(key, value)) if key == name => return Some(value),
                Ok(Token::Property(..)) => {}
                _ => return None,
            }
        }
        None
    }

    fn cell(&self, level: usize, name: &[u8], default: u32) -> Result<u32, Error> {
        match self.get(level, name) {
            None => Ok(default),
            Some(value) if value.len() == 4 => word(value, 0).ok_or(Error::Tree),
            Some(_) => Err(Error::Tree),
        }
    }

    /// Cells in the addresses and sizes of this node's children. The defaults
    /// are the specification's; parents never pass their values down.
    fn cells(&self, level: usize) -> Result<(usize, usize), Error> {
        let address = self.cell(level, b"#address-cells", 2)?;
        let size = self.cell(level, b"#size-cells", 1)?;
        if !matches!(address, 1 | 2) || !matches!(size, 1 | 2) {
            return Err(Error::Profile);
        }
        Ok((address as usize, size as usize))
    }

    fn enabled(&self, level: usize) -> bool {
        self.get(level, b"status")
            .is_none_or(|s| s == b"okay\0" || s == b"ok\0")
    }

    fn is_path(&self, level: usize, path: &[u8]) -> bool {
        self.nodes[..=level]
            .iter()
            .map(|node| node.name)
            .eq(path.split(|b| *b == b'/'))
    }

    /// Follow every bus between a device and the root. `None` means that the
    /// processor cannot reach the whole range directly.
    fn translate(&self, level: usize, base: u64, length: u64) -> Result<Option<u64>, Error> {
        let mut base = base;
        for bus in (1..level).rev() {
            let Some(ranges) = self.get(bus, b"ranges") else {
                return Ok(None);
            };
            // An empty property means that both sides use the same addresses.
            if ranges.is_empty() {
                continue;
            }
            let (child, size) = self.cells(bus)?;
            let (parent, _) = self.cells(bus - 1)?;
            let entry = (child + parent + size) * 4;
            if ranges.len() % entry != 0 {
                return Err(Error::Geometry);
            }
            let end = base.checked_add(length).ok_or(Error::Geometry)?;
            let mut target = None;
            for range in ranges.chunks_exact(entry) {
                let from = number(range, child);
                let to = number(&range[child * 4..], parent);
                let extent = number(&range[(child + parent) * 4..], size);
                let limit = from.checked_add(extent).ok_or(Error::Geometry)?;
                to.checked_add(extent).ok_or(Error::Geometry)?;
                if base >= from && end <= limit {
                    target = Some(to + (base - from));
                    break;
                }
            }
            let Some(address) = target else {
                return Ok(None);
            };
            base = address;
        }
        Ok(Some(base))
    }

    fn serial(&self, level: usize) -> Result<Option<Serial>, Error> {
        let known = |v| {
            // The second is the BPI-F3's: a 16550 with 32-bit registers.
            compatible(v, b"ns16550a") || compatible(v, b"intel,xscale-uart")
        };
        if !self.get(level, b"compatible").is_some_and(known)
            || !(0..=level).all(|n| self.enabled(n))
        {
            return Ok(None);
        }
        let reg = self.get(level, b"reg").ok_or(Error::Geometry)?;
        let (base, length) = extents(reg, self.cells(level - 1)?)?
            .next()
            .ok_or(Error::Geometry)?;
        let shift = self.cell(level, b"reg-shift", 0)?;
        let width = self.cell(level, b"reg-io-width", 1)?;
        if !matches!((width, shift), (1, 0..=2) | (4, 2))
            || length < (7 << shift) + u64::from(width)
        {
            return Ok(None);
        }
        Ok(self
            .translate(level, base, length)?
            .filter(|base| base % u64::from(width) == 0)
            .map(|base| Serial { base, shift, width }))
    }

    /// The firmware's number for a processor that can run the kernel.
    fn hart(&self, level: usize) -> Result<Option<u64>, Error> {
        if level != 2
            || self.nodes[1].name != b"cpus"
            || self.get(level, b"device_type") != Some(b"cpu\0")
            || self.get(level, b"mmu-type") == Some(b"riscv,none\0")
            || !self.enabled(level)
        {
            return Ok(None);
        }
        let reg = self.get(level, b"reg").ok_or(Error::Geometry)?;
        let cells = self.cell(1, b"#address-cells", 2)? as usize;
        if !matches!(cells, 1 | 2) || reg.len() != cells * 4 {
            return Err(Error::Geometry);
        }
        Ok(Some(number(reg, cells)))
    }

    fn pci(&self, level: usize) -> Result<Option<PciHost>, Error> {
        if !self
            .get(level, b"compatible")
            .is_some_and(|v| compatible(v, b"pci-host-ecam-generic"))
            || !(0..=level).all(|n| self.enabled(n))
            // Drivers do not maintain the caches yet.
            || (0..=level).any(|n| self.get(n, b"dma-noncoherent").is_some())
        {
            return Ok(None);
        }
        let parent = self.cells(level - 1)?;
        let reg = self.get(level, b"reg").ok_or(Error::Geometry)?;
        let (base, length) = extents(reg, parent)?.next().ok_or(Error::Geometry)?;
        let (first, last) = match self.get(level, b"bus-range") {
            None => (0, 255),
            Some(v) if v.len() == 8 => (number(v, 1), number(&v[4..], 1)),
            Some(_) => return Err(Error::Geometry),
        };
        let buses = length >> 20;
        if first > last || last > 255 || buses == 0 {
            return Err(Error::Geometry);
        }
        let Some(configuration) = self.translate(level, base, length)? else {
            return Ok(None);
        };
        let mut host = PciHost {
            configuration,
            first_bus: first as u8,
            last_bus: last.min(first + buses - 1) as u8,
            ports: None,
            memory: None,
        };
        // Each entry has a bus address of three cells, of which the first
        // names the address space.
        let ranges = self.get(level, b"ranges").unwrap_or(&[]);
        let entry = (3 + parent.0 + 2) * 4;
        if ranges.len() % entry != 0 {
            return Err(Error::Geometry);
        }
        for range in ranges.chunks_exact(entry) {
            let bus = number(&range[4..], 2);
            let physical = number(&range[12..], parent.0);
            let length = number(&range[12 + parent.0 * 4..], 2);
            if length == 0
                || bus.checked_add(length).is_none()
                || physical.checked_add(length).is_none()
            {
                return Err(Error::Geometry);
            }
            let window = match number(range, 1) >> 24 & 3 {
                1 => &mut host.ports,
                2 => &mut host.memory,
                _ => continue,
            };
            if window.is_none() {
                *window = self
                    .translate(level, physical, length)?
                    .map(|physical| Window {
                        bus,
                        physical,
                        length,
                    });
            }
        }
        Ok(Some(host))
    }
}

impl<'a> Blob<'a> {
    /// The value of one string property, without its terminator.
    fn text(self, path: &[u8], name: &[u8]) -> Result<Option<&'a [u8]>, Error> {
        let mut walk = Walk::new(self);
        while let Some(level) = walk.next()? {
            if walk.is_path(level, path) {
                return match walk.get(level, name) {
                    None => Ok(None),
                    Some(value) => value.strip_suffix(b"\0").map(Some).ok_or(Error::Tree),
                };
            }
        }
        Ok(None)
    }

    /// The path in `/chosen`. It may start with an alias and may end with
    /// line settings, as in `serial0:115200n8`.
    fn console(self) -> Result<Option<&'a [u8]>, Error> {
        let Some(value) = self.text(b"/chosen", b"stdout-path")? else {
            return Ok(None);
        };
        let path = value.split(|b| *b == b':').next().unwrap_or(value);
        if path.starts_with(b"/") {
            return Ok(Some(path));
        }
        // An alias that is not defined names no device.
        Ok(Some(self.text(b"/aliases", path)?.unwrap_or(path)))
    }
}

impl<'a> Platform<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let blob = Blob::parse(bytes)?;
        let console = blob.console()?;
        let mut platform = Self {
            model: "unknown",
            command: blob
                .text(b"/chosen", b"bootargs")?
                .and_then(|v| core::str::from_utf8(v).ok())
                .unwrap_or(""),
            serial: None,
            timebase: None,
            pci: None,
            harts: [0; MAX_HARTS],
            hart_count: 0,
            regions: [Region {
                base: 0,
                length: 0,
                kind: 2,
            }; MAX_REGIONS],
            count: 0,
        };
        for region in blob.reserved() {
            platform.add(region)?;
        }
        let mut walk = Walk::new(blob);
        while let Some(level) = walk.next()? {
            if level == 0 {
                if let Some(model) = walk.get(0, b"model") {
                    platform.model = model
                        .strip_suffix(b"\0")
                        .and_then(|v| core::str::from_utf8(v).ok())
                        .ok_or(Error::Tree)?;
                }
                continue;
            }
            if level == 1
                && walk.nodes[1].name == b"cpus"
                && let Some(value) = walk.get(1, b"timebase-frequency")
            {
                if !matches!(value.len(), 4 | 8) {
                    return Err(Error::Tree);
                }
                platform.timebase = Some(number(value, value.len() / 4)).filter(|&rate| rate != 0);
            }
            let memory = level == 1 && walk.get(level, b"device_type") == Some(b"memory\0");
            if memory && walk.enabled(level) {
                let reg = walk.get(level, b"reg").ok_or(Error::Geometry)?;
                for (base, length) in extents(reg, walk.cells(0)?)? {
                    platform.add(Region {
                        base,
                        length,
                        kind: 1,
                    })?;
                }
            }
            if level == 2 && walk.nodes[1].name == b"reserved-memory" {
                // Ignoring a reservation would hand out memory in use, so
                // refuse a layout whose addresses are not physical ones.
                if walk.get(1, b"ranges").is_some_and(|v| !v.is_empty()) {
                    return Err(Error::Profile);
                }
                // A node with only a size asks for memory from any place.
                // It has no address and no user until a driver claims it.
                if let Some(reg) = walk.get(level, b"reg") {
                    for (base, length) in extents(reg, walk.cells(1)?)? {
                        platform.add(Region {
                            base,
                            length,
                            kind: 2,
                        })?;
                    }
                }
            }
            if platform.serial.is_none() && console.is_none_or(|path| walk.is_path(level, path)) {
                platform.serial = walk.serial(level)?;
            }
            if platform.pci.is_none() {
                // Starting must not depend on PCI, so ignore a bridge that
                // makes no sense.
                platform.pci = walk.pci(level).unwrap_or(None);
            }
            if let Some(hart) = walk.hart(level)?
                && let Some(slot) = platform.harts.get_mut(platform.hart_count)
            {
                *slot = hart;
                platform.hart_count += 1;
            }
        }
        if platform.banks().next().is_none() {
            return Err(Error::Profile);
        }
        Ok(platform)
    }

    fn add(&mut self, region: Region) -> Result<(), Error> {
        // Boot loaders fill unused banks with zeros.
        if region.length != 0 {
            *self.regions.get_mut(self.count).ok_or(Error::Profile)? = region;
            self.count += 1;
        }
        Ok(())
    }

    /// RAM banks and the reservations that may overlap them.
    pub fn regions(&self) -> impl Iterator<Item = Region> + Clone + '_ {
        self.regions[..self.count].iter().copied()
    }

    pub fn banks(&self) -> impl Iterator<Item = Region> + '_ {
        self.regions().filter(|region| region.usable())
    }

    /// The firmware's numbers for the processors.
    pub fn harts(&self) -> &[u64] {
        &self.harts[..self.hart_count]
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::tests::Tree;
    use super::*;
    use std::{format, vec::Vec};

    fn cells(values: &[u64], sizes: &[usize]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (value, size) in values.iter().zip(sizes.iter().cycle()) {
            bytes.extend(&value.to_be_bytes()[8 - size * 4..]);
        }
        bytes
    }
    fn pairs(values: &[u64]) -> Vec<u8> {
        cells(values, &[2])
    }
    fn root(t: &mut Tree) {
        t.begin(b"");
        t.prop(b"#address-cells", &2u32.to_be_bytes());
        t.prop(b"#size-cells", &2u32.to_be_bytes());
        t.prop(b"model", b"test board\0");
    }
    fn memory(t: &mut Tree, name: &[u8], reg: &[u64]) {
        t.begin(name);
        t.prop(b"device_type", b"memory\0");
        t.prop(b"reg", &pairs(reg));
        t.end();
    }
    fn chosen(t: &mut Tree, path: &[u8]) {
        t.begin(b"chosen");
        t.prop(b"stdout-path", path);
        t.end();
    }
    fn bus(t: &mut Tree, name: &[u8]) {
        t.begin(name);
        t.prop(b"#address-cells", &2u32.to_be_bytes());
        t.prop(b"#size-cells", &2u32.to_be_bytes());
        t.prop(b"ranges", b"");
    }
    fn uart(t: &mut Tree, base: u64) {
        t.begin(format!("serial@{base:x}").as_bytes());
        t.prop(b"compatible", b"ns16550a\0");
        t.prop(b"reg", &pairs(&[base, 0x100]));
        t.end();
    }
    fn plain(base: u64) -> Option<Serial> {
        Some(Serial {
            base,
            shift: 0,
            width: 1,
        })
    }
    fn region(base: u64, end: u64, kind: u32) -> Region {
        Region {
            base,
            length: end - base,
            kind,
        }
    }
    fn regions(bytes: &[u8]) -> Vec<Region> {
        Platform::parse(bytes).unwrap().regions().collect()
    }

    /// QEMU virt after OpenSBI has added its own reservation.
    fn virt() -> Vec<u8> {
        let mut t = Tree::default();
        root(&mut t);
        memory(&mut t, b"memory@80000000", &[0x8000_0000, 0x1000_0000]);
        chosen(&mut t, b"/soc/serial@10000000\0");
        t.begin(b"cpus");
        t.prop(b"#address-cells", &1u32.to_be_bytes());
        t.begin(b"cpu@0");
        t.prop(b"device_type", b"cpu\0");
        t.prop(b"reg", &0u32.to_be_bytes());
        t.end();
        t.end();
        bus(&mut t, b"soc");
        uart(&mut t, 0x1000_0000);
        bridge(&mut t, None);
        t.end();
        bus(&mut t, b"reserved-memory");
        t.begin(b"mmode_resv0@80000000");
        t.prop(b"reg", &pairs(&[0x8000_0000, 0x4_0000]));
        t.prop(b"no-map", b"");
        t.end();
        t.end();
        t.finish_with(0x8700_0000, 0x1000)
    }

    /// The shape of the BPI-F3: split RAM that starts at zero, a console
    /// behind an alias and two buses, and registers spaced four bytes apart.
    fn board() -> Vec<u8> {
        let mut t = Tree::default();
        root(&mut t);
        t.begin(b"aliases");
        t.prop(b"serial0", b"/soc/dma-bus/serial@d4017000\0");
        t.end();
        chosen(&mut t, b"serial0:115200n8\0");
        memory(&mut t, b"memory@0", &[0, 0x8000_0000, 0, 0]);
        memory(&mut t, b"memory@100000000", &[0x1_0000_0000, 0x8000_0000]);
        bus(&mut t, b"reserved-memory");
        for (name, base) in [(b"a@0", 0u64), (b"b@2", 0x2ff4_0000)] {
            t.begin(name);
            // A disabled reservation may still hold firmware.
            t.prop(b"status", b"disabled\0");
            t.prop(b"reg", &pairs(&[base, 0x8_0000, base + 0x10_0000, 0x1000]));
            t.end();
        }
        t.begin(b"pool");
        t.prop(b"size", &0x100_0000u64.to_be_bytes());
        t.end();
        t.end();
        bus(&mut t, b"soc");
        uart(&mut t, 0xd401_0000);
        bus(&mut t, b"dma-bus");
        for (base, status) in [(0xd401_7000, &b"okay\0"[..]), (0xd401_7100, b"disabled\0")] {
            t.begin(format!("serial@{base:x}").as_bytes());
            t.prop(b"compatible", b"spacemit,k1-uart\0intel,xscale-uart\0");
            t.prop(b"reg", &pairs(&[base, 0x100]));
            t.prop(b"reg-shift", &2u32.to_be_bytes());
            t.prop(b"reg-io-width", &4u32.to_be_bytes());
            t.prop(b"status", status);
            t.end();
        }
        t.end();
        t.end();
        t.finish_with(0x7000_0000, 0x1000)
    }

    #[test]
    fn reads_one_bank_a_direct_console_and_firmware_memory() {
        let bytes = virt();
        let platform = Platform::parse(&bytes).unwrap();
        assert_eq!(platform.model, "test board");
        assert_eq!(platform.serial, plain(0x1000_0000));
        assert_eq!(
            regions(&bytes),
            [
                region(0x8700_0000, 0x8700_1000, 2),
                region(0x8000_0000, 0x9000_0000, 1),
                region(0x8000_0000, 0x8004_0000, 2),
            ]
        );
    }

    #[test]
    fn reads_split_ram_every_reservation_and_an_aliased_console() {
        let bytes = board();
        let platform = Platform::parse(&bytes).unwrap();
        assert_eq!(
            platform.serial,
            Some(Serial {
                base: 0xd401_7000,
                shift: 2,
                width: 4
            })
        );
        assert_eq!(
            platform.banks().collect::<Vec<_>>(),
            [
                region(0, 0x8000_0000, 1),
                region(0x1_0000_0000, 0x1_8000_0000, 1)
            ]
        );
        assert_eq!(
            platform
                .regions()
                .filter(|r| !r.usable())
                .map(|r| (r.base, r.length))
                .collect::<Vec<_>>(),
            [
                (0x7000_0000, 0x1000),
                (0, 0x8_0000),
                (0x10_0000, 0x1000),
                (0x2ff4_0000, 0x8_0000),
                (0x3004_0000, 0x1000),
            ]
        );
    }

    #[test]
    fn follows_translated_buses_and_ignores_unreachable_consoles() {
        // A bus with one-cell addresses, seen by the processor elsewhere.
        let serial = |ranges: Option<&[u64]>, address: u64| {
            let mut t = Tree::default();
            root(&mut t);
            memory(&mut t, b"memory@0", &[0, 0x1000_0000]);
            t.begin(b"soc");
            t.prop(b"#address-cells", &1u32.to_be_bytes());
            t.prop(b"#size-cells", &1u32.to_be_bytes());
            if let Some(ranges) = ranges {
                t.prop(b"ranges", &cells(ranges, &[1, 2, 1]));
            }
            t.begin(b"serial@0");
            t.prop(b"compatible", b"ns16550a\0");
            t.prop(b"reg", &cells(&[address, 0x100], &[1]));
            t.end();
            t.end();
            Platform::parse(&t.finish_with(0x1000, 0x1000)).map(|p| p.serial)
        };
        let ranges = [0, 0x9_0000_0000, 0x1000, 0x7000_0000, 0x4000_0000, 0x1_0000];
        assert_eq!(serial(Some(&ranges), 0x7000_0200), Ok(plain(0x4000_0200)));
        assert_eq!(serial(Some(&ranges), 0xf00), Ok(plain(0x9_0000_0f00)));
        assert_eq!(serial(Some(&ranges), 0xf01), Ok(None));
        assert_eq!(serial(Some(&ranges), 0x6fff_ff80), Ok(None));
        assert_eq!(serial(Some(&[]), 0x2000), Ok(plain(0x2000)));
        assert_eq!(serial(None, 0x2000), Ok(None));
        assert_eq!(serial(Some(&ranges[..2]), 0), Err(Error::Geometry));
        let wraps = [0, u64::MAX - 0xfff, 0x1001];
        assert_eq!(serial(Some(&wraps), 0), Err(Error::Geometry));
    }

    #[test]
    fn uses_the_first_supported_console_only_when_none_is_named() {
        let serial = |path: Option<&[u8]>| {
            let mut t = Tree::default();
            root(&mut t);
            if let Some(path) = path {
                chosen(&mut t, path);
            }
            memory(&mut t, b"memory@80000000", &[0x8000_0000, 0x1000_0000]);
            t.begin(b"display");
            t.end();
            uart(&mut t, 0x3000);
            uart(&mut t, 0x4000);
            Platform::parse(&t.finish_with(0x1000, 0x1000)).map(|p| p.serial)
        };
        assert_eq!(serial(None), Ok(plain(0x3000)));
        assert_eq!(serial(Some(b"/serial@4000\0")), Ok(plain(0x4000)));
        assert_eq!(serial(Some(b"/display\0")), Ok(None));
        assert_eq!(serial(Some(b"serial9:115200\0")), Ok(None));
        assert_eq!(serial(Some(b"/serial@4000")), Err(Error::Tree));
    }

    #[test]
    fn reads_the_rate_of_the_time_counter() {
        let rate = |parent: &[u8], value: Option<&[u8]>| {
            let mut t = Tree::default();
            root(&mut t);
            memory(&mut t, b"memory@0", &[0, 0x1000]);
            t.begin(parent);
            if let Some(value) = value {
                t.prop(b"timebase-frequency", value);
            }
            t.end();
            Platform::parse(&t.finish_with(0x1000, 0x1000)).map(|p| p.timebase)
        };
        let short = 24_000_000u32.to_be_bytes();
        let long = 10_000_000_000u64.to_be_bytes();
        assert_eq!(rate(b"cpus", Some(&short)), Ok(Some(24_000_000)));
        assert_eq!(rate(b"cpus", Some(&long)), Ok(Some(10_000_000_000)));
        assert_eq!(rate(b"cpus", Some(&[0; 4])), Ok(None));
        assert_eq!(rate(b"cpus", None), Ok(None));
        assert_eq!(rate(b"timer", Some(&short)), Ok(None));
        assert_eq!(rate(b"cpus", Some(&short[..3])), Err(Error::Tree));
        assert_eq!(rate(b"cpus", Some(&[])), Err(Error::Tree));
    }

    #[test]
    fn lists_processors_that_can_run_the_kernel() {
        let harts = |cells: u32, build: &dyn Fn(&mut Tree)| {
            let mut t = Tree::default();
            root(&mut t);
            memory(&mut t, b"memory@0", &[0, 0x1000]);
            t.begin(b"cpus");
            t.prop(b"#address-cells", &cells.to_be_bytes());
            t.prop(b"#size-cells", &0u32.to_be_bytes());
            build(&mut t);
            t.end();
            Platform::parse(&t.finish_with(0x1000, 0x1000)).map(|p| p.harts().to_vec())
        };
        let cpu = |t: &mut Tree, reg: &[u8], extra: Option<(&[u8], &[u8])>| {
            t.begin(b"cpu");
            t.prop(b"device_type", b"cpu\0");
            t.prop(b"reg", reg);
            if let Some((name, value)) = extra {
                t.prop(name, value);
            }
            t.begin(b"interrupt-controller");
            t.end();
            t.end();
        };
        let short = |n: u32| n.to_be_bytes();
        assert_eq!(
            harts(1, &|t| {
                cpu(t, &short(0), Some((b"mmu-type", b"riscv,none\0")));
                cpu(t, &short(1), Some((b"mmu-type", b"riscv,sv39\0")));
                cpu(t, &short(2), Some((b"status", b"disabled\0")));
                cpu(t, &short(3), None);
                t.begin(b"cpu-map");
                t.end();
            }),
            Ok([1, 3].to_vec())
        );
        let wide = |t: &mut Tree| cpu(t, &0x1_0000_0002u64.to_be_bytes(), None);
        assert_eq!(harts(2, &wide), Ok([0x1_0000_0002].to_vec()));
        assert_eq!(harts(1, &wide), Err(Error::Geometry));
        let many = |t: &mut Tree| (0..70).for_each(|n| cpu(t, &short(n), None));
        assert_eq!(harts(1, &many).unwrap().len(), MAX_HARTS);
    }

    /// QEMU virt's bridge, whose addresses fit any parent bus.
    fn bridge(t: &mut Tree, extra: Option<(&[u8], &[u8])>) {
        t.begin(b"pci@30000000");
        t.prop(b"compatible", b"pci-host-ecam-generic\0");
        t.prop(b"reg", &pairs(&[0x3000_0000, 0x1000_0000]));
        if let Some((name, value)) = extra {
            t.prop(name, value);
        }
        let ranges: [[u64; 4]; 3] = [
            [0x100_0000, 0, 0x300_0000, 0x1_0000],
            [0x200_0000, 0x4000_0000, 0x5000_0000, 0x4000_0000],
            [0x300_0000, 0x4_0000_0000, 0x4_0000_0000, 0x4_0000_0000],
        ];
        let ranges = ranges.map(|range| cells(&range, &[1, 2, 2, 2])).concat();
        t.prop(b"ranges", &ranges);
        t.end();
    }

    #[test]
    fn reads_the_pci_host_bridge_and_its_windows() {
        let host = |build: &dyn Fn(&mut Tree)| {
            let mut t = Tree::default();
            root(&mut t);
            memory(&mut t, b"memory@0", &[0, 0x1000]);
            build(&mut t);
            Platform::parse(&t.finish_with(0x1000, 0x1000)).map(|p| p.pci)
        };
        let window = |bus, physical, length| {
            Some(Window {
                bus,
                physical,
                length,
            })
        };
        let expected = PciHost {
            configuration: 0x3000_0000,
            first_bus: 0,
            last_bus: 255,
            ports: window(0, 0x300_0000, 0x1_0000),
            memory: window(0x4000_0000, 0x5000_0000, 0x4000_0000),
        };
        assert_eq!(host(&|_| {}), Ok(None));
        assert_eq!(host(&|t| bridge(t, None)), Ok(Some(expected)));
        let buses = |first: u32, last: u32| [first.to_be_bytes(), last.to_be_bytes()].concat();
        let ranged = |first, last| {
            host(&|t| bridge(t, Some((b"bus-range", &buses(first, last)))))
                .map(|host| host.map(|host| (host.first_bus, host.last_bus)))
        };
        assert_eq!(ranged(16, 31), Ok(Some((16, 31))));
        assert_eq!(ranged(32, 255), Ok(Some((32, 255))));
        assert_eq!(ranged(2, 1), Ok(None));
        assert_eq!(ranged(0, 256), Ok(None));
        for (name, value) in [
            (&b"dma-noncoherent"[..], &b""[..]),
            (b"status", b"disabled\0"),
        ] {
            assert_eq!(host(&|t| bridge(t, Some((name, value)))), Ok(None));
        }
        // Seen by the processor elsewhere, and out of its reach.
        let moved = |length: u64| {
            host(&move |t| {
                t.begin(b"soc");
                t.prop(b"#address-cells", &2u32.to_be_bytes());
                t.prop(b"#size-cells", &2u32.to_be_bytes());
                t.prop(b"ranges", &pairs(&[0, 0x10_0000_0000, length]));
                bridge(t, None);
                t.end();
            })
            .map(|host| host.map(|h| (h.configuration, h.ports, h.memory)))
        };
        assert_eq!(
            moved(0x4000_0000),
            Ok(Some((
                0x10_3000_0000,
                window(0, 0x10_0300_0000, 0x1_0000),
                None
            )))
        );
        assert_eq!(moved(0x1000_0000), Ok(None));
    }

    #[test]
    fn reads_the_command_line() {
        let command = |value: Option<&[u8]>| {
            let mut t = Tree::default();
            root(&mut t);
            memory(&mut t, b"memory@0", &[0, 0x1000]);
            t.begin(b"chosen");
            if let Some(value) = value {
                t.prop(b"bootargs", value);
            }
            t.end();
            let bytes = t.finish_with(0x1000, 0x1000);
            Platform::parse(&bytes).map(|p| std::string::String::from(p.command))
        };
        assert_eq!(command(None).as_deref(), Ok(""));
        assert_eq!(command(Some(b"one two\0")).as_deref(), Ok("one two"));
        assert_eq!(command(Some(b"\xff\0")).as_deref(), Ok(""));
        assert_eq!(command(Some(b"open")), Err(Error::Tree));
    }

    #[test]
    fn refuses_memory_it_cannot_describe() {
        let parse = |build: &dyn Fn(&mut Tree)| {
            let mut t = Tree::default();
            root(&mut t);
            build(&mut t);
            Platform::parse(&t.finish_with(0x1000, 0x1000)).map(|p| p.regions().count())
        };
        let good = |t: &mut Tree| memory(t, b"memory@0", &[0, 0x1000_0000]);
        assert_eq!(parse(&good), Ok(2));
        assert_eq!(parse(&|_| {}), Err(Error::Profile));
        assert_eq!(
            parse(&|t| memory(t, b"memory@0", &[0, 0])),
            Err(Error::Profile)
        );
        assert_eq!(
            parse(&|t| memory(t, b"memory@0", &[u64::MAX, 2])),
            Err(Error::Geometry)
        );
        assert_eq!(
            parse(&|t| memory(t, b"memory@0", &[0, 0x1000, 0x2000])),
            Err(Error::Geometry)
        );
        // A reservation on a translated bus has no known physical address.
        assert_eq!(
            parse(&|t| {
                good(t);
                t.begin(b"reserved-memory");
                t.prop(b"ranges", &pairs(&[0, 0x1000, 0x1000]));
                t.begin(b"a@0");
                t.prop(b"reg", &pairs(&[0, 0x1000]));
                t.end();
                t.end();
            }),
            Err(Error::Profile)
        );
        // One region comes from the header.
        let banks = |count: u64| {
            let reg: Vec<u64> = (0..count).flat_map(|n| [n << 32, 0x1000]).collect();
            parse(&move |t| memory(t, b"memory@0", &reg))
        };
        assert_eq!(banks(MAX_REGIONS as u64 - 1), Ok(MAX_REGIONS));
        assert_eq!(banks(MAX_REGIONS as u64), Err(Error::Profile));
    }

    #[test]
    fn refuses_truncated_and_malformed_trees() {
        for bytes in [virt(), board()] {
            for end in 0..bytes.len() {
                assert!(Platform::parse(&bytes[..end]).is_err());
            }
            // Damage may leave a valid tree, but must never cause a panic.
            for at in 0..bytes.len() {
                for value in [0, 1, 0x7f, 0xff] {
                    let mut damaged = bytes.clone();
                    damaged[at] = value;
                    let _ = Platform::parse(&damaged).map(|p| p.regions().count());
                }
            }
        }
        let nested = |depth: usize| {
            let mut t = Tree::default();
            root(&mut t);
            memory(&mut t, b"memory@0", &[0, 0x1000]);
            for _ in 1..depth {
                t.begin(b"node");
            }
            for _ in 1..depth {
                t.end();
            }
            Platform::parse(&t.finish_with(0x1000, 0x1000)).map(|_| ())
        };
        assert_eq!(nested(MAX_DEPTH), Ok(()));
        assert_eq!(nested(MAX_DEPTH + 1), Err(Error::Profile));
        let mut late = Tree::default();
        root(&mut late);
        memory(&mut late, b"memory@0", &[0, 0x1000]);
        late.prop(b"model", b"late\0");
        let late = late.finish_with(0x1000, 0x1000);
        assert!(matches!(Platform::parse(&late), Err(Error::Tree)));
    }
}
