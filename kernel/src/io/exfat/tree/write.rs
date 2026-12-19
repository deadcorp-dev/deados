//! Writes to a mounted exFAT tree: files and directories can be created,
//! replaced, renamed, moved and removed. Each change runs in a transaction
//! that sets VolumeDirty first and clears it after the device flush. There
//! is no journal; an interrupted change leaves the volume marked dirty.
//! Microsoft exFAT specification sections 3.1.13, 6.4, 7.4, 7.6 and 7.7.
//!
//! Identities name an entry's location (parent descriptor and slot), which
//! changes when an entry moves or its directory grows. Callers keep the
//! identity they were given: `grown` maps a directory's first descriptor to
//! its current one, and `moved` maps the identity of a moved entry to its
//! current location.
use super::super::super::{
    Basic,
    foreign::{Layout, LookupError, Name, resolve_path},
    storage::{
        Block, Error, ReplacementSource, SECTOR, StreamError, push_run, read_runs,
        stream_replacement,
    },
};
use super::super::{
    Geometry, Parsed, bit, checksum, d, hash, pack, put16, put32, put64, set_bit, w,
};
use super::{
    DIR_ENTRY, DIRECTORY_BYTES, DIRECTORY_CHAIN, Directory, ExfatReadStorage, TreeExfat,
    load_directory, walk_known,
};

/// Clusters of one new allocation may come in at most this many runs.
const RUNS: usize = 64;
const BITMAP_RUNS: usize = 16;
const GROWN: usize = 64;
const MOVED: usize = 64;
const SET: usize = 19 * DIR_ENTRY;
const END: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Grown {
    nominal: Directory,
    actual: Directory,
}

pub(in super::super) struct Writer<'a> {
    /// The validated allocation bitmap; bit n covers cluster n + 2.
    map: &'a mut [u8],
    /// The bitmap stream's clusters, as `push_run` runs.
    stream: [u32; 2 * BITMAP_RUNS],
    streams: usize,
    /// Changed bytes of `map`, not yet written.
    dirty: Option<(usize, usize)>,
    grown: [Option<Grown>; GROWN],
    moved: [Option<(u64, u64)>; MOVED],
    synthetic: u64,
    hint: u32,
    pub(in super::super) poisoned: bool,
    /// The main boot sector, as mounted.
    boot: [u8; SECTOR],
    /// VolumeDirty is set on the medium. A burst of transactions sets it
    /// once; `settle` clears it after a quiet interval, and `flush` at once.
    marked: bool,
    /// Completed transactions, and the count and time `settle` last saw.
    activity: u64,
    seen: (u64, u64),
}

