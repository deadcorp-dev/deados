//! FAT directory records and checked VFAT long-name sets.
use super::super::{
    Basic,
    foreign::{Entry, Name},
    storage::{Block, Error, SECTOR},
};
use super::{Catalog, File, Workspace, format::*};

const SLOT: usize = 32;
const MAX_LFN: usize = 20;
const LFN_OFFSETS: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

fn checksum(short: &[u8]) -> u8 {
    short
        .iter()
        .fold(0u8, |sum, &b| sum.rotate_right(1).wrapping_add(b))
}
fn short_allowed(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'()-@^_`{}~".contains(&b)
}
pub(super) fn decode_short(short: &[u8], case: u8) -> Result<Name, Error> {
    let (units, len) = short_units(short, case)?;
    Name::new(&units[..len])
}

pub(super) fn short_units(short: &[u8], case: u8) -> Result<([u16; 12], usize), Error> {
    if short.len() != 11 || case & !0x18 != 0 {
        return Err(Error::Unsupported);
    }
    let mut out = [0u16; 12];
    let mut len = 0;
    for (i, part) in [&short[..8], &short[8..]].into_iter().enumerate() {
        let n = part.iter().rposition(|&b| b != b' ').map_or(0, |i| i + 1);
        if i == 0 && n == 0 {
            return Err(Error::Corrupt);
        }
        if i == 1 && n != 0 {
            out[len] = u16::from(b'.');
            len += 1;
        }
        for &b in &part[..n] {
            if !short_allowed(b) || b.is_ascii_lowercase() {
                return Err(Error::Unsupported);
            }
            out[len] = u16::from(if case & (8 << i) != 0 {
                b.to_ascii_lowercase()
            } else {
                b
            });
            len += 1;
        }
    }
    Ok((out, len))
}
fn raw_alias(s: &str) -> Option<[u8; 11]> {
    let (base, ext) = s.rsplit_once('.').unwrap_or((s, ""));
    if base.is_empty()
        || base.len() > 8
        || ext.len() > 3
        || !base.bytes().chain(ext.bytes()).all(short_allowed)
    {
        return None;
    }
    let mut alias = [b' '; 11];
    for (out, b) in alias[..8].iter_mut().zip(base.bytes()) {
        *out = b.to_ascii_uppercase();
    }
    for (out, b) in alias[8..].iter_mut().zip(ext.bytes()) {
        *out = b.to_ascii_uppercase();
    }
    Some(alias)
}
#[cfg(test)]
#[test]
fn alias_suffix_preserves_all_four_digits() {
    let name = Name::new(&(*b"collision.txt").map(u16::from)).unwrap();
    let mut attempt = 0;
    let alias = make_alias(name, |_| {
        attempt += 1;
        attempt == 1000
    })
    .unwrap();
    assert_eq!(&alias, b"COL~1000TXT");
}

fn make_alias(name: Name, mut available: impl FnMut([u8; 11]) -> bool) -> Result<[u8; 11], Error> {
    let s = name.as_str();
    if let Some(alias) = raw_alias(s) {
        if available(alias) {
            return Ok(alias);
        }
    }
    let (base, ext) = s.rsplit_once('.').unwrap_or((s, ""));
    // A deterministic collision-free alias, not a claim to reproduce the
    // Windows short-name generation heuristic. Long names carry the identity.
    let mut alias = [b' '; 11];
    let mut len = 0;
    for b in base.chars().filter(|&b| b != ' ' && b != '.').take(6) {
        alias[len] = if b.is_ascii() && short_allowed(b as u8) {
            b.to_ascii_uppercase() as u8
        } else {
            b'_'
        };
        len += 1;
    }
    if len == 0 {
        alias[0] = b'_';
        len = 1;
    }
    for (out, b) in alias[8..].iter_mut().zip(ext.chars().filter(|&b| b != ' ')) {
        *out = if b.is_ascii() && short_allowed(b as u8) {
            b.to_ascii_uppercase() as u8
        } else {
            b'_'
        };
    }
    // Two names per catalog entry plus the volume label can block
    // candidates. Shorten the prefix as the numeric suffix grows.
    const CANDIDATES: usize = 2 * super::FILES + 2;
    for n in 1..=CANDIDATES {
        let mut a = alias;
        let digits = n.ilog10() as usize + 1;
        let pos = len.min(7 - digits);
        a[pos] = b'~';
        let mut value = n;
        for digit in a[pos + 1..=pos + digits].iter_mut().rev() {
            *digit = b'0' + (value % 10) as u8;
            value /= 10;
        }
        if available(a) {
            return Ok(a);
        }
    }
    Err(Error::Full)
}

