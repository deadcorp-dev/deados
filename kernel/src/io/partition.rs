//! Read-only disk layout discovery. All LBAs are 512-byte logical sectors.
//! An invalid or ambiguous table is an error, never an invitation to mount
//! the whole disk. GPT geometry follows UEFI 2.11 section 5.
use super::storage::{Block, Error, SECTOR, check_sectors};
use core::fmt;

pub const CAPACITY: usize = 32; // populated entries, not GPT table slots
const MAX_ARRAY: usize = 256 * 1024;
const GPT_MAGIC: &[u8; 8] = b"EFI PART";
const MBR_OFFSET: usize = 446;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Copies {
    Both,
    PrimaryOnly,
    BackupOnly,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scheme {
    Mbr { signature: u32 },
    Gpt { disk: Guid, copies: Copies },
}
/// GUID in its little-endian on-disk representation; formatting converts
/// the first three integral fields, not the final eight bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Guid(pub [u8; 16]);
impl Guid {
    const ZERO: Self = Self([0; 16]);
    pub const fn new(a: u32, b: u16, c: u16, d: [u8; 8]) -> Self {
        let a = a.to_le_bytes();
        let b = b.to_le_bytes();
        let c = c.to_le_bytes();
        Self([
            a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5],
            d[6], d[7],
        ])
    }
}
impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let b = &self.0;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-",
            dword(b, 0),
            word(b, 4),
            word(b, 6),
            b[8],
            b[9]
        )?;
        for byte in &b[10..] {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}
