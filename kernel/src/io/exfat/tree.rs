//! exFAT directory-tree and stream owner. It is read-only unless mounted
//! with a writer (see `write`). Unlike the writable root profile, directory
//! allocations and file data may be FAT-linked. Never consult FAT entries
//! for a NoFatChain stream; its bitmap owns the extent.
mod write;
use super::super::{
    foreign::{self, Entry, ID_BASE, Layout, LookupError, MOUNT_PREFIX, lookup_path},
    storage::{self, Block, Error, SECTOR, read_bytes},
};
use super::{DIR_ENTRY, Geometry, Parsed, bit, d, hash, parse_file, q, set_bit, verify_upcase, w};

const DIRECTORY_BYTES: usize = 128 * 1024;
const DIRECTORY_CHAIN: usize = DIRECTORY_BYTES / SECTOR;
// Room for 8192 runs of one file stream.
const FILE_CHAIN: usize = foreign::CAPACITY / SECTOR;

const DIRECTORY_SLOTS: usize = DIRECTORY_BYTES / DIR_ENTRY;
const DEPTH: usize = 64;

/// Root streams have no Stream Extension. Their descriptor has the root
/// cluster and a zero length, distinct from an empty child (cluster zero).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Directory {
    first: u32,
    length: usize,
    contiguous: bool,
}
impl Directory {
    fn root(g: Geometry) -> Self {
        Self {
            first: g.root,
            length: 0,
            contiguous: false,
        }
    }
    fn child(parsed: Parsed) -> Option<Self> {
        (parsed.file.entry.basic.attributes & 16 != 0).then_some(Self {
            first: parsed.file.cluster,
            length: parsed.file.entry.length,
            contiguous: parsed.contiguous,
        })
    }
    fn is_root(self, g: Geometry) -> bool {
        self == Self::root(g)
    }
    /// Pack the parent descriptor and entry slot into the 48-bit foreign
    /// identity payload. Larger clusters need fewer directory-length bits.
    fn id(self, g: Geometry, letter: u16, slot: usize) -> u64 {
        let length_bits = directory_length_bits(g);
        ID_BASE
            | (u64::from(letter) << 48)
            | (u64::from(self.first) << (13 + length_bits))
            | ((self.contiguous as u64) << (12 + length_bits))
            | ((self.length.div_ceil(g.bytes()) as u64) << 12)
            | slot as u64
    }
    fn from_id(g: Geometry, letter: u16, id: u64) -> Result<(Self, usize), Error> {
        if id >> 48 != (ID_BASE | (u64::from(letter) << 48)) >> 48 {
            return Err(Error::Missing);
        }
        let payload = id & ((1u64 << 48) - 1);
        let slot = (payload & 0xfff) as usize;
        if slot + 3 > DIRECTORY_SLOTS {
            return Err(Error::Missing);
        }
        let length_bits = directory_length_bits(g);
        let directory = Self {
            first: u32::try_from(payload >> (13 + length_bits)).map_err(|_| Error::Missing)?,
            length: (((payload >> 12) & ((1 << length_bits) - 1)) as usize) * g.bytes(),
            contiguous: payload & (1 << (12 + length_bits)) != 0,
        };
        if !directory.is_root(g)
            && (directory.length == 0
                || directory.length > DIRECTORY_BYTES
                || directory.first == g.root
                || g.lba(directory.first).is_err())
        {
            // Empty directories have no children and thus no child IDs.
            return Err(Error::Missing);
        }
        Ok((directory, slot))
    }
}

fn directory_length_bits(g: Geometry) -> u32 {
    (DIRECTORY_BYTES / g.bytes()).ilog2() + 1
}

pub(super) fn claim_size(g: Geometry) -> Result<usize, Error> {
    let bytes = (g.count as usize).div_ceil(8);
    let parent_bits = 48 - 13 - directory_length_bits(g);
    if bytes > foreign::MAX_VALIDATION_BITMAP || u64::from(g.count) + 1 >= 1u64 << parent_bits {
        return Err(Error::Unsupported);
    }
    Ok(bytes)
}