impl Writer<'_> {
    /// The descriptor that identities use for a directory.
    pub(in super::super) fn nominal(&self, directory: Directory) -> Directory {
        self.grown
            .iter()
            .flatten()
            .find(|g| g.actual.first == directory.first)
            .map_or(directory, |g| g.nominal)
    }
    /// The current descriptor of a directory named by an identity.
    pub(in super::super) fn actual(&self, directory: Directory) -> Directory {
        self.grown
            .iter()
            .flatten()
            .find(|g| g.nominal.first == directory.first)
            .map_or(directory, |g| g.actual)
    }
    pub(in super::super) fn location(&self, id: u64) -> Result<u64, Error> {
        let moved = self.moved.iter().flatten();
        if let Some(&(_, location)) = moved.clone().find(|(stable, _)| *stable == id) {
            return Ok(location);
        }
        // The entry that was here has moved and kept this identity.
        if moved.clone().any(|&(_, location)| location == id) {
            return Err(Error::Missing);
        }
        Ok(id)
    }
    pub(in super::super) fn stable(&mut self, location: u64) -> Result<u64, Error> {
        let moved = self.moved.iter().flatten();
        if let Some(&(stable, _)) = moved.clone().find(|(_, at)| *at == location) {
            return Ok(stable);
        }
        if !moved.clone().any(|&(stable, _)| stable == location) {
            return Ok(location);
        }
        // A moved entry still answers to this location's identity. Slot
        // 0xfff is never a location, so the new identity cannot collide.
        let base = location & !((1u64 << 48) - 1);
        let id = base | (self.synthetic << 12) | 0xfff;
        let slot = self
            .moved
            .iter_mut()
            .find(|m| m.is_none())
            .ok_or(Error::Full)?;
        self.synthetic = (self.synthetic + 1) % (1 << 36);
        *slot = Some((id, location));
        Ok(id)
    }
    fn moved_to(&mut self, id: u64, location: u64) -> Result<(), Error> {
        self.forget(id);
        if id != location {
            let slot = self
                .moved
                .iter_mut()
                .find(|m| m.is_none())
                .ok_or(Error::Full)?;
            *slot = Some((id, location));
        }
        Ok(())
    }
    pub(in super::super) fn forget(&mut self, id: u64) {
        for m in &mut self.moved {
            if m.is_some_and(|(stable, _)| stable == id) {
                *m = None;
            }
        }
    }
    fn room(&self, moves: usize, grows: usize) -> bool {
        self.moved.iter().filter(|m| m.is_none()).count() >= moves
            && self.grown.iter().filter(|g| g.is_none()).count() >= grows
    }
    fn grew(&mut self, old: Directory, new: Directory) {
        if let Some(g) = self
            .grown
            .iter_mut()
            .flatten()
            .find(|g| g.actual.first == old.first)
        {
            g.actual = new;
        } else if let Some(slot) = self.grown.iter_mut().find(|g| g.is_none()) {
            *slot = Some(Grown {
                nominal: old,
                actual: new,
            });
        }
    }
    fn removed_directory(&mut self, first: u32) {
        for g in &mut self.grown {
            if g.is_some_and(|g| g.actual.first == first) {
                *g = None;
            }
        }
    }

    fn set(&mut self, cluster: u32, used: bool) {
        set_bit(self.map, cluster, used);
        let at = (cluster - 2) as usize / 8;
        self.dirty = Some(
            self.dirty
                .map_or((at, at), |(lo, hi)| (lo.min(at), hi.max(at))),
        );
    }
    fn used(&self, cluster: u32) -> bool {
        bit(self.map, cluster)
    }
    pub(in super::super) fn free(&self, g: Geometry) -> u32 {
        g.count - super::super::super::foreign::used_clusters(self.map, g.count)
    }
    /// First fit from the last allocation, preferring one run.
    fn allocate(&mut self, g: Geometry, count: usize) -> Result<Extent, Error> {
        let mut extent = Extent::EMPTY;
        if count == 0 {
            return Ok(extent);
        }
        if count > self.free(g) as usize {
            return Err(Error::Full);
        }
        let last = g.count + 1;
        let start = self.hint.clamp(2, last);
        let order = (start..=last).chain(2..start);
        let mut run = (0u32, 0usize);
        for n in order.clone() {
            if n == 2 || self.used(n) {
                run = (n, 0);
            }
            if !self.used(n) {
                if run.1 == 0 {
                    run.0 = n;
                }
                run.1 += 1;
                if run.1 == count {
                    extent.runs[0] = (run.0, count as u32);
                    extent.used = 1;
                    break;
                }
            }
        }
        if extent.used == 0 {
            let mut need = count;
            for n in order {
                if need == 0 {
                    break;
                }
                if self.used(n) {
                    continue;
                }
                match extent.used.checked_sub(1).map(|i| &mut extent.runs[i]) {
                    Some((first, length)) if *first + *length == n => *length += 1,
                    _ => {
                        let next = extent.runs.get_mut(extent.used).ok_or(Error::Full)?;
                        *next = (n, 1);
                        extent.used += 1;
                    }
                }
                need -= 1;
            }
        }
        for c in extent.clusters() {
            self.set(c, true);
        }
        let (first, length) = extent.runs[extent.used - 1];
        self.hint = first + length;
        Ok(extent)
    }
    fn release(&mut self, extent: &Extent) {
        for c in extent.clusters() {
            self.set(c, false);
        }
    }
    /// Write the changed bitmap sectors, keeping bits past the last cluster.
    fn publish(&mut self, device: &mut impl Block, g: Geometry) -> Result<(), Error> {
        let Some((lo, hi)) = self.dirty.take() else {
            return Ok(());
        };
        for sector in lo / SECTOR..=hi / SECTOR {
            let offset = sector * SECTOR;
            let cluster = run_cluster(&self.stream[..2 * self.streams], offset / g.bytes())?;
            let lba = g.lba(cluster)? + ((offset % g.bytes()) / SECTOR) as u64;
            let mut bytes = [0; SECTOR];
            device.read(lba, &mut bytes)?;
            for (i, out) in bytes.iter_mut().enumerate() {
                let index = offset + i;
                if index >= self.map.len() {
                    break;
                }
                let bits = (g.count as usize - index * 8).min(8);
                let mask = ((1u16 << bits) - 1) as u8;
                *out = *out & !mask | self.map[index] & mask;
            }
            device.write(lba, &bytes)?;
        }
        Ok(())
    }
}

/// Cluster `index` of a chain stored as `push_run` runs.
fn run_cluster(runs: &[u32], index: usize) -> Result<u32, Error> {
    let mut prior = 0;
    for pair in runs.chunks_exact(2) {
        if (index as u32) < pair[0] {
            return Ok(pair[1] + (index as u32 - prior));
        }
        prior = pair[0];
    }
    Err(Error::Corrupt)
}

