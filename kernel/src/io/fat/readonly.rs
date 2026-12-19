//! Read-only FAT hierarchy without a resident per-file catalog. Mount
//! validates all metadata/cluster ownership, but retains only geometry
//! and one directory/chain working set; the mount claim bitmap is temporary.
use super::super::{
    foreign::{Entry, ID_BASE, Layout, LookupError, MOUNT_PREFIX, Name, resolve_path},
    storage::{Block, Error, SECTOR, read_runs},
};
use super::{
    FatBuffers, FatStorage, File,
    directory::{self, Root},
    format::*,
};

const DIRECTORY_SLOTS: usize = DIRECTORY_SECTORS * SECTOR / 32;
// The low 16 bits of the immutable file ID hold the one-based slot.
const _: () = assert!(DIRECTORY_SLOTS <= u16::MAX as usize);
const DEPTH: usize = 64;

fn identifier(letter: u16, parent: u32, slot: usize) -> u64 {
    // The first entry-set slot, including any long-name records, is an
    // immutable identity within its parent directory's first cluster.
    ID_BASE | (u64::from(letter) << 48) | (u64::from(parent) << 16) | (slot as u64 + 1)
}
fn is_directory(file: File) -> bool {
    file.entry.basic.attributes & 16 != 0
}
fn fingerprint(name: Name) -> u64 {
    name.units()
        .map(deados_filename::upper)
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        })
}
#[derive(Clone, Copy)]
struct Seen {
    names: [u64; 2],
    slot: usize,
}

/// Validate one directory's children without storing their paths or
/// metadata. Fingerprints are just a filter: any collision is checked
/// against the original entry set, so hash equality cannot reject a name.
fn validate_directory(
    device: &mut impl Block,
    g: Geometry,
    root: &Root,
    letter: u16,
    child: Option<(u32, u32)>,
    path_len: usize,
    claimed: &mut [u8],
) -> Result<usize, Error> {
    let mut seen = [Seen {
        names: [0; 2],
        slot: 0,
    }; DIRECTORY_SLOTS];
    let mut count = 0;
    root.walk(g, letter, true, child, |file| {
        if path_len + 1 + file.entry.name.unit_len() > 512 {
            return Err(Error::Unsupported);
        }
        let alias = directory::decode_short(&file.alias, 0)?;
        let names = [fingerprint(file.entry.name), fingerprint(alias)];
        for prior in &seen[..count] {
            if names.iter().any(|hash| prior.names.contains(hash)) {
                let other = root
                    .next_record(g, letter, child, prior.slot)?
                    .ok_or(Error::Corrupt)?;
                if directory::conflicts(&file, &other)? {
                    return Err(Error::Corrupt);
                }
            }
        }
        if count == seen.len() {
            return Err(Error::Corrupt);
        }
        seen[count] = Seen {
            names,
            slot: file.start,
        };
        count += 1;
        if !is_directory(file) {
            // Claims reject a cycle; the length bounds the walk.
            let count = file.entry.length.div_ceil(g.bytes());
            let walked = Reader::new(device, g)
                .walk(file.first, count, |_, cluster| claim(claimed, cluster))?;
            if walked != Some(count) {
                return Err(Error::Corrupt);
            }
        }
        Ok(())
    })?;
    Ok(count)
}