const EFI: Guid = Guid::new(
    0xc12a7328,
    0xf81f,
    0x11d2,
    [0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b],
);
const BASIC: Guid = Guid::new(
    0xebd0a0a2,
    0xb9e5,
    0x4433,
    [0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26, 0x99, 0xc7],
);
const MSR: Guid = Guid::new(
    0xe3c9e316,
    0x0b5c,
    0x4db8,
    [0x81, 0x7d, 0xf9, 0x2d, 0xf0, 0x02, 0x15, 0xae],
);
const RECOVERY: Guid = Guid::new(
    0xde94bba4,
    0x06d1,
    0x4d40,
    [0xa1, 0x6a, 0xbf, 0xd5, 0x01, 0x79, 0xd6, 0xac],
);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Mbr {
        type_id: u8,
        bootable: bool,
    },
    Gpt {
        type_id: Guid,
        unique: Guid,
        attributes: u64,
        name: [u16; 36],
    },
}
impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mbr {
                type_id: 0x01 | 0x04 | 0x06 | 0x0e,
                ..
            } => "FAT",
            Self::Mbr {
                type_id: 0x0b | 0x0c,
                ..
            } => "FAT32",
            Self::Mbr { type_id: 0x07, .. } => "Data",
            Self::Mbr { type_id: 0x27, .. } => "Recovery",
            Self::Mbr { type_id: 0x83, .. } => "Linux",
            Self::Mbr { type_id: 0x82, .. } => "Swap",
            Self::Mbr { type_id: 0xef, .. } => "EFI System",
            Self::Mbr { .. } => "Other",
            Self::Gpt { type_id: EFI, .. } => "EFI System",
            Self::Gpt { type_id: BASIC, .. } => "Basic data",
            Self::Gpt { type_id: MSR, .. } => "MS reserved",
            Self::Gpt {
                type_id: RECOVERY, ..
            } => "Recovery",
            Self::Gpt { .. } => "Other",
        }
    }
    /// Conservative automatic-letter policy. System, reserved, recovery,
    /// hidden and no-letter partitions remain inventory only.
    pub fn data_volume(self, format: super::foreign::Format) -> bool {
        use super::foreign::Format::*;
        match self {
            Self::Mbr { type_id: 0x01, .. } => format == Fat12,
            Self::Mbr {
                type_id: 0x04 | 0x06 | 0x0e,
                ..
            } => format == Fat16,
            Self::Mbr {
                type_id: 0x0b | 0x0c,
                ..
            } => format == Fat32,
            Self::Mbr { type_id: 0x07, .. } => matches!(format, Ntfs | Exfat),
            Self::Gpt {
                type_id: BASIC,
                attributes,
                ..
            } => attributes & (1 | (1 << 62) | (1 << 63)) == 0 && format != Unknown,
            _ => false,
        }
    }
    pub fn scheme(self) -> &'static str {
        match self {
            Self::Mbr { .. } => "MBR",
            Self::Gpt { .. } => "GPT",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Partition {
    pub number: u32, // on-disk entry number; logical MBR numbers start at 5
    pub start: u64,
    pub sectors: u64,
    pub kind: Kind,
}
impl Partition {
    fn end(self) -> Option<u64> {
        self.start.checked_add(self.sectors)
    }
    fn contains(self, lba: u64) -> bool {
        lba >= self.start && self.end().is_some_and(|end| lba < end)
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Table {
    pub scheme: Scheme,
    entries: [Option<Partition>; CAPACITY],
    count: usize,
}
impl Table {
    fn new(scheme: Scheme) -> Self {
        Self {
            scheme,
            entries: [None; CAPACITY],
            count: 0,
        }
    }
    pub fn entries(&self) -> impl Iterator<Item = Partition> + '_ {
        self.entries[..self.count].iter().flatten().copied()
    }
    pub fn count(&self) -> usize {
        self.count
    }
    fn insert(&mut self, p: Partition, first: u64, end: u64) -> Result<(), Error> {
        let stop = p.end().ok_or(Error::Corrupt)?;
        if p.sectors == 0
            || p.start < first
            || stop > end
            || self.entries().any(|old| {
                (p.start < old.end().unwrap() && old.start < stop)
                    || match (p.kind, old.kind) {
                        (Kind::Gpt { unique: a, .. }, Kind::Gpt { unique: b, .. }) => a == b,
                        _ => false,
                    }
            })
        {
            return Err(Error::Corrupt);
        }
        if self.count == CAPACITY {
            return Err(Error::Unsupported);
        }
        self.entries[self.count] = Some(p);
        self.count += 1;
        Ok(())
    }
}
fn word(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}
fn dword(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn qword(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn guid(b: &[u8], at: usize) -> Guid {
    Guid(b[at..at + 16].try_into().unwrap())
}
fn signature(b: &[u8; SECTOR]) -> bool {
    b[510..] == [0x55, 0xaa]
}

#[derive(Clone, Copy)]
struct MbrEntry {
    type_id: u8,
    bootable: bool,
    relative: u64,
    sectors: u64,
}
impl MbrEntry {
    fn read(b: &[u8; SECTOR], index: usize) -> Result<Option<Self>, Error> {
        let at = MBR_OFFSET + index * 16;
        let status = b[at];
        let type_id = b[at + 4];
        let relative = u64::from(dword(b, at + 8));
        let sectors = u64::from(dword(b, at + 12));
        if type_id == 0 {
            return if status == 0 && relative == 0 && sectors == 0 {
                Ok(None)
            } else {
                Err(Error::Corrupt)
            };
        }
        if !matches!(status, 0 | 0x80) || relative == 0 || sectors == 0 {
            return Err(Error::Corrupt);
        }
        Ok(Some(Self {
            type_id,
            bootable: status == 0x80,
            relative,
            sectors,
        }))
    }
    fn extended(self) -> bool {
        matches!(self.type_id, 0x05 | 0x0f | 0x85)
    }
    fn partition(self, base: u64, number: u32) -> Result<Partition, Error> {
        Ok(Partition {
            number,
            start: base.checked_add(self.relative).ok_or(Error::Corrupt)?,
            sectors: self.sectors,
            kind: Kind::Mbr {
                type_id: self.type_id,
                bootable: self.bootable,
            },
        })
    }
}
fn mbr(device: &mut impl Block, b: &[u8; SECTOR]) -> Result<Table, Error> {
    let capacity = device.sectors().min(1 << 32);
    let mut primary = Table::new(Scheme::Mbr {
        signature: dword(b, 440),
    });
    let mut extended = None;
    for index in 0..4 {
        let Some(entry) = MbrEntry::read(b, index)? else {
            continue;
        };
        let p = entry.partition(0, index as u32 + 1)?;
        if entry.extended() {
            if extended.replace(p).is_some() {
                return Err(Error::Corrupt);
            }
        }
        primary.insert(p, 1, capacity)?;
    }
    let Some(container) = extended else {
        return Ok(primary);
    };
    let mut table = Table::new(primary.scheme);
    for p in primary.entries().filter(|p| p.number != container.number) {
        table.insert(p, 1, capacity)?;
    }
    let end = container.end().unwrap();
    let mut visited = [0u64; CAPACITY];
    let mut count = 0;
    let mut ebr = container.start;
    loop {
        if ebr < container.start
            || ebr >= end
            || visited[..count].contains(&ebr)
            || table.entries().any(|p| p.contains(ebr))
        {
            return Err(Error::Corrupt);
        }
        if count == visited.len() {
            return Err(Error::Unsupported);
        }
        visited[count] = ebr;
        count += 1;
        let mut b = [0; SECTOR];
        device.read(ebr, &mut b)?;
        if !signature(&b) || MbrEntry::read(&b, 2)?.is_some() || MbrEntry::read(&b, 3)?.is_some() {
            return Err(Error::Corrupt);
        }
        let data = MbrEntry::read(&b, 0)?.ok_or(Error::Corrupt)?;
        if data.extended() || data.type_id == 0xee {
            return Err(Error::Corrupt);
        }
        let p = data.partition(ebr, 4 + count as u32)?;
        if visited[..count].iter().any(|&lba| p.contains(lba)) {
            return Err(Error::Corrupt);
        }
        table.insert(p, container.start, end)?;
        let Some(link) = MbrEntry::read(&b, 1)? else {
            break;
        };
        if !link.extended() || link.bootable {
            return Err(Error::Corrupt);
        }
        let next = link.partition(container.start, 0)?;
        if next.end().is_none_or(|stop| stop > end) {
            return Err(Error::Corrupt);
        }
        // The link is relative to the original extended partition, not
        // the current EBR; logical data is relative to its own EBR.
        ebr = next.start;
    }
    Ok(table)
}

struct Crc(u32);
impl Crc {
    fn new() -> Self {
        Self(u32::MAX)
    }
    fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u32::from(byte);
            for _ in 0..8 {
                self.0 = (self.0 >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(self.0 & 1));
            }
        }
    }
    fn finish(self) -> u32 {
        !self.0
    }
}
fn crc(bytes: &[u8]) -> u32 {
    let mut c = Crc::new();
    c.update(bytes);
    c.finish()
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct GptGeometry {
    disk: Guid,
    first: u64,
    last: u64,
    entries: u32,
    size: u32,
    array_crc: u32,
}
struct GptCopy {
    geometry: GptGeometry,
    table: Table,
}
fn gpt_copy(device: &mut impl Block, primary: bool) -> Result<GptCopy, Error> {
    let capacity = device.sectors();
    if capacity < 68 {
        return Err(Error::Corrupt);
    }
    let (here, other) = if primary {
        (1, capacity - 1)
    } else {
        (capacity - 1, 1)
    };
    let mut b = [0; SECTOR];
    device.read(here, &mut b)?;
    if &b[..8] != GPT_MAGIC
        || dword(&b, 8) != 0x00010000
        || dword(&b, 12) != 92
        || dword(&b, 20) != 0
        || b[92..].iter().any(|&x| x != 0)
        || qword(&b, 24) != here
        || qword(&b, 32) != other
    {
        return Err(Error::Corrupt);
    }
    let expected = dword(&b, 16);
    b[16..20].fill(0);
    if crc(&b[..92]) != expected {
        return Err(Error::Corrupt);
    }
    let g = GptGeometry {
        first: qword(&b, 40),
        last: qword(&b, 48),
        disk: guid(&b, 56),
        entries: dword(&b, 80),
        size: dword(&b, 84),
        array_crc: dword(&b, 88),
    };
    let array = qword(&b, 72);
    // Require room for both minimum 16 KiB arrays. Arithmetic uses u64
    // before narrowing to the bounded streaming implementation.
    if g.disk == Guid::ZERO
        || g.first < 34
        || g.last < g.first
        || g.last >= capacity - 33
        || g.entries == 0
        || g.size < 128
        || !g.size.is_power_of_two()
    {
        return Err(Error::Corrupt);
    }
    let bytes = u64::from(g.entries) * u64::from(g.size);
    if bytes < 16384 {
        return Err(Error::Corrupt);
    }
    if bytes > MAX_ARRAY as u64 {
        return Err(Error::Unsupported);
    }
    let sectors = bytes.div_ceil(SECTOR as u64);
    let array_end = array.checked_add(sectors).ok_or(Error::Corrupt)?;
    if (primary && (array < 2 || array_end > g.first))
        || (!primary && (array <= g.last || array_end > here))
    {
        return Err(Error::Corrupt);
    }
    let mut table = Table::new(Scheme::Gpt {
        disk: g.disk,
        copies: Copies::Both,
    });
    let mut hash = Crc::new();
    let mut consumed = 0usize;
    let mut parse_error = None;
    // Supported entry sizes are powers of two, at least 128 bytes. Their
    // standard prefix is sector-contained; larger reserved tails still
    // participate in the CRC without a file-sized kernel allocation.
    for offset in 0..sectors {
        device.read(array + offset, &mut b)?;
        let used = (bytes as usize - consumed).min(SECTOR);
        hash.update(&b[..used]);
        for (at, chunk) in b[..used].chunks_exact(128).enumerate() {
            let pos = consumed + at * 128;
            if pos % g.size as usize != 0 {
                continue;
            }
            let type_id = guid(chunk, 0);
            if type_id == Guid::ZERO || parse_error.is_some() {
                continue;
            }
            let unique = guid(chunk, 16);
            let start = qword(chunk, 32);
            let last = qword(chunk, 40);
            if unique == Guid::ZERO || last < start || last > g.last {
                parse_error = Some(Error::Corrupt);
                continue;
            }
            let mut name = [0u16; 36];
            for (i, c) in name.iter_mut().enumerate() {
                *c = word(chunk, 56 + i * 2);
            }
            parse_error = table
                .insert(
                    Partition {
                        number: (pos / g.size as usize + 1) as u32,
                        start,
                        sectors: last - start + 1,
                        kind: Kind::Gpt {
                            type_id,
                            unique,
                            attributes: qword(chunk, 48),
                            name,
                        },
                    },
                    g.first,
                    g.last + 1,
                )
                .err();
        }
        consumed += used;
    }
    if hash.finish() != g.array_crc {
        return Err(Error::Corrupt);
    }
    if let Some(error) = parse_error {
        return Err(error);
    }
    Ok(GptCopy { geometry: g, table })
}
fn gpt(device: &mut impl Block, b: &[u8; SECTOR]) -> Result<Table, Error> {
    // No hybrid MBR or broken protective range. In particular never fall
    // back to a whole-device filesystem when GPT metadata is ambiguous.
    if !signature(b) {
        return Err(Error::Corrupt);
    }
    let mut protected = false;
    for index in 0..4 {
        if let Some(entry) = MbrEntry::read(b, index)? {
            if protected
                || entry.type_id != 0xee
                || entry.bootable
                || entry.relative != 1
                || entry.sectors != device.sectors().saturating_sub(1).min(u64::from(u32::MAX))
            {
                return Err(Error::Corrupt);
            }
            protected = true;
        }
    }
    if !protected {
        return Err(Error::Corrupt);
    }
    let a = gpt_copy(device, true);
    let b = gpt_copy(device, false);
    if matches!(&a, Err(Error::Unsupported)) || matches!(&b, Err(Error::Unsupported)) {
        return Err(Error::Unsupported);
    }
    let (mut selected, copies) = match (a, b) {
        (Ok(a), Ok(b)) => {
            if a.geometry != b.geometry || a.table != b.table {
                return Err(Error::Corrupt);
            }
            (a, Copies::Both)
        }
        (Ok(a), Err(_)) => (a, Copies::PrimaryOnly),
        (Err(_), Ok(b)) => (b, Copies::BackupOnly),
        (Err(a), Err(b)) => return Err(if a != Error::Corrupt { a } else { b }),
    };
    selected.table.scheme = Scheme::Gpt {
        disk: selected.geometry.disk,
        copies,
    };
    Ok(selected.table)
}
/// None means no partition table was identified. A recognized but invalid
/// partition table returns an error and must not be treated as unpartitioned.
/// No operation in this module modifies media, even for degraded GPT copies.
pub fn scan(device: &mut impl Block) -> Result<Option<Table>, Error> {
    if device.sectors() == 0 {
        return Err(Error::Range);
    }
    let mut b = [0; SECTOR];
    device.read(0, &mut b)?;
    let mut second = [0; SECTOR];
    if device.sectors() > 1 {
        device.read(1, &mut second)?;
    }
    let protective = signature(&b) && (0..4).any(|i| b[MBR_OFFSET + i * 16 + 4] == 0xee);
    if protective || &second[..8] == GPT_MAGIC {
        return gpt(device, &b).map(Some);
    }
    if !signature(&b) || b[MBR_OFFSET..510].iter().all(|&x| x == 0) {
        return Ok(None);
    }
    // A valid legacy MBR is interpreted by its LBA fields, never by a
    // filesystem-looking OEM string or bootstrap bytes. If these records
    // are malformed, err on the side of withholding the disk from writes.
    let table = mbr(device, &b)?;
    if table.count() == 0 {
        Ok(None)
    } else {
        Ok(Some(table))
    }
}

/// A FAT32 write loan uses only a scanned data extent. The caller must
/// also require both GPT copies and a successful FAT32 and device probe.
#[derive(Clone, Copy, Debug)]
pub struct WriteExtent {
    start: u64,
    sectors: u64,
}
impl WriteExtent {
    pub fn fat32(p: Partition, capacity: u64) -> Option<Self> {
        let eligible = match p.kind {
            Kind::Mbr {
                type_id: 0x0b | 0x0c,
                bootable: false,
            } => (1..=4).contains(&p.number),
            Kind::Gpt {
                type_id: BASIC,
                attributes: 0,
                ..
            } => true,
            _ => false,
        };
        (eligible && p.start != 0 && p.sectors != 0 && p.end()? <= capacity).then_some(Self {
            start: p.start,
            sectors: p.sectors,
        })
    }

    pub fn sectors(self) -> u64 {
        self.sectors
    }
    pub fn start(self) -> u64 {
        self.start
    }

    pub fn translate(self, sector: u64, bytes: usize) -> Result<u64, Error> {
        check_sectors(self.sectors, sector, bytes)?;
        self.start.checked_add(sector).ok_or(Error::Range)
    }
}

/// One temporary exclusive, range-checked read-only loan of a physical disk.
/// It cannot publish writes, even through the Block staging interface.
pub struct ReadOnly<'a, D: Block> {
    device: &'a mut D,
    start: u64,
    sectors: u64,
}
impl<'a, D: Block> ReadOnly<'a, D> {
    pub fn new(device: &'a mut D, p: Partition) -> Result<Self, Error> {
        if p.start == 0 || p.sectors == 0 || p.end().is_none_or(|end| end > device.sectors()) {
            return Err(Error::Range);
        }
        Ok(Self {
            device,
            start: p.start,
            sectors: p.sectors,
        })
    }
}
impl<D: Block> Block for ReadOnly<'_, D> {
    fn media_offset(&self) -> u64 {
        self.start
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.read_sectors(sector, out)
    }
    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), Error> {
        check_sectors(self.sectors, sector, out.len())?;
        self.device
            .read_sectors(self.start.checked_add(sector).ok_or(Error::Range)?, out)
    }
    fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn write_sectors(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn stage_write_sectors(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    } // no write can have been staged
}

/// A persistent read-only range over a single separately owned transport.
/// Multiple ranges serialize each hardware request via a checked RefCell
/// loan. Revocation takes the parent out of the cell; old handles fail
/// rather than retain an invalid physical pointer. No reference to the
/// underlying Block escapes this type.
pub struct SharedReadOnly<'a, D: Block> {
    owner: &'a core::cell::RefCell<Option<D>>,
    partition: Partition,
}
impl<'a, D: Block> SharedReadOnly<'a, D> {
    pub fn new(
        owner: &'a core::cell::RefCell<Option<D>>,
        partition: Partition,
    ) -> Result<Self, Error> {
        let cell = owner.try_borrow().map_err(|_| Error::Device)?;
        let disk = cell.as_ref().ok_or(Error::Absent)?;
        if partition.start == 0
            || partition.sectors == 0
            || partition.end().is_none_or(|end| end > disk.sectors())
        {
            return Err(Error::Range);
        }
        Ok(Self { owner, partition })
    }
}
impl<D: Block> Block for SharedReadOnly<'_, D> {
    fn sectors(&self) -> u64 {
        self.partition.sectors
    }
    fn media_offset(&self) -> u64 {
        self.partition.start
    }
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.read_sectors(sector, out)
    }
    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), Error> {
        check_sectors(self.sectors(), sector, out.len())?;
        let mut loan = self.owner.try_borrow_mut().map_err(|_| Error::Device)?;
        let disk = loan.as_mut().ok_or(Error::Absent)?;
        ReadOnly::new(disk, self.partition)?.read_sectors(sector, out)
    }
    fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn write_sectors(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn stage_write_sectors(&mut self, _: u64, _: &[u8]) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    } // no pending writes
}