/// A new allocation as runs of (first cluster, count).
#[derive(Clone, Copy)]
struct Extent {
    runs: [(u32, u32); RUNS],
    used: usize,
}
impl Extent {
    const EMPTY: Self = Self {
        runs: [(0, 0); RUNS],
        used: 0,
    };
    fn clusters(&self) -> impl Iterator<Item = u32> + '_ {
        self.runs[..self.used]
            .iter()
            .flat_map(|&(first, count)| first..first + count)
    }
    fn first(&self) -> u32 {
        if self.used == 0 { 0 } else { self.runs[0].0 }
    }
    fn sector(&self, g: Geometry, sector: usize) -> Result<u64, Error> {
        let spc = g.spc as usize;
        let mut index = sector / spc;
        for &(first, count) in &self.runs[..self.used] {
            if index < count as usize {
                return Ok(g.lba(first + index as u32)? + (sector % spc) as u64);
            }
            index -= count as usize;
        }
        Err(Error::Range)
    }
}

/// Read-modify-write of FAT sectors, one sector at a time.
struct Fat {
    lba: Option<u64>,
    bytes: [u8; SECTOR],
}
impl Fat {
    fn new() -> Self {
        Self {
            lba: None,
            bytes: [0; SECTOR],
        }
    }
    fn set(
        &mut self,
        device: &mut impl Block,
        g: Geometry,
        cluster: u32,
        next: u32,
    ) -> Result<(), Error> {
        g.lba(cluster)?;
        let at = u64::from(cluster) * 4;
        let lba = g.fat + at / SECTOR as u64;
        if self.lba != Some(lba) {
            self.done(device)?;
            device.read(lba, &mut self.bytes)?;
            self.lba = Some(lba);
        }
        put32(&mut self.bytes, at as usize % SECTOR, next);
        Ok(())
    }
    fn done(&mut self, device: &mut impl Block) -> Result<(), Error> {
        if let Some(lba) = self.lba.take() {
            device.write(lba, &self.bytes)?;
        }
        Ok(())
    }
    fn link(&mut self, device: &mut impl Block, g: Geometry, extent: &Extent) -> Result<(), Error> {
        let mut clusters = extent.clusters().peekable();
        while let Some(c) = clusters.next() {
            self.set(device, g, c, clusters.peek().copied().unwrap_or(END))?;
        }
        self.done(device)
    }
}

/// Stream Extension allocation fields.
#[derive(Clone, Copy)]
struct Stream {
    contiguous: bool,
    cluster: u32,
    length: u64,
}

fn attributes(basic: Basic, directory: bool) -> u16 {
    (basic.attributes & 0x27) as u16 | if directory { 0x10 } else { 0 }
}
/// File entry times; offsets are recorded as UTC.
fn set_times(set: &mut [u8], times: [i64; 4]) {
    let (created, created_ms) = pack(times[0]);
    let (accessed, _) = pack(times[1]);
    let (written, written_ms) = pack(times[2]);
    put32(set, 8, created);
    put32(set, 12, written);
    put32(set, 16, accessed);
    set[20] = created_ms;
    set[21] = written_ms;
    set[22..25].fill(0x80);
}
fn set_stream(set: &mut [u8], stream: Stream) {
    set[33] = if stream.contiguous && stream.cluster != 0 {
        3
    } else {
        1
    };
    put64(set, 40, stream.length);
    put32(set, 52, stream.cluster);
    put64(set, 56, stream.length);
}
fn seal(set: &mut [u8]) {
    let sum = checksum(set);
    put16(set, 2, sum);
}
/// Write the File Name entries and their count, length and hash after the
/// primary and stream entries already in `set`. Returns the entry count.
fn set_name(set: &mut [u8; SET], name: Name) -> usize {
    let bytes = name.as_str().as_bytes();
    let slots = 2 + bytes.len().div_ceil(15);
    set[64..].fill(0);
    set[1] = slots as u8 - 1;
    set[35] = bytes.len() as u8;
    put16(set, 36, hash(name));
    for (j, chunk) in bytes.chunks(15).enumerate() {
        let at = 64 + j * DIR_ENTRY;
        set[at] = 0xc1;
        for (i, &b) in chunk.iter().enumerate() {
            put16(set, at + 2 + i * 2, u16::from(b));
        }
    }
    seal(&mut set[..slots * DIR_ENTRY]);
    slots
}

