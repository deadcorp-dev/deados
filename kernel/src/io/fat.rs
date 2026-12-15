//! Native Rust FAT12/16/32 owner for bounded writable volumes.
//! File allocation is traversed and checked at mount. Directory edits
//! and data replacements are planned before the first write. FAT16/32
//! dirty bits stay cleared until metadata and data have both been flushed;
//! a failed mutation poisons the mount (FAT12 has no standard dirty bit).
mod directory;
mod format;
mod readonly;
use super::{
    Basic,
    foreign::{self, Entry, FAT32_FILES as FILES, Format, ID_BASE, Layout, Name},
    storage::{Block, Error, ReplacementSource, SECTOR, StreamError, stream_replacement},
};
use directory::Root;
use format::*;
pub use readonly::ReadOnlyFat;

fn component(format: Format, units: &[u16]) -> Result<Name, Error> {
    if format != Format::Fat32 {
        return Name::new(units);
    }
    // VFAT reserves this value for padding after the terminator.
    if units.contains(&0xffff) {
        return Err(Error::Unsupported);
    }
    Name::unicode(units)
}

#[derive(Clone, Copy)]
struct File {
    // First cluster of the containing directory, or zero for the root.
    parent: u32,
    entry: Entry,
    first: u32,
    start: usize,
    slots: usize,
    alias: [u8; 11],
}

impl File {
    fn directory(&self) -> bool {
        self.entry.basic.attributes & 16 != 0
    }

    // A standalone 8.3 record already supplies the primary spelling.
    fn short_name(&self, format: Format) -> Result<[u16; 12], Error> {
        if format != Format::Fat32 || self.slots == 1 {
            return Ok([0; 12]);
        }
        Ok(directory::short_units(&self.alias, 0)?.0)
    }

    /// Some(true) identifies an alias. Prefer the long spelling on a
    /// case-only match so an explicit change of case survives a rename.
    fn match_name(
        &self,
        format: Format,
        name: &Name,
        insensitive: bool,
    ) -> Result<Option<bool>, Error> {
        let long = &self.entry.name;
        if long.as_str() == name.as_str() || (insensitive && long.eq_insensitive(name)) {
            return Ok(Some(false));
        }
        if format == Format::Fat32 && self.slots > 1 {
            let (short, len) = directory::short_units(&self.alias, 0)?;
            let query = name.units().map(|u| {
                if insensitive {
                    deados_filename::upper(u)
                } else {
                    u
                }
            });
            if query.eq(short[..len].iter().copied()) {
                return Ok(Some(true));
            }
        }
        Ok(None)
    }

    fn projected<'a>(&'a self, renamed: Option<&'a File>) -> &'a File {
        renamed
            .filter(|new| new.entry.id == self.entry.id)
            .unwrap_or(self)
    }

    /// Check the proposed ancestry as well as the new name. A folder
    /// keeps its cluster identity while its own parent can change.
    fn path(
        &self,
        files: &Catalog<'_, '_>,
        renamed: Option<&File>,
        letter: u16,
        output: &mut [u16; 512],
    ) -> Result<usize, Error> {
        // Each ancestor needs at least a separator and one UTF-16 unit.
        let mut parents = [0; 512 / 2];
        let mut depth = 0;
        let mut parent = self.projected(renamed).parent;
        while parent != 0 {
            if self.directory() && parent == self.first {
                return Err(Error::Unsupported);
            }
            let index = files
                .iter()
                .position(|f| {
                    f.as_ref()
                        .is_some_and(|f| f.directory() && f.first == parent)
                })
                .ok_or(Error::Corrupt)?;
            *parents.get_mut(depth).ok_or(Error::Corrupt)? = index;
            depth += 1;
            parent = files[index].as_ref().unwrap().projected(renamed).parent;
        }
        let prefix = super::foreign::MOUNT_PREFIX;
        output[..prefix.len()].copy_from_slice(&prefix);
        output[prefix.len()..prefix.len() + 2].copy_from_slice(&[92, letter]);
        let mut at = prefix.len() + 2;
        for file in parents[..depth]
            .iter()
            .rev()
            .map(|&i| files[i].as_ref().unwrap())
            .chain(core::iter::once(self))
        {
            let file = file.projected(renamed);
            for unit in core::iter::once(92).chain(file.entry.name.units()) {
                *output.get_mut(at).ok_or(Error::Unsupported)? = unit;
                at += 1;
            }
        }
        Ok(at)
    }
}

// Keep the first block in the drive's existing storage. Borrow additional
// blocks only when import or creation exhausts the previous ones. Slot
// indices and file IDs remain stable across growth and deletion.
const BLOCK_FILES: usize = 256;
pub const EXTRA_BLOCKS: usize = FILES.div_ceil(BLOCK_FILES) - 1;
pub struct CatalogBlock([Option<File>; BLOCK_FILES]);
impl CatalogBlock {
    pub const fn new() -> Self {
        Self([None; BLOCK_FILES])
    }
}