/// One immutable directory cache and one file-chain working set per
/// mounted volume, independent of the number of directories or files.
pub struct ExfatReadStorage {
    directory: [u8; DIRECTORY_BYTES],
    directory_key: Option<Directory>,
    directory_length: usize,
    /// Clusters of the cached directory, for writing its entries back.
    directory_chain: [u32; DIRECTORY_CHAIN],
    /// The keyed file's chain as runs (see `storage::push_run`).
    chain: [u32; FILE_CHAIN],
    runs: usize,
    key: Option<u64>,
}
impl ExfatReadStorage {
    pub const fn new() -> Self {
        Self {
            directory: [0; DIRECTORY_BYTES],
            directory_key: None,
            directory_length: 0,
            directory_chain: [0; DIRECTORY_CHAIN],
            chain: [0; FILE_CHAIN],
            runs: 0,
            key: None,
        }
    }
}

pub struct TreeExfat<'a, D> {
    free: u32,
    device: D,
    pub layout: Layout,
    geometry: Geometry,
    storage: &'a mut ExfatReadStorage,
    count: usize,
    letter: u16,
    enumeration: Option<(Option<u64>, Directory)>,
    /// First cluster of the FAT-linked allocation bitmap stream.
    bitmap: u32,
    writer: Option<write::Writer<'a>>,
}

// DataLength describes the complete allocation. FAT-linked streams must
// end at exactly the expected cluster, even if only a prefix is initialized.
fn walk_known(
    device: &mut impl Block,
    g: Geometry,
    first: u32,
    length: usize,
    contiguous: bool,
    mut visit: impl FnMut(u32) -> Result<(), Error>,
) -> Result<(), Error> {
    let count = length.div_ceil(g.bytes());
    if count == 0 {
        return if first == 0 {
            Ok(())
        } else {
            Err(Error::Corrupt)
        };
    }
    if count > g.count as usize {
        return Err(Error::Corrupt);
    }
    let mut current = first;
    for i in 0..count {
        g.lba(current)?;
        visit(current)?;
        if contiguous {
            if i + 1 < count {
                current = current.checked_add(1).ok_or(Error::Corrupt)?;
            }
        } else {
            let next = g.chain(device, current)?;
            if (next == u32::MAX) != (i + 1 == count) {
                return Err(Error::Corrupt);
            }
            current = next;
        }
    }
    Ok(())
}
// The root has no Stream Extension. Its FAT chain determines the size.
fn root_chain(
    device: &mut impl Block,
    g: Geometry,
    output: &mut [u32; DIRECTORY_CHAIN],
) -> Result<usize, Error> {
    let mut current = g.root;
    for i in 0..DIRECTORY_BYTES / g.bytes() {
        g.lba(current)?;
        if output[..i].contains(&current) {
            return Err(Error::Corrupt);
        }
        output[i] = current;
        let next = g.chain(device, current)?;
        if next == u32::MAX {
            return Ok(i + 1);
        }
        current = next;
    }
    Err(Error::Unsupported)
}
fn claim(g: Geometry, owned: &mut [u8], cluster: u32) -> Result<(), Error> {
    g.lba(cluster)?;
    if bit(owned, cluster) {
        return Err(Error::Corrupt);
    }
    set_bit(owned, cluster, true);
    Ok(())
}

// The bitmap is a FAT-linked system stream, not a resident cluster.
// Compare every valid bit, including the unused tail of the last sector.
fn verify_bitmap(
    device: &mut impl Block,
    g: Geometry,
    mut cluster: u32,
    owned: &[u8],
) -> Result<(), Error> {
    let mut offset = 0;
    let mut orphan = false;
    let mut buffer = [0; 4096];
    while offset < owned.len() {
        let lba = g.lba(cluster)?;
        let take = (owned.len() - offset).min(g.bytes());
        for at in (0..take).step_by(buffer.len()) {
            let n = (take - at).min(buffer.len());
            read_bytes(device, lba * SECTOR as u64 + at as u64, &mut buffer[..n])?;
            for i in 0..n {
                let index = offset + at + i;
                let bits = (g.count as usize - index * 8).min(8);
                let mask = ((1u16 << bits) - 1) as u8;
                if owned[index] & !buffer[i] & mask != 0 {
                    return Err(Error::Corrupt);
                }
                orphan |= buffer[i] & !owned[index] & mask != 0;
            }
        }
        offset += take;
        cluster = g.chain(device, cluster)?;
        if (cluster == u32::MAX) != (offset == owned.len()) {
            return Err(Error::Corrupt);
        }
    }
    if orphan {
        Err(Error::Unsupported)
    } else {
        Ok(())
    }
}