fn flags(device: &mut impl Block, boot: &[u8; SECTOR], dirty: bool) -> Result<(), Error> {
    let mut boot = *boot;
    put16(&mut boot, 106, if dirty { 2 } else { 0 });
    // PercentInUse is not maintained.
    boot[112] = 0xff;
    device.write(0, &boot)?;
    device.flush()
}
fn zero_cluster(device: &mut impl Block, g: Geometry, cluster: u32) -> Result<(), Error> {
    let zero = [0; 4096];
    let lba = g.lba(cluster)?;
    for at in (0..g.bytes()).step_by(zero.len()) {
        let n = (g.bytes() - at).min(zero.len());
        device.write_sectors(lba + (at / SECTOR) as u64, &zero[..n])?;
    }
    Ok(())
}
/// Write the sectors holding entries `first..first + count` of the cached
/// directory.
fn write_entries(
    device: &mut impl Block,
    g: Geometry,
    storage: &ExfatReadStorage,
    first: usize,
    count: usize,
) -> Result<(), Error> {
    let start = first * DIR_ENTRY;
    let end = (first + count) * DIR_ENTRY;
    if count == 0 || end > storage.directory_length {
        return Err(Error::Range);
    }
    for sector in start / SECTOR..=(end - 1) / SECTOR {
        let offset = sector * SECTOR;
        let cluster = storage.directory_chain[offset / g.bytes()];
        let lba = g.lba(cluster)? + ((offset % g.bytes()) / SECTOR) as u64;
        let bytes = &storage.directory[offset..offset + SECTOR];
        device.write(lba, bytes.try_into().unwrap())?;
    }
    Ok(())
}
/// Clear the InUse bit of each entry of a set. Type codes stay non-zero,
/// so an unused entry is never taken for the end of the directory.
fn mark_unused(storage: &mut ExfatReadStorage, first: usize, count: usize) {
    for i in first..first + count {
        storage.directory[i * DIR_ENTRY] &= 0x7f;
    }
}
fn unused(storage: &ExfatReadStorage, slot: usize) -> bool {
    storage.directory[slot * DIR_ENTRY] & 0x80 == 0
}

/// A directory and, below the root, where its own entry set is.
#[derive(Clone, Copy)]
struct Place {
    directory: Directory,
    entry: Option<(Directory, usize)>,
}

fn lookup_error(error: LookupError) -> Error {
    match error {
        LookupError::Storage(error) => error,
        LookupError::InvalidName => Error::Unsupported,
        _ => Error::Missing,
    }
}
fn split(path: &[u16]) -> (&[u16], &[u16]) {
    match path.iter().rposition(|&u| u == 92) {
        Some(i) => (&path[..i], &path[i + 1..]),
        None => (&[], path),
    }
}