/// All loans last until mount rejection or destruction of the volume.
pub trait Workspace<'a> {
    fn bitmap(&mut self, _bytes: usize) -> Result<&'a mut [u8], Error> {
        Err(Error::Full)
    }
    fn block(&mut self) -> Result<&'a mut CatalogBlock, Error> {
        Err(Error::Full)
    }
}
impl Workspace<'_> for () {}

struct Catalog<'f, 'a> {
    first: &'f mut CatalogBlock,
    extra: [Option<&'a mut CatalogBlock>; EXTRA_BLOCKS],
}

impl<'a> Catalog<'_, 'a> {
    fn iter(&self) -> impl Iterator<Item = &Option<File>> + Clone {
        self.first.0.iter().chain(
            self.extra
                .iter()
                .map_while(Option::as_deref)
                .flat_map(|b| b.0.iter()),
        )
    }

    fn reserve(&mut self, index: usize, workspace: &mut impl Workspace<'a>) -> Result<(), Error> {
        if index >= FILES {
            return Err(Error::Full);
        }
        if index >= BLOCK_FILES {
            let slot = &mut self.extra[index / BLOCK_FILES - 1];
            if slot.is_none() {
                let block = workspace.block()?;
                block.0.fill(None);
                *slot = Some(block);
            }
        }
        Ok(())
    }
}

impl core::ops::Index<usize> for Catalog<'_, '_> {
    type Output = Option<File>;
    fn index(&self, index: usize) -> &Self::Output {
        let block = if index < BLOCK_FILES {
            &*self.first
        } else {
            self.extra[index / BLOCK_FILES - 1]
                .as_deref()
                .expect("reserved catalog block")
        };
        &block.0[index % BLOCK_FILES]
    }
}
impl core::ops::IndexMut<usize> for Catalog<'_, '_> {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        let block = if index < BLOCK_FILES {
            &mut *self.first
        } else {
            self.extra[index / BLOCK_FILES - 1]
                .as_deref_mut()
                .expect("reserved catalog block")
        };
        &mut block.0[index % BLOCK_FILES]
    }
}

/// Large per-disk caches are explicitly donated by the mount owner rather
/// than copied through the boot stack with every Storage owner enum.
pub struct FatStorage {
    inline: Bitmap,
    first: CatalogBlock,
    // Keep both the last committed directory and an unpublished edit
    // off the stack. Writable volumes swap references after a flush.
    root: Root,
    plan: Root,
    buffers: FatBuffers,
}
struct FatBuffers {
    // One bounded logical-chain working set per exclusive volume owner.
    // Donated storage avoids moving 256 KiB through each read's stack.
    read_chain: [u32; MAX_CHAIN],
    read_key: Option<(u64, u32, usize)>,
}
impl FatStorage {
    pub const fn new() -> Self {
        Self {
            inline: [0; BITMAP_BYTES],
            first: CatalogBlock::new(),
            root: Root::empty(),
            plan: Root::empty(),
            buffers: FatBuffers {
                read_chain: [0; MAX_CHAIN],
                read_key: None,
            },
        }
    }
}

pub struct FatVolume<'a, D> {
    device: D,
    pub layout: Layout,
    letter: u16,
    geometry: Geometry,
    storage: &'a mut FatBuffers,
    root: &'a mut Root,
    plan: &'a mut Root,
    occupied: &'a mut [u8],
    files: Catalog<'a, 'a>,
    count: usize,
    sequence: u64,
    poisoned: bool,
}

fn admit<'a>(
    device: &mut impl Block,
    g: Geometry,
    letter: u16,
    files: &mut Catalog<'_, 'a>,
    limit: usize,
    workspace: &mut impl Workspace<'a>,
    root: &mut Root,
    dir: &mut Root,
    chain: &mut [u32; MAX_CHAIN],
    claimed: &mut [u8],
) -> Result<usize, Error> {
    claimed.fill(0);
    root.read_directory(device, g, g.root_cluster, claimed)?;
    // The catalog doubles as a bounded breadth-first work queue.
    // Claim directory and data chains in the same allocation bitmap.
    let mut count = 0;
    root.append_records(g, letter, None, files, &mut count, limit, workspace)?;
    let mut index = 0;
    while index < count {
        let file = files[index].ok_or(Error::Corrupt)?;
        index += 1;
        file.path(files, None, letter, &mut [0; 512])?;
        if file.directory() {
            dir.read_directory(device, g, file.first, claimed)?;
            dir.append_records(g, letter, Some(file), files, &mut count, limit, workspace)?;
            continue;
        }
        let count = Reader::new(device, g).chain(file.first, chain, claimed)?;
        if count != file.entry.length.div_ceil(g.bytes()) {
            return Err(Error::Corrupt);
        }
    }
    // Reconcile every allocation and mirror before trusting this same
    // bitmap for free-space selection. No second volume-sized map is needed.
    verify_claims(device, g, claimed)?;
    Ok(count)
}