// Read contiguous runs where possible, but never coalesce across a break
// in a FAT-linked chain or past the caller's initialized data range.
fn read_chain(
    device: &mut impl Block,
    g: Geometry,
    chain: &[u32],
    offset: usize,
    output: &mut [u8],
) -> Result<(), Error> {
    let bytes = g.bytes();
    if offset
        .checked_add(output.len())
        .is_none_or(|end| end > chain.len() * bytes)
    {
        return Err(Error::Range);
    }
    let mut done = 0;
    while done < output.len() {
        let position = offset + done;
        let index = position / bytes;
        let within = position % bytes;
        let mut take = (bytes - within).min(output.len() - done);
        let mut next = index + 1;
        while take < output.len() - done
            && next < chain.len()
            && chain[next - 1].checked_add(1) == Some(chain[next])
        {
            take += bytes.min(output.len() - done - take);
            next += 1;
        }
        read_bytes(
            device,
            g.lba(chain[index])? * SECTOR as u64 + within as u64,
            &mut output[done..done + take],
        )?;
        done += take;
    }
    Ok(())
}

struct SystemEntries {
    bitmap: Option<u32>,
    upcase: Option<(u32, u64, u32)>,
    label: Option<[u16; 32]>,
}
impl SystemEntries {
    const fn new() -> Self {
        Self {
            bitmap: None,
            upcase: None,
            label: None,
        }
    }
}
/// Consume file entry sets, skipping unused slots and root metadata.
/// A complete mount scan tracks the unique system records; runtime
/// scans resume only at previously validated entry-set boundaries.
struct Scan {
    cursor: usize,
    system: SystemEntries,
}
impl Scan {
    fn new(cursor: usize) -> Self {
        Self {
            cursor,
            system: SystemEntries::new(),
        }
    }
    fn next(
        &mut self,
        data: &[u8],
        g: Geometry,
        letter: u16,
        directory: Directory,
    ) -> Result<Option<Parsed>, Error> {
        let slots = data.len() / DIR_ENTRY;
        while self.cursor < slots {
            let i = self.cursor;
            let item = &data[i * DIR_ENTRY..(i + 1) * DIR_ENTRY];
            self.cursor += 1;
            match item[0] {
                0 => {
                    self.cursor = slots;
                    return Ok(None);
                }
                ty if ty & 128 == 0 => {}
                0x81 if directory.is_root(g) && self.system.bitmap.is_none() => {
                    if item[1] != 0 || q(item, 24) != u64::from(g.count).div_ceil(8) {
                        return Err(Error::Unsupported);
                    }
                    self.system.bitmap = Some(d(item, 20));
                }
                0x82 if directory.is_root(g) && self.system.upcase.is_none() => {
                    self.system.upcase = Some((d(item, 20), q(item, 24), d(item, 4)));
                }
                0x83 if directory.is_root(g) && self.system.label.is_none() => {
                    let n = usize::from(item[1]);
                    if n > 11 {
                        return Err(Error::Corrupt);
                    }
                    let mut label = [0; 32];
                    for (j, out) in label[..n].iter_mut().enumerate() {
                        let unit = w(item, 2 + j * 2);
                        if !(32..127).contains(&unit) {
                            return Err(Error::Unsupported);
                        }
                        *out = unit;
                    }
                    self.system.label = Some(label);
                }
                0x85 => {
                    let set_slots = usize::from(item[1]) + 1;
                    if !(3..=19).contains(&set_slots) || i + set_slots > slots {
                        return Err(Error::Corrupt);
                    }
                    let parsed = parse_file(
                        &data[i * DIR_ENTRY..(i + set_slots) * DIR_ENTRY],
                        g,
                        directory.id(g, letter, i),
                        i,
                        true,
                    )?;
                    if Directory::child(parsed).is_some_and(|child| child.length > DIRECTORY_BYTES)
                    {
                        return Err(Error::Unsupported);
                    }
                    self.cursor = i + set_slots;
                    return Ok(Some(parsed));
                }
                _ => return Err(Error::Unsupported),
            }
        }
        Ok(None)
    }
}