impl<'a, D: Block> TreeExfat<'a, D> {
    /// Validate the tree as for a read-only mount, then keep the checked
    /// ownership bitmap, which equals the on-disk bitmap, for allocation.
    pub fn mount_writable(
        device: D,
        layout: Layout,
        letter: u16,
        storage: &'a mut ExfatReadStorage,
        map: &'a mut [u8],
    ) -> Result<Self, (D, Error)> {
        let mut fs = Self::mount(device, layout, letter, storage, &mut *map)?;
        let g = fs.geometry;
        let bytes = (g.count as usize).div_ceil(8);
        let mut stream = [0; 2 * BITMAP_RUNS];
        let (mut streams, mut n) = (0, 0);
        let walked = walk_known(&mut fs.device, g, fs.bitmap, bytes, false, |cluster| {
            push_run(&mut stream, &mut streams, n, cluster)?;
            n += 1;
            Ok(())
        });
        let mut boot = [0; SECTOR];
        let read = walked.and_then(|()| fs.device.read(0, &mut boot));
        // Writes need a volume that was left clean.
        if let Err(error) = read.and_then(|()| match w(&boot, 106) {
            0 => Ok(()),
            _ => Err(Error::Unsupported),
        }) {
            return Err((fs.device, error));
        }
        fs.writer = Some(Writer {
            map: &mut map[..bytes],
            stream,
            streams,
            dirty: None,
            grown: [None; GROWN],
            moved: [None; MOVED],
            synthetic: 0,
            hint: 2,
            poisoned: false,
            boot,
            marked: false,
            activity: 0,
            seen: (0, 0),
        });
        Ok(fs)
    }
    pub fn writable(&self) -> bool {
        self.writer.is_some()
    }
    fn writer(&mut self) -> Result<&mut Writer<'a>, Error> {
        match &mut self.writer {
            None => Err(Error::Unsupported),
            Some(w) if w.poisoned => Err(Error::Poisoned),
            Some(w) => Ok(w),
        }
    }
    /// Clear VolumeDirty once no transaction has run for `quiet` ms.
    pub fn settle(&mut self, now: u64, quiet: u64) {
        let Some(w) = &mut self.writer else { return };
        if !w.marked || w.poisoned {
            return;
        }
        if w.seen.0 != w.activity {
            w.seen = (w.activity, now);
        } else if now.saturating_sub(w.seen.1) >= quiet {
            let _ = self.clean();
        }
    }
    /// Write the clean flag. A failure poisons the mount.
    pub(super) fn clean(&mut self) -> Result<(), Error> {
        let w = self.writer()?;
        let (marked, boot) = (w.marked, w.boot);
        if !marked {
            let result = self.device.flush();
            if result.is_err() {
                self.writer.as_mut().expect("writable exFAT").poisoned = true;
            }
            return result;
        }
        let result = self
            .device
            .flush()
            .and_then(|()| flags(&mut self.device, &boot, false));
        let w = self.writer.as_mut().expect("writable exFAT");
        match result {
            Ok(()) => w.marked = false,
            Err(_) => w.poisoned = true,
        }
        result
    }
    /// The namespace no longer holds this identity.
    pub fn forget(&mut self, id: u64) {
        if let Some(w) = &mut self.writer {
            w.forget(id);
        }
    }
    /// Mark the volume dirty unless a recent transaction left it marked,
    /// act, then flush: a completed transaction is durable, and the volume
    /// stays marked until `settle` or `flush` clears it.
    fn transaction<T>(
        &mut self,
        action: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let w = self.writer()?;
        let mark = if w.marked {
            Ok(())
        } else {
            let boot = w.boot;
            flags(&mut self.device, &boot, true)
        };
        self.enumeration = None;
        let result = mark.and_then(|()| {
            self.writer.as_mut().expect("writable exFAT").marked = true;
            let value = action(self)?;
            self.device.flush()?;
            Ok(value)
        });
        if let Some(w) = &mut self.writer {
            w.activity += 1;
        }
        if result.is_err() {
            if let Some(w) = &mut self.writer {
                w.poisoned = true;
            }
            self.storage.directory_key = None;
            self.storage.key = None;
        }
        result
    }
    fn parts(&mut self) -> (&mut D, &mut ExfatReadStorage, &mut Writer<'a>) {
        (
            &mut self.device,
            &mut *self.storage,
            self.writer.as_mut().expect("writable exFAT"),
        )
    }
    fn load(&mut self, directory: Directory) -> Result<(), Error> {
        load_directory(&mut self.device, self.geometry, directory, self.storage)
    }

    fn resolve_directory(&mut self, path: &[u16]) -> Result<Place, Error> {
        let root = Directory::root(self.geometry);
        if path.is_empty() {
            return Ok(Place {
                directory: root,
                entry: None,
            });
        }
        let mut canonical = [0; 512];
        let (_, _, place) = resolve_path(
            self.letter,
            root,
            path,
            true,
            &mut canonical,
            Name::new,
            |directory, name, _| {
                let Some(p) = self.find_name(directory, name)? else {
                    return Ok(None);
                };
                let child = Directory::child(p);
                let place = child.map(|c| Place {
                    directory: c,
                    entry: Some((directory, p.file.start)),
                });
                Ok(Some((p.file.entry, child, place)))
            },
        )
        .map_err(lookup_error)?;
        place.ok_or(Error::Missing)
    }
    fn find_name(&mut self, directory: Directory, name: Name) -> Result<Option<Parsed>, Error> {
        let mut cursor = 0;
        while let Some(p) = self.next_in(directory, cursor)? {
            if p.file
                .entry
                .name
                .as_str()
                .eq_ignore_ascii_case(name.as_str())
            {
                return Ok(Some(p));
            }
            cursor = p.file.start + p.file.slots;
        }
        Ok(None)
    }
    fn free_run(&self, slots: usize) -> Option<usize> {
        let total = self.storage.directory_length / DIR_ENTRY;
        let mut run = 0;
        for i in 0..total {
            if unused(self.storage, i) {
                run += 1;
                if run == slots {
                    return Some(i + 1 - slots);
                }
            } else {
                run = 0;
            }
        }
        None
    }
    /// Refuse a change that would run out of space before it writes:
    /// `clusters` for new streams plus one if the directory must grow.
    fn reserve(&mut self, place: Place, slots: usize, clusters: u32) -> Result<(), Error> {
        let g = self.geometry;
        self.load(place.directory)?;
        let grow = self.free_run(slots).is_none();
        if grow
            && (self.storage.directory_length + g.bytes() > DIRECTORY_BYTES
                || !self.writer()?.room(0, 1))
        {
            return Err(Error::Full);
        }
        if self.writer()?.free(g) < clusters + u32::from(grow) {
            return Err(Error::Full);
        }
        Ok(())
    }
    /// Find room for an entry set, growing the directory by one cluster
    /// when needed. The directory stays loaded.
    fn place(&mut self, mut place: Place, slots: usize) -> Result<(Directory, usize), Error> {
        self.load(place.directory)?;
        if let Some(start) = self.free_run(slots) {
            return Ok((place.directory, start));
        }
        place.directory = self.grow(place)?;
        self.load(place.directory)?;
        let start = self.free_run(slots).ok_or(Error::Full)?;
        Ok((place.directory, start))
    }
    fn grow(&mut self, place: Place) -> Result<Directory, Error> {
        let g = self.geometry;
        let old = place.directory;
        let root = old.is_root(g);
        self.load(old)?;
        let clusters = self.storage.directory_length / g.bytes();
        if (clusters + 1) * g.bytes() > DIRECTORY_BYTES || !self.writer()?.room(0, 1) {
            return Err(Error::Full);
        }
        let mut chain = [0; DIRECTORY_CHAIN];
        chain[..clusters].copy_from_slice(&self.storage.directory_chain[..clusters]);
        let (device, storage, writer) = self.parts();
        // An empty directory has no allocation yet.
        let last = clusters.checked_sub(1).map(|i| chain[i]);
        let adjacent = last.filter(|&last| last < g.count + 1 && !writer.used(last + 1));
        let cluster = match adjacent {
            Some(last) => {
                writer.set(last + 1, true);
                last + 1
            }
            None => writer.allocate(g, 1)?.first(),
        };
        storage.directory_key = None;
        zero_cluster(device, g, cluster)?;
        writer.publish(device, g)?;
        if root {
            // The root's FAT link publishes the cluster.
            device.flush()?;
        }
        let contiguous = !root && (last.is_none() || old.contiguous && adjacent.is_some());
        if let Some(last) = last
            && !contiguous
        {
            let mut fat = Fat::new();
            if !root && old.contiguous {
                for pair in chain[..clusters].windows(2) {
                    fat.set(device, g, pair[0], pair[1])?;
                }
            }
            fat.set(device, g, last, cluster)?;
            fat.set(device, g, cluster, END)?;
            fat.done(device)?;
        }
        if root {
            return Ok(old);
        }
        let new = Directory {
            first: if last.is_none() { cluster } else { old.first },
            length: old.length + g.bytes(),
            contiguous,
        };
        let (container, slot) = place.entry.ok_or(Error::Corrupt)?;
        self.load(container)?;
        let set = &mut self.storage.directory[slot * DIR_ENTRY..];
        let count = usize::from(set[1]) + 1;
        if set[0] != 0x85 || set[32] != 0xc0 || d(set, 52) != old.first {
            return Err(Error::Corrupt);
        }
        set_stream(
            &mut set[..count * DIR_ENTRY],
            Stream {
                contiguous,
                cluster: new.first,
                length: new.length as u64,
            },
        );
        seal(&mut set[..count * DIR_ENTRY]);
        // The cleared cluster and any FAT links reach the medium first.
        self.device.flush()?;
        write_entries(&mut self.device, g, self.storage, slot, count)?;
        // A directory that had no allocation had no children to identify.
        if last.is_some() {
            self.writer()?.grew(old, new);
        }
        Ok(new)
    }
    /// Free every cluster of a stream.
    fn free_stream(&mut self, first: u32, length: usize, contiguous: bool) -> Result<(), Error> {
        let g = self.geometry;
        let (device, _, writer) = self.parts();
        walk_known(device, g, first, length, contiguous, |cluster| {
            writer.set(cluster, false);
            Ok(())
        })
    }
    /// Mark an entry set unused in its loaded directory and free its stream.
    fn drop_set(&mut self, directory: Directory, p: Parsed) -> Result<(), Error> {
        self.load(directory)?;
        mark_unused(self.storage, p.file.start, p.file.slots);
        write_entries(
            &mut self.device,
            self.geometry,
            self.storage,
            p.file.start,
            p.file.slots,
        )?;
        self.free_stream(p.file.cluster, p.file.entry.length, p.contiguous)
    }
    fn location_of(&mut self, id: u64) -> Result<(Parsed, Directory, u64), Error> {
        let location = self.writer()?.location(id)?;
        let (parsed, directory) = self.at_location(location)?;
        Ok((parsed, directory, location))
    }

    pub fn create(&mut self, path: &[u16], directory: bool, basic: Basic) -> Result<u64, Error> {
        self.writer()?;
        let g = self.geometry;
        let (parent, leaf) = split(path);
        let name = Name::new(leaf)?;
        let place = self.resolve_directory(parent)?;
        if self.find_name(place.directory, name)?.is_some() {
            return Err(Error::Duplicate);
        }
        if !self.writer()?.room(1, 1) {
            return Err(Error::Full);
        }
        let slots = 2 + name.as_str().len().div_ceil(15);
        self.reserve(place, slots, u32::from(directory))?;
        let letter = self.letter;
        let location = self.transaction(|s| {
            let mut stream = Stream {
                contiguous: true,
                cluster: 0,
                length: 0,
            };
            if directory {
                let (device, _, writer) = s.parts();
                stream.cluster = writer.allocate(g, 1)?.first();
                stream.length = g.bytes() as u64;
                zero_cluster(device, g, stream.cluster)?;
                writer.publish(device, g)?;
                device.flush()?;
            }
            let mut set = [0; SET];
            set[0] = 0x85;
            put16(&mut set, 4, attributes(basic, directory));
            set_times(&mut set, basic.times);
            set[32] = 0xc0;
            set_stream(&mut set, stream);
            let slots = set_name(&mut set, name);
            let (at, start) = s.place(place, slots)?;
            s.storage.directory[start * DIR_ENTRY..(start + slots) * DIR_ENTRY]
                .copy_from_slice(&set[..slots * DIR_ENTRY]);
            write_entries(&mut s.device, g, s.storage, start, slots)?;
            let (device, _, writer) = s.parts();
            writer.publish(device, g)?;
            Ok(writer.nominal(at).id(g, letter, start))
        })?;
        self.stable(location)
    }

    pub fn directory_empty(&mut self, id: u64) -> Result<bool, Error> {
        let p = self.by_id(id)?;
        match Directory::child(p) {
            Some(child) => Ok(self.next_in(child, 0)?.is_none()),
            None => Ok(true),
        }
    }

    pub fn remove(&mut self, id: u64) -> Result<(), Error> {
        let (p, directory, _) = self.location_of(id)?;
        let child = Directory::child(p);
        if let Some(child) = child
            && self.next_in(child, 0)?.is_some()
        {
            return Err(Error::Unsupported);
        }
        let g = self.geometry;
        self.transaction(|s| {
            s.drop_set(directory, p)?;
            let (device, _, writer) = s.parts();
            writer.publish(device, g)
        })?;
        let writer = self.writer()?;
        writer.forget(id);
        if let Some(child) = child {
            writer.removed_directory(child.first);
        }
        if self.storage.key == Some(id) {
            self.storage.key = None;
        }
        Ok(())
    }

    /// Rename or move an entry, replacing the file `target` names there.
    pub fn rename(&mut self, id: u64, path: &[u16], target: Option<u64>) -> Result<(), Error> {
        let g = self.geometry;
        let (source, from, _) = self.location_of(id)?;
        let letter = self.letter;
        let (parent, leaf) = split(path);
        let name = Name::new(leaf)?;
        let place = self.resolve_directory(parent)?;
        if Directory::child(source).is_some_and(|c| c.first == place.directory.first) {
            return Err(Error::Unsupported);
        }
        let start = source.file.start;
        let same = |p: &Parsed| place.directory == from && p.file.start == start;
        let displaced = match self.find_name(place.directory, name)? {
            Some(p) if same(&p) => None,
            Some(p) => {
                if Directory::child(p).is_some() || target != Some(self.stable(p.file.entry.id)?) {
                    return Err(Error::Duplicate);
                }
                Some(p)
            }
            None if target.is_some() => return Err(Error::Missing),
            None => None,
        };
        // A synthetic identity for the displaced name and the move itself.
        if !self.writer()?.room(2, 1) {
            return Err(Error::Full);
        }
        let old = source.file.slots;
        let needed = 2 + name.as_str().len().div_ceil(15);
        if place.directory != from || needed > old {
            self.reserve(place, needed, 0)?;
        }
        self.load(from)?;
        let mut set = [0; SET];
        set[..old * DIR_ENTRY]
            .copy_from_slice(&self.storage.directory[start * DIR_ENTRY..(start + old) * DIR_ENTRY]);
        let slots = set_name(&mut set, name);
        let moved = self.transaction(|s| {
            if let Some(p) = displaced {
                s.drop_set(place.directory, p)?;
            }
            s.load(from)?;
            let total = s.storage.directory_length / DIR_ENTRY;
            let in_place = place.directory == from
                && (start + old..start + slots).all(|i| i < total && unused(s.storage, i));
            let moved = if in_place {
                s.storage.directory[start * DIR_ENTRY..(start + slots) * DIR_ENTRY]
                    .copy_from_slice(&set[..slots * DIR_ENTRY]);
                if slots < old {
                    mark_unused(s.storage, start + slots, old - slots);
                }
                write_entries(&mut s.device, g, s.storage, start, slots.max(old))?;
                None
            } else {
                let (at, new) = s.place(place, slots)?;
                s.storage.directory[new * DIR_ENTRY..(new + slots) * DIR_ENTRY]
                    .copy_from_slice(&set[..slots * DIR_ENTRY]);
                write_entries(&mut s.device, g, s.storage, new, slots)?;
                // Remove the old name only after the new one is written.
                s.load(if from == place.directory { at } else { from })?;
                mark_unused(s.storage, start, old);
                write_entries(&mut s.device, g, s.storage, start, old)?;
                Some(s.writer()?.nominal(at).id(g, letter, new))
            };
            let (device, _, writer) = s.parts();
            writer.publish(device, g)?;
            Ok(moved)
        })?;
        let writer = self.writer()?;
        if let Some(target) = target {
            writer.forget(target);
        }
        if let Some(new) = moved {
            writer.moved_to(id, new)?;
        }
        if self.storage.key.is_some_and(|k| Some(k) == target) {
            self.storage.key = None;
        }
        Ok(())
    }

    /// ReplaceFile within one directory: `destination` takes the `backup`
    /// name or is removed, `source` takes the destination's name and keeps
    /// its creation time. Returns the source's new basic information.
    pub fn replace_file(
        &mut self,
        source: u64,
        destination: u64,
        path: &[u16],
        backup: Option<&[u16]>,
    ) -> Result<Basic, Error> {
        let (src, from, _) = self.location_of(source)?;
        let (dst, to, _) = self.location_of(destination)?;
        if from != to || Directory::child(src).is_some() || Directory::child(dst).is_some() {
            return Err(Error::Unsupported);
        }
        let mut basic = src.file.entry.basic;
        basic.times[0] = dst.file.entry.basic.times[0];
        let Some(backup) = backup else {
            self.rename(source, path, Some(destination))?;
            self.set_basic(source, basic)?;
            return Ok(basic);
        };
        let (parent, leaf) = split(backup);
        let name = Name::new(leaf)?;
        if self.resolve_directory(parent)?.directory != to {
            return Err(Error::Unsupported);
        }
        if self.find_name(to, name)?.is_some() {
            return Err(Error::Duplicate);
        }
        if !self.writer()?.room(4, 2) {
            return Err(Error::Full);
        }
        self.rename(destination, backup, None)?;
        if let Err(error) = self.rename(source, path, None) {
            // Restore the destination's name; if even that fails, the
            // namespace no longer matches the medium.
            if self.rename(destination, path, None).is_err()
                && let Some(w) = &mut self.writer
            {
                w.poisoned = true;
            }
            return Err(error);
        }
        self.set_basic(source, basic)?;
        Ok(basic)
    }

    pub fn set_basic(&mut self, id: u64, basic: Basic) -> Result<(), Error> {
        let (p, directory, _) = self.location_of(id)?;
        let g = self.geometry;
        self.transaction(|s| {
            s.load(directory)?;
            let start = p.file.start;
            let set =
                &mut s.storage.directory[start * DIR_ENTRY..(start + p.file.slots) * DIR_ENTRY];
            put16(set, 4, attributes(basic, Directory::child(p).is_some()));
            set_times(set, basic.times);
            seal(set);
            write_entries(&mut s.device, g, s.storage, start, p.file.slots)
        })
    }

    /// Write a complete new stream to fresh clusters, then switch the entry
    /// to it and free the old clusters. A source refusal changes nothing.
    pub fn replace_from(
        &mut self,
        id: u64,
        length: usize,
        basic: Basic,
        source: &mut impl ReplacementSource,
    ) -> Result<(), Error> {
        let (old, directory, _) = self.location_of(id)?;
        if Directory::child(old).is_some() {
            return Err(Error::Unsupported);
        }
        let g = self.geometry;
        let count = length.div_ceil(g.bytes());
        let (old_length, valid) = (old.file.entry.length, old.valid);
        // The file's runs, as `with_reader` keeps them.
        self.storage.key = None;
        let mut runs = 0;
        {
            let (device, storage, _) = self.parts();
            let mut n = 0;
            walk_known(
                device,
                g,
                old.file.cluster,
                old_length,
                old.contiguous,
                |c| {
                    push_run(&mut storage.chain, &mut runs, n, c)?;
                    n += 1;
                    Ok(())
                },
            )?;
        }
        let mut refused = None;
        // Allocate first: running out of space changes nothing.
        let extent = self.writer()?.allocate(g, count)?;
        self.transaction(|s| {
            let (device, storage, writer) = s.parts();
            let chain = &storage.chain[..2 * runs];
            let streamed = stream_replacement(
                device,
                length,
                count * g.spc as usize,
                |device, offset, output| {
                    if offset
                        .checked_add(output.len())
                        .is_none_or(|end| end > old_length)
                    {
                        return Err(Error::Range);
                    }
                    let initialized = valid.saturating_sub(offset).min(output.len());
                    if initialized != 0 {
                        read_runs(
                            device,
                            chain,
                            g.bytes(),
                            |c| g.lba(c),
                            offset,
                            &mut output[..initialized],
                        )?;
                    }
                    output[initialized..].fill(0);
                    Ok(())
                },
                |sector| extent.sector(g, sector),
                source,
                |_| {},
            );
            match streamed {
                Ok(()) => {}
                Err(StreamError::Source(error)) => {
                    writer.release(&extent);
                    writer.dirty = None;
                    refused = Some(error);
                    return Ok(());
                }
                Err(StreamError::Device(error)) => return Err(error),
            }
            if extent.used > 1 {
                Fat::new().link(device, g, &extent)?;
            }
            writer.publish(device, g)?;
            // New data reaches the medium before the entry refers to it.
            device.flush()?;
            s.load(directory)?;
            let start = old.file.start;
            let slots = old.file.slots;
            let set = &mut s.storage.directory[start * DIR_ENTRY..(start + slots) * DIR_ENTRY];
            put16(set, 4, attributes(basic, false));
            set_times(set, basic.times);
            set_stream(
                set,
                Stream {
                    contiguous: extent.used == 1,
                    cluster: extent.first(),
                    length: length as u64,
                },
            );
            seal(set);
            write_entries(&mut s.device, g, s.storage, start, slots)?;
            let (device, storage, writer) = s.parts();
            for pair in storage.chain[..2 * runs]
                .chunks_exact(2)
                .enumerate()
                .map(|(i, p)| {
                    let prior = if i == 0 { 0 } else { storage.chain[2 * i - 2] };
                    (p[1], p[0] - prior)
                })
            {
                let (first, count) = pair;
                for c in first..first + count {
                    writer.set(c, false);
                }
            }
            writer.publish(device, g)
        })?;
        match refused {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}
