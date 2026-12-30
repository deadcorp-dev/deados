//! One filesystem owner for live node identity, metadata and donated byte storage.
use crate::drivers::boot_file::Source;
use core::{
    marker::PhantomData,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT_DOMAIN: AtomicU64 = AtomicU64::new(1);
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Directory,
    File,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Name,
    OutsideVolume,
    MissingName,
    MissingPath,
    Directory,
    Capacity,
    Duplicate,
    Foreign,
    ReadOnly,
    Busy,
    Image,
    Deleted,
    DirectoryNotEmpty,
    /// The read-only attribute protects the name from deletion.
    CannotDelete,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Basic {
    pub times: [i64; 4],
    pub attributes: u32,
}
impl Basic {
    /// NORMAL is valid only when no other attribute is present.
    pub fn mark_archived(&mut self) {
        self.attributes = (self.attributes & !0x80) | 0x20;
    }
    pub fn wire(self) -> [u8; 40] {
        let mut out = [0; 40];
        for (dst, time) in out[..32].chunks_exact_mut(8).zip(self.times) {
            dst.copy_from_slice(&time.to_le_bytes());
        }
        out[32..36].copy_from_slice(&self.attributes.to_le_bytes());
        out
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Info {
    pub basic: Basic,
    pub length: Option<u64>,
    pub links: u32,
    /// The media and name accept changes. The read-only attribute is
    /// separate: it limits new opens and deletion, not existing handles.
    pub writable: bool,
    pub read_only: bool,
    pub revision: u64,
    pub deleted: bool,
    pub linked: bool,
    pub descriptions: u32,
    pub images: u32,
    pub sections: u32,
}
#[derive(Debug)]
pub struct Buffers<'a> {
    pub name: &'a mut [u16],
    pub data: &'a mut [u8],
}
enum Path<'a> {
    Borrowed(&'a [u16]),
    Owned { units: &'a mut [u16], length: usize },
}
impl Path<'_> {
    fn units(&self) -> &[u16] {
        match self {
            Self::Borrowed(units) => units,
            Self::Owned { units, length } => &units[..*length],
        }
    }
}
enum Data<'a> {
    Directory(Option<&'a mut [u8]>),
    Immutable(Source<'a>),
    Writable {
        bytes: &'a mut [u8],
        length: usize,
        // A persistent file has an independent storage limit and may have
        // no resident bytes. Donated in-memory test/files retain their full
        // buffer and never participate in eviction.
        limit: usize,
        persistent: bool,
    },
}
impl Data<'_> {
    fn kind(&self) -> Kind {
        if matches!(self, Self::Directory(_)) {
            Kind::Directory
        } else {
            Kind::File
        }
    }
    fn length(&self) -> Option<u64> {
        match self {
            Self::Directory(_) => None,
            Self::Immutable(source) => Some(source.len()),
            Self::Writable { length, .. } => Some(*length as u64),
        }
    }
}
struct Entry<'a> {
    name: Path<'a>,
    data: Data<'a>,
    basic: Basic,
    revision: u64,
    descriptions: u32,
    images: u32,
    sections: u32,
    section_writers: u32,
    deleted: bool,
    delete_on_close: bool,
    linked: bool,
    mount: bool,
    media_read_only: bool,
    lazy: bool,
    links: u32,
    id: u64,
}
/// A data-section owner pins the file separately from an executable image.
#[derive(Debug)]
#[must_use = "release through the owning volume"]
pub struct SectionLease<'a> {
    node: Node<'a>,
    writable: bool,
}
impl<'a> SectionLease<'a> {
    pub fn node(&self) -> Node<'a> {
        self.node
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Node<'a> {
    domain: u64,
    index: usize,
    generation: u64,
    id: u64,
    kind: Kind,
    lifetime: PhantomData<&'a [u8]>,
}
impl Node<'_> {
    pub fn identifier(self) -> u64 {
        self.id
    }
    pub fn volume_identifier(self) -> u64 {
        self.domain
    }
    pub fn same_file(self, other: Self) -> bool {
        self.domain == other.domain
            && self.index == other.index
            && self.generation == other.generation
    }
    pub fn kind(self) -> Kind {
        self.kind
    }
}
pub struct Volume<'a, const N: usize> {
    domain: u64,
    root: &'a [u16],
    entries: [Option<Entry<'a>>; N],
    generations: [u64; N],
    free: [Option<Buffers<'a>>; N],
    /// When each on-demand entry was last installed or found, so the
    /// least recently used one is retired first.
    used: [u64; N],
    clock: u64,
}
// DOSFS and the boot namespace retain their ASCII contract. External
// providers validate each component against their own disk format.
fn supported_name(path: &[u16]) -> bool {
    path.iter().all(|&u| u <= 127)
        || (matches!(super::foreign::volume_path(path), Ok(Some(_)))
            && core::char::decode_utf16(path.iter().copied()).all(|c| c.is_ok()))
}
/// `path` names an entry inside the directory `parent`.
fn below(path: &[u16], parent: &[u16]) -> bool {
    path.len() > parent.len()
        && path[parent.len()] == 92
        && equal(&path[..parent.len()], parent, true)
}
fn equal(a: &[u16], b: &[u16], insensitive: bool) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a == b || (insensitive && deados_filename::upper(*a) == deados_filename::upper(*b))
        })
}
fn valid(path: &[u16]) -> bool {
    path.first() == Some(&92)
        && path.last() != Some(&92)
        && !path.contains(&0)
        && !path
            .iter()
            .any(|u| matches!(*u, 34 | 42 | 47 | 58 | 60 | 62 | 63 | 124))
        && !path.windows(2).any(|p| p == [92, 92])
        && !path.split(|u| *u == 92).any(|p| p == [46] || p == [46, 46])
}
impl<'a, const N: usize> Volume<'a, N> {
    pub fn new(root: &'a [u16]) -> Result<Self, Error> {
        if N == 0
            || N > u32::MAX as usize
            || root.len() > 1024
            || !valid(root)
            || root.iter().any(|u| *u > 127)
        {
            return Err(Error::Name);
        }
        let mut current = NEXT_DOMAIN.load(Ordering::Relaxed);
        let domain = loop {
            let next = current.checked_add(1).ok_or(Error::Capacity)?;
            match NEXT_DOMAIN.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break current,
                Err(actual) => current = actual,
            }
        };
        let mut entries = core::array::from_fn(|_| None);
        entries[0] = Some(Entry {
            name: Path::Borrowed(root),
            data: Data::Directory(None),
            basic: Basic {
                times: [0; 4],
                attributes: 16,
            },
            revision: 0,
            descriptions: 0,
            images: 0,
            sections: 0,
            section_writers: 0,
            deleted: false,
            delete_on_close: false,
            linked: true,
            mount: false,
            media_read_only: false,
            lazy: false,
            links: 1,
            id: 1,
        });
        Ok(Self {
            domain,
            root,
            entries,
            generations: [1; N],
            free: core::array::from_fn(|_| None),
            used: [0; N],
            clock: 0,
        })
    }
    fn node(&self, index: usize) -> Node<'a> {
        let entry = self.entries[index].as_ref().unwrap();
        Node {
            domain: self.domain,
            index,
            generation: self.generations[index],
            id: entry.id,
            kind: entry.data.kind(),
            lifetime: PhantomData,
        }
    }
    fn entry(&self, node: Node<'a>) -> Result<&Entry<'a>, Error> {
        if node.domain != self.domain || self.generations.get(node.index) != Some(&node.generation)
        {
            return Err(Error::Foreign);
        }
        self.entries[node.index].as_ref().ok_or(Error::Foreign)
    }
    fn entry_mut(&mut self, node: Node<'a>) -> Result<&mut Entry<'a>, Error> {
        self.entry(node)?;
        Ok(self.entries[node.index].as_mut().unwrap())
    }
    fn find(&self, path: &[u16], insensitive: bool) -> Option<usize> {
        self.entries.iter().position(|e| {
            e.as_ref().is_some_and(|e| {
                // Lazy providers resolve Unicode using their own collation
                // before installing the canonical spelling in this cache.
                let stored = e.name.units();
                if !e.linked || stored.len() != path.len() {
                    return false;
                }
                if e.lazy && insensitive {
                    return stored.iter().zip(path).all(|(&a, &b)| {
                        a == b
                            || (a <= 127 && b <= 127 && (a as u8).eq_ignore_ascii_case(&(b as u8)))
                    });
                }
                equal(stored, path, insensitive)
            })
        })
    }
    fn in_volume(&self, path: &[u16], insensitive: bool) -> bool {
        path.len() >= self.root.len()
            && equal(&path[..self.root.len()], self.root, insensitive)
            && (path.len() == self.root.len() || path[self.root.len()] == 92)
    }
    fn admit_name(&self, path: &[u16]) -> Result<(), Error> {
        if path.len() > 1024 || !valid(path) || !supported_name(path) {
            return Err(Error::Name);
        }
        if !self.in_volume(path, true) || path.len() == self.root.len() {
            return Err(Error::OutsideVolume);
        }
        Ok(())
    }
    fn available(&self) -> Result<usize, Error> {
        self.entries
            .iter()
            .position(|e| e.is_none())
            .ok_or(Error::Capacity)
    }
    fn fresh_id(&self, index: usize) -> Result<u64, Error> {
        self.generations[index]
            .checked_sub(1)
            .and_then(|g| g.checked_mul(1u64 << 32))
            .and_then(|g| g.checked_add(index as u64 + 1))
            .ok_or(Error::Capacity)
    }
    pub fn add_file(
        &mut self,
        path: &'a [u16],
        bytes: &'a [u8],
        basic: Basic,
    ) -> Result<(), Error> {
        self.prepare_file(path, basic)?;
        let index = self.available()?;
        self.entries[index] = Some(Entry {
            name: Path::Borrowed(path),
            data: Data::Immutable(Source::new(bytes)),
            basic,
            revision: 0,
            descriptions: 0,
            images: 0,
            sections: 0,
            section_writers: 0,
            deleted: false,
            delete_on_close: false,
            linked: true,
            mount: false,
            media_read_only: false,
            lazy: false,
            links: 1,
            id: self.fresh_id(index)?,
        });
        Ok(())
    }
    /// Install a private, fixed-capacity RAM copy with the same parent
    /// directory rules as an immutable boot file.
    pub fn add_resident_file(
        &mut self,
        path: &'a [u16],
        bytes: &[u8],
        basic: Basic,
        buffers: Buffers<'a>,
    ) -> Result<Node<'a>, Error> {
        if buffers.name.len() < path.len() || buffers.data.len() < bytes.len() {
            return Err(Error::Capacity);
        }
        self.prepare_file(path, basic)?;
        self.donate(buffers).map_err(|_| Error::Capacity)?;
        self.install_owned(path, Kind::File, basic, bytes, None)
    }
    fn prepare_file(&mut self, path: &'a [u16], basic: Basic) -> Result<(), Error> {
        if basic.attributes & 16 != 0 {
            return Err(Error::Name);
        }
        self.prepare_boot_path(path)
    }
    /// Create a fixed boot directory whose new children belong to the
    /// data volume. Implicit ancestors and immutable files stay read-only.
    pub fn add_boot_directory(&mut self, path: &'a [u16]) -> Result<(), Error> {
        self.prepare_boot_path(path)?;
        self.mount_directory(path, true).map(|_| ())
    }
    fn prepare_boot_path(&mut self, path: &'a [u16]) -> Result<(), Error> {
        self.admit_name(path)?;
        if self.find(path, true).is_some() {
            return Err(Error::Duplicate);
        }
        let mut needed = 1;
        for at in self.root.len() + 1..path.len() {
            if path[at] == 92 {
                match self.find(&path[..at], true) {
                    Some(i) if self.entries[i].as_ref().unwrap().data.kind() != Kind::Directory => {
                        return Err(Error::MissingPath);
                    }
                    Some(_) => {}
                    None => needed += 1,
                }
            }
        }
        if self.entries.iter().filter(|e| e.is_none()).count() < needed {
            return Err(Error::Capacity);
        }
        for at in self.root.len() + 1..path.len() {
            if path[at] == 92 && self.find(&path[..at], true).is_none() {
                let index = self.available()?;
                self.entries[index] = Some(Entry {
                    name: Path::Borrowed(&path[..at]),
                    data: Data::Directory(None),
                    basic: Basic {
                        times: [0; 4],
                        attributes: 16,
                    },
                    revision: 0,
                    descriptions: 0,
                    images: 0,
                    sections: 0,
                    section_writers: 0,
                    deleted: false,
                    delete_on_close: false,
                    linked: true,
                    mount: false,
                    media_read_only: false,
                    lazy: false,
                    links: 1,
                    id: self.fresh_id(index)?,
                });
            }
        }
        Ok(())
    }
    /// Allocation units occupied by immutable boot files. External mounts
    /// and the separately accounted writable store are excluded.
    pub fn boot_sectors(&self) -> u64 {
        self.entries.iter().flatten().filter_map(|entry| {
            if let Data::Immutable(source) = &entry.data {
                Some(source.len().div_ceil(512))
            } else {
                None
            }
        }).sum()
    }
    pub fn info(&self, node: Node<'a>) -> Result<Info, Error> {
        let entry = self.entry(node)?;
        Ok(Info {
            basic: entry.basic,
            length: entry.data.length(),
            links: entry.links,
            writable: !entry.media_read_only
                && (entry.mount || matches!(entry.name, Path::Owned { .. })),
            read_only: entry.basic.attributes & 1 != 0,
            revision: entry.revision,
            deleted: entry.deleted,
            linked: entry.linked,
            descriptions: entry.descriptions,
            images: entry.images,
            sections: entry.sections,
        })
    }
    pub fn name(&self, node: Node<'a>) -> Result<&[u16], Error> {
        Ok(self.entry(node)?.name.units())
    }
    pub fn immutable_bytes(&self, node: Node<'a>) -> Option<&'a [u8]> {
        match &self.entry(node).ok()?.data {
            Data::Immutable(source) => Some(source.bytes()),
            _ => None,
        }
    }
    pub fn data(&self, node: Node<'a>) -> Result<&[u8], Error> {
        match &self.entry(node)?.data {
            Data::Immutable(source) => Ok(source.bytes()),
            Data::Writable { bytes, length, .. } => bytes.get(..*length).ok_or(Error::Capacity),
            _ => Err(Error::Directory),
        }
    }
    pub fn read_at(&self, node: Node<'a>, offset: u64, output: &mut [u8]) -> Result<usize, Error> {
        let bytes = self.data(node)?;
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(bytes.len());
        let count = output.len().min(bytes.len() - start);
        output[..count].copy_from_slice(&bytes[start..start + count]);
        Ok(count)
    }
    pub fn donate(&mut self, buffers: Buffers<'a>) -> Result<(), Buffers<'a>> {
        if self.free.iter().filter(|s| s.is_some()).count()
            + self
                .entries
                .iter()
                .flatten()
                .filter(|e| matches!(e.name, Path::Owned { .. }))
                .count()
            >= N
        {
            return Err(buffers);
        }
        if let Some(slot) = self.free.iter_mut().find(|s| s.is_none()) {
            *slot = Some(buffers);
            Ok(())
        } else {
            Err(buffers)
        }
    }
    pub fn install_owned(
        &mut self,
        path: &[u16],
        kind: Kind,
        basic: Basic,
        bytes: &[u8],
        id: Option<u64>,
    ) -> Result<Node<'a>, Error> {
        self.install(path, kind, basic, bytes, bytes.len(), None, id, false)
    }
    /// Publish validated persistent metadata without retaining a file-sized
    /// memory buffer. Names still use the donated, bounded namespace pool.
    pub fn install_persistent(
        &mut self,
        path: &[u16],
        kind: Kind,
        basic: Basic,
        length: usize,
        limit: usize,
        id: u64,
    ) -> Result<Node<'a>, Error> {
        if length > limit {
            return Err(Error::Capacity);
        }
        self.install(path, kind, basic, &[], length, Some(limit), Some(id), false)
    }
    /// A filesystem import whose storage is read-only independently of
    /// the per-file READONLY attribute. It still participates in persistent
    /// cache, image and read-only data-section access.
    pub fn install_read_only_persistent(
        &mut self,
        path: &[u16],
        basic: Basic,
        length: usize,
        limit: usize,
        id: u64,
    ) -> Result<Node<'a>, Error> {
        let node = self.install_persistent(path, Kind::File, basic, length, limit, id)?;
        self.entry_mut(node)?.media_read_only = true;
        Ok(node)
    }
    /// A validated foreign directory, with an owned namespace name and no
    /// writable mount permission. It is installed before publishing the root.
    pub fn install_read_only_directory(
        &mut self,
        path: &[u16],
        basic: Basic,
        id: u64,
    ) -> Result<Node<'a>, Error> {
        let node = self.install_persistent(path, Kind::Directory, basic, 0, 0, id)?;
        self.entry_mut(node)?.media_read_only = true;
        Ok(node)
    }
    /// Materialize immutable metadata without requiring resident ancestors.
    pub fn install_lazy_read_only(
        &mut self,
        path: &[u16],
        kind: Kind,
        basic: Basic,
        length: usize,
        limit: usize,
        id: u64,
        links: u32,
    ) -> Result<Node<'a>, Error> {
        self.install_lazy(path, kind, basic, length, limit, id, links, false)
    }
    /// Materialize on-demand metadata without requiring resident ancestors.
    /// A writable node's bytes and name belong to its storage provider.
    pub fn install_lazy(
        &mut self,
        path: &[u16],
        kind: Kind,
        basic: Basic,
        length: usize,
        limit: usize,
        id: u64,
        links: u32,
        writable: bool,
    ) -> Result<Node<'a>, Error> {
        if length > limit {
            return Err(Error::Capacity);
        }
        if links == 0 || kind == Kind::Directory && links != 1 {
            return Err(Error::Name);
        }
        let node = self.install(path, kind, basic, &[], length, Some(limit), Some(id), true)?;
        let entry = self.entry_mut(node)?;
        entry.links = links;
        entry.media_read_only = !writable;
        Ok(node)
    }
    /// The namespace holds one resident owner for each read-only file
    /// ID, even when the storage provider validates multiple paths.
    pub fn lazy_node_by_id(&self, id: u64) -> Option<Node<'a>> {
        self.entries
            .iter()
            .position(|entry| {
                entry
                    .as_ref()
                    .is_some_and(|e| e.lazy && e.id == id && e.linked && !e.deleted)
            })
            .map(|i| self.node(i))
    }
    pub fn is_lazy(&self, node: Node<'a>) -> Result<bool, Error> {
        Ok(self.entry(node)?.lazy)
    }
    pub fn lazy_count(&self) -> usize {
        self.entries.iter().flatten().filter(|e| e.lazy).count()
    }
    /// The least recently used on-demand entry that nothing holds open.
    /// An operation that has just made a directory resident keeps it
    /// while it installs the entries it needs below it.
    pub fn idle_lazy(&self) -> Option<Node<'a>> {
        (0..N)
            .filter(|&i| {
                self.entries[i].as_ref().is_some_and(|e| {
                    e.lazy && e.descriptions == 0 && e.images == 0 && e.sections == 0
                })
            })
            .min_by_key(|&i| self.used[i])
            .map(|i| self.node(i))
    }
    /// Mark an on-demand entry as just used.
    pub fn touch(&mut self, node: Node<'a>) {
        if self.entry(node).is_ok_and(|e| e.lazy) {
            self.clock += 1;
            self.used[node.index] = self.clock;
        }
    }
    pub fn retire_lazy(&mut self, node: Node<'a>) -> Result<(), Error> {
        if !self.is_lazy(node)? {
            return Err(Error::ReadOnly);
        }
        self.remove(node)
    }
    fn install(
        &mut self,
        path: &[u16],
        kind: Kind,
        basic: Basic,
        bytes: &[u8],
        length: usize,
        limit: Option<usize>,
        id: Option<u64>,
        lazy: bool,
    ) -> Result<Node<'a>, Error> {
        if lazy {
            if path.len() > 1024
                || !valid(path)
                || core::char::decode_utf16(path.iter().copied()).any(|c| c.is_err())
            {
                return Err(Error::Name);
            }
            if !self.in_volume(path, true) || path.len() == self.root.len() {
                return Err(Error::OutsideVolume);
            }
        } else {
            self.admit_name(path)?;
        }
        if self.find(path, true).is_some() {
            return Err(Error::Duplicate);
        }
        let index = self.available()?;
        let pool = self
            .free
            .iter()
            .position(|b| {
                b.as_ref().is_some_and(|b| {
                    path.len() <= b.name.len()
                        && bytes.len() <= b.data.len()
                        && (limit.is_none() || b.data.is_empty())
                })
            })
            .ok_or(Error::Capacity)?;
        let id = match id {
            Some(id) => id,
            None => self.fresh_id(index)?,
        };
        if id == 0 || self.entries.iter().flatten().any(|e| e.id == id) {
            return Err(Error::Duplicate);
        }
        if kind == Kind::Directory && length != 0 {
            return Err(Error::Directory);
        }
        let buffers = self.free[pool].take().unwrap();
        buffers.name[..path.len()].copy_from_slice(path);
        buffers.data.fill(0);
        buffers.data[..bytes.len()].copy_from_slice(bytes);
        self.entries[index] = Some(Entry {
            name: Path::Owned {
                units: buffers.name,
                length: path.len(),
            },
            data: if kind == Kind::Directory {
                Data::Directory(Some(buffers.data))
            } else {
                Data::Writable {
                    limit: limit.unwrap_or(buffers.data.len()),
                    persistent: limit.is_some(),
                    bytes: buffers.data,
                    length,
                }
            },
            basic: Basic {
                attributes: if kind == Kind::Directory {
                    basic.attributes | 16
                } else {
                    basic.attributes & !16
                },
                ..basic
            },
            revision: 0,
            descriptions: 0,
            images: 0,
            sections: 0,
            section_writers: 0,
            deleted: false,
            delete_on_close: false,
            linked: true,
            mount: false,
            media_read_only: lazy,
            lazy,
            links: 1,
            id,
        });
        let node = self.node(index);
        self.touch(node);
        Ok(node)
    }
    /// Persistent entries are metadata only; their byte owner is the
    /// mounted-volume page cache. In-memory donations remain independent.
    pub fn persistent(&self, node: Node<'a>) -> Result<bool, Error> {
        Ok(matches!(
            self.entry(node)?.data,
            Data::Writable {
                persistent: true,
                ..
            }
        ))
    }
    pub fn can_publish_persistent(&self, node: Node<'a>, length: usize) -> Result<(), Error> {
        let info = self.info(node)?;
        if info.images != 0 || info.sections != 0 {
            return Err(Error::Busy);
        }
        if !info.writable {
            return Err(Error::ReadOnly);
        }
        if !self.persistent(node)? {
            return Err(Error::ReadOnly);
        }
        if length > self.capacity(node)? {
            return Err(Error::Capacity);
        }
        info.revision.checked_add(1).ok_or(Error::Capacity)?;
        Ok(())
    }
    /// Only called after the data owner has successfully published every
    /// byte (durable storage, or a fully retained unlinked file).
    pub fn publish_persistent(
        &mut self,
        node: Node<'a>,
        length: usize,
        basic: Basic,
    ) -> Result<(), Error> {
        self.can_publish_persistent(node, length)?;
        let e = self.entry_mut(node)?;
        let Data::Writable { length: old, .. } = &mut e.data else {
            unreachable!()
        };
        *old = length;
        e.basic = basic;
        e.revision += 1;
        Ok(())
    }
    /// Roll back an import before the mount root is published. Read-only
    /// attributes must not prevent retirement of a never-opened node.
    pub fn discard_import(&mut self, node: Node<'a>) -> Result<(), Error> {
        let entry = self.entry(node)?;
        if !self.persistent(node)?
            && !(matches!(&entry.data, Data::Directory(Some(data)) if data.is_empty())
                && matches!(entry.name, Path::Owned { .. }))
        {
            return Err(Error::ReadOnly);
        }
        self.remove(node)
    }
    pub fn mount_busy(&self, path: &[u16]) -> Result<bool, Error> {
        self.mount_state(path).map(|(_, busy)| busy)
    }
    fn mount_state(&self, path: &[u16]) -> Result<(usize, bool), Error> {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.as_ref().is_some_and(|e| e.name.units() == path))
            .ok_or(Error::MissingPath)?;
        let root = self.entries[index].as_ref().unwrap();
        if index == 0
            || !(root.media_read_only || root.mount)
            || root.lazy
            || !matches!(root.name, Path::Borrowed(_))
            || !matches!(root.data, Data::Directory(None))
        {
            return Err(Error::ReadOnly);
        }
        let mut busy = root.descriptions != 0 || root.images != 0 || root.sections != 0;
        for child in self
            .entries
            .iter()
            .flatten()
            .filter(|e| below(e.name.units(), path))
        {
            busy |= child.descriptions != 0 || child.images != 0 || child.sections != 0;
            let owned = matches!(child.name, Path::Owned { .. });
            // Writable on-demand volumes have writable lazy children.
            let expected = if child.lazy {
                root.mount || child.media_read_only
            } else {
                root.mount
                    && matches!(
                        child.data,
                        Data::Writable {
                            persistent: true,
                            ..
                        } | Data::Directory(Some(_))
                    )
            };
            if !owned || !expected {
                return Err(Error::Busy);
            }
        }
        Ok((index, busy))
    }
    /// Hide a removable root and all its file names immediately.
    /// Keep their identities reserved until the last open file, image and
    /// section is gone. The caller retains the filesystem during that wait.
    pub fn withdraw_mount(&mut self, path: &[u16]) -> Result<bool, Error> {
        let (index, busy) = self.mount_state(path)?;
        for (i, entry) in self.entries.iter_mut().enumerate() {
            let Some(e) = entry else { continue };
            if i == index || below(e.name.units(), path) {
                e.linked = false;
                e.media_read_only = true;
            }
        }
        if busy {
            return Ok(false);
        }
        for i in 0..N {
            if self.entries[i]
                .as_ref()
                .is_some_and(|e| below(e.name.units(), path))
            {
                self.remove(self.node(i))?;
            }
        }
        self.generations[index] = self.generations[index]
            .checked_add(1)
            .ok_or(Error::Capacity)?;
        self.entries[index] = None;
        Ok(true)
    }
    /// Publish a volume mount point without giving it an ordinary
    /// writable name buffer or a removable on-disk file identity.
    pub fn mount_directory(&mut self, path: &'a [u16], writable: bool) -> Result<Node<'a>, Error> {
        self.admit_name(path)?;
        if self
            .entries
            .iter()
            .flatten()
            .any(|e| equal(e.name.units(), path, true))
        {
            return Err(Error::Duplicate);
        }
        self.parent(path)?;
        let index = self.available()?;
        self.entries[index] = Some(Entry {
            name: Path::Borrowed(path),
            data: Data::Directory(None),
            basic: Basic {
                times: [0; 4],
                attributes: 16,
            },
            revision: 0,
            descriptions: 0,
            images: 0,
            sections: 0,
            section_writers: 0,
            deleted: false,
            delete_on_close: false,
            linked: true,
            mount: writable,
            media_read_only: !writable,
            lazy: false,
            links: 1,
            id: self.fresh_id(index)?,
        });
        Ok(self.node(index))
    }
    /// Persistent data storage makes the system root a writable directory
    /// for new files without making the immutable boot modules writable.
    pub fn allow_root_creation(&mut self) {
        self.entries[0].as_mut().unwrap().mount = true;
    }
    pub fn parent(&self, path: &[u16]) -> Result<Node<'a>, Error> {
        let end = path.iter().rposition(|u| *u == 92).ok_or(Error::Name)?;
        let node = self
            .lookup(None, &path[..end], true)
            .map_err(|_| Error::MissingPath)?;
        if node.kind() != Kind::Directory {
            return Err(Error::MissingPath);
        }
        Ok(node)
    }
    pub fn can_create(&self, path: &[u16]) -> Result<(), Error> {
        self.admit_name(path)?;
        if let Some(index) = self.find(path, true) {
            return Err(if self.entries[index].as_ref().unwrap().deleted {
                Error::Deleted
            } else {
                Error::Duplicate
            });
        }
        if !self.info(self.parent(path)?)?.writable {
            return Err(Error::ReadOnly);
        }
        self.available()?;
        if !self
            .free
            .iter()
            .any(|s| s.as_ref().is_some_and(|b| b.name.len() >= path.len()))
        {
            return Err(Error::Capacity);
        }
        Ok(())
    }
    pub fn can_supersede(&self, node: Node<'a>, path: &[u16]) -> Result<(), Error> {
        self.can_rename(node, path)?;
        self.can_delete(node)?;
        if self.info(node)?.descriptions == 0 {
            return Ok(());
        }
        self.available()?;
        if !self
            .free
            .iter()
            .any(|b| b.as_ref().is_some_and(|b| b.name.len() >= path.len()))
        {
            return Err(Error::Capacity);
        }
        Ok(())
    }
    pub fn retain(&mut self, node: Node<'a>) -> Result<(), Error> {
        let e = self.entry_mut(node)?;
        if e.deleted {
            return Err(Error::Deleted);
        }
        e.descriptions = e.descriptions.checked_add(1).ok_or(Error::Capacity)?;
        Ok(())
    }
    /// An executable mapping retains the file identity independently of open
    /// descriptions. It permits ordinary readers but excludes data mutation
    /// and deletion until the final image view is retired.
    pub fn can_retain_image(&self, node: Node<'a>) -> Result<(), Error> {
        let entry = self.entry(node)?;
        if entry.deleted {
            return Err(Error::Deleted);
        }
        if node.kind() != Kind::File {
            return Err(Error::Directory);
        }
        if entry.section_writers != 0 || entry.delete_on_close {
            return Err(Error::Busy);
        }
        entry.images.checked_add(1).ok_or(Error::Capacity)?;
        Ok(())
    }
    pub fn retain_image(&mut self, node: Node<'a>) -> Result<(), Error> {
        self.can_retain_image(node)?;
        self.entry_mut(node)?.images += 1;
        Ok(())
    }
    pub fn release_image(&mut self, node: Node<'a>) -> Result<(), Error> {
        let entry = self.entry_mut(node)?;
        entry.images = entry.images.checked_sub(1).ok_or(Error::Foreign)?;
        Ok(())
    }
    pub fn retain_section(
        &mut self,
        node: Node<'a>,
        writable: bool,
    ) -> Result<SectionLease<'a>, Error> {
        if writable && !self.info(node)?.writable {
            return Err(Error::ReadOnly);
        }
        let e = self.entry_mut(node)?;
        if e.deleted || !e.linked {
            return Err(Error::Deleted);
        }
        if node.kind() != Kind::File {
            return Err(Error::Directory);
        }
        if e.delete_on_close || writable && e.images != 0 {
            return Err(Error::Busy);
        }
        let sections = e.sections.checked_add(1).ok_or(Error::Capacity)?;
        if writable {
            e.section_writers = e.section_writers.checked_add(1).ok_or(Error::Capacity)?;
        }
        e.sections = sections;
        Ok(SectionLease { node, writable })
    }
    pub fn release_section(&mut self, lease: SectionLease<'a>) -> Result<(), Error> {
        let e = self.entry_mut(lease.node)?;
        let sections = e.sections.checked_sub(1).ok_or(Error::Foreign)?;
        if lease.writable {
            e.section_writers = e.section_writers.checked_sub(1).ok_or(Error::Foreign)?;
        }
        e.sections = sections;
        Ok(())
    }
    /// Both the mapped writer and ordinary file writer must publish through
    /// the cache owner while a section lease exists. Image leases still exclude
    /// every data mutation. Ordinary writes may extend, but cannot shrink, a
    /// live backing (SetEndOfFile/overwrite have separate admission).
    fn admit_cached_publication(
        &self,
        lease: &SectionLease<'a>,
        len: usize,
        mapped_writer: bool,
    ) -> Result<(), Error> {
        let e = self.entry(lease.node)?;
        if e.sections == 0
            || e.deleted
            || !e.linked
            || e.images != 0
            || (mapped_writer && e.section_writers == 0)
        {
            return Err(Error::Foreign);
        }
        if !mapped_writer && !self.info(lease.node)?.writable {
            return Err(Error::ReadOnly);
        }
        let Data::Writable {
            bytes,
            length,
            limit,
            persistent,
        } = &e.data
        else {
            return Err(Error::ReadOnly);
        };
        if len > *limit || (!persistent && len > bytes.len()) {
            return Err(Error::Capacity);
        }
        if len < *length {
            return Err(Error::Busy);
        }
        e.revision.checked_add(1).ok_or(Error::Capacity)?;
        Ok(())
    }
    pub fn can_publish_section(&self, lease: &SectionLease<'a>, len: usize) -> Result<(), Error> {
        self.admit_cached_publication(lease, len, true)
    }
    /// For a successfully admitted ordinary file write whose node has a data
    /// section. Read-only views do not prevent an authorized file handle from
    /// updating the underlying file; the dispatcher updates their backing too.
    pub fn can_publish_cached_write(
        &self,
        lease: &SectionLease<'a>,
        len: usize,
    ) -> Result<(), Error> {
        self.admit_cached_publication(lease, len, false)
    }
    fn publish_cached(
        &mut self,
        lease: &SectionLease<'a>,
        data: &[u8],
        basic: Basic,
        mapped_writer: bool,
    ) -> Result<(), Error> {
        self.admit_cached_publication(lease, data.len(), mapped_writer)?;
        let e = self.entry_mut(lease.node)?;
        let Data::Writable {
            bytes,
            length,
            persistent,
            ..
        } = &mut e.data
        else {
            unreachable!()
        };
        if !*persistent {
            bytes[..data.len()].copy_from_slice(data);
        }
        *length = data.len();
        e.basic = basic;
        e.revision += 1;
        Ok(())
    }
    /// A persistent byte owner has already published the streamed file.
    /// No contiguous data slice is required to update namespace metadata.
    pub fn publish_persistent_section(
        &mut self,
        lease: &SectionLease<'a>,
        len: usize,
        basic: Basic,
        mapped_writer: bool,
    ) -> Result<(), Error> {
        self.admit_cached_publication(lease, len, mapped_writer)?;
        let e = self.entry_mut(lease.node)?;
        let Data::Writable {
            persistent: true,
            length,
            ..
        } = &mut e.data
        else {
            return Err(Error::ReadOnly);
        };
        *length = len;
        e.basic = basic;
        e.revision += 1;
        Ok(())
    }
    pub fn publish_section(
        &mut self,
        lease: &SectionLease<'a>,
        data: &[u8],
        basic: Basic,
    ) -> Result<(), Error> {
        self.publish_cached(lease, data, basic, true)
    }
    pub fn publish_cached_write(
        &mut self,
        lease: &SectionLease<'a>,
        data: &[u8],
        basic: Basic,
    ) -> Result<(), Error> {
        self.publish_cached(lease, data, basic, false)
    }
    pub fn release(&mut self, node: Node<'a>) -> Result<(), Error> {
        let e = self.entry_mut(node)?;
        e.descriptions = e.descriptions.checked_sub(1).ok_or(Error::Foreign)?;
        if e.deleted && e.descriptions == 0 {
            self.remove(node)?;
        }
        Ok(())
    }
    pub fn write_at(
        &mut self,
        node: Node<'a>,
        offset: u64,
        data: &[u8],
        time: i64,
    ) -> Result<(), Error> {
        if self.info(node)?.images != 0 || self.info(node)?.sections != 0 {
            return Err(Error::Busy);
        }
        if !self.info(node)?.writable {
            return Err(Error::ReadOnly);
        }
        let e = self.entry_mut(node)?;
        let next = e.revision.checked_add(1).ok_or(Error::Capacity)?;
        let Data::Writable {
            bytes,
            length,
            limit,
            ..
        } = &mut e.data
        else {
            return Err(Error::Directory);
        };
        let at = usize::try_from(offset).map_err(|_| Error::Capacity)?;
        let end = at
            .checked_add(data.len())
            .filter(|end| *end <= bytes.len().min(*limit))
            .ok_or(Error::Capacity)?;
        if data.is_empty() {
            return Ok(());
        }
        if *length > bytes.len() {
            return Err(Error::Capacity);
        }
        if at > *length {
            bytes[*length..at].fill(0);
        }
        bytes[at..end].copy_from_slice(data);
        *length = (*length).max(end);
        e.revision = next;
        e.basic.times[2] = time;
        e.basic.times[3] = time;
        e.basic.mark_archived();
        Ok(())
    }
    pub fn set_len(&mut self, node: Node<'a>, length: u64, time: i64) -> Result<(), Error> {
        if self.info(node)?.images != 0 || self.info(node)?.sections != 0 {
            return Err(Error::Busy);
        }
        if !self.info(node)?.writable {
            return Err(Error::ReadOnly);
        }
        let e = self.entry_mut(node)?;
        let next = e.revision.checked_add(1).ok_or(Error::Capacity)?;
        let Data::Writable {
            bytes,
            length: old,
            limit,
            ..
        } = &mut e.data
        else {
            return Err(Error::Directory);
        };
        let length = usize::try_from(length)
            .ok()
            .filter(|n| *n <= bytes.len().min(*limit))
            .ok_or(Error::Capacity)?;
        if *old > bytes.len() {
            return Err(Error::Capacity);
        }
        if length > *old {
            bytes[*old..length].fill(0);
        }
        *old = length;
        e.revision = next;
        e.basic.times[2] = time;
        e.basic.times[3] = time;
        e.basic.mark_archived();
        Ok(())
    }
    pub fn capacity(&self, node: Node<'a>) -> Result<usize, Error> {
        match &self.entry(node)?.data {
            Data::Writable { limit, .. } => Ok(*limit),
            _ => Err(Error::ReadOnly),
        }
    }
    pub fn can_rename(&self, node: Node<'a>, path: &[u16]) -> Result<(), Error> {
        self.can_rename_over(node, path, None)
    }
    pub fn can_rename_over(
        &self,
        node: Node<'a>,
        path: &[u16],
        target: Option<Node<'a>>,
    ) -> Result<(), Error> {
        self.admit_name(path)?;
        let e = self.entry(node)?;
        if e.deleted {
            return Err(Error::Deleted);
        }
        if e.sections != 0 {
            return Err(Error::Busy);
        }
        if !self.info(node)?.writable {
            return Err(Error::ReadOnly);
        }
        let Path::Owned { units, length } = &e.name else {
            return Err(Error::ReadOnly);
        };
        if path.len() > units.len() {
            return Err(Error::Capacity);
        }
        e.revision.checked_add(1).ok_or(Error::Capacity)?;
        if node.kind() == Kind::Directory {
            // Everything below moves with the directory. Windows refuses
            // the move while anything below is open, and refuses a
            // destination inside the directory itself.
            let name = &units[..*length];
            if target.is_some() || below(path, name) {
                return Err(Error::ReadOnly);
            }
            for child in self.entries.iter().flatten() {
                if !below(child.name.units(), name) {
                    continue;
                }
                let Path::Owned { units, length } = &child.name else {
                    return Err(Error::ReadOnly);
                };
                if child.mount
                    || child.descriptions != 0
                    || child.images != 0
                    || child.sections != 0
                {
                    return Err(Error::ReadOnly);
                }
                let moved = path.len() + *length - name.len();
                if moved > 1024 || moved > units.len() {
                    return Err(Error::Capacity);
                }
                child.revision.checked_add(1).ok_or(Error::Capacity)?;
            }
        }
        if !self.info(self.parent(path)?)?.writable {
            return Err(Error::ReadOnly);
        }
        match (self.find(path, true), target) {
            (Some(index), Some(target))
                if index != node.index && self.node(index).same_file(target) =>
            {
                if target.kind() != Kind::File {
                    return Err(Error::Directory);
                }
                self.can_delete(target)?;
            }
            (Some(index), None) if index == node.index => {}
            (None, None) => {}
            _ => return Err(Error::Duplicate),
        }
        Ok(())
    }
    pub fn rename(&mut self, node: Node<'a>, path: &[u16]) -> Result<(), Error> {
        self.rename_over(node, path, None)
    }
    pub fn rename_over(
        &mut self,
        node: Node<'a>,
        path: &[u16],
        target: Option<Node<'a>>,
    ) -> Result<(), Error> {
        self.can_rename_over(node, path, target)?;
        if let Some(target) = target {
            self.unlink(target)?;
        }
        if node.kind() == Kind::Directory {
            let mut old = [0; 1024];
            let name = self.name(node)?;
            let prefix = name.len();
            old[..prefix].copy_from_slice(name);
            for child in self.entries.iter_mut().flatten() {
                if !below(child.name.units(), &old[..prefix]) {
                    continue;
                }
                let Path::Owned { units, length } = &mut child.name else {
                    unreachable!("admitted directory rename");
                };
                let end = path.len() + *length - prefix;
                units.copy_within(prefix..*length, path.len());
                units[..path.len()].copy_from_slice(path);
                *length = end;
                child.revision += 1;
            }
        }
        let e = self.entry_mut(node)?;
        let next = e.revision.checked_add(1).ok_or(Error::Capacity)?;
        let Path::Owned { units, length } = &mut e.name else {
            return Err(Error::ReadOnly);
        };
        units[..path.len()].copy_from_slice(path);
        *length = path.len();
        e.revision = next;
        Ok(())
    }
    pub fn can_set_basic(&self, node: Node<'a>, basic: Basic) -> Result<(), Error> {
        let e = self.entry(node)?;
        if e.media_read_only
            || e.delete_on_close && basic.attributes & 1 != 0
            || !matches!(e.name, Path::Owned { .. })
            || (basic.attributes & 16 != 0) != (node.kind() == Kind::Directory)
        {
            return Err(Error::ReadOnly);
        }
        e.revision.checked_add(1).ok_or(Error::Capacity)?;
        Ok(())
    }
    pub fn set_basic(&mut self, node: Node<'a>, basic: Basic) -> Result<(), Error> {
        self.can_set_basic(node, basic)?;
        let e = self.entry_mut(node)?;
        e.basic = basic;
        e.revision += 1;
        Ok(())
    }
    /// Until the requesting description retires, compatible opens can
    /// still resolve the name. Image and section leases cannot outlive
    /// cleanup in this profile, so reject new leases from this point.
    pub fn arm_delete_on_close(&mut self, node: Node<'a>) -> Result<(), Error> {
        self.can_delete(node)?;
        let e = self.entry_mut(node)?;
        if e.descriptions == 0 {
            return Err(Error::Foreign);
        }
        e.delete_on_close = true;
        Ok(())
    }
    pub fn restore(&mut self, node: Node<'a>) -> Result<(), Error> {
        let e = self.entry_mut(node)?;
        if !e.linked || e.delete_on_close && e.deleted {
            return Err(Error::Deleted);
        }
        e.deleted = false;
        Ok(())
    }
    pub fn unlink(&mut self, node: Node<'a>) -> Result<(), Error> {
        self.can_delete(node)?;
        let e = self.entry_mut(node)?;
        e.deleted = true;
        e.linked = false;
        if e.descriptions == 0 {
            self.remove(node)?;
        }
        Ok(())
    }
    pub fn can_delete(&self, node: Node<'a>) -> Result<(), Error> {
        if self.entry(node)?.mount {
            return Err(Error::ReadOnly);
        }
        if self.info(node)?.images != 0 || self.info(node)?.sections != 0 {
            return Err(Error::Image);
        }
        if self.info(node)?.deleted {
            return Err(Error::Deleted);
        }
        if !self.info(node)?.writable {
            return Err(Error::ReadOnly);
        }
        if self.info(node)?.read_only {
            return Err(Error::CannotDelete);
        }
        if node.kind() == Kind::Directory {
            let parent = self.name(node)?;
            if self
                .entries
                .iter()
                .flatten()
                .any(|e| e.linked && below(e.name.units(), parent))
            {
                return Err(Error::DirectoryNotEmpty);
            }
        }
        Ok(())
    }
    pub fn delete(&mut self, node: Node<'a>) -> Result<(), Error> {
        self.can_delete(node)?;
        let e = self.entry_mut(node)?;
        e.deleted = true;
        if e.descriptions == 0 {
            self.remove(node)?;
        }
        Ok(())
    }
    fn remove(&mut self, node: Node<'a>) -> Result<(), Error> {
        let e = self.entry(node)?;
        if e.descriptions != 0 || e.images != 0 || e.sections != 0 {
            return Err(Error::Busy);
        }
        let next = self.generations[node.index]
            .checked_add(1)
            .ok_or(Error::Capacity)?;
        let entry = self.entries[node.index].take().unwrap();
        let Path::Owned { units, .. } = entry.name else {
            self.entries[node.index] = Some(entry);
            return Err(Error::ReadOnly);
        };
        let data = match entry.data {
            Data::Writable {
                persistent: true, ..
            } => &mut [],
            Data::Directory(Some(data)) | Data::Writable { bytes: data, .. } => data,
            _ => unreachable!("owned entry carries donated buffers"),
        };
        self.generations[node.index] = next;
        self.donate(Buffers { name: units, data })
            .map_err(|_| Error::Capacity)
    }
    pub fn lookup(
        &self,
        root: Option<Node<'a>>,
        path: &[u16],
        insensitive: bool,
    ) -> Result<Node<'a>, Error> {
        if path.contains(&0) || path.len() > 1024 {
            return Err(Error::Name);
        }
        let mut joined = [0; 1024];
        let path = if let Some(root) = root {
            if self.entry(root)?.deleted {
                return Err(Error::Deleted);
            }
            if root.kind() != Kind::Directory {
                return Err(Error::Directory);
            }
            if path.is_empty() {
                return Ok(root);
            }
            if path.first() == Some(&92) {
                return Err(Error::Name);
            }
            let prefix = self.name(root)?;
            let length = prefix.len() + 1 + path.len();
            if length > joined.len() {
                return Err(Error::Name);
            }
            joined[..prefix.len()].copy_from_slice(prefix);
            joined[prefix.len()] = 92;
            joined[prefix.len() + 1..length].copy_from_slice(path);
            &joined[..length]
        } else {
            path
        };
        if !valid(path) || (insensitive && !supported_name(path)) {
            return Err(Error::Name);
        }
        if !self.in_volume(path, insensitive) {
            return Err(Error::OutsideVolume);
        }
        if let Some(index) = self.find(path, insensitive) {
            if self.entries[index].as_ref().unwrap().deleted {
                return Err(Error::Deleted);
            }
            return Ok(self.node(index));
        }
        let parent = path.iter().rposition(|u| *u == 92).unwrap();
        if self
            .find(&path[..parent], insensitive)
            .is_some_and(|i| self.entries[i].as_ref().unwrap().data.kind() == Kind::Directory)
        {
            Err(Error::MissingName)
        } else {
            Err(Error::MissingPath)
        }
    }
    pub fn entries(&self) -> impl Iterator<Item = Node<'a>> + '_ {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| e.as_ref().filter(|e| !e.deleted).map(|_| self.node(i)))
    }
    pub fn child(
        &self,
        directory: Node<'a>,
        ordinal: usize,
    ) -> Result<Option<(Node<'a>, &[u16])>, Error> {
        self.entry(directory)?;
        if directory.kind() != Kind::Directory {
            return Err(Error::Directory);
        }
        let parent = self.name(directory)?;
        Ok(self
            .entries()
            .filter_map(|node| {
                let path = self.name(node).ok()?;
                if path.len() <= parent.len() + 1
                    || !equal(&path[..parent.len()], parent, true)
                    || path[parent.len()] != 92
                {
                    return None;
                }
                let name = &path[parent.len() + 1..];
                if name.contains(&92) {
                    None
                } else {
                    Some((node, name))
                }
            })
            .nth(ordinal))
    }
    pub fn relative_name(&self, node: Node<'a>) -> Result<&[u16], Error> {
        let path = self.name(node)?;
        if path.len() == self.root.len() {
            Ok(&[92])
        } else {
            Ok(&path[self.root.len()..])
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec::Vec;
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }
    #[test]
    fn resident_boot_file_has_private_bounded_data() {
        let root = wide("\\Device\\BootVolume");
        let path = wide("\\Device\\BootVolume\\Game\\Data\\assets.bin");
        let other = wide("\\Device\\BootVolume\\Game\\Data\\index.bin");
        let mut name = [0; 128];
        let mut data = [0; 8];
        let mut volume = Volume::<6>::new(&root).unwrap();
        let basic = Basic { times: [0; 4], attributes: 0x20 };
        let original = *b"data";
        let node = volume.add_resident_file(
            &path, &original, basic, Buffers { name: &mut name, data: &mut data },
        ).unwrap();
        assert!(!volume.persistent(node).unwrap());
        assert!(volume.info(node).unwrap().writable);
        assert!(volume.immutable_bytes(node).is_none());
        volume.write_at(node, 0, b"D", 1).unwrap();
        assert_eq!(volume.write_at(node, 8, b"x", 2), Err(Error::Capacity));
        assert_eq!(volume.data(node).unwrap(), b"Data");
        assert_eq!(&original, b"data");
        volume.add_file(&other, &original, basic).unwrap();
        let index = volume.lookup(None, &other, false).unwrap();
        assert_eq!(volume.write_at(index, 0, b"x", 3), Err(Error::ReadOnly));
        volume.delete(node).unwrap();
        assert!(volume.lookup(None, &path, false).is_err());
    }
    #[test]
    fn boot_directory_accepts_new_children_only_at_the_requested_level() {
        let root = wide("\\Device\\BootVolume");
        let dir = wide("\\Device\\BootVolume\\App\\Cache");
        let file = wide("\\Device\\BootVolume\\App\\Cache\\data");
        let new = wide("\\Device\\BootVolume\\App\\Cache\\new");
        let sibling = wide("\\Device\\BootVolume\\App\\other");
        let mut name = [0; 128];
        let mut volume = Volume::<6>::new(&root).unwrap();
        volume.donate(Buffers { name: &mut name, data: &mut [] }).unwrap();
        volume.add_boot_directory(&dir).unwrap();
        assert_eq!(volume.add_boot_directory(&dir), Err(Error::Duplicate));
        volume.add_file(&file, b"immutable", Basic { times: [0; 4], attributes: 0x21 }).unwrap();
        assert_eq!(volume.can_create(&new), Ok(()));
        assert_eq!(volume.can_create(&sibling), Err(Error::ReadOnly));
        let dir = volume.lookup(None, &dir, true).unwrap();
        let file = volume.lookup(None, &file, true).unwrap();
        assert_eq!(volume.can_delete(dir), Err(Error::ReadOnly));
        assert!(!volume.info(file).unwrap().writable);
    }

    #[test]
    fn persistent_root_can_admit_files_but_mount_points_are_not_removable() {
        let root = wide("\\Device\\BootVolume");
        let mount = wide("\\Device\\BootVolume\\Volumes");
        let drive = wide("\\Device\\BootVolume\\Volumes\\D");
        let file = wide("\\Device\\BootVolume\\test.txt");
        let foreign = wide("\\Device\\BootVolume\\Volumes\\D\\test.txt");
        let mut name = [0u16; 128];
        let mut bytes = [0u8; 64];
        let mut volume = Volume::<8>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut bytes,
            })
            .unwrap();
        assert_eq!(volume.can_create(&file), Err(Error::ReadOnly));
        volume.allow_root_creation();
        assert_eq!(volume.can_create(&file), Ok(()));
        let root = volume.lookup(None, &root, true).unwrap();
        assert_eq!(volume.can_delete(root), Err(Error::ReadOnly));
        volume.mount_directory(&mount, false).unwrap();
        let drive = volume.mount_directory(&drive, true).unwrap();
        assert_eq!(volume.can_create(&foreign), Ok(()));
        assert_eq!(volume.can_delete(drive), Err(Error::ReadOnly));
    }
    #[test]
    fn persistent_metadata_is_independent_of_resident_pages() {
        let root = wide("\\V");
        let path = wide("\\V\\file");
        let mut name = [0; 32];
        let mut volume = Volume::<2>::new(&root).unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut [],
            })
            .unwrap();
        volume.allow_root_creation();
        let file = volume
            .install_persistent(&path, Kind::File, basic, 3, 8, 77)
            .unwrap();
        assert!(volume.persistent(file).unwrap());
        assert_eq!(volume.info(file).unwrap().length, Some(3));
        assert_eq!(volume.capacity(file), Ok(8));
        assert_eq!(volume.data(file), Err(Error::Capacity));
        assert_eq!(volume.can_publish_persistent(file, 9), Err(Error::Capacity));
        assert_eq!(volume.write_at(file, 0, b"x", 1), Err(Error::Capacity));
        volume.retain(file).unwrap();
        let lease = volume.retain_section(file, true).unwrap();
        assert_eq!(volume.can_publish_persistent(file, 6), Err(Error::Busy));
        volume.publish_section(&lease, b"abcdef", basic).unwrap();
        assert_eq!(volume.info(file).unwrap().length, Some(6));
        assert_eq!(volume.info(file).unwrap().revision, 1);
        volume.release_section(lease).unwrap();
        volume.unlink(file).unwrap();
        volume.publish_persistent(file, 2, basic).unwrap();
        assert_eq!(volume.info(file).unwrap().length, Some(2));
        assert!(!volume.info(file).unwrap().linked);
        volume.release(file).unwrap();
        assert_eq!(volume.persistent(file), Err(Error::Foreign));
        let next = volume
            .install_persistent(&path, Kind::File, basic, 0, 8, 78)
            .unwrap();
        assert!(!file.same_file(next));
        assert_eq!(volume.data(next).unwrap(), b"");
    }
    #[test]
    fn file_loans_metadata_relative_names_and_short_reads_share_actual_storage() {
        let root = wide("\\Device\\BootVolume");
        let path = wide("\\Device\\BootVolume\\Windows\\a.exe");
        let directory = wide("\\Device\\BootVolume\\Windows");
        let mut volume = Volume::<8>::new(&root).unwrap();
        let bytes = [1, 2, 3, 4];
        let basic = Basic {
            times: [7, 8, 9, 10],
            attributes: 0x21,
        };
        volume.add_file(&path, &bytes, basic).unwrap();
        let folder = volume.lookup(None, &directory, true).unwrap();
        let file = volume.lookup(Some(folder), &wide("A.EXE"), true).unwrap();
        assert_eq!(
            volume.immutable_bytes(file).unwrap().as_ptr(),
            bytes.as_ptr()
        );
        assert_eq!(volume.info(file).unwrap().length, Some(4));
        assert_eq!(volume.info(file).unwrap().basic, basic);
        let mut out = [0xa5; 4];
        assert_eq!(volume.read_at(file, 2, &mut out), Ok(2));
        assert_eq!(out, [3, 4, 0xa5, 0xa5]);
        assert_eq!(volume.read_at(file, u64::MAX, &mut out), Ok(0));
        assert_eq!(volume.read_at(folder, 0, &mut out), Err(Error::Directory));
        assert_eq!(volume.info(file).unwrap().basic.wire()[32], 0x21);
        assert!(file.same_file(volume.lookup(None, &path, true).unwrap()));
    }
    #[test]
    fn failed_install_is_atomic_and_foreign_directories_cannot_select_another_volume() {
        let root = wide("\\Device\\BootVolume");
        let path = wide("\\Device\\BootVolume\\one\\two\\a.exe");
        let mut volume = Volume::<3>::new(&root).unwrap();
        assert_eq!(
            volume.add_file(
                &path,
                &[1],
                Basic {
                    times: [0; 4],
                    attributes: 0x21
                }
            ),
            Err(Error::Capacity)
        );
        assert_eq!(volume.entries().count(), 1);
        let foreign = Volume::<3>::new(&root).unwrap();
        let foreign = foreign.lookup(None, &root, true).unwrap();
        assert_eq!(
            volume.lookup(Some(foreign), &wide("a"), true).unwrap_err(),
            Error::Foreign
        );
        assert_eq!(
            volume
                .lookup(None, &wide("\\Device\\BootVolume\\missing\\a"), true)
                .unwrap_err(),
            Error::MissingPath
        );
        assert_eq!(
            volume
                .lookup(None, &wide("\\Device\\BootVolume\\a"), true)
                .unwrap_err(),
            Error::MissingName
        );
    }
    #[test]
    fn section_leases_preserve_identity_and_exclude_unsynchronized_mutation() {
        let root = wide("\\V");
        let path = wide("\\V\\mapped");
        let other = wide("\\V\\other");
        let mut name = [0; 32];
        let mut data = [0; 16];
        let basic = Basic {
            times: [0; 4],
            attributes: 0,
        };
        let mut volume = Volume::<2>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut data,
            })
            .unwrap();
        let node = volume
            .install_owned(&path, Kind::File, basic, b"old", None)
            .unwrap();
        volume.retain(node).unwrap();
        let first = volume.retain_section(node, true).unwrap();
        let second = volume.retain_section(node, false).unwrap();
        assert_eq!(volume.info(node).unwrap().sections, 2);
        assert_eq!(volume.can_retain_image(node), Err(Error::Busy));
        assert_eq!(volume.write_at(node, 0, b"bad", 0), Err(Error::Busy));
        assert_eq!(volume.set_len(node, 0, 0), Err(Error::Busy));
        assert_eq!(volume.can_rename(node, &other), Err(Error::Busy));
        assert!(volume.can_delete(node).is_err());
        assert_eq!(volume.can_publish_section(&first, 17), Err(Error::Capacity));
        assert_eq!(volume.data(node).unwrap(), b"old");
        volume.publish_section(&second, b"new data", basic).unwrap();
        volume.release(node).unwrap();
        volume.release_section(first).unwrap();
        volume.retain_image(node).unwrap();
        assert_eq!(volume.can_publish_section(&second, 8), Err(Error::Foreign));
        assert_eq!(
            volume.can_publish_cached_write(&second, 8),
            Err(Error::Foreign)
        );
        volume.release_image(node).unwrap();
        assert_eq!(volume.data(node).unwrap(), b"new data");
        assert_eq!(
            volume.can_publish_cached_write(&second, 7),
            Err(Error::Busy)
        );
        assert_eq!(
            volume.can_publish_cached_write(&second, 17),
            Err(Error::Capacity)
        );
        assert_eq!(volume.can_publish_section(&second, 8), Err(Error::Foreign));
        volume
            .publish_cached_write(&second, b"new data!", basic)
            .unwrap();
        assert_eq!(volume.data(node).unwrap(), b"new data!");
        assert_eq!(volume.set_len(node, 0, 0), Err(Error::Busy));
        let foreign = Volume::<2>::new(&root).unwrap();
        assert_eq!(foreign.can_publish_section(&second, 8), Err(Error::Foreign));
        volume.release_section(second).unwrap();
        volume.set_len(node, 0, 0).unwrap();
        volume.retain_image(node).unwrap();
        assert!(matches!(
            volume.retain_section(node, true),
            Err(Error::Busy)
        ));
        volume.release_image(node).unwrap();
        volume.delete(node).unwrap();
    }

    #[test]
    fn delete_on_close_excludes_pinned_views_before_cleanup() {
        let root = wide("\\V");
        let path = wide("\\V\\private.tmp");
        let mut name = [0; 32];
        let mut data = [0; 16];
        let mut volume = Volume::<2>::new(&root).unwrap();
        volume.donate(Buffers { name: &mut name, data: &mut data }).unwrap();
        let basic = Basic { times: [0; 4], attributes: 0 };
        let node = volume.install_owned(&path, Kind::File, basic, &[1], None).unwrap();
        volume.retain(node).unwrap();
        let pinned = volume.retain_section(node, false).unwrap();
        assert_eq!(volume.arm_delete_on_close(node), Err(Error::Image));
        volume.release_section(pinned).unwrap();
        volume.arm_delete_on_close(node).unwrap();
        assert!(volume.lookup(None, &path, false).is_ok());
        assert_eq!(volume.can_retain_image(node), Err(Error::Busy));
        assert!(matches!(volume.retain_section(node, true), Err(Error::Busy)));
        volume.retain(node).unwrap();
        volume.delete(node).unwrap();
        volume.release(node).unwrap();
        assert_eq!(volume.restore(node), Err(Error::Deleted));
        assert_eq!(volume.data(node).unwrap(), &[1]);
        volume.release(node).unwrap();
        assert!(volume.info(node).is_err());
    }

    #[test]
    fn live_nodes_follow_writes_renames_and_delete_pending_until_final_release() {
        let root = wide("\\V");
        let folder = wide("\\V\\Data");
        let path = wide("\\V\\data\\a");
        let renamed = wide("\\V\\Data\\b");
        let mut folder_name = [0; 32];
        let mut folder_data = [];
        let mut file_name = [0; 32];
        let mut file_data = [0xa5; 16];
        let mut volume = Volume::<3>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut folder_name,
                data: &mut folder_data,
            })
            .unwrap();
        volume
            .donate(Buffers {
                name: &mut file_name,
                data: &mut file_data,
            })
            .unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 0,
        };
        let directory = volume
            .install_owned(&folder, Kind::Directory, basic, &[], None)
            .unwrap();
        let node = volume
            .install_owned(&path, Kind::File, basic, &[1, 2], None)
            .unwrap();
        volume.retain(node).unwrap();
        assert!(
            volume
                .child(directory, 0)
                .unwrap()
                .unwrap()
                .0
                .same_file(node)
        );
        volume.write_at(node, 4, &[7], 10).unwrap();
        assert_eq!(volume.data(node).unwrap(), &[1, 2, 0, 0, 7]);
        assert_eq!(volume.info(node).unwrap().length, Some(5));
        assert_eq!(volume.info(node).unwrap().basic.times, [0, 0, 10, 10]);
        let before = volume.info(node).unwrap().revision;
        assert_eq!(volume.write_at(node, 15, &[8, 9], 11), Err(Error::Capacity));
        assert_eq!(volume.info(node).unwrap().revision, before);
        volume.set_len(node, 1, 12).unwrap();
        volume.set_len(node, 5, 13).unwrap();
        assert_eq!(volume.data(node).unwrap(), &[1, 0, 0, 0, 0]);
        volume.rename(node, &renamed).unwrap();
        assert_eq!(volume.name(node).unwrap(), renamed);
        assert!(volume.lookup(None, &renamed, true).unwrap().same_file(node));
        assert_eq!(
            volume.lookup(None, &path, true).unwrap_err(),
            Error::MissingName
        );
        assert_eq!(volume.delete(directory), Err(Error::DirectoryNotEmpty));
        volume.delete(node).unwrap();
        assert_eq!(
            volume.lookup(None, &renamed, true).unwrap_err(),
            Error::Deleted
        );
        assert!(volume.child(directory, 0).unwrap().is_none());
        assert_eq!(volume.retain(node), Err(Error::Deleted));
        volume.write_at(node, 0, &[9], 14).unwrap();
        assert_eq!(volume.data(node).unwrap(), &[9, 0, 0, 0, 0]);
        volume.release(node).unwrap();
        assert_eq!(volume.info(node).unwrap_err(), Error::Foreign);
        let replacement = volume
            .install_owned(&renamed, Kind::File, basic, &[6], None)
            .unwrap();
        assert!(!node.same_file(replacement));
        assert_ne!(node.identifier(), replacement.identifier());
        assert_eq!(volume.data(replacement).unwrap(), &[6]);
    }
    #[test]
    fn rejected_install_keeps_buffers_and_file_identity_available() {
        let mut name = [0; 32];
        let mut data = [0; 8];
        let root = wide("\\V");
        let path = wide("\\V\\a");
        let basic = Basic {
            times: [0; 4],
            attributes: 0,
        };
        let mut volume = Volume::<2>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut data,
            })
            .unwrap();
        assert_eq!(
            volume
                .install_owned(&path, Kind::File, basic, &[1], Some(1))
                .unwrap_err(),
            Error::Duplicate
        );
        let node = volume
            .install_owned(&path, Kind::File, basic, &[1], Some(100))
            .unwrap();
        assert_eq!(node.identifier(), 100);
        volume.delete(node).unwrap();
        assert!(
            volume
                .install_owned(&path, Kind::File, basic, &[2], None)
                .is_ok()
        );
    }
    #[test]
    fn replaced_open_nodes_keep_private_bytes_and_pending_deletion_can_be_cancelled() {
        let root = wide("\\V");
        let folder = wide("\\V\\D");
        let source_name = wide("\\V\\D\\src");
        let destination = wide("\\V\\D\\dst");
        let mut names = [[0; 32]; 3];
        let mut bytes = [[0; 16]; 3];
        let mut volume = Volume::<8>::new(&root).unwrap();
        for (name, data) in names.iter_mut().zip(bytes.iter_mut()) {
            volume.donate(Buffers { name, data }).unwrap();
        }
        let basic = Basic {
            times: [0; 4],
            attributes: 0,
        };
        volume
            .install_owned(&folder, Kind::Directory, basic, &[], None)
            .unwrap();
        let source = volume
            .install_owned(&source_name, Kind::File, basic, b"new", None)
            .unwrap();
        let old = volume
            .install_owned(&destination, Kind::File, basic, b"old", None)
            .unwrap();
        volume.retain(old).unwrap();
        volume.rename_over(source, &destination, Some(old)).unwrap();
        assert!(
            volume
                .lookup(None, &destination, true)
                .unwrap()
                .same_file(source)
        );
        assert!(!volume.info(old).unwrap().linked);
        assert_eq!(volume.data(old).unwrap(), b"old");
        volume.write_at(old, 0, b"xxx", 1).unwrap();
        assert_eq!(volume.data(source).unwrap(), b"new");
        assert_eq!(volume.restore(old), Err(Error::Deleted));
        volume.release(old).unwrap();
        assert_eq!(volume.info(old).unwrap_err(), Error::Foreign);
        volume.retain(source).unwrap();
        volume.delete(source).unwrap();
        let directory = volume.lookup(None, &folder, true).unwrap();
        assert_eq!(volume.delete(directory), Err(Error::DirectoryNotEmpty));
        assert!(volume.info(source).unwrap().linked);
        assert_eq!(
            volume.lookup(None, &destination, true).unwrap_err(),
            Error::Deleted
        );
        volume.restore(source).unwrap();
        volume.release(source).unwrap();
        assert!(
            volume
                .lookup(None, &destination, true)
                .unwrap()
                .same_file(source)
        );
    }
    #[test]
    fn read_only_persistent_import_cannot_be_mutated_even_with_normal_attributes() {
        let root = deados_abi::ascii_wide::<2>("\\R");
        let mount = deados_abi::ascii_wide::<4>("\\R\\D");
        let path = deados_abi::ascii_wide::<10>("\\R\\D\\A.TXT");
        let new = deados_abi::ascii_wide::<10>("\\R\\D\\B.TXT");
        let mut name = [0u16; 32];
        let mut volume = Volume::<8>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut [],
            })
            .unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        let node = volume
            .install_read_only_persistent(&path, basic, 7, 8, 17)
            .unwrap();
        let drive = volume.mount_directory(&mount, false).unwrap();
        assert!(volume.persistent(node).unwrap());
        assert!(!volume.info(node).unwrap().writable);
        assert_eq!(volume.info(node).unwrap().basic, basic);
        assert_eq!(volume.can_create(&new), Err(Error::ReadOnly));
        assert_eq!(volume.can_delete(drive), Err(Error::ReadOnly));
        assert_eq!(volume.can_delete(node), Err(Error::ReadOnly));
        assert_eq!(volume.can_rename(node, &new), Err(Error::ReadOnly));
        assert_eq!(
            volume.set_basic(
                node,
                Basic {
                    attributes: 0,
                    ..basic
                }
            ),
            Err(Error::ReadOnly)
        );
        assert_eq!(volume.can_publish_persistent(node, 7), Err(Error::ReadOnly));
        assert_eq!(volume.write_at(node, 0, b"x", 0), Err(Error::ReadOnly));
        assert_eq!(volume.set_len(node, 1, 0), Err(Error::ReadOnly));
        assert!(matches!(
            volume.retain_section(node, true),
            Err(Error::ReadOnly)
        ));
        let lease = volume.retain_section(node, false).unwrap();
        volume.release_section(lease).unwrap();
        // Internal import rollback may release an unpublished read-only node.
        volume.discard_import(node).unwrap();
        assert!(volume.info(node).is_err());
    }
    #[test]
    fn read_only_directory_import_retains_metadata_and_retires_owned_names() {
        let root = deados_abi::ascii_wide::<2>("\\R");
        let mount = deados_abi::ascii_wide::<4>("\\R\\D");
        let directory = deados_abi::ascii_wide::<9>("\\R\\D\\DOCS");
        let file = deados_abi::ascii_wide::<15>("\\R\\D\\DOCS\\A.TXT");
        let other = deados_abi::ascii_wide::<15>("\\R\\D\\DOCS\\B.TXT");
        let mut names = [[0u16; 32]; 2];
        let mut volume = Volume::<8>::new(&root).unwrap();
        for name in &mut names {
            volume
                .donate(Buffers {
                    name,
                    data: &mut [],
                })
                .unwrap();
        }
        let basic = Basic {
            times: [1, 2, 3, 4],
            attributes: 18,
        };
        let dir = volume
            .install_read_only_directory(&directory, basic, 17)
            .unwrap();
        let node = volume
            .install_read_only_persistent(
                &file,
                Basic {
                    attributes: 32,
                    ..basic
                },
                7,
                8,
                18,
            )
            .unwrap();
        volume.mount_directory(&mount, false).unwrap();
        assert_eq!(volume.info(dir).unwrap().basic, basic);
        assert!(!volume.info(dir).unwrap().writable);
        assert!(volume.parent(&file).unwrap().same_file(dir));
        assert!(
            volume
                .lookup(Some(dir), &file[10..], true)
                .unwrap()
                .same_file(node)
        );
        assert_eq!(volume.can_create(&other), Err(Error::ReadOnly));
        assert_eq!(volume.can_delete(dir), Err(Error::ReadOnly));
        assert_eq!(
            volume.set_basic(
                dir,
                Basic {
                    attributes: 16,
                    ..basic
                }
            ),
            Err(Error::ReadOnly)
        );
        // Mount rollback releases both the file and directory's owned name.
        volume.discard_import(node).unwrap();
        volume.discard_import(dir).unwrap();
        assert!(volume.info(dir).is_err());
        assert!(volume.info(node).is_err());
        volume
            .install_read_only_directory(&directory, basic, 17)
            .unwrap();
        volume
            .install_read_only_persistent(
                &file,
                Basic {
                    attributes: 32,
                    ..basic
                },
                7,
                8,
                18,
            )
            .unwrap();
    }
    #[test]
    fn lazy_hardlink_owner_keeps_one_identity_and_actual_link_count() {
        let root = [92, 82];
        let path = [92, 82, 92, 68, 92, 65];
        let mut name = [0; 32];
        let mut volume = Volume::<4>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut [],
            })
            .unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        let first = volume
            .install_lazy_read_only(&path, Kind::File, basic, 4, 8, 17, 3)
            .unwrap();
        let other = volume.lazy_node_by_id(17).unwrap();
        assert!(first.same_file(other));
        assert_eq!(volume.info(other).unwrap().links, 3);
        assert!(!volume.info(other).unwrap().writable);
        volume.retain(first).unwrap();
        assert!(volume.idle_lazy().is_none());
        volume.release(other).unwrap();
        volume.retire_lazy(first).unwrap();
        assert!(volume.lazy_node_by_id(17).is_none());
        assert!(volume.info(other).is_err());
    }
    #[test]
    fn idle_lazy_retires_the_least_recently_used_entry() {
        let root = [92, 82];
        let (dir, file) = ([92, 82, 92, 68], [92, 82, 92, 65]);
        let mut names = [[0; 8]; 3];
        let mut volume = Volume::<4>::new(&root).unwrap();
        for name in &mut names {
            volume
                .donate(Buffers {
                    name,
                    data: &mut [],
                })
                .unwrap();
        }
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        let d = volume
            .install_lazy_read_only(&dir, Kind::Directory, basic, 0, 0, 17, 1)
            .unwrap();
        let f = volume
            .install_lazy_read_only(&file, Kind::File, basic, 0, 8, 18, 1)
            .unwrap();
        assert!(volume.idle_lazy().unwrap().same_file(d));
        volume.retire_lazy(d).unwrap();
        // The directory made resident again takes the lowest free slot but
        // is the most recently used entry.
        let d = volume
            .install_lazy_read_only(&dir, Kind::Directory, basic, 0, 0, 17, 1)
            .unwrap();
        assert!(volume.idle_lazy().unwrap().same_file(f));
        volume.touch(f);
        assert!(volume.idle_lazy().unwrap().same_file(d));
    }

    #[test]
    fn writable_mount_directories_rollback_and_retire_with_children() {
        let root = wide("\\V");
        let drive = wide("\\V\\D");
        let dir = wide("\\V\\D\\Long Folder");
        let path = wide("\\V\\D\\Long Folder\\A.TXT");
        let mut names = [[0; 32]; 2];
        let mut v = Volume::<4>::new(&root).unwrap();
        for name in &mut names {
            v.donate(Buffers { name, data: &mut [] }).unwrap();
        }
        let basic = Basic { times: [0; 4], attributes: 16 };
        let node = v.install_persistent(&dir, Kind::Directory, basic, 0, 0, 76).unwrap();
        v.discard_import(node).unwrap();
        for _ in 0..2 {
            let node = v.install_persistent(&dir, Kind::Directory, basic, 0, 0, 76).unwrap();
            let file = v.install_persistent(&path, Kind::File, basic, 0, 80, 77).unwrap();
            v.mount_directory(&drive, true).unwrap();
            v.retain(node).unwrap();
            assert_eq!(v.mount_busy(&drive), Ok(true));
            assert!(v.info(file).unwrap().writable);
            assert_eq!(v.withdraw_mount(&drive), Ok(false));
            assert!(!v.info(file).unwrap().writable);
            v.release(node).unwrap();
            assert_eq!(v.withdraw_mount(&drive), Ok(true));
        }
    }

    #[test]
    fn unplugged_writable_mount_blocks_new_writes_and_recycles_names() {
        let root = wide("\\V");
        let drive = wide("\\V\\D");
        let path = wide("\\V\\D\\A.TXT");
        let mut name = [0; 32];
        let mut v = Volume::<3>::new(&root).unwrap();
        v.donate(Buffers {
            name: &mut name,
            data: &mut [],
        })
        .unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        for _ in 0..3 {
            let mount = v.mount_directory(&drive, true).unwrap();
            let file = v
                .install_persistent(&path, Kind::File, basic, 2, 8, 77)
                .unwrap();
            assert_eq!(v.mount_busy(&drive), Ok(false));
            let lease = v.retain_section(file, true).unwrap();
            assert_eq!(v.mount_busy(&drive), Ok(true));
            assert!(v.info(file).unwrap().writable);
            assert!(v.lookup(None, &path, true).is_ok());
            v.retain(file).unwrap();
            assert_eq!(v.withdraw_mount(&drive), Ok(false));
            assert!(!v.info(mount).unwrap().writable);
            assert!(!v.info(file).unwrap().writable);
            assert!(v.can_publish_section(&lease, 2).is_err());
            assert!(v.lookup(None, &path, true).is_err());
            assert!(v.mount_directory(&drive, true).is_err());
            v.release_section(lease).unwrap();
            assert_eq!(v.withdraw_mount(&drive), Ok(false));
            v.release(file).unwrap();
            assert_eq!(v.withdraw_mount(&drive), Ok(true));
            assert!(v.info(file).is_err());
        }
    }

    #[test]
    fn removed_mount_hides_names_and_defers_reuse_until_leases_end() {
        let root = [92, 82];
        let drive = [92, 82, 92, 68];
        let path = [92, 82, 92, 68, 92, 65];
        let mut name = [0; 32];
        let mut volume = Volume::<4>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut [],
            })
            .unwrap();
        let first = volume.mount_directory(&drive, false).unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        let file = volume
            .install_lazy_read_only(&path, Kind::File, basic, 4, 8, 17, 1)
            .unwrap();
        volume.retain(first).unwrap();
        assert_eq!(volume.mount_busy(&drive), Ok(true));
        volume.release(first).unwrap();
        volume.retain_image(file).unwrap();
        assert_eq!(volume.mount_busy(&drive), Ok(true));
        volume.retain(first).unwrap();
        let section = volume.retain_section(file, false).unwrap();
        assert_eq!(volume.withdraw_mount(&drive), Ok(false));
        assert!(volume.lookup(None, &path, false).is_err());
        assert!(volume.lookup(None, &drive, false).is_err());
        assert!(matches!(
            volume.mount_directory(&drive, false),
            Err(Error::Duplicate)
        ));
        volume.release(first).unwrap();
        assert_eq!(volume.withdraw_mount(&drive), Ok(false));
        volume.release_image(file).unwrap();
        assert_eq!(volume.withdraw_mount(&drive), Ok(false));
        assert!(matches!(
            volume.retain_section(file, false),
            Err(Error::Deleted)
        ));
        volume.release_section(section).unwrap();
        assert_eq!(volume.withdraw_mount(&drive), Ok(true));
        assert!(volume.info(first).is_err());
        assert!(volume.info(file).is_err());
        let next = volume.mount_directory(&drive, false).unwrap();
        assert!(!first.same_file(next));
        let other = volume
            .install_lazy_read_only(&path, Kind::File, basic, 4, 8, 17, 1)
            .unwrap();
        assert!(!file.same_file(other));
    }

    #[test]
    fn lazy_unicode_case_resolution_stays_with_the_provider() {
        let root = wide(r"\Device\BootVolume");
        let mut name = [0; 64];
        let mut volume = Volume::<4>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut [],
            })
            .unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        // Long s maps to ASCII S in the default uppercase table. A
        // provider with its own upcase table must resolve that lookup.
        let stored = wide("\\Device\\BootVolume\\Volumes\\D\\\u{017f}");
        let query = wide(r"\Device\BootVolume\Volumes\D\S");
        let node = volume
            .install_lazy_read_only(&stored, Kind::File, basic, 1, 8, 17, 1)
            .unwrap();
        assert!(volume.lookup(None, &query, true).is_err());
        assert_eq!(volume.lookup(None, &stored, false).unwrap().identifier(), 17);
        volume.retire_lazy(node).unwrap();
        volume
            .install_persistent(&stored, Kind::File, basic, 1, 8, 18)
            .unwrap();
        assert_eq!(volume.lookup(None, &query, true).unwrap().identifier(), 18);
    }

    #[test]
    fn validated_unicode_lazy_name_is_immutable_and_reclaimable() {
        let root = [92, 82];
        let path = [92, 82, 92, 68, 92, 0x00e9, 0xd83d, 0xde42];
        let mut name = [0; 32];
        let mut volume = Volume::<4>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut [],
            })
            .unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        assert!(matches!(
            volume.install_persistent(&path, Kind::File, basic, 1, 8, 17),
            Err(Error::Name)
        ));
        let node = volume
            .install_lazy_read_only(&path, Kind::File, basic, 1, 8, 17, 1)
            .unwrap();
        assert_eq!(volume.name(node).unwrap(), &path);
        assert_eq!(volume.lookup(None, &path, false).unwrap().identifier(), 17);
        assert!(!volume.info(node).unwrap().writable);
        volume.retire_lazy(node).unwrap();
        assert!(volume.info(node).is_err());
        assert!(matches!(
            volume.install_lazy_read_only(&[92, 82, 92, 0xd800], Kind::File, basic, 1, 8, 18, 1),
            Err(Error::Name)
        ));
    }

    #[test]
    fn lazy_nodes_retire_only_after_last_description_image_and_section() {
        let root = deados_abi::ascii_wide::<2>("\\R");
        let path = deados_abi::ascii_wide::<15>("\\R\\D\\DOCS\\A.TXT");
        let mut name = [0; 32];
        let mut volume = Volume::<4>::new(&root).unwrap();
        volume
            .donate(Buffers {
                name: &mut name,
                data: &mut [],
            })
            .unwrap();
        let basic = Basic {
            times: [0; 4],
            attributes: 32,
        };
        let node = volume
            .install_lazy_read_only(&path, Kind::File, basic, 1, 8, 17, 1)
            .unwrap();
        volume.retain(node).unwrap();
        volume.retain_image(node).unwrap();
        let lease = volume.retain_section(node, false).unwrap();
        assert!(volume.idle_lazy().is_none());
        assert_eq!(volume.retire_lazy(node), Err(Error::Busy));
        volume.release(node).unwrap();
        volume.release_image(node).unwrap();
        assert!(volume.idle_lazy().is_none());
        volume.release_section(lease).unwrap();
        assert_eq!(volume.idle_lazy().unwrap().identifier(), 17);
        volume.retire_lazy(node).unwrap();
        assert!(volume.info(node).is_err());
        assert_eq!(volume.lazy_count(), 0);
        let again = volume
            .install_lazy_read_only(&path, Kind::File, basic, 1, 8, 17, 1)
            .unwrap();
        assert_eq!(again.identifier(), 17);
        assert!(volume.info(node).is_err());
        assert_eq!(volume.lazy_count(), 1);
    }
}