fn read_directory(
    device: &mut impl Block,
    g: Geometry,
    directory: Directory,
    data: &mut [u8; DIRECTORY_BYTES],
    chain: &mut [u32; DIRECTORY_CHAIN],
) -> Result<(usize, usize), Error> {
    let (size, clusters) = if directory.is_root(g) {
        let clusters = root_chain(device, g, chain)?;
        (clusters * g.bytes(), clusters)
    } else {
        if directory.length > DIRECTORY_BYTES {
            return Err(Error::Unsupported);
        }
        let mut n = 0;
        walk_known(
            device,
            g,
            directory.first,
            directory.length,
            directory.contiguous,
            |cluster| {
                *chain.get_mut(n).ok_or(Error::Full)? = cluster;
                n += 1;
                Ok(())
            },
        )?;
        (directory.length, n)
    };
    read_chain(device, g, &chain[..clusters], 0, &mut data[..size])?;
    Ok((size, clusters))
}

fn load_directory(
    device: &mut impl Block,
    g: Geometry,
    directory: Directory,
    storage: &mut ExfatReadStorage,
) -> Result<(), Error> {
    if storage.directory_key == Some(directory) {
        return Ok(());
    }
    storage.directory_key = None;
    let (size, _) = read_directory(
        device,
        g,
        directory,
        &mut storage.directory,
        &mut storage.directory_chain,
    )?;
    storage.directory_length = size;
    storage.directory_key = Some(directory);
    Ok(())
}

fn validate_directory(
    device: &mut impl Block,
    g: Geometry,
    directory: Directory,
    storage: &ExfatReadStorage,
    letter: u16,
    path_len: usize,
    owned: &mut [u8],
) -> Result<usize, Error> {
    // The published NameHash is only a mismatch filter. On collision,
    // reparse the exact prior entry set and compare the upcased names.
    let mut seen = [(0u16, 0u16); DIRECTORY_SLOTS / 3];
    let mut count = 0;
    let data = &storage.directory[..storage.directory_length];
    let mut scan = Scan::new(0);
    while let Some(parsed) = scan.next(data, g, letter, directory)? {
        let name = parsed.file.entry.name;
        if path_len + 1 + name.as_str().len() > 512 {
            return Err(Error::Unsupported);
        }
        let fingerprint = hash(name);
        for &(prior_hash, prior_slot) in &seen[..count] {
            if prior_hash == fingerprint {
                let prior = Scan::new(prior_slot as usize)
                    .next(data, g, letter, directory)?
                    .ok_or(Error::Corrupt)?;
                if prior
                    .file
                    .entry
                    .name
                    .as_str()
                    .eq_ignore_ascii_case(name.as_str())
                {
                    return Err(Error::Corrupt);
                }
            }
        }
        *seen.get_mut(count).ok_or(Error::Corrupt)? = (fingerprint, parsed.file.start as u16);
        count += 1;
        walk_known(
            device,
            g,
            parsed.file.cluster,
            parsed.file.entry.length,
            parsed.contiguous,
            |cluster| claim(g, owned, cluster),
        )?;
    }
    Ok(count)
}

#[derive(Clone, Copy)]
struct Frame {
    directory: Directory,
    path_len: usize,
    next: usize,
    entered: bool,
}
fn validate_tree(
    device: &mut impl Block,
    g: Geometry,
    storage: &mut ExfatReadStorage,
    letter: u16,
    owned: &mut [u8],
) -> Result<usize, Error> {
    let root = Directory::root(g);
    let mut stack = [Frame {
        directory: root,
        path_len: MOUNT_PREFIX.len() + 2,
        next: 0,
        entered: false,
    }; DEPTH];
    let mut depth = 1;
    let mut count = 0usize;
    while depth != 0 {
        let frame = &mut stack[depth - 1];
        load_directory(device, g, frame.directory, storage)?;
        if !frame.entered {
            count = count
                .checked_add(validate_directory(
                    device,
                    g,
                    frame.directory,
                    storage,
                    letter,
                    frame.path_len,
                    owned,
                )?)
                .ok_or(Error::Full)?;
            frame.entered = true;
        }
        let data = &storage.directory[..storage.directory_length];
        let Some(parsed) = Scan::new(frame.next).next(data, g, letter, frame.directory)? else {
            depth -= 1;
            continue;
        };
        frame.next = parsed.file.start + parsed.file.slots;
        if let Some(directory) = Directory::child(parsed) {
            if depth == DEPTH {
                return Err(Error::Unsupported);
            }
            let path_len = frame.path_len + 1 + parsed.file.entry.name.as_str().len();
            stack[depth] = Frame {
                directory,
                path_len,
                next: 0,
                entered: false,
            };
            depth += 1;
        }
    }
    Ok(count)
}