impl<'a, D: Block> FatVolume<'a, D> {
    pub fn mount(
        device: D,
        layout: Layout,
        letter: u16,
        storage: &'a mut FatStorage,
    ) -> Result<Self, (D, Error)> {
        Self::try_mount(device, layout, letter, storage, FILES)
            .map_err(|(disk, error, _)| (disk, error))
    }

    /// Admission only reads the disk. Return both loans on rejection so a
    /// removable drive can still use the broader read-only FAT profile.
    pub fn try_mount(
        device: D,
        layout: Layout,
        letter: u16,
        storage: &'a mut FatStorage,
        budget: usize,
    ) -> Result<Self, (D, Error, &'a mut FatStorage)> {
        Self::try_mount_with_workspace(device, layout, letter, storage, budget, &mut ())
    }

    /// The donor keeps ownership of the extra storage. Its loan lasts for
    /// the writable mount only. Small volumes use their inline map.
    pub fn try_mount_with_workspace(
        mut device: D,
        layout: Layout,
        letter: u16,
        storage: &'a mut FatStorage,
        budget: usize,
        workspace: &mut impl Workspace<'a>,
    ) -> Result<Self, (D, Error, &'a mut FatStorage)> {
        let geometry = match Geometry::read(&mut device, layout) {
            Ok(g) => g,
            Err(e) => return Err((device, e, storage)),
        };
        let bytes = geometry.claim_bytes();
        let mut extra = if bytes > BITMAP_BYTES {
            match workspace.bitmap(bytes) {
                Ok(map) if map.len() >= bytes => Some(&mut map[..bytes]),
                Ok(_) => return Err((device, Error::Full, storage)),
                Err(e) => return Err((device, e, storage)),
            }
        } else {
            None
        };
        let buffers = &mut storage.buffers;
        buffers.read_key = None;
        storage.first.0.fill(None);
        let mut files = Catalog {
            first: &mut storage.first,
            extra: [const { None }; EXTRA_BLOCKS],
        };
        let limit = if layout.format == Format::Fat32 {
            budget.min(FILES)
        } else {
            foreign::FILES
        };
        let occupied = extra.as_deref_mut().unwrap_or(&mut storage.inline);
        let result = admit(
            &mut device,
            geometry,
            letter,
            &mut files,
            limit,
            workspace,
            &mut storage.root,
            &mut storage.plan,
            &mut buffers.read_chain,
            &mut occupied[..bytes],
        );
        let extra_blocks = files.extra;
        match result {
            Ok(count) => {
                let occupied = extra.unwrap_or(&mut storage.inline);
                Ok(Self {
                    device,
                    layout,
                    letter,
                    geometry,
                    storage: &mut storage.buffers,
                    root: &mut storage.root,
                    plan: &mut storage.plan,
                    occupied: &mut occupied[..bytes],
                    files: Catalog {
                        first: &mut storage.first,
                        extra: extra_blocks,
                    },
                    count,
                    sequence: FILES as u64 + 1,
                    poisoned: false,
                })
            }
            Err(e) => Err((device, e, storage)),
        }
    }
    /// Reserve before the durable mutation. Holes are reused first.
    pub fn reserve_create(&mut self, workspace: &mut impl Workspace<'a>) -> Result<(), Error> {
        if self.layout.format == Format::Fat32 {
            self.files.reserve(self.count, workspace)?;
        }
        Ok(())
    }
    pub fn count(&self) -> usize {
        self.count
    }
    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.files.iter().flatten().map(|f| f.entry)
    }
    pub fn space(&self) -> (u32, u32, u32) {
        let g = self.geometry;
        // FAT numbers data clusters from two. The first two bits of
        // the zero-initialized ownership map are never claimed.
        let used = foreign::used_clusters(self.occupied, g.count + 2);
        (g.count, g.count - used, g.spc as u32)
    }
    pub fn healthy(&self) -> bool {
        !self.poisoned
    }
    pub fn device_mut(&mut self) -> &mut D {
        // A raw-device borrow may change allocation metadata. Never retain
        // a cached mapping across it, including in fault-test fixtures.
        self.storage.read_key = None;
        &mut self.device
    }
    pub fn into_device(self) -> D {
        self.device
    }
    fn ready(&self) -> Result<(), Error> {
        if self.poisoned {
            Err(Error::Poisoned)
        } else {
            Ok(())
        }
    }
    fn slot(&self, id: u64) -> Result<usize, Error> {
        self.files
            .iter()
            .position(|f| f.as_ref().is_some_and(|f| f.entry.id == id))
            .ok_or(Error::Missing)
    }
    pub fn record(&self, index: usize, path: &mut [u16; 512]) -> Option<(Entry, usize)> {
        let file = self.files.iter().flatten().nth(index)?;
        Some((
            file.entry,
            file.path(&self.files, None, self.letter, path).ok()?,
        ))
    }

    pub fn short_name(&self, id: u64) -> Result<[u16; 12], Error> {
        self.files[self.slot(id)?]
            .as_ref()
            .ok_or(Error::Missing)?
            .short_name(self.layout.format)
    }

    /// Expand existing aliases before the namespace checks sharing or
    /// publishes a mutation. Leave an absent final component available for
    /// creation. Never publish a partial expansion on failure.
    pub fn expand_aliases(
        &self,
        path: &[u16],
        insensitive: bool,
        out: &mut [u16],
    ) -> Result<Option<usize>, Error> {
        if self.layout.format != Format::Fat32 {
            return Ok(None);
        }
        let mut parent = 0;
        let mut at = 0;
        let mut changed = false;
        let mut parts = path.split(|&u| u == 92).peekable();
        while let Some(part) = parts.next() {
            let Ok(name) = component(self.layout.format, part) else {
                return Ok(None);
            };
            let last = parts.peek().is_none();
            let mut found = None;
            for file in self.files.iter().flatten().filter(|f| f.parent == parent) {
                if let Some(alias) = file.match_name(self.layout.format, &name, insensitive)? {
                    found = Some((file, alias));
                    break;
                }
            }
            if !last {
                let Some((folder, _)) = found.filter(|(f, _)| f.directory()) else {
                    return Ok(None);
                };
                parent = folder.first;
            }
            if at != 0 {
                *out.get_mut(at).ok_or(Error::Range)? = 92;
                at += 1;
            }
            if let Some((file, true)) = found {
                changed = true;
                for u in file.entry.name.units() {
                    *out.get_mut(at).ok_or(Error::Range)? = u;
                    at += 1;
                }
            } else {
                out.get_mut(at..at + part.len())
                    .ok_or(Error::Range)?
                    .copy_from_slice(part);
                at += part.len();
            }
        }
        Ok(changed.then_some(at))
    }

    fn destination(&self, path: &[u16]) -> Result<(u32, Name), Error> {
        if path.len() > 512 - super::foreign::MOUNT_PREFIX.len() - 3 {
            return Err(Error::Unsupported);
        }
        let mut parts = path.split(|&u| u == 92).peekable();
        let mut parent = 0;
        while let Some(part) = parts.next() {
            let name = component(self.layout.format, part)?;
            if parts.peek().is_none() {
                return Ok((parent, name));
            }
            let dir = self
                .files
                .iter()
                .flatten()
                .find(|f| f.parent == parent && f.directory() && f.entry.name.eq_insensitive(&name))
                .ok_or(Error::Missing)?;
            parent = dir.first;
        }
        Err(Error::Missing)
    }

    fn named(&self, parent: u32, name: Name) -> Option<usize> {
        self.files.iter().position(|f| {
            f.as_ref().is_some_and(|f| {
                f.parent == parent
                    && (f.entry.name.eq_insensitive(&name)
                        || directory::decode_short(&f.alias, 0)
                            .is_ok_and(|n| n.eq_insensitive(&name)))
            })
        })
    }
    fn clean(&mut self, on: bool) -> Result<(), Error> {
        let g = self.geometry;
        if g.format == Format::Fat12 {
            return Ok(());
        }
        let old = Reader::new(&mut self.device, g).entry(1)?;
        let mask = g.clean_mask();
        if (old & mask != 0) == on {
            return Err(Error::Corrupt);
        }
        let value = if on { old | mask } else { old & !mask };
        g.write_fat(&mut self.device, 1, value)?;
        self.device.flush()
    }
    fn mutate<T>(
        &mut self,
        action: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.ready()?;
        // The disk owner is exclusive while mounted. Any mutation can
        // change allocation or publish a different identity; invalidate
        // before even marking the volume dirty (also on abort).
        self.storage.read_key = None;
        let result = (|| {
            self.clean(false)?;
            let value = action(self)?;
            self.geometry
                .update_fsinfo(&mut self.device, self.occupied)?;
            self.device.flush()?;
            self.clean(true)?;
            Ok(value)
        })();
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
    /// Only one directory is cached. Its first cluster identifies it
    /// uniquely for the life of this exclusive mount. Deleting a directory
    /// loads its parent before releasing the deleted directory's chain.
    fn stage_directory(&mut self, parent: u32) -> Result<(), Error> {
        let first = if parent == 0 {
            self.geometry.root_cluster
        } else {
            parent
        };
        if self.root.clusters[0] != first {
            let g = self.geometry;
            self.plan
                .read_directory_with(&mut self.device, g, first, |n| {
                    if bit(self.occupied, n) {
                        Ok(())
                    } else {
                        Err(Error::Corrupt)
                    }
                })?;
            let child = if parent == 0 {
                None
            } else {
                let owner = self
                    .files
                    .iter()
                    .flatten()
                    .find(|f| f.directory() && f.first == parent)
                    .ok_or(Error::Corrupt)?;
                Some((first, owner.parent))
            };
            // Slot locations from the catalog must still identify the same
            // records before they can be used to update or erase a name.
            let mut count = 0;
            self.plan.walk(g, self.letter, false, child, |disk| {
                if !self.files.iter().flatten().any(|f| {
                    f.parent == parent
                        && f.start == disk.start
                        && f.slots == disk.slots
                        && f.alias == disk.alias
                        && f.entry.name.as_str() == disk.entry.name.as_str()
                        && f.first == disk.first
                        && f.entry.length == disk.entry.length
                        && f.directory() == disk.directory()
                }) {
                    return Err(Error::Corrupt);
                }
                count += 1;
                Ok(())
            })?;
            if self
                .files
                .iter()
                .flatten()
                .filter(|f| f.parent == parent)
                .count()
                != count
            {
                return Err(Error::Corrupt);
            }
            self.root.copy_from(self.plan);
        } else {
            // Discard any failed edit before preparing another one.
            self.plan.copy_from(self.root);
        }
        Ok(())
    }

    fn save_directory(&mut self) -> Result<(), Error> {
        self.plan
            .commit(&mut self.device, self.geometry, self.root, self.occupied)?;
        core::mem::swap(&mut self.root, &mut self.plan);
        Ok(())
    }
    fn validate_file_chain(
        device: &mut D,
        geometry: Geometry,
        occupied: &[u8],
        file: File,
        chain: &mut [u32; MAX_CHAIN],
    ) -> Result<usize, Error> {
        // A loop cannot terminate at an end marker. Bound revalidation
        // by the exact published length and reject both short and long
        // chains without allocating another volume-sized visited set.
        let expected = file.entry.length.div_ceil(geometry.bytes());
        let output = chain.get_mut(..expected).ok_or(Error::Corrupt)?;
        let count = Reader::new(device, geometry)
            .chain_with(file.first, output, |n| {
                if bit(occupied, n) {
                    Ok(())
                } else {
                    Err(Error::Corrupt)
                }
            })
            .map_err(|e| {
                if e == Error::Unsupported {
                    Error::Corrupt
                } else {
                    e
                }
            })?;
        if count != expected {
            return Err(Error::Corrupt);
        }
        Ok(count)
    }
    /// Mutation admission always rechecks the on-disk chain and its mirrors,
    /// rather than treating a prior read as proof of allocation ownership.
    fn file_chain(&mut self, file: File) -> Result<usize, Error> {
        self.storage.read_key = None;
        Self::validate_file_chain(
            &mut self.device,
            self.geometry,
            self.occupied,
            file,
            &mut self.storage.read_chain,
        )
    }
    fn allocate(&self, length: usize, chain: &mut [u32; MAX_CHAIN]) -> Result<usize, Error> {
        let needed = length.div_ceil(self.geometry.bytes());
        if needed > chain.len() {
            return Err(Error::Full);
        }
        if needed == 0 {
            return Ok(0);
        }
        let mut count = 0;
        for cluster in 2..=self.geometry.count + 1 {
            if !bit(self.occupied, cluster) {
                chain[count] = cluster;
                count += 1;
                if count == needed {
                    return Ok(count);
                }
            }
        }
        Err(Error::Full)
    }
    fn publish_chain(&mut self, chain: &[u32]) -> Result<(), Error> {
        self.geometry.write_chain(&mut self.device, chain, true)?;
        for &cluster in chain {
            set(self.occupied, cluster, true);
        }
        self.device.flush()
    }
    fn read_chain(
        device: &mut D,
        geometry: Geometry,
        chain: &[u32],
        length: usize,
        offset: usize,
        output: &mut [u8],
    ) -> Result<(), Error> {
        if offset
            .checked_add(output.len())
            .is_none_or(|end| end > length)
        {
            return Err(Error::Range);
        }
        let cluster_bytes = geometry.bytes();
        let mut done = 0;
        while done < output.len() {
            let position = offset + done;
            let within = position % cluster_bytes;
            let remaining = output.len() - done;
            let mut chunk = (cluster_bytes - within).min(remaining);
            let chain_index = position / cluster_bytes;
            let cluster = *chain.get(chain_index).ok_or(Error::Corrupt)?;
            // The admitted chain may be fragmented. Only physically
            // consecutive clusters can share one contiguous sector read.
            let mut next = chain_index + 1;
            let mut last = cluster;
            while chunk < remaining {
                let candidate = *chain.get(next).ok_or(Error::Corrupt)?;
                if last.checked_add(1) != Some(candidate) {
                    break;
                }
                geometry.sector(candidate)?;
                chunk += cluster_bytes.min(remaining - chunk);
                next += 1;
                last = candidate;
            }
            let at = geometry.sector(cluster)? * SECTOR as u64 + within as u64;
            super::storage::read_bytes(device, at, &mut output[done..done + chunk])?;
            done += chunk;
        }
        Ok(())
    }
    fn release_cached(&mut self, count: usize) -> Result<(), Error> {
        let chain = &self.storage.read_chain[..count];
        self.geometry.write_chain(&mut self.device, chain, false)?;
        for &cluster in chain {
            set(self.occupied, cluster, false);
        }
        self.device.flush()
    }
    pub fn load(&mut self, id: u64, output: &mut [u8]) -> Result<usize, Error> {
        self.with_reader(id, |length, read| {
            let bytes = output.get_mut(..length).ok_or(Error::Full)?;
            read(0, bytes)?;
            Ok(length)
        })
    }
    /// Resolve and check the current chain at most once for consecutive
    /// read windows of the same file. The cache contains only geometry,
    /// never file bytes; all reads still go to the actual data sectors.
    pub fn with_reader<T>(
        &mut self,
        id: u64,
        action: impl FnOnce(
            usize,
            &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
        ) -> Result<T, Error>,
    ) -> Result<T, Error> {
        self.ready()?;
        let file = self.files[self.slot(id)?].unwrap();
        if file.directory() {
            return Err(Error::Unsupported);
        }
        let geometry = self.geometry;
        let length = file.entry.length;
        let key = (file.entry.id, file.first, length);
        let count = length.div_ceil(geometry.bytes());
        if self.storage.read_key != Some(key) {
            self.storage.read_key = None;
            Self::validate_file_chain(
                &mut self.device,
                geometry,
                self.occupied,
                file,
                &mut self.storage.read_chain,
            )?;
            // Publication must follow complete chain and mirror validation.
            self.storage.read_key = Some(key);
        }
        let result = action(length, &mut |offset, output| {
            Self::read_chain(
                &mut self.device,
                geometry,
                &self.storage.read_chain[..count],
                length,
                offset,
                output,
            )
        });
        if result.is_err() {
            self.storage.read_key = None;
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
    pub fn create(&mut self, name: Name, basic: Basic) -> Result<u64, Error> {
        self.create_in(0, name, basic)
    }
    pub fn create_path(&mut self, path: &[u16], basic: Basic) -> Result<u64, Error> {
        let (parent, name) = self.destination(path)?;
        self.create_in(parent, name, basic)
    }
    fn file_attributes(&self, attributes: u32) -> bool {
        if self.layout.format == Format::Fat32 {
            attributes == 0x80 || attributes & !0x23 == 0
        } else {
            attributes & !32 == 0
        }
    }

    /// Publish metadata through the parent directory without replacing
    /// the chain. This must work even when no data clusters are free.
    pub fn set_basic(&mut self, id: u64, basic: Basic) -> Result<(), Error> {
        self.ready()?;
        let slot = self.slot(id)?;
        let mut file = self.files[slot].unwrap();
        if self.layout.format != Format::Fat32
            || file.directory()
            || basic.attributes == 0
            || !self.file_attributes(basic.attributes)
        {
            return Err(Error::Unsupported);
        }
        file.entry.basic = basic;
        self.stage_directory(file.parent)?;
        self.plan.update(self.geometry, file);
        self.mutate(|s| s.save_directory())?;
        self.files[slot] = Some(file);
        Ok(())
    }

    fn create_in(&mut self, parent: u32, name: Name, basic: Basic) -> Result<u64, Error> {
        self.ready()?;
        let directory = basic.attributes & 16 != 0;
        if (directory && (basic.attributes & !0x30 != 0 || self.layout.format != Format::Fat32))
            || (!directory && !self.file_attributes(basic.attributes))
        {
            return Err(Error::Unsupported);
        }
        if self.named(parent, name).is_some() {
            return Err(Error::Duplicate);
        }
        let limit = if self.layout.format == Format::Fat32 {
            FILES
        } else {
            foreign::FILES
        };
        let slot = self
            .files
            .iter()
            .take(limit)
            .position(Option::is_none)
            .ok_or(Error::Full)?;
        let id = ID_BASE | (u64::from(self.letter) << 48) | self.sequence;
        let next = self
            .sequence
            .checked_add(1)
            .filter(|n| *n < 1 << 48)
            .ok_or(Error::Full)?;
        self.stage_directory(parent)?;
        // Reserve the new child in the plan before the parent may grow.
        // No FAT entry or in-memory ownership changes until admission.
        let first = if directory {
            (2..=self.geometry.count + 1)
                .find(|&n| !bit(self.occupied, n))
                .ok_or(Error::Full)?
        } else {
            0
        };
        let file = self.plan.insert(
            self.geometry,
            self.occupied,
            File {
                parent,
                entry: Entry {
                    links: 1,
                    name,
                    id,
                    length: 0,
                    basic,
                },
                first,
                start: 0,
                slots: 0,
                alias: [0; 11],
            },
            self.files.iter().flatten(),
        )?;
        self.mutate(|s| {
            if directory {
                Root::initialize(&mut s.device, s.geometry, file)?;
                s.publish_chain(&[first])?;
            }
            s.save_directory()
        })?;
        self.files[slot] = Some(file);
        self.count += 1;
        self.sequence = next;
        Ok(id)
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
        self.ready()?;
        if !self.file_attributes(basic.attributes) || length > self.layout.format.file_limit() {
            return Err(Error::Unsupported);
        }
        let slot = self.slot(id)?;
        let mut file = self.files[slot].unwrap();
        if file.directory() {
            return Err(Error::Unsupported);
        }
        let old_length = file.entry.length;
        // The exclusive mutation keeps the validated prior chain in the
        // read cache until its replacement has been published.
        let old_count = self.file_chain(file)?;
        let mut chain = [0; MAX_CHAIN];
        let count = self.allocate(length, &mut chain)?;
        file.first = if count == 0 { 0 } else { chain[0] };
        file.entry.length = length;
        file.entry.basic = basic;
        self.stage_directory(file.parent)?;
        self.plan.update(self.geometry, file);
        let g = self.geometry;
        let mut refused = None;
        self.mutate(|s| {
            match stream_replacement(
                &mut s.device,
                length,
                count * g.spc,
                |device, offset, out| {
                    Self::read_chain(
                        device,
                        g,
                        &s.storage.read_chain[..old_count],
                        old_length,
                        offset,
                        out,
                    )
                },
                |sector| Ok(g.sector(chain[sector / g.spc])? + (sector % g.spc) as u64),
                source,
                |_| {},
            ) {
                Ok(()) => {}
                Err(StreamError::Source(error)) => {
                    // Candidate blocks were never linked into the FAT.
                    // Restore the clean flag before reporting the failure.
                    refused = Some(error);
                    return Ok(());
                }
                Err(StreamError::Device(error)) => return Err(error),
            }
            s.publish_chain(&chain[..count])?;
            s.save_directory()?;
            s.release_cached(old_count)
        })?;
        if let Some(error) = refused {
            return Err(error);
        }
        self.files[slot] = Some(file);
        Ok(())
    }
    pub fn rename(&mut self, id: u64, name: Name) -> Result<(), Error> {
        self.rename_in(id, 0, name)
    }
    pub fn rename_path(&mut self, id: u64, path: &[u16]) -> Result<(), Error> {
        let (parent, name) = self.destination(path)?;
        self.rename_in(id, parent, name)
    }
    /// The namespace owner has admitted replacement of a closed target.
    /// Bind that identity to the requested long name before freeing anything.
    pub fn rename_over_path(&mut self, id: u64, path: &[u16], target: u64) -> Result<(), Error> {
        self.ready()?;
        if self.layout.format != Format::Fat32 || id == target {
            return Err(Error::Unsupported);
        }
        let (parent, name) = self.destination(path)?;
        let src = self.slot(id)?;
        let dst = self.slot(target)?;
        let source = self.files[src].unwrap();
        let old = self.files[dst].unwrap();
        if source.directory() || old.directory() || old.entry.basic.attributes & 1 != 0 {
            return Err(Error::Unsupported);
        }
        if old.parent != parent || !old.entry.name.eq_insensitive(&name) {
            return Err(Error::Missing);
        }

        // Two terminating FAT chains intersect iff their last clusters
        // match. Recheck both, leaving only the old target in read_chain.
        let source_count = self.file_chain(source)?;
        let last = self.storage.read_chain[..source_count].last().copied();
        let count = self.file_chain(old)?;
        if last.is_some() && self.storage.read_chain[..count].last().copied() == last {
            return Err(Error::Corrupt);
        }

        let removal = if source.parent != parent {
            self.stage_directory(source.parent)?;
            Some(self.plan.plan_removal(self.geometry, source)?)
        } else {
            None
        };
        self.stage_directory(parent)?;
        let mut moved = File {
            entry: Entry {
                name,
                ..source.entry
            },
            first: source.first,
            ..old
        };
        if old.entry.name.as_str() == name.as_str() {
            // Reuse the target's complete entry set and alias, even in a
            // full directory. Only its data and basic metadata change.
            self.plan.update(self.geometry, moved);
        } else {
            // A change in spelling may require additional VFAT records.
            self.plan.erase(old);
            let aliases = self.files.iter().flatten().filter(|f| f.entry.id != target);
            moved = self
                .plan
                .insert(self.geometry, self.occupied, moved, aliases)?;
        }

        self.mutate(|s| {
            s.save_directory()?;
            if let Some(removal) = removal {
                removal.commit(&mut s.device)?;
            } else {
                // Both names can share a sector. Erase from the newly
                // flushed image so the replacement cannot be reverted.
                s.plan.copy_from(s.root);
                s.plan.erase(source);
                s.save_directory()?;
            }
            s.release_cached(count)
        })?;
        self.files[src] = Some(moved);
        self.files[dst] = None;
        self.count -= 1;
        Ok(())
    }

    fn rename_in(&mut self, id: u64, parent: u32, name: Name) -> Result<(), Error> {
        self.ready()?;
        let slot = self.slot(id)?;
        let mut file = self.files[slot].unwrap();
        let moving = file.parent != parent;
        if moving && self.layout.format != Format::Fat32 {
            return Err(Error::Unsupported);
        }
        if self.named(parent, name).is_some_and(|i| i != slot) {
            return Err(Error::Duplicate);
        }
        let old = file;
        file.parent = parent;
        file.entry.name = name;
        if file.directory() {
            // Validate the moved folder first so that following its new
            // parent cannot cycle while checking the descendant paths.
            file.path(&self.files, None, self.letter, &mut [0; 512])?;
            for f in self.files.iter().flatten().filter(|f| f.entry.id != id) {
                f.path(&self.files, Some(&file), self.letter, &mut [0; 512])?;
            }
        }
        let parent_update = if moving && file.directory() {
            Some(directory::ParentUpdate::prepare(
                &mut self.device,
                self.geometry,
                &old,
                parent,
            )?)
        } else {
            None
        };
        self.stage_directory(old.parent)?;
        let removal = if moving {
            let removal = self.plan.plan_removal(self.geometry, old)?;
            self.stage_directory(parent)?;
            Some(removal)
        } else {
            self.plan.erase(old);
            None
        };
        let aliases = self.files.iter().flatten().filter(|f| f.entry.id != id);
        let file = self
            .plan
            .insert(self.geometry, self.occupied, file, aliases)?;
        // Flush the new name and any changed parent link before removing
        // the old name. All writes share one dirty interval. Failure
        // poisons the mount and must never free the shared chain.
        self.mutate(|s| {
            s.save_directory()?;
            if let Some(update) = parent_update {
                update.commit(&mut s.device)?;
            }
            if let Some(removal) = removal {
                removal.commit(&mut s.device)?;
            }
            Ok(())
        })?;
        self.files[slot] = Some(file);
        Ok(())
    }
    pub fn remove(&mut self, id: u64) -> Result<(), Error> {
        self.ready()?;
        let slot = self.slot(id)?;
        let file = self.files[slot].unwrap();
        let count = if file.directory() {
            if self
                .files
                .iter()
                .flatten()
                .any(|child| child.parent == file.first)
            {
                return Err(Error::Unsupported);
            }
            self.stage_directory(file.first)?;
            let dir = &*self.root;
            self.storage.read_key = None;
            self.storage.read_chain[..dir.cluster_len]
                .copy_from_slice(&dir.clusters[..dir.cluster_len]);
            dir.cluster_len
        } else {
            self.file_chain(file)?
        };
        self.stage_directory(file.parent)?;
        self.plan.erase(file);
        self.mutate(|s| {
            s.save_directory()?;
            s.release_cached(count)
        })?;
        self.files[slot] = None;
        self.count -= 1;
        Ok(())
    }
    pub fn replace_file(
        &mut self,
        source: u64,
        destination: u64,
        backup: Name,
    ) -> Result<Basic, Error> {
        self.replace_in(source, destination, 0, backup)
    }
    pub fn replace_path(
        &mut self,
        source: u64,
        destination: u64,
        path: &[u16],
    ) -> Result<Basic, Error> {
        let (parent, name) = self.destination(path)?;
        self.replace_in(source, destination, parent, name)
    }
    fn replace_in(
        &mut self,
        source: u64,
        destination: u64,
        parent: u32,
        backup: Name,
    ) -> Result<Basic, Error> {
        self.ready()?;
        if source == destination {
            return Err(Error::Range);
        }
        if self.named(parent, backup).is_some() {
            return Err(Error::Duplicate);
        }
        let src = self.slot(source)?;
        let dst = self.slot(destination)?;
        let mut a = self.files[src].unwrap();
        let mut b = self.files[dst].unwrap();
        if a.directory() || b.directory() || a.parent != parent || b.parent != parent {
            return Err(Error::Unsupported);
        }
        self.stage_directory(parent)?;
        self.plan.erase(a);
        self.plan.erase(b);
        a.entry.name = b.entry.name;
        a.entry.basic.times[0] = b.entry.basic.times[0];
        b.entry.name = backup;
        let aliases = self
            .files
            .iter()
            .flatten()
            .filter(|f| f.entry.id != source && f.entry.id != destination);
        // Reserve each planned long name when assigning its peer's alias.
        let b = self
            .plan
            .insert(self.geometry, self.occupied, b, aliases.clone().chain([&a]))?;
        let a = self
            .plan
            .insert(self.geometry, self.occupied, a, aliases.chain([&b]))?;
        self.mutate(|s| s.save_directory())?;
        self.files[src] = Some(a);
        self.files[dst] = Some(b);
        Ok(a.entry.basic)
    }
    pub fn flush(&mut self) -> Result<(), Error> {
        self.ready()?;
        self.device.flush().inspect_err(|_| self.poisoned = true)
    }
}

#[cfg(test)]
mod tests;