fn time(date: u16, clock: u16, increment: u8) -> i64 {
    if date == 0 || increment > 199 {
        return 0;
    }
    let value = deados_abi::SystemTime {
        year: 1980 + (date >> 9),
        month: (date >> 5) & 15,
        day: date & 31,
        weekday: 0,
        hour: clock >> 11,
        minute: (clock >> 5) & 63,
        second: (clock & 31) * 2 + u16::from(increment / 100),
        milliseconds: u16::from(increment % 100) * 10,
    };
    deados_time::encode(&value).unwrap_or(0) as i64
}
fn pack(value: i64) -> (u16, u16, u8) {
    let Some(t) = u64::try_from(value).ok().and_then(deados_time::decode) else {
        return (0, 0, 0);
    };
    if !(1980..=2107).contains(&t.year) {
        return (0, 0, 0);
    }
    (
        ((t.year - 1980) << 9) | (t.month << 5) | t.day,
        (t.hour << 11) | (t.minute << 5) | (t.second / 2),
        (t.second % 2 * 100 + t.milliseconds / 10) as u8,
    )
}
fn basics(raw: &[u8]) -> Basic {
    let written = time(w(raw, 24), w(raw, 22), 0);
    Basic {
        times: [
            time(w(raw, 16), w(raw, 14), raw[13]),
            time(w(raw, 18), 0, 0),
            written,
            written,
        ],
        attributes: 32,
    }
}
fn first_cluster(raw: &[u8], g: Geometry) -> Result<u32, Error> {
    let hi = w(raw, 20);
    if (g.root_cluster == 0 && hi != 0) || hi & 0xf000 != 0 {
        return Err(Error::Unsupported);
    }
    Ok((u32::from(hi) << 16) | u32::from(w(raw, 26)))
}
pub(super) fn conflicts(file: &File, other: &File) -> Result<bool, Error> {
    // walk_from already validated both uppercase 8.3 records. Without
    // long names, case flags only affect display. Compare the raw keys
    // instead of decoding two new names for every pair in the directory.
    if file.slots == 1 && other.slots == 1 {
        return Ok(file.alias == other.alias);
    }
    let alias = decode_short(&file.alias, 0)?;
    let previous = decode_short(&other.alias, 0)?;
    Ok([&file.entry.name, &alias].iter().any(|n| {
        [&other.entry.name, &previous]
            .iter()
            .any(|x| n.eq_insensitive(x))
    }))
}
fn set_basics(raw: &mut [u8], basic: Basic) {
    // FILE_ATTRIBUTE_NORMAL denotes an empty attribute byte on FAT.
    raw[11] = (basic.attributes & !0x80) as u8;
    let (date, clock, inc) = pack(basic.times[0]);
    raw[13] = inc;
    pw(raw, 14, clock);
    pw(raw, 16, date);
    pw(raw, 18, pack(basic.times[1]).0);
    let (date, clock, _) = pack(basic.times[2]);
    pw(raw, 22, clock);
    pw(raw, 24, date);
}
fn set_data(raw: &mut [u8], g: Geometry, first: u32, len: usize) {
    pw(
        raw,
        20,
        if g.root_cluster != 0 {
            (first >> 16) as u16
        } else {
            0
        },
    );
    pw(raw, 26, first as u16);
    pd(raw, 28, len as u32);
}

fn validate_dots(bytes: &[u8], g: Geometry, current: u32, parent: u32) -> Result<(), Error> {
    for (i, (name, cluster)) in [(b".          ", current), (b"..         ", parent)]
        .into_iter()
        .enumerate()
    {
        let entry = &bytes[i * SLOT..(i + 1) * SLOT];
        if &entry[..11] != name
            || entry[11] & !0x37 != 0
            || entry[11] & 16 == 0
            || d(entry, 28) != 0
            || first_cluster(entry, g)? != cluster
        {
            return Err(Error::Corrupt);
        }
    }
    Ok(())
}

// The first sector of a moved folder contains both dot entries and
// potentially live children. Only the cluster fields of ".." change.
pub(super) struct ParentUpdate {
    sector: u64,
    bytes: [u8; SECTOR],
}