impl<'a, D: Block> TreeExfat<'a, D> {
    pub fn claim_bytes(device: &mut D, layout: Layout) -> Result<usize, Error> {
        claim_size(Geometry::admit(device, layout, true)?)
    }

    pub fn mount(
        mut device: D,
        layout: Layout,
        letter: u16,
        storage: &'a mut ExfatReadStorage,
        claims: &mut [u8],
    ) -> Result<Self, (D, Error)> {
        storage.directory_key = None;
        storage.key = None;
        let result = (|| {
            let g = Geometry::admit(&mut device, layout, true)?;
            let root = Directory::root(g);
            let (size, n) = read_directory(
                &mut device,
                g,
                root,
                &mut storage.directory,
                &mut storage.directory_chain,
            )?;
            let mut scan = Scan::new(0);
            while scan
                .next(&storage.directory[..size], g, letter, root)?
                .is_some()
            {}
            let system = scan.system;
            let bitmap = system.bitmap.ok_or(Error::Corrupt)?;
            // Prove ownership of every allocated stream before publishing.
            // The temporary claims bitmap is released by the mount caller.
            let owned = claims.get_mut(..claim_size(g)?).ok_or(Error::Full)?;
            owned.fill(0);
            let size_bytes = owned.len();
            let mut claim = |cluster| claim(g, owned, cluster);
            for &cluster in &storage.directory_chain[..n] {
                claim(cluster)?;
            }
            walk_known(&mut device, g, bitmap, size_bytes, false, &mut claim)?;
            verify_upcase(
                &mut device,
                g,
                system.upcase.ok_or(Error::Corrupt)?,
                &mut claim,
            )?;
            storage.directory_key = Some(root);
            storage.directory_length = size;
            let count = validate_tree(&mut device, g, storage, letter, owned)?;
            verify_bitmap(&mut device, g, bitmap, owned)?;
            Ok((g, count, system.label.unwrap_or([0; 32]), bitmap))
        })();
        match result {
            Ok((geometry, count, label, bitmap)) => Ok(Self {
                free: geometry.count - foreign::used_clusters(claims, geometry.count),
                device,
                layout: Layout { label, ..layout },
                geometry,
                storage,
                count,
                letter,
                enumeration: None,
                bitmap,
                writer: None,
            }),
            Err(error) => Err((device, error)),
        }
    }
    /// Entries carry location identities derived from the directory's
    /// descriptor when first seen; see `write::Writer::nominal`.
    fn next_in(&mut self, directory: Directory, cursor: usize) -> Result<Option<Parsed>, Error> {
        load_directory(&mut self.device, self.geometry, directory, self.storage)?;
        let nominal = self
            .writer
            .as_ref()
            .map_or(directory, |w| w.nominal(directory));
        Scan::new(cursor).next(
            &self.storage.directory[..self.storage.directory_length],
            self.geometry,
            self.letter,
            nominal,
        )
    }
    /// The entry at a location identity and its directory's descriptor.
    fn at_location(&mut self, location: u64) -> Result<(Parsed, Directory), Error> {
        let (nominal, slot) = Directory::from_id(self.geometry, self.letter, location)?;
        let directory = self.writer.as_ref().map_or(nominal, |w| w.actual(nominal));
        let parsed = self.next_in(directory, slot)?.ok_or(Error::Missing)?;
        if parsed.file.entry.id != location {
            return Err(Error::Missing);
        }
        Ok((parsed, directory))
    }
    fn by_id(&mut self, id: u64) -> Result<Parsed, Error> {
        let location = match &self.writer {
            Some(w) => w.location(id)?,
            None => id,
        };
        let (mut parsed, _) = self.at_location(location)?;
        parsed.file.entry.id = id;
        Ok(parsed)
    }
    /// The identity under which callers know the entry at `location`.
    fn stable(&mut self, location: u64) -> Result<u64, Error> {
        match &mut self.writer {
            Some(w) => w.stable(location),
            None => Ok(location),
        }
    }
    pub fn lookup(
        &mut self,
        path: &[u16],
        insensitive: bool,
        canonical: &mut [u16; 512],
    ) -> Result<(Entry, usize), LookupError> {
        lookup_path(
            self.letter,
            Directory::root(self.geometry),
            path,
            insensitive,
            canonical,
            foreign::Name::new,
            |directory, cursor| {
                let Some(p) = self.next_in(directory, cursor)? else {
                    return Ok(None);
                };
                let mut entry = p.file.entry;
                entry.id = self.stable(entry.id)?;
                Ok(Some((
                    entry,
                    p.file.start + p.file.slots,
                    Directory::child(p),
                )))
            },
        )
    }
    pub fn allocation(&self, entry: Entry) -> usize {
        if entry.basic.attributes & 16 != 0 {
            0
        } else {
            entry.length.div_ceil(self.geometry.bytes()) * self.geometry.bytes()
        }
    }
    pub fn directory_next(
        &mut self,
        id: Option<u64>,
        cursor: usize,
    ) -> Result<Option<(Entry, usize, u64)>, Error> {
        let directory = match self.enumeration {
            Some((key, directory))
                if key == id && self.storage.directory_key == Some(directory) =>
            {
                directory
            }
            _ => match id {
                None => Directory::root(self.geometry),
                Some(id) => Directory::child(self.by_id(id)?).ok_or(Error::Unsupported)?,
            },
        };
        let result = self.next_in(directory, cursor)?;
        self.enumeration = Some((id, directory));
        let Some(p) = result else {
            return Ok(None);
        };
        let mut entry = p.file.entry;
        entry.id = self.stable(entry.id)?;
        let allocation = self.allocation(entry);
        if Directory::child(p).is_some() {
            entry.length = 0;
        }
        Ok(Some((
            entry,
            p.file.start + p.file.slots,
            allocation as u64,
        )))
    }
    pub fn count(&self) -> usize {
        self.count
    }
    pub fn space(&self) -> (u32, u32, u32) {
        let free = self
            .writer
            .as_ref()
            .map_or(self.free, |w| w.free(self.geometry));
        (self.geometry.count, free, self.geometry.spc as u32)
    }
    pub fn healthy(&self) -> bool {
        self.writer.as_ref().is_none_or(|w| !w.poisoned)
    }
    pub fn into_device(self) -> D {
        self.device
    }
    pub fn with_reader<T>(
        &mut self,
        id: u64,
        action: impl FnOnce(
            usize,
            &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
        ) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let f = self.by_id(id)?;
        if Directory::child(f).is_some() {
            return Err(Error::Unsupported);
        }
        let length = f.file.entry.length;
        let g = self.geometry;
        if self.storage.key != Some(id) {
            self.storage.key = None;
            let (mut n, mut runs) = (0, 0);
            let chain = &mut self.storage.chain;
            walk_known(
                &mut self.device,
                g,
                f.file.cluster,
                length,
                f.contiguous,
                |cluster| {
                    storage::push_run(chain, &mut runs, n, cluster)?;
                    n += 1;
                    Ok(())
                },
            )?;
            self.storage.runs = runs;
            self.storage.key = Some(id);
        }
        let result = action(length, &mut |offset, output| {
            if offset
                .checked_add(output.len())
                .is_none_or(|end| end > length)
            {
                return Err(Error::Range);
            }
            let valid = f.valid.saturating_sub(offset).min(output.len());
            if valid != 0 {
                storage::read_runs(
                    &mut self.device,
                    &self.storage.chain[..2 * self.storage.runs],
                    g.bytes(),
                    |cluster| g.lba(cluster),
                    offset,
                    &mut output[..valid],
                )?;
            }
            // ValidDataLength prevents reading uninitialized disk contents.
            output[valid..].fill(0);
            Ok(())
        });
        if result.is_err() {
            self.storage.key = None;
        }
        result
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
    /// Make completed transactions durable and mark the volume clean.
    pub fn flush(&mut self) -> Result<(), Error> {
        match &self.writer {
            None => Ok(()),
            Some(_) => self.clean(),
        }
    }
}