#[derive(Clone, Copy)]
struct Frame {
    first: u32,
    child: Option<(u32, u32)>,
    path_len: usize,
    next: usize,
    entered: bool,
}
impl Frame {
    const EMPTY: Self = Self {
        first: 0,
        child: None,
        path_len: 0,
        next: 0,
        entered: false,
    };
}
fn validate_tree(
    device: &mut impl Block,
    g: Geometry,
    letter: u16,
    storage: &mut FatStorage,
    claimed: &mut [u8],
) -> Result<usize, Error> {
    let claimed = claimed.get_mut(..g.claim_bytes()).ok_or(Error::Full)?;
    claimed.fill(0);
    Reader::new(device, g).validate_header()?;
    let mut stack = [Frame::EMPTY; DEPTH];
    stack[0] = Frame {
        first: g.root_cluster,
        path_len: MOUNT_PREFIX.len() + 2,
        ..Frame::EMPTY
    };
    let mut depth = 1;
    let mut count = 0usize;
    let mut cached = None;
    while depth != 0 {
        let frame = &mut stack[depth - 1];
        if !frame.entered {
            storage
                .root
                .read_directory(device, g, frame.first, claimed)?;
            count = count
                .checked_add(validate_directory(
                    device,
                    g,
                    &storage.root,
                    letter,
                    frame.child,
                    frame.path_len,
                    claimed,
                )?)
                .ok_or(Error::Full)?;
            frame.entered = true;
            cached = Some(frame.first);
        } else if cached != Some(frame.first) {
            // Revisiting an ancestor must not claim its already-owned
            // directory clusters twice. The stopped block owner is immutable.
            storage
                .root
                .read_directory_with(device, g, frame.first, |_| Ok(()))?;
            cached = Some(frame.first);
        }
        let Some(file) = storage
            .root
            .next_record(g, letter, frame.child, frame.next)?
        else {
            depth -= 1;
            continue;
        };
        frame.next = file.start + file.slots;
        if is_directory(file) {
            if depth == DEPTH {
                return Err(Error::Unsupported);
            }
            let first = file.first;
            let dotdot = if frame.first == g.root_cluster {
                0
            } else {
                frame.first
            };
            let path_len = frame.path_len + 1 + file.entry.name.unit_len();
            stack[depth] = Frame {
                first,
                child: Some((first, dotdot)),
                path_len,
                ..Frame::EMPTY
            };
            depth += 1;
        }
    }
    verify_claims(device, g, claimed)?;
    Ok(count)
}