impl ParentUpdate {
    pub fn prepare(
        device: &mut impl Block,
        g: Geometry,
        folder: &File,
        parent: u32,
    ) -> Result<Self, Error> {
        let sector = g.sector(folder.first)?;
        let mut bytes = [0; SECTOR];
        device.read(sector, &mut bytes)?;
        validate_dots(&bytes, g, folder.first, folder.parent)?;
        // FAT32 encodes a parent at the volume root as cluster zero.
        set_data(&mut bytes[SLOT..2 * SLOT], g, parent, 0);
        Ok(Self { sector, bytes })
    }

    pub fn commit(self, device: &mut impl Block) -> Result<(), Error> {
        device.write(self.sector, &self.bytes)?;
        device.flush()
    }
}

// One complete VFAT name can begin at the last slot of a sector.
// Keep just the affected source sectors while staging the destination.
// A fragmented directory can place each sector at an unrelated LBA.
const NAME_SECTORS: usize = 1 + (MAX_LFN * SLOT).div_ceil(SECTOR);
pub(super) struct Removal {
    sectors: [(u64, [u8; SECTOR]); NAME_SECTORS],
    len: usize,
}

impl Removal {
    pub fn commit(self, device: &mut impl Block) -> Result<(), Error> {
        for (lba, bytes) in &self.sectors[..self.len] {
            device.write(*lba, bytes)?;
        }
        device.flush()
    }
}

pub(super) struct Root {
    bytes: [u8; DIRECTORY_SECTORS * SECTOR],
    pub sectors: usize,
    pub clusters: [u32; DIRECTORY_SECTORS],
    pub cluster_len: usize,
    slots: usize,
}
impl Root {
    pub const fn empty() -> Self {
        Self {
            bytes: [0; DIRECTORY_SECTORS * SECTOR],
            sectors: 0,
            clusters: [0; DIRECTORY_SECTORS],
            cluster_len: 0,
            slots: 0,
        }
    }
    pub fn copy_from(&mut self, source: &Root) {
        self.sectors = source.sectors;
        self.slots = source.slots;
        self.cluster_len = source.cluster_len;
        self.clusters[..self.cluster_len].copy_from_slice(&source.clusters[..self.cluster_len]);
        let bytes = self.sectors * SECTOR;
        self.bytes[..bytes].copy_from_slice(&source.bytes[..bytes]);
    }

    pub fn read_directory(
        &mut self,
        device: &mut impl Block,
        g: Geometry,
        first: u32,
        claimed: &mut [u8],
    ) -> Result<(), Error> {
        self.read_directory_with(device, g, first, |cluster| claim(claimed, cluster))
    }