/// A persistent partition range like `SharedReadOnly` that can also write.
/// Every request is checked against the partition before it reaches the
/// shared transport, so writes cannot touch the table or other partitions.
pub struct SharedWritable<'a, D: Block> {
    owner: &'a core::cell::RefCell<Option<D>>,
    partition: Partition,
}
impl<'a, D: Block> SharedWritable<'a, D> {
    pub fn new(
        owner: &'a core::cell::RefCell<Option<D>>,
        partition: Partition,
    ) -> Result<Self, Error> {
        SharedReadOnly::new(owner, partition)?;
        Ok(Self { owner, partition })
    }
    fn with<T>(
        &self,
        sector: u64,
        bytes: usize,
        action: impl FnOnce(&mut D, u64) -> Result<T, Error>,
    ) -> Result<T, Error> {
        check_sectors(self.partition.sectors, sector, bytes)?;
        let mut loan = self.owner.try_borrow_mut().map_err(|_| Error::Device)?;
        let disk = loan.as_mut().ok_or(Error::Absent)?;
        if self.partition.end().is_none_or(|end| end > disk.sectors()) {
            return Err(Error::Range);
        }
        let at = self
            .partition
            .start
            .checked_add(sector)
            .ok_or(Error::Range)?;
        action(disk, at)
    }
}
impl<D: Block> Block for SharedWritable<'_, D> {
    fn sectors(&self) -> u64 {
        self.partition.sectors
    }
    fn media_offset(&self) -> u64 {
        self.partition.start
    }
    fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.read_sectors(sector, out)
    }
    fn read_sectors(&mut self, sector: u64, out: &mut [u8]) -> Result<(), Error> {
        self.with(sector, out.len(), |disk, at| disk.read_sectors(at, out))
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        self.write_sectors(sector, input)
    }
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        self.with(sector, input.len(), |disk, at| {
            disk.write_sectors(at, input)
        })
    }
    fn replacement_pages(&self) -> usize {
        self.owner
            .try_borrow()
            .ok()
            .and_then(|loan| loan.as_ref().map(Block::replacement_pages))
            .unwrap_or(1)
    }
    fn stage_write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        self.with(sector, input.len(), |disk, at| {
            disk.stage_write_sectors(at, input)
        })
    }
    fn complete_staged_writes(&mut self) -> Result<(), Error> {
        let mut loan = self.owner.try_borrow_mut().map_err(|_| Error::Device)?;
        loan.as_mut().ok_or(Error::Absent)?.complete_staged_writes()
    }
    fn abort_staged_writes(&mut self) {
        if let Ok(mut loan) = self.owner.try_borrow_mut()
            && let Some(disk) = loan.as_mut()
        {
            disk.abort_staged_writes();
        }
    }
    fn flush(&mut self) -> Result<(), Error> {
        let mut loan = self.owner.try_borrow_mut().map_err(|_| Error::Device)?;
        loan.as_mut().ok_or(Error::Absent)?.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_write_extent_guards_siblings_and_metadata() {
        let mut p = Partition {
            number: 1,
            start: 2048,
            sectors: 256,
            kind: Kind::Mbr {
                type_id: 12,
                bootable: false,
            },
        };
        let extent = WriteExtent::fat32(p, 2304).unwrap();
        assert_eq!(extent.translate(0, SECTOR), Ok(2048));
        assert_eq!(extent.translate(254, 2 * SECTOR), Ok(2302));
        for (start, bytes) in [
            (255, 2 * SECTOR),
            (256, SECTOR),
            (0, 511),
            (u64::MAX, SECTOR),
        ] {
            assert_eq!(extent.translate(start, bytes), Err(Error::Range));
        }
        assert!(WriteExtent::fat32(p, 2303).is_none());
        for start in [0, u64::MAX] {
            assert!(WriteExtent::fat32(Partition { start, ..p }, u64::MAX).is_none());
        }
        assert!(WriteExtent::fat32(Partition { number: 5, ..p }, 2304).is_none());
        p.kind = Kind::Mbr {
            type_id: 11,
            bootable: true,
        };
        assert!(WriteExtent::fat32(p, 2304).is_none());
        for (type_id, attributes, allowed) in [
            (BASIC, 0, true),
            (EFI, 0, false),
            (BASIC, 1 << 60, false),
            (BASIC, 1, false),
        ] {
            p.kind = Kind::Gpt {
                type_id,
                unique: Guid([1; 16]),
                attributes,
                name: [0; 36],
            };
            assert_eq!(WriteExtent::fat32(p, 2304).is_some(), allowed);
        }
    }

    const N: usize = 256;
    struct Image {
        data: [[u8; SECTOR]; N],
        writes: usize,
        flushes: usize,
        reads: usize,
    }
    impl Image {
        fn new() -> Self {
            Self {
                data: [[0; SECTOR]; N],
                writes: 0,
                flushes: 0,
                reads: 0,
            }
        }
        fn record(&mut self, lba: usize, index: usize, kind: u8, start: u32, sectors: u32) {
            let b = &mut self.data[lba];
            b[510..].copy_from_slice(&[0x55, 0xaa]);
            let at = MBR_OFFSET + index * 16;
            b[at + 4] = kind;
            b[at + 8..at + 12].copy_from_slice(&start.to_le_bytes());
            b[at + 12..at + 16].copy_from_slice(&sectors.to_le_bytes());
        }
        fn gpt_entry(&mut self, slot: usize, size: usize, start: u64, last: u64, unique: u8) {
            let pos = slot * size;
            let offset = pos % 512;
            let b = &mut self.data[2 + pos / 512][offset..offset + 128];
            b[..16].copy_from_slice(&BASIC.0);
            b[16] = unique;
            b[32..40].copy_from_slice(&start.to_le_bytes());
            b[40..48].copy_from_slice(&last.to_le_bytes());
            b[56..58].copy_from_slice(&u16::from(b'X').to_le_bytes());
        }
        fn gpt_headers(&mut self, size: usize) {
            self.record(0, 0, 0xee, 1, (N - 1) as u32);
            let sectors = 128 * size / SECTOR;
            let backup = N - 1 - sectors;
            let mut hash = Crc::new();
            for i in 0..sectors {
                let b = self.data[2 + i];
                hash.update(&b);
                self.data[backup + i] = b;
            }
            let crc = hash.finish();
            for (at, other, array) in [(1, N - 1, 2), (N - 1, 1, backup)] {
                let b = &mut self.data[at];
                b.fill(0);
                b[..8].copy_from_slice(GPT_MAGIC);
                b[8..12].copy_from_slice(&0x10000u32.to_le_bytes());
                b[12..16].copy_from_slice(&92u32.to_le_bytes());
                b[24..32].copy_from_slice(&(at as u64).to_le_bytes());
                b[32..40].copy_from_slice(&(other as u64).to_le_bytes());
                b[40..48].copy_from_slice(&((2 + sectors) as u64).to_le_bytes());
                b[48..56].copy_from_slice(&((backup - 1) as u64).to_le_bytes());
                b[56] = 7;
                b[72..80].copy_from_slice(&(array as u64).to_le_bytes());
                b[80..84].copy_from_slice(&128u32.to_le_bytes());
                b[84..88].copy_from_slice(&(size as u32).to_le_bytes());
                b[88..92].copy_from_slice(&crc.to_le_bytes());
                b[16..20].fill(0);
                let c = super::crc(&b[..92]);
                b[16..20].copy_from_slice(&c.to_le_bytes());
            }
        }
    }
    impl Block for Image {
        fn sectors(&self) -> u64 {
            N as u64
        }
        fn read(&mut self, lba: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            self.reads += 1;
            *out = *self.data.get(lba as usize).ok_or(Error::Range)?;
            Ok(())
        }
        fn write(&mut self, lba: u64, data: &[u8; SECTOR]) -> Result<(), Error> {
            self.writes += 1;
            *self.data.get_mut(lba as usize).ok_or(Error::Range)? = *data;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
            self.flushes += 1;
            Ok(())
        }
    }
    #[test]
    fn crc_known_vector_and_raw_disk() {
        assert_eq!(crc(b"123456789"), 0xcbf43926);
        let mut d = Image::new();
        assert_eq!(scan(&mut d), Ok(None));
        d.data[0][510..].copy_from_slice(&[0x55, 0xaa]);
        assert_eq!(scan(&mut d), Ok(None));
        assert_eq!(d.writes, 0);
    }
    #[test]
    fn mbr_primary_and_two_ebr_links_are_relative_to_different_bases() {
        let mut d = Image::new();
        d.record(0, 0, 0x06, 10, 10);
        d.record(0, 1, 0x0f, 40, 180);
        d.record(40, 0, 0x07, 2, 20);
        d.record(40, 1, 0x0f, 60, 120);
        d.record(100, 0, 0x0c, 3, 15);
        let t = scan(&mut d).unwrap().unwrap();
        assert_eq!(t.count(), 3);
        let p: [Partition; 3] = core::array::from_fn(|i| t.entries().nth(i).unwrap());
        assert_eq!((p[0].number, p[0].start, p[0].sectors), (1, 10, 10));
        assert_eq!((p[1].number, p[1].start, p[1].sectors), (5, 42, 20));
        assert_eq!((p[2].number, p[2].start, p[2].sectors), (6, 103, 15));
        assert_eq!(d.writes, 0);
        d.record(100, 1, 0x0f, 60, 120);
        assert_eq!(scan(&mut d), Err(Error::Corrupt)); // cycle
        d.record(40, 1, 0x0f, 3, 170);
        assert_eq!(scan(&mut d), Err(Error::Corrupt)); // EBR overlaps data
    }
    #[test]
    fn rejects_mbr_overlap_and_outside_device() {
        let mut d = Image::new();
        d.record(0, 0, 0x06, 10, 20);
        d.record(0, 1, 0x07, 29, 4);
        assert_eq!(scan(&mut d), Err(Error::Corrupt));
        d.record(0, 1, 0x07, 250, 10);
        assert_eq!(scan(&mut d), Err(Error::Corrupt));
        d.record(0, 1, 0x07, 40, 10);
        d.data[0][MBR_OFFSET + 16] = 1;
        assert_eq!(scan(&mut d), Err(Error::Corrupt));
    }
    #[test]
    fn gpt_both_copies_sparse_entries_and_backup_recovery_never_write() {
        let mut d = Image::new();
        d.gpt_entry(0, 128, 40, 60, 1);
        d.gpt_entry(7, 128, 100, 120, 2);
        d.gpt_headers(128);
        let t = scan(&mut d).unwrap().unwrap();
        assert!(matches!(
            t.scheme,
            Scheme::Gpt {
                copies: Copies::Both,
                ..
            }
        ));
        assert_eq!(t.count(), 2);
        assert_eq!(t.entries().nth(1).unwrap().number, 8);
        d.data[1][16] ^= 1;
        let t = scan(&mut d).unwrap().unwrap();
        assert!(matches!(
            t.scheme,
            Scheme::Gpt {
                copies: Copies::BackupOnly,
                ..
            }
        ));
        d.data[1][16] ^= 1;
        d.data[N - 1][16] ^= 1;
        let t = scan(&mut d).unwrap().unwrap();
        assert!(matches!(
            t.scheme,
            Scheme::Gpt {
                copies: Copies::PrimaryOnly,
                ..
            }
        ));
        d.data[1][16] ^= 1;
        assert_eq!(scan(&mut d), Err(Error::Corrupt));
        assert_eq!(d.writes, 0);
    }
    #[test]
    fn gpt_array_crc_disagreement_hybrid_and_duplicate_guids() {
        let mut d = Image::new();
        d.gpt_entry(0, 128, 40, 60, 1);
        d.gpt_headers(128);
        // Backup array corruption with header intact: primary-only.
        d.data[N - 33][0] ^= 1;
        assert!(matches!(
            scan(&mut d).unwrap().unwrap().scheme,
            Scheme::Gpt {
                copies: Copies::PrimaryOnly,
                ..
            }
        ));
        d.gpt_headers(128);
        let saved = d.data[N - 1];
        let mut old = [[0; SECTOR]; 32];
        old.copy_from_slice(&d.data[N - 33..N - 1]);
        d.gpt_entry(0, 128, 41, 61, 1);
        d.gpt_headers(128);
        d.data[N - 1] = saved;
        d.data[N - 33..N - 1].copy_from_slice(&old);
        assert_eq!(scan(&mut d), Err(Error::Corrupt)); // independently valid, different tables
        d.gpt_headers(128);
        d.record(0, 1, 7, 40, 20);
        assert_eq!(scan(&mut d), Err(Error::Corrupt));
        d.data[0][MBR_OFFSET + 16..MBR_OFFSET + 32].fill(0);
        d.gpt_entry(1, 128, 80, 90, 1);
        d.gpt_headers(128);
        assert_eq!(scan(&mut d), Err(Error::Corrupt));
        d.gpt_entry(1, 128, 50, 80, 2);
        d.gpt_headers(128);
        assert_eq!(scan(&mut d), Err(Error::Corrupt));
    }
    #[test]
    fn larger_gpt_entries_and_metadata_bounds() {
        let mut d = Image::new();
        d.gpt_entry(0, 256, 66, 80, 1);
        d.gpt_entry(3, 256, 100, 101, 2);
        d.gpt_headers(256);
        let t = scan(&mut d).unwrap().unwrap();
        assert_eq!(t.entries().nth(1).unwrap().number, 4);
        d.gpt_entry(3, 256, 65, 66, 2);
        d.gpt_headers(256);
        assert_eq!(scan(&mut d), Err(Error::Corrupt)); // primary array
    }
    struct Large {
        image: Image,
        capacity: u64,
    }
    impl Block for Large {
        fn sectors(&self) -> u64 {
            self.capacity
        }
        fn read(&mut self, lba: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            if lba >= self.capacity {
                return Err(Error::Range);
            }
            if lba >= self.capacity - 33 {
                self.image
                    .read((N - 33) as u64 + lba - (self.capacity - 33), out)
            } else if lba < N as u64 {
                self.image.read(lba, out)
            } else {
                out.fill(if lba == (1 << 32) + 2048 { 0x6a } else { 0 });
                Ok(())
            }
        }
        fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
            panic!("no writes")
        }
        fn flush(&mut self) -> Result<(), Error> {
            panic!("no flush")
        }
    }
    #[test]
    fn gpt_lba_above_32_bits_and_mbr_limit() {
        let capacity = (1u64 << 32) + 4096;
        let mut image = Image::new();
        image.gpt_entry(0, 128, (1 << 32) + 2048, (1 << 32) + 2175, 1);
        image.gpt_headers(128);
        image.record(0, 0, 0xee, 1, u32::MAX);
        for (index, here, other, array) in [
            (1, 1, capacity - 1, 2),
            (N - 1, capacity - 1, 1, capacity - 33),
        ] {
            let b = &mut image.data[index];
            b[24..32].copy_from_slice(&here.to_le_bytes());
            b[32..40].copy_from_slice(&other.to_le_bytes());
            b[48..56].copy_from_slice(&(capacity - 34).to_le_bytes());
            b[72..80].copy_from_slice(&array.to_le_bytes());
            b[16..20].fill(0);
            let c = crc(&b[..92]);
            b[16..20].copy_from_slice(&c.to_le_bytes());
        }
        let mut disk = Large { image, capacity };
        let t = scan(&mut disk).unwrap().unwrap();
        let p = t.entries().next().unwrap();
        assert_eq!(p.start, (1 << 32) + 2048);
        assert_eq!(p.sectors, 128);
        let mut view = ReadOnly::new(&mut disk, p).unwrap();
        let mut b = [0; SECTOR];
        view.read(0, &mut b).unwrap();
        assert_eq!(b, [0x6a; SECTOR]);
        disk.image.data[0].fill(0);
        disk.image.data[1].fill(0);
        disk.image.record(0, 0, 7, u32::MAX - 5, 10);
        assert_eq!(scan(&mut disk), Err(Error::Corrupt));
    }
    #[test]
    fn shared_ranges_revoke_together_and_never_write() {
        let mut disk = Image::new();
        disk.record(0, 0, 6, 10, 3);
        disk.record(0, 1, 7, 20, 3);
        disk.data[10].fill(0x11);
        disk.data[20].fill(0x22);
        let parts = scan(&mut disk).unwrap().unwrap();
        let cell = core::cell::RefCell::new(Some(disk));
        let mut a = SharedReadOnly::new(&cell, parts.entries().next().unwrap()).unwrap();
        let mut b = SharedReadOnly::new(&cell, parts.entries().nth(1).unwrap()).unwrap();
        let mut out = [0; SECTOR];
        a.read(0, &mut out).unwrap();
        assert_eq!(out, [0x11; SECTOR]);
        b.read(0, &mut out).unwrap();
        assert_eq!(out, [0x22; SECTOR]);
        assert_eq!((a.media_offset(), b.media_offset()), (10, 20));
        assert_eq!(a.read(3, &mut out), Err(Error::Range));
        assert_eq!(b.write(0, &out), Err(Error::Unsupported));
        assert_eq!(b.stage_write_sectors(0, &out), Err(Error::Unsupported));
        a.flush().unwrap();
        let loan = cell.borrow_mut();
        assert_eq!(b.read(0, &mut out), Err(Error::Device));
        drop(loan);
        let disk = cell.borrow_mut().take().unwrap();
        assert_eq!((disk.writes, disk.flushes), (0, 0));
        assert_eq!(a.read(0, &mut out), Err(Error::Absent));
        assert_eq!(b.read(0, &mut out), Err(Error::Absent));
    }
    #[test]
    fn data_letter_policy_excludes_system_hidden_and_type_mismatch() {
        use super::super::foreign::Format::*;
        let gpt = |type_id, attributes| Kind::Gpt {
            type_id,
            attributes,
            unique: Guid([1; 16]),
            name: [0; 36],
        };
        assert!(gpt(BASIC, 1 << 60).data_volume(Ntfs));
        for attrs in [1, 1 << 62, 1 << 63] {
            assert!(!gpt(BASIC, attrs).data_volume(Ntfs));
        }
        for kind in [EFI, MSR, RECOVERY] {
            assert!(!gpt(kind, 0).data_volume(Fat16));
        }
        assert!(!gpt(BASIC, 0).data_volume(Unknown));
        for ty in [0x11, 0x16, 0x27, 0xef] {
            assert!(
                !Kind::Mbr {
                    type_id: ty,
                    bootable: false
                }
                .data_volume(Fat16)
            );
        }
        assert!(
            !Kind::Mbr {
                type_id: 6,
                bootable: false
            }
            .data_volume(Ntfs)
        );
        assert!(
            Kind::Mbr {
                type_id: 7,
                bootable: false
            }
            .data_volume(Exfat)
        );
    }
    #[test]
    fn read_only_view_bounds_and_no_write_forwarding() {
        let mut d = Image::new();
        d.record(0, 0, 0x07, 10, 3);
        d.data[10].fill(10);
        d.data[12].fill(12);
        d.data[13].fill(13);
        let p = scan(&mut d).unwrap().unwrap().entries().next().unwrap();
        let mut view = ReadOnly::new(&mut d, p).unwrap();
        let mut b = [0; SECTOR];
        view.read(0, &mut b).unwrap();
        assert_eq!(b, [10; SECTOR]);
        view.read(2, &mut b).unwrap();
        assert_eq!(b, [12; SECTOR]);
        assert_eq!(view.read(3, &mut b), Err(Error::Range));
        assert_eq!(b, [12; SECTOR]);
        let mut pair = [0; 2 * SECTOR];
        assert_eq!(view.read_sectors(2, &mut pair), Err(Error::Range));
        assert_eq!(pair, [0; 2 * SECTOR]);
        assert_eq!(view.write(0, &b), Err(Error::Unsupported));
        assert_eq!(view.write_sectors(0, &pair), Err(Error::Unsupported));
        assert_eq!(view.stage_write_sectors(0, &pair), Err(Error::Unsupported));
        view.flush().unwrap();
        assert_eq!((d.writes, d.flushes), (0, 0));
        assert_eq!(d.data[13], [13; SECTOR]);
    }
}