pub struct ReadOnlyFat<'a, D> {
    free: u32,
    device: D,
    pub layout: Layout,
    geometry: Geometry,
    storage: &'a mut FatBuffers,
    root: &'a mut Root,
    count: usize,
    letter: u16,
    cached: Option<u32>,
    enumeration: Option<(Option<u64>, u32)>,
    /// Runs of the chain named by the storage's read key.
    runs: usize,
}
impl<'a, D: Block> ReadOnlyFat<'a, D> {
    /// Size the temporary ownership bitmap before borrowing storage.
    /// Only the mount admission needs it; no volume-sized runtime loan
    /// survives a successful or rejected read-only mount.
    pub fn claim_bytes(device: &mut D, layout: Layout) -> Result<usize, Error> {
        Ok(Geometry::read_only(device, layout)?.claim_bytes())
    }
    pub fn mount(
        mut device: D,
        layout: Layout,
        letter: u16,
        storage: &'a mut FatStorage,
        claimed: &mut [u8],
    ) -> Result<Self, (D, Error)> {
        storage.buffers.read_key = None;
        let result = (|| {
            let g = Geometry::read_only(&mut device, layout)?;
            let count = validate_tree(&mut device, g, letter, storage, claimed)?;
            Ok((g, count))
        })();
        match result {
            Ok((geometry, count)) => Ok(Self {
                free: geometry.count - super::foreign::used_clusters(claimed, geometry.count + 2),
                device,
                layout,
                geometry,
                storage: &mut storage.buffers,
                root: &mut storage.root,
                count,
                letter,
                cached: None,
                enumeration: None,
                runs: 0,
            }),
            Err(error) => Err((device, error)),
        }
    }
    fn load_directory(&mut self, first: u32) -> Result<(), Error> {
        if self.cached == Some(first) {
            return Ok(());
        }
        if first != self.geometry.root_cluster && !self.geometry.cluster(first) {
            return Err(Error::Corrupt);
        }
        self.cached = None;
        self.root
            .read_directory_with(&mut self.device, self.geometry, first, |_| Ok(()))?;
        self.cached = Some(first);
        Ok(())
    }
    fn next_in(&mut self, first: u32, cursor: usize) -> Result<Option<File>, Error> {
        self.load_directory(first)?;
        let child = self.root.child(self.geometry, first)?;
        let entry = self
            .root
            .next_record(self.geometry, self.letter, child, cursor)?;
        Ok(entry.map(|mut file| {
            file.entry.id = identifier(self.letter, first, file.start);
            file
        }))
    }
    fn by_id(&mut self, id: u64) -> Result<File, Error> {
        if id >> 48 != (ID_BASE | (u64::from(self.letter) << 48)) >> 48 {
            return Err(Error::Missing);
        }
        let first = ((id & ((1u64 << 48) - 1)) >> 16) as u32;
        let slot = (id as u16 as usize)
            .checked_sub(1)
            .filter(|&n| n < DIRECTORY_SLOTS)
            .ok_or(Error::Missing)?;
        let file = self.next_in(first, slot)?.ok_or(Error::Missing)?;
        if file.entry.id != id {
            return Err(Error::Missing);
        }
        Ok(file)
    }
    /// Directory lookup is relative to the mounted root. Only the requested
    /// final node is returned; the canonical path is built from actual names.
    pub fn lookup(
        &mut self,
        path: &[u16],
        insensitive: bool,
        canonical: &mut [u16; 512],
    ) -> Result<(Entry, usize), LookupError> {
        let format = self.geometry.format;
        let (entry, length, ()) = resolve_path(
            self.letter,
            self.geometry.root_cluster,
            path,
            insensitive,
            canonical,
            |units| super::component(format, units),
            |first, name, insensitive| {
                let mut cursor = 0;
                while let Some(file) = self.next_in(first, cursor)? {
                    if file.match_name(format, &name, insensitive)?.is_some() {
                        return Ok(Some((
                            file.entry,
                            is_directory(file).then_some(file.first),
                            (),
                        )));
                    }
                    cursor = file.start + file.slots;
                }
                Ok(None)
            },
        )?;
        Ok((entry, length))
    }
    pub fn allocation(&self, entry: Entry) -> usize {
        if entry.basic.attributes & 16 != 0 {
            0
        } else {
            entry.length.div_ceil(self.geometry.bytes()) * self.geometry.bytes()
        }
    }
    /// The cursor is a physical directory entry-set boundary, independent
    /// of namespace slot assignment and other handles' enumerations.
    pub fn directory_next(
        &mut self,
        directory: Option<u64>,
        cursor: usize,
    ) -> Result<Option<(Entry, usize, u64)>, Error> {
        Ok(self
            .directory_next_with_short(directory, cursor)?
            .map(|(entry, next, allocation, _)| (entry, next, allocation)))
    }
    pub fn directory_next_with_short(
        &mut self,
        directory: Option<u64>,
        cursor: usize,
    ) -> Result<Option<(Entry, usize, u64, [u16; 12])>, Error> {
        let first = match self.enumeration {
            Some((key, first)) if key == directory && self.cached == Some(first) => first,
            _ => match directory {
                None => self.geometry.root_cluster,
                Some(id) => {
                    let f = self.by_id(id)?;
                    if !is_directory(f) {
                        return Err(Error::Unsupported);
                    }
                    f.first
                }
            },
        };
        let result = self.next_in(first, cursor)?;
        self.enumeration = Some((directory, first));
        result
            .map(|f| {
                Ok((
                    f.entry,
                    f.start + f.slots,
                    self.allocation(f.entry) as u64,
                    f.short_name(self.layout.format)?,
                ))
            })
            .transpose()
    }
    pub fn count(&self) -> usize {
        self.count
    }
    pub fn space(&self) -> (u32, u32, u32) {
        (self.geometry.count, self.free, self.geometry.spc as u32)
    }
    pub fn healthy(&self) -> bool {
        true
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
        let file = self.by_id(id)?;
        if is_directory(file) {
            return Err(Error::Unsupported);
        }
        let g = self.geometry;
        let length = file.entry.length;
        let key = (id, file.first, length);
        let count = length.div_ceil(g.bytes());
        if self.storage.read_key != Some(key) {
            self.storage.read_key = None;
            self.runs = Reader::new(&mut self.device, g).runs(
                file.first,
                count,
                &mut self.storage.read_chain,
            )?;
            self.storage.read_key = Some(key);
        }
        let runs = &self.storage.read_chain[..2 * self.runs];
        let result = action(length, &mut |offset, output| {
            if offset
                .checked_add(output.len())
                .is_none_or(|end| end > length)
            {
                return Err(Error::Range);
            }
            let lba = |cluster| g.sector(cluster);
            read_runs(&mut self.device, runs, g.bytes(), lba, offset, output)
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
    pub fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}