    // Fill an unpublished buffer in place. A failed transfer can leave
    // partial data, so only the caller may mark this directory current.
    pub fn read_directory_with(
        &mut self,
        device: &mut impl Block,
        g: Geometry,
        first: u32,
        visit: impl FnMut(u32) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if first == 0 {
            self.slots = g.root_entries;
            self.sectors = (self.slots * SLOT).div_ceil(SECTOR);
            self.cluster_len = 0;
            self.clusters[0] = 0;
        } else {
            self.cluster_len = Reader::new(device, g).chain_with(
                first,
                &mut self.clusters[..g.directory_sectors() / g.spc],
                visit,
            )?;
            self.sectors = self.cluster_len * g.spc;
            self.slots = self.sectors * SECTOR / SLOT;
        }
        if self.sectors == 0 || self.sectors > g.directory_sectors() {
            return Err(Error::Corrupt);
        }
        let length = self.sectors * SECTOR;
        let bytes = &mut self.bytes[..length];
        if first == 0 {
            return device.read_sectors(g.root_start, bytes);
        }
        super::FatVolume::read_chain(
            device,
            g,
            &self.clusters[..self.cluster_len],
            length,
            0,
            bytes,
        )
    }
    fn sector(&self, g: Geometry, i: usize) -> Result<u64, Error> {
        if i >= self.sectors {
            return Err(Error::Range);
        }
        if self.cluster_len == 0 {
            Ok(g.root_start + i as u64)
        } else {
            Ok(g.sector(self.clusters[i / g.spc])? + (i % g.spc) as u64)
        }
    }
    fn raw(&self, slot: usize) -> &[u8] {
        &self.bytes[slot * SLOT..(slot + 1) * SLOT]
    }
    fn raw_mut(&mut self, slot: usize) -> &mut [u8] {
        &mut self.bytes[slot * SLOT..(slot + 1) * SLOT]
    }
    fn end(&self) -> usize {
        (0..self.slots)
            .find(|&i| self.raw(i)[0] == 0)
            .unwrap_or(self.slots)
    }
    pub fn append_records<'a>(
        &self,
        g: Geometry,
        letter: u16,
        directory: Option<File>,
        files: &mut Catalog<'_, 'a>,
        count: &mut usize,
        limit: usize,
        workspace: &mut impl Workspace<'a>,
    ) -> Result<(), Error> {
        let child = directory.map(|f| (f.first, f.parent));
        self.walk(g, letter, false, child, |mut file| {
            if *count == limit {
                return Err(Error::Full);
            }
            files.reserve(*count, workspace)?;
            for other in files
                .iter()
                .take(*count)
                .flatten()
                .filter(|f| f.parent == file.parent)
            {
                if conflicts(&file, other)? {
                    return Err(Error::Corrupt);
                }
            }
            file.entry.id = super::ID_BASE | (u64::from(letter) << 48) | (*count as u64 + 1);
            files[*count] = Some(file);
            *count += 1;
            Ok(())
        })
    }

    /// Initialize an unpublished FAT32 directory. A child of the root
    /// encodes its parent as zero even when the root cluster is nonzero.
    pub fn initialize(device: &mut impl Block, g: Geometry, file: File) -> Result<(), Error> {
        let sector = g.sector(file.first)?;
        let mut bytes = [0; SECTOR];
        for (i, (name, first)) in [(b".          ", file.first), (b"..         ", file.parent)]
            .into_iter()
            .enumerate()
        {
            let raw = &mut bytes[i * SLOT..(i + 1) * SLOT];
            raw[..11].copy_from_slice(name);
            set_basics(raw, file.entry.basic);
            set_data(raw, g, first, 0);
        }
        device.write(sector, &bytes)?;
        for i in 1..g.spc {
            device.write(sector + i as u64, &[0; SECTOR])?;
        }
        device.flush()
    }

    /// Child directories use the same record parser as the writable root,
    /// but their first two records must refer to themselves and their parent.
    pub fn walk(
        &self,
        g: Geometry,
        letter: u16,
        read_only: bool,
        child: Option<(u32, u32)>,
        mut emit: impl FnMut(File) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.walk_from(g, letter, read_only, child, 0, |file| {
            emit(file)?;
            Ok(true)
        })
    }
    /// Resume at an on-disk entry-set boundary. The caller owns the cursor;
    /// returning false stops before parsing any later directory record.
    fn walk_from(
        &self,
        g: Geometry,
        letter: u16,
        read_only: bool,
        child: Option<(u32, u32)>,
        cursor: usize,
        mut emit: impl FnMut(File) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let first_slot = if let Some((current, parent)) = child {
            if self.slots < 2 {
                return Err(Error::Corrupt);
            }
            validate_dots(&self.bytes, g, current, parent)?;
            2
        } else {
            0
        };
        let mut count = 0;
        let mut start = 0;
        let mut total = 0usize;
        let mut remaining = 0usize;
        let mut expected = 0;
        let mut name = [0xffffu16; MAX_LFN * 13];
        let mut label = false;
        for i in cursor.max(first_slot)..self.slots {
            let raw = self.raw(i);
            if raw[0] == 0 {
                break;
            }
            if raw[0] == 0xe5 {
                if remaining != 0 || total != 0 {
                    return Err(Error::Corrupt);
                }
                continue;
            }
            if raw[11] == 0x0f {
                let ordinal = usize::from(raw[0] & 0x1f);
                if raw[0] & 0xa0 != 0
                    || ordinal == 0
                    || ordinal > MAX_LFN
                    || raw[12] != 0
                    || w(raw, 26) != 0
                {
                    return Err(Error::Corrupt);
                }
                if raw[0] & 0x40 != 0 {
                    if total != 0 {
                        return Err(Error::Corrupt);
                    }
                    start = i;
                    total = ordinal;
                    remaining = ordinal;
                    expected = raw[13];
                    name.fill(0xffff);
                }
                if remaining != ordinal || remaining == 0 || expected != raw[13] {
                    return Err(Error::Corrupt);
                }
                for (j, &off) in LFN_OFFSETS.iter().enumerate() {
                    name[(ordinal - 1) * 13 + j] = w(raw, off);
                }
                remaining -= 1;
                continue;
            }
            if raw[11] == 8 {
                if child.is_some()
                    || total != 0
                    || label
                    || w(raw, 20) != 0
                    || w(raw, 26) != 0
                    || d(raw, 28) != 0
                {
                    return Err(Error::Corrupt);
                }
                label = true;
                continue;
            }
            let allowed = if read_only {
                0x37
            } else if g.root_cluster != 0 {
                if raw[11] & 16 != 0 { 0x30 } else { 0x23 }
            } else {
                32
            };
            if raw[11] & !allowed != 0 || raw[13] > 199 {
                return Err(Error::Unsupported);
            }
            let short: [u8; 11] = raw[..11].try_into().unwrap();
            let alias = decode_short(&short, raw[12])?;
            let long = if total != 0 {
                if remaining != 0 || checksum(&short) != expected {
                    return Err(Error::Corrupt);
                }
                let chars = &name[..total * 13];
                let len = chars.iter().position(|&u| u == 0).unwrap_or(chars.len());
                if len <= (total - 1) * 13
                    || len > 255
                    || chars[..len].contains(&0xffff)
                    || (len < chars.len() && chars[len + 1..].iter().any(|&u| u != 0xffff))
                {
                    return Err(Error::Corrupt);
                }
                super::component(g.format, &chars[..len])?
            } else {
                start = i;
                alias
            };
            let first = first_cluster(raw, g)?;
            let length = d(raw, 28) as usize;
            let directory = raw[11] & 16 != 0;
            // Read-only volumes admit any length the entry can express.
            if (!read_only && length > g.format.file_limit())
                || (if directory {
                    length != 0 || first == 0
                } else {
                    (length == 0) != (first == 0)
                })
                || first != 0 && !g.cluster(first)
            {
                return Err(Error::Unsupported);
            }
            let mut basic = basics(raw);
            if read_only || directory || g.root_cluster != 0 {
                basic.attributes = if raw[11] == 0 {
                    0x80
                } else {
                    u32::from(raw[11])
                };
            }
            if !emit(File {
                parent: child.map_or(0, |(first, _)| first),
                entry: Entry {
                    links: 1,
                    name: long,
                    id: super::ID_BASE | (u64::from(letter) << 48) | (count as u64 + 1),
                    length,
                    basic,
                },
                first,
                start,
                slots: total + 1,
                alias: short,
            })? {
                return Ok(());
            }
            count += 1;
            total = 0;
            remaining = 0;
        }
        if total != 0 {
            return Err(Error::Corrupt);
        }
        Ok(())
    }
    pub(super) fn child(&self, g: Geometry, first: u32) -> Result<Option<(u32, u32)>, Error> {
        if first == g.root_cluster {
            return Ok(None);
        }
        if self.slots < 2 {
            return Err(Error::Corrupt);
        }
        let parent = first_cluster(self.raw(1), g)?;
        if parent != 0 && !g.cluster(parent) {
            return Err(Error::Corrupt);
        }
        Ok(Some((first, parent)))
    }
    pub(super) fn next_record(
        &self,
        g: Geometry,
        letter: u16,
        child: Option<(u32, u32)>,
        cursor: usize,
    ) -> Result<Option<File>, Error> {
        let mut found = None;
        self.walk_from(g, letter, true, child, cursor, |file| {
            found = Some(file);
            Ok(false)
        })?;
        Ok(found)
    }
    fn expand(&mut self, g: Geometry, occupied: &[u8], reserved: u32) -> Result<(), Error> {
        if g.root_cluster == 0 || self.sectors + g.spc > g.directory_sectors() {
            return Err(Error::Full);
        }
        let cluster = (2..=g.count + 1)
            .find(|&n| {
                n != reserved
                    && !bit(occupied, n)
                    && !self.clusters[..self.cluster_len].contains(&n)
            })
            .ok_or(Error::Full)?;
        // If the old root's logical tail was already unused, keep the
        // old end marker; all newly acquired directory storage is zero.
        self.clusters[self.cluster_len] = cluster;
        self.cluster_len += 1;
        self.bytes[self.sectors * SECTOR..(self.sectors + g.spc) * SECTOR].fill(0);
        self.sectors += g.spc;
        self.slots = self.sectors * SECTOR / SLOT;
        Ok(())
    }
    pub fn erase(&mut self, file: File) {
        for i in file.start..file.start + file.slots {
            self.raw_mut(i)[0] = 0xe5;
        }
    }
    pub fn plan_removal(&mut self, g: Geometry, file: File) -> Result<Removal, Error> {
        let start = file.start * SLOT / SECTOR;
        let end = ((file.start + file.slots) * SLOT).div_ceil(SECTOR);
        let mut removal = Removal {
            sectors: [(0, [0; SECTOR]); NAME_SECTORS],
            len: end - start,
        };
        if removal.len > NAME_SECTORS || end > self.sectors {
            return Err(Error::Corrupt);
        }
        self.erase(file);
        for (i, sector) in (start..end).enumerate() {
            removal.sectors[i].0 = self.sector(g, sector)?;
            removal.sectors[i]
                .1
                .copy_from_slice(&self.bytes[sector * SECTOR..(sector + 1) * SECTOR]);
        }
        Ok(removal)
    }

    pub fn update(&mut self, g: Geometry, file: File) {
        let raw = self.raw_mut(file.start + file.slots - 1);
        set_basics(raw, file.entry.basic);
        set_data(raw, g, file.first, file.entry.length);
    }
    pub fn insert<'a>(
        &mut self,
        g: Geometry,
        occupied: &[u8],
        mut file: File,
        aliases: impl Iterator<Item = &'a File> + Clone,
    ) -> Result<File, Error> {
        let name = file.entry.name;
        let end = self.end();
        let alias = make_alias(name, |a| {
            let unique = !(0..end).any(|i| {
                let e = self.raw(i);
                e[0] != 0xe5 && e[11] != 0x0f && e[..11] == a
            });
            unique
                && decode_short(&a, 0).is_ok_and(|n| {
                    !aliases
                        .clone()
                        .any(|e| e.parent == file.parent && n.eq_insensitive(&e.entry.name))
                })
        })?;
        // Record boundaries count UTF-16 units and may split a pair.
        let mut long = [0xffff; MAX_LFN * 13];
        let mut len = 0;
        for unit in name.units() {
            long[len] = unit;
            len += 1;
        }
        long[len] = 0;
        let count = if decode_short(&alias, 0)?.as_str() == name.as_str() {
            0
        } else {
            len.div_ceil(13)
        };
        let needed = count + 1;
        let (start, end) = loop {
            let end = self.end();
            let mut run = 0;
            let found = (0..self.slots).find_map(|i| {
                if i >= end || self.raw(i)[0] == 0xe5 {
                    run += 1;
                } else {
                    run = 0;
                }
                (run == needed).then(|| i + 1 - needed)
            });
            if let Some(start) = found {
                break (start, end);
            }
            // A newly created directory owns its first cluster before the
            // parent growth plan is published to the allocation bitmap.
            self.expand(g, occupied, file.first)?;
        };
        let check = checksum(&alias);
        for j in 0..count {
            let ordinal = count - j;
            let raw = self.raw_mut(start + j);
            raw.fill(0);
            raw[0] = ordinal as u8 | if j == 0 { 0x40 } else { 0 };
            raw[11] = 0x0f;
            raw[13] = check;
            for (k, &at) in LFN_OFFSETS.iter().enumerate() {
                let i = (ordinal - 1) * 13 + k;
                pw(raw, at, long[i]);
            }
        }
        let raw = self.raw_mut(start + count);
        raw.fill(0);
        raw[..11].copy_from_slice(&alias);
        file.alias = alias;
        file.start = start;
        file.slots = needed;
        self.update(g, file);
        // A consumed end marker must be moved after the new live entries.
        if start + needed > end && start + needed < self.slots {
            self.raw_mut(start + needed).fill(0);
        }
        Ok(file)
    }
    pub fn commit(
        &self,
        device: &mut impl Block,
        g: Geometry,
        old: &Root,
        occupied: &mut [u8],
    ) -> Result<(), Error> {
        if self.cluster_len > old.cluster_len {
            for &cluster in &self.clusters[old.cluster_len..self.cluster_len] {
                let sector = g.sector(cluster)?;
                for i in 0..g.spc {
                    device.write(sector + i as u64, &[0; SECTOR])?;
                }
                set(occupied, cluster, true);
            }
            device.flush()?;
            for i in old.cluster_len..self.cluster_len {
                g.write_fat(
                    device,
                    self.clusters[i],
                    self.clusters
                        .get(i + 1)
                        .copied()
                        .filter(|_| i + 1 < self.cluster_len)
                        .unwrap_or(g.mask()),
                )?;
            }
            device.flush()?;
            g.write_fat(
                device,
                self.clusters[old.cluster_len - 1],
                self.clusters[old.cluster_len],
            )?;
            device.flush()?;
        }
        for i in 0..self.sectors {
            let bytes = &self.bytes[i * SECTOR..(i + 1) * SECTOR];
            if i >= old.sectors || bytes != &old.bytes[i * SECTOR..(i + 1) * SECTOR] {
                device.write(self.sector(g, i)?, bytes.try_into().unwrap())?;
            }
        }
        device.flush()
    }
}
