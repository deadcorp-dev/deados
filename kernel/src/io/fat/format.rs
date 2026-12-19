//! On-disk geometry and allocation entries from Microsoft's FAT32 File
//! System Specification, version 1.03 (FAT12/16/32).
use super::super::{
    foreign::{self, Format, Layout},
    storage::{Block, Error, SECTOR},
};

pub(super) const INLINE_CLUSTERS: u32 = 262_144;
pub(super) const BITMAP_BYTES: usize = (INLINE_CLUSTERS as usize + 2).div_ceil(8);
const MAX_CLUSTER_SECTORS: usize = 64;
const FIXED_ROOT_SECTORS: usize = 64;
pub(super) const DIRECTORY_SECTORS: usize = 256;
pub(super) const MAX_CHAIN: usize = foreign::MAX_FILE_BYTES / SECTOR;
pub(super) type Bitmap = [u8; BITMAP_BYTES];
pub(super) fn bit(map: &[u8], cluster: u32) -> bool {
    map[cluster as usize / 8] & (1 << (cluster % 8)) != 0
}
pub(super) fn set(map: &mut [u8], cluster: u32, value: bool) {
    let byte = &mut map[cluster as usize / 8];
    let mask = 1 << (cluster % 8);
    if value {
        *byte |= mask;
    } else {
        *byte &= !mask;
    }
}
pub(super) fn claim(map: &mut [u8], cluster: u32) -> Result<(), Error> {
    if cluster as usize / 8 >= map.len() {
        return Err(Error::Full);
    }
    if bit(map, cluster) {
        return Err(Error::Corrupt);
    }
    set(map, cluster, true);
    Ok(())
}
pub(super) fn w(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}
pub(super) fn d(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
pub(super) fn pw(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}
pub(super) fn pd(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub format: Format,
    pub spc: usize,
    pub count: u32,
    pub reserved: u64,
    pub fat_sectors: u64,
    pub copies: u64,
    pub root_start: u64,
    pub root_entries: usize,
    pub root_cluster: u32,
    pub heap: u64,
    pub fsinfo: [Option<u64>; 2],
    media: u8,
}
impl Geometry {
    pub fn directory_sectors(self) -> usize {
        if self.format == Format::Fat32 {
            DIRECTORY_SECTORS
        } else {
            FIXED_ROOT_SECTORS
        }
    }

    pub fn read(device: &mut impl Block, layout: Layout) -> Result<Self, Error> {
        Self::read_profile(device, layout, false)
    }
    pub fn read_only(device: &mut impl Block, layout: Layout) -> Result<Self, Error> {
        Self::read_profile(device, layout, true)
    }
    fn read_profile(
        device: &mut impl Block,
        layout: Layout,
        read_only: bool,
    ) -> Result<Self, Error> {
        if !layout.fat() || foreign::probe(device)? != layout {
            return Err(Error::Corrupt);
        }
        let mut boot = [0; SECTOR];
        device.read(0, &mut boot)?;
        if !read_only
            && device.media_offset() != 0
            && u64::from(d(&boot, 28)) != device.media_offset()
        {
            return Err(Error::Unsupported);
        }
        let reserved = u64::from(w(&boot, 14));
        let copies = u64::from(boot[16]);
        let spc = usize::from(boot[13]);
        let root_entries = usize::from(w(&boot, 17));
        let fat32 = layout.format == Format::Fat32;
        let fat_sectors = if fat32 {
            u64::from(d(&boot, 36))
        } else {
            u64::from(w(&boot, 22))
        };
        let root_start = reserved + copies * fat_sectors;
        let root_sectors = (root_entries * 32).div_ceil(SECTOR);
        let heap = root_start + root_sectors as u64;
        let count =
            u32::try_from((layout.sectors - heap) / spc as u64).map_err(|_| Error::Unsupported)?;
        let mut g = Self {
            format: layout.format,
            spc,
            count,
            reserved,
            fat_sectors,
            copies,
            root_start,
            root_entries,
            root_cluster: if fat32 { d(&boot, 44) } else { 0 },
            heap,
            fsinfo: [None; 2],
            media: boot[21],
        };
        if count + 1 >= g.reserved_value()
            || spc > MAX_CLUSTER_SECTORS
            || root_sectors > FIXED_ROOT_SECTORS
            || (g.media != 0xf0 && g.media < 0xf8)
            || (!fat32 && (root_entries == 0 || w(&boot, 22) == 0))
        {
            return Err(Error::Unsupported);
        }
        if fat32 {
            // Only version 0, mirrored allocation tables. Do not use an
            // inactive copy as if it were an authoritative table.
            if w(&boot, 40) != 0 || w(&boot, 42) != 0 || !g.cluster(g.root_cluster) {
                return Err(Error::Unsupported);
            }
            let info = u64::from(w(&boot, 48));
            let backup = u64::from(w(&boot, 50));
            if info != 0 && info != 0xffff {
                if info >= reserved {
                    return Err(Error::Corrupt);
                }
                g.fsinfo[0] = Some(info);
            }
            if backup != 0 && backup != 0xffff {
                if backup >= reserved {
                    return Err(Error::Corrupt);
                }
                let mut other = [0; SECTOR];
                device.read(backup, &mut other)?;
                if other[11..90] != boot[11..90] || other[510..] != [0x55, 0xaa] {
                    return Err(Error::Corrupt);
                }
                if let Some(info) = g.fsinfo[0] {
                    if backup + info >= reserved {
                        return Err(Error::Corrupt);
                    }
                    g.fsinfo[1] = Some(backup + info);
                }
            }
            for sector in g.fsinfo.into_iter().flatten() {
                let mut b = [0; SECTOR];
                device.read(sector, &mut b)?;
                if !valid_fsinfo(&b) {
                    return Err(Error::Corrupt);
                }
            }
        }
        Ok(g)
    }
    pub fn claim_bytes(self) -> usize {
        (self.count as usize + 2).div_ceil(8)
    }
    pub fn cluster(self, n: u32) -> bool {
        (2..=self.count + 1).contains(&n)
    }
    pub fn bytes(self) -> usize {
        self.spc * SECTOR
    }
    pub fn sector(self, cluster: u32) -> Result<u64, Error> {
        if !self.cluster(cluster) {
            return Err(Error::Corrupt);
        }
        Ok(self.heap + u64::from(cluster - 2) * self.spc as u64)
    }
    pub fn reserved_value(self) -> u32 {
        match self.format {
            Format::Fat12 => 0xff0,
            Format::Fat16 => 0xfff0,
            _ => 0x0fff_fff0,
        }
    }
    pub fn mask(self) -> u32 {
        self.reserved_value() | 15
    }
    pub fn end(self, value: u32) -> bool {
        value >= self.reserved_value() + 8 && value <= self.mask()
    }
    pub fn clean_mask(self) -> u32 {
        match self.format {
            Format::Fat12 => 0,
            Format::Fat16 => 0x8000,
            _ => 0x0800_0000,
        }
    }
    pub fn entry_at(self, n: u32) -> (u64, usize) {
        match self.format {
            Format::Fat12 => (u64::from(n) + u64::from(n) / 2, 2),
            Format::Fat16 => (u64::from(n) * 2, 2),
            _ => (u64::from(n) * 4, 4),
        }
    }
    fn value(self, n: u32, bytes: [u8; 4]) -> u32 {
        let raw = u32::from_le_bytes(bytes);
        let value = if self.format == Format::Fat12 && n & 1 != 0 {
            raw >> 4
        } else {
            raw
        };
        value & self.mask()
    }
    pub fn write_fat(self, device: &mut impl Block, n: u32, value: u32) -> Result<(), Error> {
        if n > self.count + 1 || value > self.mask() {
            return Err(Error::Range);
        }
        let (at, width) = self.entry_at(n);
        let sector = at / SECTOR as u64;
        let offset = at as usize % SECTOR;
        let cross = offset + width > SECTOR;
        if sector + u64::from(cross) >= self.fat_sectors {
            return Err(Error::Corrupt);
        }
        let mut a = [0; SECTOR];
        let mut b = [0; SECTOR];
        device.read(self.reserved + sector, &mut a)?;
        if cross {
            device.read(self.reserved + sector + 1, &mut b)?;
        }
        let mut bytes = [0; 4];
        for (i, out) in bytes[..width].iter_mut().enumerate() {
            *out = if offset + i < SECTOR {
                a[offset + i]
            } else {
                b[offset + i - SECTOR]
            };
        }
        let old = u32::from_le_bytes(bytes);
        let raw = match self.format {
            Format::Fat12 if n & 1 != 0 => (old & 0xf) | (value << 4),
            Format::Fat12 => (old & 0xf000) | value,
            Format::Fat16 => value,
            _ => (old & 0xf000_0000) | value,
        }
        .to_le_bytes();
        for (i, &v) in raw[..width].iter().enumerate() {
            if offset + i < SECTOR {
                a[offset + i] = v;
            } else {
                b[offset + i - SECTOR] = v;
            }
        }
        for copy in 0..self.copies {
            let dest = self.reserved + copy * self.fat_sectors + sector;
            device.write(dest, &a)?;
            if cross {
                device.write(dest + 1, &b)?;
            }
        }
        Ok(())
    }
    /// Edit adjacent entries of the logical chain in the same FAT sector
    /// together. Keep the packed, potentially cross-sector FAT12 path.
    /// FAT16/32 preserve untouched entries and the FAT32 reserved high bits.
    pub fn write_chain(
        self,
        device: &mut impl Block,
        chain: &[u32],
        publish: bool,
    ) -> Result<(), Error> {
        if chain.iter().any(|&cluster| !self.cluster(cluster)) {
            return Err(Error::Corrupt);
        }
        if self.format == Format::Fat12 {
            for (i, &cluster) in chain.iter().enumerate() {
                let value = if publish {
                    chain.get(i + 1).copied().unwrap_or(self.mask())
                } else {
                    0
                };
                self.write_fat(device, cluster, value)?;
            }
            return Ok(());
        }
        let mut first = 0;
        while first < chain.len() {
            let sector = self.entry_at(chain[first]).0 / SECTOR as u64;
            if sector >= self.fat_sectors {
                return Err(Error::Corrupt);
            }
            let mut bytes = [0; SECTOR];
            device.read(self.reserved + sector, &mut bytes)?;
            for copy in 1..self.copies {
                let mut other = [0; SECTOR];
                device.read(self.reserved + copy * self.fat_sectors + sector, &mut other)?;
                if other != bytes {
                    return Err(Error::Corrupt);
                }
            }
            while first < chain.len() {
                let cluster = chain[first];
                let (at, width) = self.entry_at(cluster);
                if at / SECTOR as u64 != sector {
                    break;
                }
                let at = at as usize % SECTOR;
                let raw = if width == 2 {
                    u32::from(w(&bytes, at))
                } else {
                    d(&bytes, at)
                };
                let old = raw & self.mask();
                let next = chain.get(first + 1).copied();
                if publish && old != 0
                    || !publish && !next.map_or_else(|| self.end(old), |n| old == n)
                {
                    return Err(Error::Corrupt);
                }
                let value = if publish {
                    next.unwrap_or(self.mask())
                } else {
                    0
                };
                if width == 2 {
                    pw(&mut bytes, at, value as u16);
                } else {
                    pd(&mut bytes, at, (raw & !self.mask()) | value);
                }
                first += 1;
            }
            for copy in 0..self.copies {
                device.write(self.reserved + copy * self.fat_sectors + sector, &bytes)?;
            }
        }
        Ok(())
    }
    pub fn update_fsinfo(self, device: &mut impl Block, occupied: &[u8]) -> Result<(), Error> {
        if self.fsinfo[0].is_none() {
            return Ok(());
        }
        let mut free = 0u32;
        let mut next = u32::MAX;
        for n in 2..=self.count + 1 {
            if !bit(occupied, n) {
                free += 1;
                next = next.min(n);
            }
        }
        for sector in self.fsinfo.into_iter().flatten() {
            let mut b = [0; SECTOR];
            device.read(sector, &mut b)?;
            if !valid_fsinfo(&b) {
                return Err(Error::Corrupt);
            }
            pd(&mut b, 488, free);
            pd(&mut b, 492, next);
            device.write(sector, &b)?;
        }
        Ok(())
    }
}
fn valid_fsinfo(b: &[u8; SECTOR]) -> bool {
    d(b, 0) == 0x4161_5252 && d(b, 484) == 0x6141_7272 && d(b, 508) == 0xaa55_0000
}

/// Sequential allocation scan uses one cached sector and verifies each
/// consumed sector against the other FAT copy. Also handles FAT12's shared
/// nibbles when an entry crosses a sector boundary.
pub(super) struct Reader<'a, D> {
    device: &'a mut D,
    geometry: Geometry,
    cached: u64,
    bytes: [u8; SECTOR],
}
impl<'a, D: Block> Reader<'a, D> {
    pub fn new(device: &'a mut D, geometry: Geometry) -> Self {
        Self {
            device,
            geometry,
            cached: u64::MAX,
            bytes: [0; SECTOR],
        }
    }
    fn byte(&mut self, at: u64) -> Result<u8, Error> {
        let sector = at / SECTOR as u64;
        if sector >= self.geometry.fat_sectors {
            return Err(Error::Corrupt);
        }
        if sector != self.cached {
            let g = self.geometry;
            self.device.read(g.reserved + sector, &mut self.bytes)?;
            for copy in 1..g.copies {
                let mut other = [0; SECTOR];
                self.device
                    .read(g.reserved + copy * g.fat_sectors + sector, &mut other)?;
                if other != self.bytes {
                    return Err(Error::Corrupt);
                }
            }
            self.cached = sector;
        }
        Ok(self.bytes[at as usize % SECTOR])
    }
    pub fn entry(&mut self, n: u32) -> Result<u32, Error> {
        if n > self.geometry.count + 1 {
            return Err(Error::Corrupt);
        }
        let (at, width) = self.geometry.entry_at(n);
        let mut bytes = [0; 4];
        for (i, b) in bytes[..width].iter_mut().enumerate() {
            *b = self.byte(at + i as u64)?;
        }
        Ok(self.geometry.value(n, bytes))
    }
    pub fn validate_header(&mut self) -> Result<(), Error> {
        let g = self.geometry;
        if self.entry(0)? != (g.mask() & !255) | u32::from(g.media) || !g.end(self.entry(1)?) {
            // FAT16/32 dirty or I/O-error flags fail the end-marker check.
            return Err(Error::Corrupt);
        }
        Ok(())
    }
    pub fn chain(
        &mut self,
        start: u32,
        output: &mut [u32],
        claimed: &mut [u8],
    ) -> Result<usize, Error> {
        self.chain_with(start, output, |cluster| claim(claimed, cluster))
    }
    /// Traverse exactly the admitted bounded chain, applying the caller's
    /// ownership policy before accepting a cluster. An immutable runtime
    /// traversal need not allocate another volume-sized claim bitmap: a
    /// cycle cannot reach an end marker within the supplied output bound.
    pub fn chain_with(
        &mut self,
        start: u32,
        output: &mut [u32],
        mut visit: impl FnMut(u32) -> Result<(), Error>,
    ) -> Result<usize, Error> {
        self.walk(start, output.len(), |i, cluster| {
            visit(cluster)?;
            output[i] = cluster;
            Ok(())
        })?
        .ok_or(Error::Unsupported)
    }
    /// Visit at most `bound` clusters of a chain in order. None when the
    /// chain continues past the bound.
    pub fn walk(
        &mut self,
        start: u32,
        bound: usize,
        mut visit: impl FnMut(usize, u32) -> Result<(), Error>,
    ) -> Result<Option<usize>, Error> {
        if start == 0 {
            return Ok(Some(0));
        }
        let mut current = start;
        for i in 0..bound {
            if !self.geometry.cluster(current) {
                return Err(Error::Corrupt);
            }
            visit(i, current)?;
            let next = self.entry(current)?;
            if self.geometry.end(next) {
                return Ok(Some(i + 1));
            }
            current = next;
        }
        Ok(None)
    }
    /// Store a chain of exactly `count` clusters as physically contiguous
    /// runs: pairs of the logical cluster count at each run's end and the
    /// run's first cluster. Returns the number of runs.
    pub fn runs(&mut self, start: u32, count: usize, output: &mut [u32]) -> Result<usize, Error> {
        let mut runs = 0;
        let walked = self.walk(start, count, |i, cluster| {
            super::super::storage::push_run(output, &mut runs, i, cluster)
        })?;
        if walked != Some(count) {
            return Err(Error::Corrupt);
        }
        Ok(runs)
    }
}

