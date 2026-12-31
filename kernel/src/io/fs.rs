//! Owned data-volume format: alternating checked roots and file extents.
//! Data reaches stable storage before a new root is published. Failed writes
//! poison this mount until recovery, including indeterminate flush failures.
use super::{
    Basic, Kind,
    storage::{
        Block, Error, READ_GROUP_PAGES, ReplacementSource, SECTOR, STREAM_PAGE, StreamError,
        read_old_extent, stream_replacement,
    },
};
/// The shared I/O staging buffer, and the largest transfer that uses it.
/// The length limit of a file belongs to the layout of its volume.
pub const STAGING_BYTES: usize = 1 << 20;
const ROOT_UNIT: usize = 65536;
pub const RECORD_BYTES: usize = 2112;
/// The shape of one volume: its records, each with two extents of
/// `file_bytes`. The device length selects it, never an unverified root
/// (either bank may be torn).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub files: usize,
    pub file_bytes: usize,
}
impl Layout {
    pub const fn root_bytes(self) -> usize {
        (64 + self.files * RECORD_BYTES + 4).div_ceil(ROOT_UNIT) * ROOT_UNIT
    }
    pub const fn sectors(self) -> u64 {
        self.data_sector(self.files, 0)
    }
    const fn data_sector(self, slot: usize, bank: usize) -> u64 {
        ((2 * self.root_bytes() + (slot * 2 + bank) * self.file_bytes) / SECTOR) as u64
    }
}
pub const LAYOUTS: [Layout; 4] = [
    Layout { files: 16, file_bytes: 1 << 20 },
    Layout { files: 30, file_bytes: 1 << 20 },
    Layout { files: 320, file_bytes: 1 << 20 },
    Layout { files: 640, file_bytes: 8 << 20 },
];
const LARGEST: Layout = LAYOUTS[LAYOUTS.len() - 1];
pub const MAX_FILES: usize = LARGEST.files;
pub const MAX_ROOT_BYTES: usize = LARGEST.root_bytes();
pub fn geometry(sectors: u64) -> Option<Layout> {
    LAYOUTS.into_iter().find(|layout| layout.sectors() == sectors)
}
pub const MAGIC: &[u8; 8] = b"DOSFS01\0";
const FIRST_ID: u64 = 1 << 40;
#[derive(Debug)]
pub struct Record {
    pub id: u64,
    pub basic: Basic,
    pub kind: Kind,
    pub length: usize,
    pub name: [u16; 1024],
    pub units: usize,
    bank: usize,
    checksum: u32,
}
pub struct Store<'a, D> {
    device: D,
    roots: [&'a mut [u8]; 2],
    // Differences between the two roots on disk, independent of any
    // uncommitted changes to the staging buffer.
    different: [u64; (MAX_ROOT_BYTES / SECTOR).div_ceil(64)],
    layout: Layout,
    active: usize,
    poisoned: bool,
}
pub struct Mounted<'a, D> {
    pub store: Store<'a, D>,
    pub scratch: &'a mut [u8; STAGING_BYTES],
}
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}
fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
// The volume cache checks each cold page during file replacement.
// Precompute the reflected IEEE CRC-32 slicing-by-8 recurrence.
const CRC: [[u32; 256]; 8] = {
    let mut table = [[0; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut n = 0;
        while n < 8 {
            let mut bit = 0;
            while bit < 8 {
                crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
                bit += 1;
            }
            table[n][i] = crc;
            n += 1;
        }
        i += 1;
    }
    table
};
fn update(mut crc: u32, bytes: &[u8]) -> u32 {
    let (blocks, tail) = bytes.as_chunks::<8>();
    for &block in blocks {
        let hi = (CRC[3][block[4] as usize] ^ CRC[2][block[5] as usize])
            ^ (CRC[1][block[6] as usize] ^ CRC[0][block[7] as usize]);
        let [a, b, c, d] =
            (crc ^ u32::from_le_bytes([block[0], block[1], block[2], block[3]])).to_le_bytes();
        crc = ((CRC[7][a as usize] ^ CRC[6][b as usize])
            ^ (CRC[5][c as usize] ^ CRC[4][d as usize]))
            ^ hi;
    }
    for &byte in tail {
        crc = (crc >> 8) ^ CRC[0][(crc as u8 ^ byte) as usize];
    }
    crc
}
pub fn checksum(bytes: &[u8]) -> u32 {
    !update(u32::MAX, bytes)
}
fn header(layout: Layout, output: &mut [u8]) {
    output[..8].copy_from_slice(MAGIC);
    output[8..12].copy_from_slice(&1u32.to_le_bytes());
    output[12..16].copy_from_slice(&(layout.files as u32).to_le_bytes());
    output[16..24].copy_from_slice(&1u64.to_le_bytes());
    output[24..32].copy_from_slice(&FIRST_ID.to_le_bytes());
    output[32..40].copy_from_slice(&layout.sectors().to_le_bytes());
    output[40..48].copy_from_slice(&(layout.file_bytes as u64).to_le_bytes());
    output[48..52].copy_from_slice(&(RECORD_BYTES as u32).to_le_bytes());
}
/// Both root banks of a quick format: an empty volume, then zeros. Setup
/// writes and independently verifies them in pieces, without a full root
/// on the kernel stack or a long pause for a large one.
pub(super) struct EmptyRoots {
    layout: Layout,
    checksum: u32,
}
impl EmptyRoots {
    pub(super) const PIECE: usize = 4096;
    pub(super) fn new(layout: Layout) -> Self {
        let mut piece = [0; Self::PIECE];
        header(layout, &mut piece);
        let mut crc = update(u32::MAX, &piece);
        piece.fill(0);
        for _ in 2..layout.root_bytes() / Self::PIECE {
            crc = update(crc, &piece);
        }
        Self {
            layout,
            checksum: !update(crc, &piece[4..]),
        }
    }
    pub(super) fn bytes(&self) -> usize {
        2 * self.layout.root_bytes()
    }
    /// The piece starting at `offset`, a multiple of `PIECE`.
    pub(super) fn piece(&self, offset: usize) -> [u8; Self::PIECE] {
        let mut piece = [0; Self::PIECE];
        if offset == 0 {
            header(self.layout, &mut piece);
        } else if offset + Self::PIECE == self.layout.root_bytes() {
            piece[Self::PIECE - 4..].copy_from_slice(&self.checksum.to_le_bytes());
        }
        piece
    }
}
fn fold(unit: u16) -> u16 {
    if (97..=122).contains(&unit) { unit - 32 } else { unit }
}
fn equal(a: &[u16], b: &[u16]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(&a, &b)| fold(a) == fold(b))
}
/// `path` names a record inside the directory `parent`.
fn below(path: &[u16], parent: &[u16]) -> bool {
    path.len() > parent.len() && path[parent.len()] == 92 && equal(&path[..parent.len()], parent)
}
fn valid_name(name: &[u16]) -> bool {
    const PREFIX: [u16; 19] = deados_abi::ascii_wide("\\Device\\BootVolume\\");
    name.len() > PREFIX.len()
        && name.len() <= 1024
        && equal(&name[..PREFIX.len()], &PREFIX)
        && name.last() != Some(&92)
        && name
            .iter()
            .all(|u| (1..=127).contains(u) && !matches!(*u, 34 | 42 | 47 | 58 | 60 | 62 | 63 | 124))
        && !name.windows(2).any(|p| p == [92, 92])
        && !name.split(|u| *u == 92).any(|p| p == [46] || p == [46, 46])
}
fn record_bytes(root: &[u8], slot: usize) -> &[u8] {
    &root[64 + slot * RECORD_BYTES..64 + (slot + 1) * RECORD_BYTES]
}
/// Whether an already validated record has this name. Paths in one
/// directory differ at their end, so compare backwards.
fn named(bytes: &[u8], name: &[u16]) -> bool {
    bytes[54..56] == (name.len() as u16).to_le_bytes()
        && bytes[64..64 + name.len() * 2]
            .as_chunks::<2>()
            .0
            .iter()
            .zip(name)
            .rev()
            .all(|(&a, &b)| fold(u16::from_le_bytes(a)) == fold(b))
}
fn record(layout: Layout, root: &[u8], slot: usize) -> Result<Option<Record>, Error> {
    if slot >= layout.files {
        return Err(Error::Range);
    }
    let bytes = record_bytes(root, slot);
    let id = u64_at(bytes, 0);
    if id == 0 {
        return if bytes.iter().all(|b| *b == 0) {
            Ok(None)
        } else {
            Err(Error::Corrupt)
        };
    }
    let length = usize::try_from(u64_at(bytes, 8)).map_err(|_| Error::Corrupt)?;
    let bank = bytes[52] as usize;
    let kind = match bytes[53] {
        0 => Kind::File,
        1 => Kind::Directory,
        _ => return Err(Error::Corrupt),
    };
    let units = u16::from_le_bytes(bytes[54..56].try_into().unwrap()) as usize;
    if units == 0
        || units > 1024
        || length > layout.file_bytes
        || bank > 1
        || id < FIRST_ID
        || u32_at(bytes, 60) != 0
    {
        return Err(Error::Corrupt);
    }
    let mut name = [0; 1024];
    for (unit, pair) in name[..units]
        .iter_mut()
        .zip(bytes[64..64 + units * 2].chunks_exact(2))
    {
        *unit = u16::from_le_bytes(pair.try_into().unwrap());
    }
    if !valid_name(&name[..units]) || bytes[64 + units * 2..].iter().any(|b| *b != 0) {
        return Err(Error::Corrupt);
    }
    let basic = Basic {
        times: core::array::from_fn(|i| u64_at(bytes, 16 + i * 8) as i64),
        attributes: u32_at(bytes, 48),
    };
    let checksum = u32_at(bytes, 56);
    if (kind == Kind::Directory) != (basic.attributes & 16 != 0)
        || kind == Kind::Directory && (length != 0 || checksum != 0)
    {
        return Err(Error::Corrupt);
    }
    Ok(Some(Record {
        id,
        basic,
        kind,
        length,
        name,
        units,
        bank,
        checksum,
    }))
}
fn put_record(root: &mut [u8], slot: usize, rec: &Record) {
    let at = 64 + slot * RECORD_BYTES;
    let bytes = &mut root[at..at + RECORD_BYTES];
    bytes.fill(0);
    bytes[..8].copy_from_slice(&rec.id.to_le_bytes());
    bytes[8..16].copy_from_slice(&(rec.length as u64).to_le_bytes());
    for (i, time) in rec.basic.times.iter().enumerate() {
        bytes[16 + i * 8..24 + i * 8].copy_from_slice(&time.to_le_bytes());
    }
    bytes[48..52].copy_from_slice(&rec.basic.attributes.to_le_bytes());
    bytes[52] = rec.bank as u8;
    bytes[53] = u8::from(rec.kind == Kind::Directory);
    bytes[54..56].copy_from_slice(&(rec.units as u16).to_le_bytes());
    bytes[56..60].copy_from_slice(&rec.checksum.to_le_bytes());
    for (pair, unit) in bytes[64..64 + rec.units * 2]
        .chunks_exact_mut(2)
        .zip(&rec.name)
    {
        pair.copy_from_slice(&unit.to_le_bytes());
    }
}
// Mounting reads all retained data. Match the cache's largest group.
const WINDOW: usize = READ_GROUP_PAGES * STREAM_PAGE;
/// The device while it replaces the extent that the active root does not
/// use. That extent often holds the previous version of the same file.
/// Write only the pages that differ, so repeated appends to a large file
/// do not write its beginning each time.
struct Shadow<'a, D>(&'a mut D);
impl<D: Block> Block for Shadow<'_, D> {
    fn sectors(&self) -> u64 {
        self.0.sectors()
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.0.read(sector, output)
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        self.0.write(sector, input)
    }
    fn read_sectors(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
        self.0.read_sectors(sector, output)
    }
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        let mut window = [0; WINDOW];
        for (i, input) in input.chunks(WINDOW).enumerate() {
            let sector = sector + (i * WINDOW / SECTOR) as u64;
            let stored = &mut window[..input.len()];
            if self.0.read_sectors(sector, stored).is_err() {
                self.0.write_sectors(sector, input)?;
                continue;
            }
            let mut at = 0;
            while at < input.len() {
                let start = at;
                while at < input.len() {
                    let page = at..input.len().min(at + STREAM_PAGE);
                    if input[page.clone()] == stored[page.clone()] {
                        break;
                    }
                    at = page.end;
                }
                if start != at {
                    self.0
                        .write_sectors(sector + (start / SECTOR) as u64, &input[start..at])?;
                } else {
                    at = input.len().min(at + STREAM_PAGE);
                }
            }
        }
        Ok(())
    }
    fn replacement_pages(&self) -> usize {
        self.0.replacement_pages()
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.0.flush()
    }
}
impl<'a, D: Block> Store<'a, D> {
    pub fn mount<const N: usize>(mut device: D, roots: &'a mut [[u8; N]; 2]) -> Result<Self, Error> {
        let layout = geometry(device.sectors()).ok_or(Error::Unsupported)?;
        let bytes = layout.root_bytes();
        if N < bytes {
            return Err(Error::Range);
        }
        let [a, b] = roots;
        let mut roots = [&mut a[..bytes], &mut b[..bytes]];
        for (bank, root) in roots.iter_mut().enumerate() {
            device.read_sectors((bank * bytes / SECTOR) as u64, root)?;
        }
        let mut different = [0; (MAX_ROOT_BYTES / SECTOR).div_ceil(64)];
        for (i, (a, b)) in roots[0].chunks_exact(SECTOR).zip(roots[1].chunks_exact(SECTOR)).enumerate() {
            if a != b {
                different[i / 64] |= 1 << (i % 64);
            }
        }
        let mut mounted = Self {
            device,
            roots,
            different,
            layout,
            active: 0,
            poisoned: false,
        };
        let a = mounted.validate(0, false)?;
        let b = mounted.validate(1, a.is_some())?;
        mounted.active = match (a, b) {
            (None, None) => return Err(Error::Corrupt),
            (Some(_), None) => 0,
            (None, Some(_)) => 1,
            (Some(a), Some(b)) if a == b => {
                if mounted.roots[0] != mounted.roots[1] {
                    return Err(Error::Corrupt);
                }
                0
            }
            (Some(a), Some(b)) => usize::from(b > a),
        };
        Ok(mounted)
    }
    /// Check one root and the data it retains. The banks usually share
    /// most extents. When `other_valid`, an extent already read for the
    /// other root is not read again.
    fn validate(&mut self, bank: usize, other_valid: bool) -> Result<Option<u64>, Error> {
        let layout = self.layout;
        let root = &self.roots[bank];
        if &root[..8] != MAGIC
            || u32_at(root, 8) != 1
            || u32_at(root, 12) != layout.files as u32
            || u64_at(root, 32) != layout.sectors()
            || u64_at(root, 40) != layout.file_bytes as u64
            || u32_at(root, 48) != RECORD_BYTES as u32
            || u64_at(root, 16) == 0
            || u64_at(root, 24) < FIRST_ID
            || root[52..64].iter().any(|b| *b != 0)
            || root[64 + layout.files * RECORD_BYTES..root.len() - 4]
                .iter()
                .any(|b| *b != 0)
            || checksum(&root[..root.len() - 4]) != u32_at(root, root.len() - 4)
        {
            return Ok(None);
        }
        let mut window = [0; WINDOW];
        for i in 0..layout.files {
            let rec = match record(layout, &self.roots[bank], i) {
                Ok(Some(r)) => r,
                Ok(None) => continue,
                Err(_) => return Ok(None),
            };
            if rec.id >= u64_at(&self.roots[bank], 24) {
                return Ok(None);
            }
            for j in 0..i {
                let other = record_bytes(&self.roots[bank], j);
                if u64_at(other, 0) == rec.id || named(other, &rec.name[..rec.units]) {
                    return Ok(None);
                }
            }
            if other_valid
                && record(layout, &self.roots[1 - bank], i)?.is_some_and(|other| {
                    (other.bank, other.length, other.checksum)
                        == (rec.bank, rec.length, rec.checksum)
                })
            {
                continue;
            }
            let base = layout.data_sector(i, rec.bank) * SECTOR as u64;
            let mut crc = u32::MAX;
            for at in (0..rec.length).step_by(WINDOW) {
                let count = (rec.length - at).min(WINDOW);
                read_old_extent(&mut self.device, base, rec.length, at, &mut window[..count])?;
                crc = update(crc, &window[..count]);
            }
            if !crc != rec.checksum {
                return Ok(None);
            }
        }
        Ok(Some(u64_at(&self.roots[bank], 16)))
    }
    /// Each DOSFS directory or file reserves a complete slot. Only one
    /// data bank per slot is usable, the other is a transactional shadow.
    pub fn free_slots(&self) -> Result<usize, Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        let mut free = 0;
        for slot in 0..self.layout.files {
            free += usize::from(self.entry(slot)?.is_none());
        }
        Ok(free)
    }
    pub fn slots(&self) -> usize {
        self.layout.files
    }
    /// The longest file this volume can store.
    pub fn file_limit(&self) -> usize {
        self.layout.file_bytes
    }
    pub fn entry(&self, slot: usize) -> Result<Option<Record>, Error> {
        record(self.layout, &self.roots[self.active], slot)
    }
    fn slot(&self, id: u64) -> Result<usize, Error> {
        let root = &self.roots[self.active];
        (0..self.layout.files)
            .find(|&slot| id != 0 && u64_at(record_bytes(root, slot), 0) == id)
            .ok_or(Error::Missing)
    }
    /// Stream a complete file, in order, through `action`'s reader. The
    /// bytes it consumed must have the committed checksum.
    pub fn load_with(
        &mut self,
        id: u64,
        action: impl FnOnce(
            usize,
            &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
        ) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let expected = self.entry(self.slot(id)?)?.unwrap().checksum;
        let mut crc = u32::MAX;
        let mut next = 0;
        self.with_reader(id, |length, read| {
            action(length, &mut |offset, output| {
                if offset != next {
                    return Err(Error::Range);
                }
                read(offset, output)?;
                next += output.len();
                crc = update(crc, output);
                Ok(())
            })
        })?;
        if !crc != expected {
            return Err(Error::Corrupt);
        }
        Ok(())
    }
    #[cfg(test)]
    pub(super) fn load(&mut self, id: u64, output: &mut [u8]) -> Result<usize, Error> {
        let mut loaded = 0;
        self.load_with(id, |length, read| {
            let output = output.get_mut(..length).ok_or(Error::Range)?;
            for (i, page) in output.chunks_mut(STREAM_PAGE).enumerate() {
                read(i * STREAM_PAGE, page)?;
            }
            loaded = length;
            Ok(())
        })?;
        Ok(loaded)
    }
    /// Retain the committed bank for a batch of validated range reads.
    pub fn with_reader<T>(
        &mut self,
        id: u64,
        action: impl FnOnce(
            usize,
            &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
        ) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        let slot = self.slot(id)?;
        let rec = self.entry(slot)?.unwrap();
        if rec.kind != Kind::File {
            return Err(Error::Range);
        }
        let base = self.layout.data_sector(slot, rec.bank) * SECTOR as u64;
        action(rec.length, &mut |offset, output| {
            read_old_extent(&mut self.device, base, rec.length, offset, output)
        })
    }
    pub fn read_at(&mut self, id: u64, offset: usize, output: &mut [u8]) -> Result<usize, Error> {
        self.with_reader(id, |length, read| {
            let count = length.saturating_sub(offset).min(output.len());
            if count != 0 {
                read(offset, &mut output[..count])?;
            }
            Ok(count)
        })
    }
    fn stage(&mut self) -> Result<usize, Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        let next = 1 - self.active;
        let (a, b) = self.roots.split_at_mut(1);
        if next == 0 {
            a[0].copy_from_slice(&b[0]);
        } else {
            b[0].copy_from_slice(&a[0]);
        }
        Ok(next)
    }
    fn commit(&mut self, next: usize) -> Result<(), Error> {
        let sequence = u64_at(&self.roots[self.active], 16)
            .checked_add(1)
            .ok_or(Error::Full)?;
        self.roots[next][16..24].copy_from_slice(&sequence.to_le_bytes());
        let bytes = self.roots[next].len();
        let crc = checksum(&self.roots[next][..bytes - 4]);
        self.roots[next][bytes - 4..].copy_from_slice(&crc.to_le_bytes());
        self.poisoned = true;
        for (i, chunk) in self.roots[next].chunks_exact(SECTOR).enumerate() {
            // The inactive bank may be a generation behind, or invalid at
            // mount. Skip only sectors known equal across all three images.
            let changed = chunk != &self.roots[self.active][i * SECTOR..(i + 1) * SECTOR];
            let mask = 1u64 << (i % 64);
            let word = &mut self.different[i / 64];
            if changed || *word & mask != 0 {
                self.device
                    .write((next * bytes / SECTOR + i) as u64, chunk.try_into().unwrap())?;
            }
            *word = (*word & !mask) | if changed { mask } else { 0 };
        }
        self.device.flush()?;
        self.active = next;
        self.poisoned = false;
        Ok(())
    }
    pub fn create(&mut self, name: &[u16], kind: Kind, basic: Basic) -> Result<u64, Error> {
        if !valid_name(name) {
            return Err(Error::Range);
        }
        let mut free = None;
        for i in 0..self.layout.files {
            match self.entry(i)? {
                Some(r) if equal(name, &r.name[..r.units]) => return Err(Error::Duplicate),
                None => {
                    free.get_or_insert(i);
                }
                _ => {}
            }
        }
        let slot = free.ok_or(Error::Full)?;
        let next = self.stage()?;
        let id = u64_at(&self.roots[self.active], 24);
        let next_id = id.checked_add(1).ok_or(Error::Full)?;
        let mut rec = Record {
            id,
            basic,
            kind,
            length: 0,
            name: [0; 1024],
            units: name.len(),
            bank: 0,
            checksum: 0,
        };
        rec.basic.attributes =
            (basic.attributes & !16) | if kind == Kind::Directory { 16 } else { 0 };
        rec.name[..name.len()].copy_from_slice(name);
        put_record(&mut self.roots[next], slot, &rec);
        self.roots[next][24..32].copy_from_slice(&next_id.to_le_bytes());
        self.commit(next)?;
        Ok(id)
    }
    pub fn supersede(&mut self, old: u64, basic: Basic) -> Result<u64, Error> {
        let slot = self.slot(old)?;
        let mut record = self.entry(slot)?.unwrap();
        if record.kind != Kind::File || basic.attributes & 16 != 0 {
            return Err(Error::Range);
        }
        let next_id = u64_at(&self.roots[self.active], 24);
        let following = next_id.checked_add(1).ok_or(Error::Full)?;
        let next = self.stage()?;
        record.id = next_id;
        record.basic = basic;
        record.length = 0;
        record.checksum = 0;
        record.bank = 0;
        put_record(&mut self.roots[next], slot, &record);
        self.roots[next][24..32].copy_from_slice(&following.to_le_bytes());
        self.commit(next)?;
        Ok(next_id)
    }
    pub fn replace_data(&mut self, id: u64, mut data: &[u8], basic: Basic) -> Result<(), Error> {
        self.replace_from(id, data.len(), basic, &mut data)
    }
    pub fn replace_from(
        &mut self,
        id: u64,
        length: usize,
        basic: Basic,
        source: &mut impl ReplacementSource,
    ) -> Result<(), Error> {
        if length > self.layout.file_bytes {
            return Err(Error::Full);
        }
        let slot = self.slot(id)?;
        let mut rec = self.entry(slot)?.unwrap();
        if rec.kind != Kind::File || basic.attributes & 16 != 0 {
            return Err(Error::Range);
        }
        let next = self.stage()?;
        let old = self.layout.data_sector(slot, rec.bank) * SECTOR as u64;
        let old_length = rec.length;
        rec.bank = 1 - rec.bank;
        rec.length = length;
        rec.basic = basic;
        let base = self.layout.data_sector(slot, rec.bank);
        let mut crc = u32::MAX;
        match stream_replacement(
            &mut Shadow(&mut self.device),
            length,
            length.div_ceil(SECTOR),
            |device, offset, out| read_old_extent(device, old, old_length, offset, out),
            |index| Ok(base + index as u64),
            source,
            |bytes| crc = update(crc, bytes),
        ) {
            Ok(()) => {}
            Err(StreamError::Source(error)) => return Err(error),
            Err(StreamError::Device(error)) => {
                self.poisoned = true;
                return Err(error);
            }
        }
        rec.checksum = !crc;
        put_record(&mut self.roots[next], slot, &rec);
        self.commit(next)
    }
    /// Times and attributes only; the data extent stays where it is.
    pub fn set_basic(&mut self, id: u64, basic: Basic) -> Result<(), Error> {
        let slot = self.slot(id)?;
        let mut rec = self.entry(slot)?.unwrap();
        if (basic.attributes & 16 != 0) != (rec.kind == Kind::Directory) {
            return Err(Error::Range);
        }
        let next = self.stage()?;
        rec.basic = basic;
        put_record(&mut self.roots[next], slot, &rec);
        self.commit(next)
    }
    pub fn rename(&mut self, id: u64, name: &[u16]) -> Result<(), Error> {
        let basic = self.entry(self.slot(id)?)?.unwrap().basic;
        self.rename_over(id, name, None, basic)
    }
    /// Renames a file, optionally over `target`, or a directory together
    /// with every record below it, and stores `basic` for the renamed
    /// record, all in one root.
    pub fn rename_over(
        &mut self,
        id: u64,
        name: &[u16],
        target: Option<u64>,
        basic: Basic,
    ) -> Result<(), Error> {
        if !valid_name(name) {
            return Err(Error::Range);
        }
        let slot = self.slot(id)?;
        let mut rec = self.entry(slot)?.unwrap();
        if (basic.attributes & 16 != 0) != (rec.kind == Kind::Directory)
            || rec.kind == Kind::Directory && target.is_some()
        {
            return Err(Error::Range);
        }
        let target_slot = target.map(|id| self.slot(id)).transpose()?;
        if let Some(index) = target_slot {
            let old = self.entry(index)?.unwrap();
            if old.kind != Kind::File || old.id == id || !equal(name, &old.name[..old.units]) {
                return Err(Error::Range);
            }
        }
        for i in 0..self.layout.files {
            if self.entry(i)?.is_some_and(|r| {
                r.id != id && Some(r.id) != target && equal(name, &r.name[..r.units])
            }) {
                return Err(Error::Duplicate);
            }
        }
        let next = self.stage()?;
        if let Some(index) = target_slot {
            self.roots[next][64 + index * RECORD_BYTES..64 + (index + 1) * RECORD_BYTES].fill(0);
        }
        if rec.kind == Kind::Directory {
            let old = &rec.name[..rec.units];
            for i in 0..self.layout.files {
                let Some(mut child) = record(self.layout, &self.roots[next], i)? else {
                    continue;
                };
                if !below(&child.name[..child.units], old) {
                    continue;
                }
                let units = name.len() + child.units - old.len();
                let mut moved = [0; 1024];
                // A refused rename leaves the staged bank unused; the next
                // change copies the active root again.
                if units > moved.len() {
                    return Err(Error::Range);
                }
                moved[..name.len()].copy_from_slice(name);
                moved[name.len()..units].copy_from_slice(&child.name[old.len()..child.units]);
                if !valid_name(&moved[..units]) {
                    return Err(Error::Range);
                }
                child.name = moved;
                child.units = units;
                put_record(&mut self.roots[next], i, &child);
            }
        }
        rec.name.fill(0);
        rec.name[..name.len()].copy_from_slice(name);
        rec.units = name.len();
        rec.basic = basic;
        put_record(&mut self.roots[next], slot, &rec);
        self.commit(next)
    }
    pub fn replace_file(
        &mut self,
        source: u64,
        destination: u64,
        backup: Option<&[u16]>,
        old_backup: Option<u64>,
    ) -> Result<Basic, Error> {
        if source == destination {
            return Err(Error::Range);
        }
        let src_slot = self.slot(source)?;
        let dst_slot = self.slot(destination)?;
        let mut src = self.entry(src_slot)?.unwrap();
        let mut dst = self.entry(dst_slot)?.unwrap();
        if src.kind != Kind::File || dst.kind != Kind::File {
            return Err(Error::Range);
        }
        let backup_slot = old_backup.map(|id| self.slot(id)).transpose()?;
        if let Some(name) = backup {
            if !valid_name(name)
                || equal(name, &src.name[..src.units])
                || equal(name, &dst.name[..dst.units])
            {
                return Err(Error::Range);
            }
            for i in 0..self.layout.files {
                if let Some(other) = self.entry(i)? {
                    if equal(name, &other.name[..other.units]) && Some(other.id) != old_backup {
                        return Err(Error::Duplicate);
                    }
                }
            }
            if let Some(slot) = backup_slot {
                let old = self.entry(slot)?.unwrap();
                if old.kind != Kind::File || !equal(name, &old.name[..old.units]) {
                    return Err(Error::Range);
                }
            }
        } else if old_backup.is_some() {
            return Err(Error::Range);
        }
        let next = self.stage()?;
        src.name.copy_from_slice(&dst.name);
        src.units = dst.units;
        src.basic.times[0] = dst.basic.times[0];
        if let Some(slot) = backup_slot {
            self.roots[next][64 + slot * RECORD_BYTES..64 + (slot + 1) * RECORD_BYTES].fill(0);
        }
        if let Some(name) = backup {
            dst.name.fill(0);
            dst.name[..name.len()].copy_from_slice(name);
            dst.units = name.len();
            put_record(&mut self.roots[next], dst_slot, &dst);
        } else {
            self.roots[next][64 + dst_slot * RECORD_BYTES..64 + (dst_slot + 1) * RECORD_BYTES]
                .fill(0);
        }
        let basic = src.basic;
        put_record(&mut self.roots[next], src_slot, &src);
        self.commit(next)?;
        Ok(basic)
    }
    pub fn remove(&mut self, id: u64) -> Result<(), Error> {
        let slot = self.slot(id)?;
        let next = self.stage()?;
        self.roots[next][64 + slot * RECORD_BYTES..64 + (slot + 1) * RECORD_BYTES].fill(0);
        self.commit(next)
    }
    pub fn flush(&mut self) -> Result<(), Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        self.device.flush()
    }
    pub fn into_device(self) -> D {
        self.device
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const SMALL: Layout = LAYOUTS[0];
    const INSTALL: Layout = LAYOUTS[1];
    const LARGE: Layout = LAYOUTS[2];
    const ROOT_BYTES: usize = SMALL.root_bytes();

    #[test]
    fn page_checksums_match_bitwise_crc_across_stream_boundaries() {
        assert_eq!(checksum(b"123456789"), 0xcbf43926);
        let data: [u8; 4099] = core::array::from_fn(|i| (i ^ (i >> 3)) as u8);
        let mut reference = u32::MAX;
        for (i, &byte) in data.iter().enumerate() {
            reference ^= u32::from(byte);
            for _ in 0..8 {
                reference = (reference >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(reference & 1));
            }
            if i < 10 || i >= 4095 {
                for split in 0..=(i + 1).min(7) {
                    let part = update(u32::MAX, &data[..split]);
                    assert_eq!(update(part, &data[split..=i]), reference);
                }
            }
        }
    }

    extern crate std;
    use std::{boxed::Box, collections::BTreeMap};
    #[derive(Default)]
    struct Disk {
        sectors: u64,
        stable: BTreeMap<u64, [u8; SECTOR]>,
        pending: BTreeMap<u64, [u8; SECTOR]>,
        writes: usize,
        fail: Option<usize>,
        flushes: usize,
        fail_flush: Option<usize>,
    }
    impl Disk {
        fn empty() -> Self {
            Self::with_layout(SMALL)
        }
        fn with_layout(layout: Layout) -> Self {
            let mut disk = Self { sectors: layout.sectors(), ..Self::default() };
            let bytes = layout.root_bytes();
            let mut root = std::vec![0; bytes];
            root[..8].copy_from_slice(MAGIC);
            root[8..12].copy_from_slice(&1u32.to_le_bytes());
            root[12..16].copy_from_slice(&(layout.files as u32).to_le_bytes());
            root[16..24].copy_from_slice(&1u64.to_le_bytes());
            root[24..32].copy_from_slice(&FIRST_ID.to_le_bytes());
            root[32..40].copy_from_slice(&disk.sectors.to_le_bytes());
            root[40..48].copy_from_slice(&(layout.file_bytes as u64).to_le_bytes());
            root[48..52].copy_from_slice(&(RECORD_BYTES as u32).to_le_bytes());
            let crc = checksum(&root[..bytes - 4]);
            root[bytes - 4..].copy_from_slice(&crc.to_le_bytes());
            for (i, chunk) in root.chunks_exact(SECTOR).enumerate() {
                disk.stable.insert(i as u64, chunk.try_into().unwrap());
            }
            disk
        }
        fn power_loss(mut self, persist_pending: bool) -> Self {
            if persist_pending {
                self.stable.append(&mut self.pending);
            } else {
                self.pending.clear();
            }
            self.fail = None;
            self.fail_flush = None;
            self
        }
    }
    impl Block for Disk {
        fn sectors(&self) -> u64 {
            self.sectors
        }
        fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            *out = self
                .pending
                .get(&sector)
                .or_else(|| self.stable.get(&sector))
                .copied()
                .unwrap_or([0; SECTOR]);
            Ok(())
        }
        fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
            if sector < 256 && self.pending.range(256..).next().is_some() {
                return Err(Error::Device);
            }
            if self.fail == Some(self.writes) {
                return Err(Error::Device);
            }
            self.writes += 1;
            self.pending.insert(sector, *input);
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
            let current = self.flushes;
            self.flushes += 1;
            if self.fail_flush == Some(current) {
                return Err(Error::Device);
            }
            self.stable.append(&mut self.pending);
            Ok(())
        }
    }
    const PATH: [u16; 20] = deados_abi::ascii_wide("\\Device\\BootVolume\\a");
    fn basic() -> Basic {
        Basic {
            times: [1, 2, 3, 4],
            attributes: 32,
        }
    }
    fn large_roots() -> Box<[[u8; MAX_ROOT_BYTES]; 2]> {
        std::vec![[0; MAX_ROOT_BYTES]; 2].try_into().unwrap()
    }
    #[test]
    fn device_length_alone_selects_a_layout() {
        for (layout, sectors) in LAYOUTS.into_iter().zip([65_792, 123_136, 1_313_536, 20_976_896]) {
            assert_eq!(geometry(sectors), Some(layout));
            assert_eq!(geometry(sectors - 1), None);
            assert_eq!(geometry(sectors + 1), None);
        }
        assert_eq!(LARGEST.root_bytes(), 1_376_256);
        // A root copied from another layout does not match its device.
        let mut roots = large_roots();
        for layout in LAYOUTS {
            for other in LAYOUTS {
                let mut disk = Disk::with_layout(other);
                disk.sectors = layout.sectors();
                let mounted = Store::mount(disk, &mut roots);
                if layout == other {
                    assert_eq!(mounted.unwrap().file_limit(), layout.file_bytes);
                } else {
                    assert!(matches!(mounted, Err(Error::Corrupt)));
                }
            }
        }
    }

    #[test]
    fn quick_format_mounts_an_empty_volume_of_every_layout() {
        let mut roots = large_roots();
        for layout in LAYOUTS {
            let format = EmptyRoots::new(layout);
            let mut disk = Disk { sectors: layout.sectors(), ..Disk::default() };
            for at in (0..format.bytes()).step_by(EmptyRoots::PIECE) {
                disk.write_sectors((at / SECTOR) as u64, &format.piece(at)).unwrap();
            }
            disk.flush().unwrap();
            assert_eq!(disk.stable, {
                let mut expected = Disk::with_layout(layout).stable;
                let root = expected.len() as u64;
                expected.extend((root..2 * root).map(|sector| (sector, [0; SECTOR])));
                expected
            });
            let store = Store::mount(disk, &mut roots).unwrap();
            assert_eq!(store.free_slots(), Ok(layout.files));
        }
    }

    #[test]
    fn enlarged_volume_recovers_the_last_slot() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut store = Store::mount(Disk::with_layout(INSTALL), &mut roots).unwrap();
        let mut path = PATH;
        for i in 0..INSTALL.files {
            *path.last_mut().unwrap() = u16::from(b"0123456789bcdefghijklmnopqrstu"[i]);
            store.create(&path, Kind::File, basic()).unwrap();
        }
        assert_eq!(store.free_slots(), Ok(0));
        assert_eq!(store.create(&PATH, Kind::File, basic()), Err(Error::Full));
        let disk = store.device.power_loss(false);
        let mut store = Store::mount(disk, &mut roots).unwrap();
        let last = store.entry(INSTALL.files - 1).unwrap().unwrap();
        assert_eq!(&last.name[..last.units], &path);
        store.remove(last.id).unwrap();
        assert_eq!(store.free_slots(), Ok(1));
    }

    #[test]
    fn large_volumes_round_trip_the_last_extent_and_recover_the_older_root() {
        let mut small = Box::new([[0; ROOT_BYTES]; 2]);
        let mut roots = large_roots();
        for layout in [LARGE, LARGEST] {
            assert!(matches!(
                Store::mount(Disk::with_layout(layout), &mut small),
                Err(Error::Range)
            ));
            let mut store = Store::mount(Disk::with_layout(layout), &mut roots).unwrap();
            let id = store.create(&PATH, Kind::File, basic()).unwrap();
            // A sparse directory exercises the final record without filling
            // every other one first.
            let next = store.stage().unwrap();
            let at = 64 + (layout.files - 1) * RECORD_BYTES;
            store.roots[next].copy_within(64..64 + RECORD_BYTES, at);
            store.roots[next][64..64 + RECORD_BYTES].fill(0);
            store.commit(next).unwrap();
            store.replace_data(id, b"older", basic()).unwrap();
            store.replace_data(id, b"old", basic()).unwrap();
            let mut contents = std::vec![0xab; layout.file_bytes + 1];
            assert_eq!(store.replace_data(id, &contents, basic()), Err(Error::Full));
            contents.pop();
            store.replace_data(id, &contents, basic()).unwrap();
            // The second extent of the last record ends the volume.
            let last = store.device.stable.last_key_value().unwrap();
            assert_eq!(last, (&(layout.sectors() - 1), &[0xab; SECTOR]));
            let disk = store.into_device().power_loss(false);
            let mut store = Store::mount(disk, &mut roots).unwrap();
            assert_eq!(store.free_slots(), Ok(layout.files - 1));
            let mut read = std::vec![0; layout.file_bytes];
            assert_eq!(store.load(id, &mut read), Ok(layout.file_bytes));
            assert!(read == contents);
            let bank = store.active;
            let mut disk = store.into_device();
            let sector = ((bank + 1) * layout.root_bytes() / SECTOR - 1) as u64;
            disk.stable.get_mut(&sector).unwrap()[SECTOR - 1] ^= 1;
            let mut store = Store::mount(disk, &mut roots).unwrap();
            assert_eq!(store.load(id, &mut read), Ok(3));
            assert_eq!(&read[..3], b"old");
        }
    }

    #[test]
    fn appends_and_edits_write_only_pages_that_the_shadow_extent_lacks() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let id = fs.create(&PATH, Kind::File, basic()).unwrap();
        let mut contents = std::vec::Vec::new();
        let mut written = std::vec::Vec::new();
        for step in 0..40u8 {
            contents.extend_from_slice(&[step + 1; 5000]);
            if step == 30 {
                contents[WINDOW + 3] ^= 0xff;
            }
            let before = fs.device.writes;
            fs.replace_data(id, &contents, basic()).unwrap();
            written.push(fs.device.writes - before);
            let mut read = std::vec![0; contents.len()];
            assert_eq!(fs.load(id, &mut read), Ok(contents.len()));
            assert!(read == contents);
        }
        // The last two appends, rounded out to pages, and the root.
        let page = STREAM_PAGE / SECTOR;
        assert!(written.iter().all(|&writes| writes <= 5 * page + 4));
        // Every page is still checked against the root after a restart.
        let disk = fs.into_device().power_loss(false);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        let mut read = std::vec![0; contents.len()];
        assert_eq!(fs.load(id, &mut read), Ok(contents.len()));
        assert!(read == contents);
    }

    #[test]
    fn roots_with_repeated_names_or_identities_are_refused() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        for (name, same_id, valid) in [("A", false, false), ("b", true, false), ("b", false, true)] {
            let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
            fs.create(&PATH, Kind::File, basic()).unwrap();
            let mut other = PATH;
            *other.last_mut().unwrap() = b'c'.into();
            fs.create(&other, Kind::File, basic()).unwrap();
            for _ in 0..2 {
                let next = fs.stage().unwrap();
                let mut second = fs.entry(1).unwrap().unwrap();
                second.name[PATH.len() - 1] = name.as_bytes()[0].into();
                if same_id {
                    second.id = fs.entry(0).unwrap().unwrap().id;
                }
                put_record(&mut fs.roots[next], 1, &second);
                fs.commit(next).unwrap();
            }
            let mounted = Store::mount(fs.into_device(), &mut roots);
            assert_eq!(mounted.is_ok(), valid);
            assert!(valid || matches!(mounted, Err(Error::Corrupt)));
        }
    }

    #[test]
    fn data_retained_by_both_roots_is_checked_and_checked_again_when_loaded() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let id = fs.create(&PATH, Kind::File, basic()).unwrap();
        fs.replace_data(id, &[7; WINDOW + 5], basic()).unwrap();
        fs.set_basic(id, basic()).unwrap();
        let bank = fs.entry(0).unwrap().unwrap().bank;
        let sector = SMALL.data_sector(0, bank) + (WINDOW / SECTOR) as u64;
        let disk = fs.into_device().power_loss(false);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        assert_eq!(
            fs.load_with(id, |_, read| read(SECTOR, &mut [0; SECTOR])),
            Err(Error::Range)
        );
        fs.device.stable.get_mut(&sector).unwrap()[4] ^= 1;
        assert_eq!(fs.load(id, &mut [0; WINDOW + 5]), Err(Error::Corrupt));
        assert!(matches!(
            Store::mount(fs.into_device(), &mut roots),
            Err(Error::Corrupt)
        ));
    }

    #[test]
    fn root_writes_cover_both_generations_after_an_abandoned_edit() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut disk = Disk::empty();
        // Even a corrupt, unused sector of the inactive bank needs repair.
        disk.stable.insert(150, [0xff; SECTOR]);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        let a = fs.create(&PATH, Kind::File, basic()).unwrap();
        assert_eq!(fs.device.writes, 3); // header + first record, repair, CRC
        let mut name = PATH;
        *name.last_mut().unwrap() = b'b' as u16;
        let b = fs.create(&name, Kind::File, basic()).unwrap();
        assert_eq!(fs.device.writes, 6);
        // Staging copies b into RAM but hasn't updated its on-disk bank yet.
        let _ = fs.stage().unwrap();
        let mut changed = basic();
        changed.times[1] += 1;
        fs.set_basic(a, changed).unwrap();
        assert_eq!(fs.device.writes, 9);
        assert_eq!(fs.device.flushes, 3);
        let disk = fs.into_device().power_loss(false);
        let fs = Store::mount(disk, &mut roots).unwrap();
        assert_eq!(fs.entry(0).unwrap().unwrap().basic, changed);
        assert_eq!(fs.entry(1).unwrap().unwrap().id, b);
    }

    #[test]
    fn available_slots_follow_creation_and_deletion() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut store = Store::mount(Disk::empty(), &mut roots).unwrap();
        assert_eq!(store.free_slots(), Ok(SMALL.files));
        let id = store.create(&PATH, Kind::File, basic()).unwrap();
        assert_eq!(store.free_slots(), Ok(SMALL.files - 1));
        store.remove(id).unwrap();
        assert_eq!(store.free_slots(), Ok(SMALL.files));
    }
    #[test]
    fn streamed_candidate_refusal_leaves_old_root_and_retry_commits_ranges() {
        use crate::io::storage::test_source::Patch;
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let id = fs.create(&PATH, Kind::File, basic()).unwrap();
        let old = [0x39; 8195];
        fs.replace_data(id, &old, basic()).unwrap();
        let mut source = Patch::new(old.len(), 12295, 4093, b"new bytes");
        source.fail_at = Some(4096);
        assert_eq!(
            fs.replace_from(id, 12295, basic(), &mut source),
            Err(Error::Device)
        );
        let mut read = [0; 12295];
        assert_eq!(fs.load(id, &mut read), Ok(old.len()));
        assert_eq!(&read[..old.len()], &old);
        let disk = fs.into_device().power_loss(true);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        assert_eq!(fs.load(id, &mut read), Ok(old.len()));
        let mut source = Patch::new(old.len(), 12295, 4093, b"new bytes");
        fs.replace_from(id, read.len(), basic(), &mut source)
            .unwrap();
        assert_eq!(source.calls, 4);
        let disk = fs.into_device().power_loss(false);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        let mut expected = [0; 12295];
        expected[..old.len()].copy_from_slice(&old);
        expected[4093..4102].copy_from_slice(b"new bytes");
        assert_eq!(fs.load(id, &mut read), Ok(read.len()));
        assert_eq!(read, expected);
    }
    #[test]
    fn directory_rename_publishes_all_descendants_and_keeps_file_metadata() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let dir = fs.create(&PATH, Kind::Directory, basic()).unwrap();
        let child = deados_abi::ascii_wide::<22>("\\Device\\BootVolume\\A\\x");
        let sibling = deados_abi::ascii_wide::<21>("\\Device\\BootVolume\\ab");
        let file = fs.create(&child, Kind::File, basic()).unwrap();
        fs.create(&sibling, Kind::File, basic()).unwrap();
        fs.replace_data(file, b"bytes", basic()).unwrap();
        let updated = Basic {
            times: [12; 4],
            attributes: 3,
        };
        fs.set_basic(file, updated).unwrap();
        assert_eq!(fs.set_basic(dir, updated), Err(Error::Range));

        let renamed = deados_abi::ascii_wide::<23>("\\Device\\BootVolume\\long");
        let moved = deados_abi::ascii_wide::<25>("\\Device\\BootVolume\\long\\x");
        // Fail the checksum sector after both renamed records.
        fs.device.fail = Some(fs.device.writes + 2);
        assert_eq!(fs.rename(dir, &renamed), Err(Error::Device));
        let disk = fs.into_device().power_loss(true);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        assert_eq!(&fs.entry(0).unwrap().unwrap().name[..20], &PATH);
        assert_eq!(&fs.entry(1).unwrap().unwrap().name[..22], &child);
        fs.rename(dir, &renamed).unwrap();
        let disk = fs.into_device().power_loss(false);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        assert_eq!(&fs.entry(0).unwrap().unwrap().name[..23], &renamed);
        let record = fs.entry(1).unwrap().unwrap();
        assert_eq!(&record.name[..record.units], &moved);
        assert_eq!(record.basic, updated);
        assert_eq!(&fs.entry(2).unwrap().unwrap().name[..21], &sibling);
        let mut data = [0; 5];
        assert_eq!(fs.load(file, &mut data), Ok(5));
        assert_eq!(&data, b"bytes");
    }
    #[test]
    fn committed_names_data_and_removal_survive_new_mounts() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let id = fs.create(&PATH, Kind::File, basic()).unwrap();
        let bytes = [73; 1537];
        fs.replace_data(id, &bytes, basic()).unwrap();
        let disk = fs.into_device().power_loss(false);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        let mut out = [0; 1537];
        assert_eq!(fs.load(id, &mut out), Ok(bytes.len()));
        assert_eq!(out, bytes);
        let renamed = deados_abi::ascii_wide::<20>("\\Device\\BootVolume\\b");
        fs.rename(id, &renamed).unwrap();
        let disk = fs.into_device().power_loss(false);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        assert_eq!(&fs.entry(0).unwrap().unwrap().name[..20], &renamed);
        fs.remove(id).unwrap();
        let disk = fs.into_device().power_loss(false);
        let fs = Store::mount(disk, &mut roots).unwrap();
        assert!(fs.entry(0).unwrap().is_none());
    }
    #[test]
    fn range_reads_follow_current_bank_and_clip_at_eof() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let id = fs.create(&PATH, Kind::File, basic()).unwrap();
        let data: [u8; 8195] = core::array::from_fn(|i| (i % 251) as u8);
        fs.replace_data(id, &data, basic()).unwrap();
        let mut out = [0xa5; 4096];
        assert_eq!(fs.read_at(id, 511, &mut out), Ok(4096));
        assert_eq!(&out, &data[511..4607]);
        let mut changed = data;
        changed[4096] = 0xee;
        changed[8194] = 0x73;
        fs.replace_data(id, &changed, basic()).unwrap();
        assert_eq!(fs.read_at(id, 4096, &mut out), Ok(4096));
        assert_eq!(&out, &changed[4096..8192]);
        out.fill(0xa5);
        assert_eq!(fs.read_at(id, 8192, &mut out), Ok(3));
        assert_eq!(&out[..3], &changed[8192..]);
        assert!(out[3..].iter().all(|&b| b == 0xa5));
        assert_eq!(fs.read_at(id, usize::MAX, &mut out), Ok(0));
        fs.poisoned = true;
        assert_eq!(fs.read_at(id, 0, &mut out), Err(Error::Poisoned));
    }
    #[test]
    fn torn_root_refuses_more_writes_and_recovers_the_previous_committed_file() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let id = fs.create(&PATH, Kind::File, basic()).unwrap();
        fs.replace_data(id, b"old", basic()).unwrap();
        // One data sector and the root header precede the checksum.
        fs.device.fail = Some(fs.device.writes + 2);
        assert_eq!(
            fs.replace_data(id, b"new data", basic()),
            Err(Error::Device)
        );
        assert_eq!(fs.rename(id, &PATH), Err(Error::Poisoned));
        let disk = fs.into_device().power_loss(true);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        let mut bytes = [0; 8];
        assert_eq!(fs.load(id, &mut bytes), Ok(3));
        assert_eq!(&bytes[..3], b"old");
    }
    #[test]
    fn checked_extent_recovery_does_not_reset_corrupt_media_to_an_empty_volume() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let id = fs.create(&PATH, Kind::File, basic()).unwrap();
        fs.replace_data(id, b"first", basic()).unwrap();
        fs.replace_data(id, b"second", basic()).unwrap();
        let rec = fs.entry(0).unwrap().unwrap();
        let mut disk = fs.into_device();
        disk.stable.get_mut(&SMALL.data_sector(0, rec.bank)).unwrap()[0] ^= 1;
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        let mut bytes = [0; 8];
        assert_eq!(fs.load(id, &mut bytes), Ok(5));
        assert_eq!(&bytes[..5], b"first");
        let mut disk = fs.into_device();
        disk.stable.get_mut(&0).unwrap()[0] = 0;
        disk.stable.get_mut(&128).unwrap()[0] = 0;
        assert!(matches!(
            Store::mount(disk, &mut roots),
            Err(Error::Corrupt)
        ));
    }
    #[test]
    fn failed_flushes_refuse_mutation_until_the_indeterminate_commit_is_remounted() {
        for fail_root_flush in [false, true] {
            let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
            let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
            let id = fs.create(&PATH, Kind::File, basic()).unwrap();
            fs.replace_data(id, b"old", basic()).unwrap();
            fs.device.fail_flush = Some(fs.device.flushes + usize::from(fail_root_flush));
            assert_eq!(fs.replace_data(id, b"new", basic()), Err(Error::Device));
            assert_eq!(fs.flush(), Err(Error::Poisoned));
            let disk = fs.into_device().power_loss(true);
            let mut fs = Store::mount(disk, &mut roots).unwrap();
            let mut bytes = [0; 3];
            assert_eq!(fs.load(id, &mut bytes), Ok(3));
            assert_eq!(&bytes, if fail_root_flush { b"new" } else { b"old" });
        }
    }
    #[test]
    fn replacement_and_backup_names_publish_together_and_preserve_file_identity_and_creation() {
        let destination = PATH;
        let source = deados_abi::ascii_wide::<20>("\\Device\\BootVolume\\b");
        let backup = deados_abi::ascii_wide::<20>("\\Device\\BootVolume\\c");
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let old = fs.create(&destination, Kind::File, basic()).unwrap();
        fs.replace_data(old, b"old", basic()).unwrap();
        let next_basic = Basic {
            times: [10, 20, 30, 40],
            attributes: 32,
        };
        let new = fs.create(&source, Kind::File, next_basic).unwrap();
        fs.replace_data(new, b"new", next_basic).unwrap();
        let obsolete = fs.create(&backup, Kind::File, basic()).unwrap();
        fs.device.fail = Some(fs.device.writes + 2);
        assert_eq!(
            fs.replace_file(new, old, Some(&backup), Some(obsolete)),
            Err(Error::Device)
        );
        let disk = fs.into_device().power_loss(true);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        assert_eq!(
            &fs.entry(fs.slot(old).unwrap()).unwrap().unwrap().name[..20],
            &destination
        );
        let basic = fs
            .replace_file(new, old, Some(&backup), Some(obsolete))
            .unwrap();
        assert_eq!(basic.times, [1, 20, 30, 40]);
        let disk = fs.into_device().power_loss(false);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        assert_eq!(
            &fs.entry(fs.slot(new).unwrap()).unwrap().unwrap().name[..20],
            &destination
        );
        assert_eq!(
            &fs.entry(fs.slot(old).unwrap()).unwrap().unwrap().name[..20],
            &backup
        );
        assert_eq!(fs.slot(obsolete), Err(Error::Missing));
        let mut bytes = [0; 3];
        fs.load(new, &mut bytes).unwrap();
        assert_eq!(&bytes, b"new");
        fs.load(old, &mut bytes).unwrap();
        assert_eq!(&bytes, b"old");
    }
    #[test]
    fn supersede_replaces_identity_and_eof_in_one_recoverable_root() {
        let mut roots = Box::new([[0; ROOT_BYTES]; 2]);
        let mut fs = Store::mount(Disk::empty(), &mut roots).unwrap();
        let old = fs.create(&PATH, Kind::File, basic()).unwrap();
        fs.replace_data(old, b"before", basic()).unwrap();
        let metadata = Basic {
            times: [4, 3, 2, 1],
            attributes: 2,
        };
        let new = fs.supersede(old, metadata).unwrap();
        assert_ne!(old, new);
        let disk = fs.into_device().power_loss(false);
        let mut fs = Store::mount(disk, &mut roots).unwrap();
        assert_eq!(fs.slot(old), Err(Error::Missing));
        let record = fs.entry(fs.slot(new).unwrap()).unwrap().unwrap();
        assert_eq!(record.length, 0);
        assert_eq!(record.basic, metadata);
        assert_eq!(fs.load(new, &mut []), Ok(0));
    }
}