/// Full mount-time allocation reconciliation. The tree's one claim bit
/// per cluster is sufficient: stream the FAT and compare its nonzero
/// entries directly, including every consumed sector in each mirror.
/// FAT32 uses sequential multi-sector I/O, not one request per sector.
pub(super) fn verify_claims(
    device: &mut impl Block,
    g: Geometry,
    claimed: &[u8],
) -> Result<(), Error> {
    if claimed.len() < g.claim_bytes() {
        return Err(Error::Full);
    }
    let check = |n: u32, value: u32| -> Result<(), Error> {
        if value != 0 && !g.cluster(value) && !g.end(value) {
            return Err(Error::Unsupported);
        }
        if (value != 0) != bit(claimed, n) {
            return Err(Error::Unsupported);
        }
        Ok(())
    };
    if g.format != Format::Fat32 {
        let mut reader = Reader::new(device, g);
        reader.validate_header()?;
        for n in 2..=g.count + 1 {
            check(n, reader.entry(n)?)?;
        }
        return Ok(());
    }
    const WINDOW: usize = 32 * 1024;
    let mut first = [0; WINDOW];
    let mut other = [0; WINDOW];
    let entries = u64::from(g.count) + 2;
    let sectors = (entries * 4).div_ceil(SECTOR as u64);
    if sectors > g.fat_sectors {
        return Err(Error::Corrupt);
    }
    let mut sector = 0;
    while sector < sectors {
        let n = (sectors - sector).min((WINDOW / SECTOR) as u64);
        let bytes = n as usize * SECTOR;
        device.read_sectors(g.reserved + sector, &mut first[..bytes])?;
        for copy in 1..g.copies {
            device.read_sectors(
                g.reserved + copy * g.fat_sectors + sector,
                &mut other[..bytes],
            )?;
            if other[..bytes] != first[..bytes] {
                return Err(Error::Corrupt);
            }
        }
        let base = sector * (SECTOR / 4) as u64;
        for (index, word) in first[..bytes].chunks_exact(4).enumerate() {
            let cluster = base + index as u64;
            if cluster >= entries {
                break;
            }
            let value = u32::from_le_bytes(word.try_into().unwrap()) & g.mask();
            match cluster {
                0 if value != (g.mask() & !255) | u32::from(g.media) => return Err(Error::Corrupt),
                1 if !g.end(value) => return Err(Error::Corrupt),
                0 | 1 => {}
                _ => check(cluster as u32, value)?,
            }
        }
        sector += n;
    }
    Ok(())
}
