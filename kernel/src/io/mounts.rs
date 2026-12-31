//! Disk ownership and routing between the immutable boot namespace, DOSFS
//! data disk and independently discovered foreign block volumes.
use super::{DEVICE_CAPACITY, MountDisk, PartitionDisks};
use super::BootDisk;
use crate::init::files::SystemVolume;
use core::{cell::RefCell, fmt::Write};
use deados_kernel::io::pnp::{DeviceId, Manager};
use deados_kernel::io::{
    Basic, Buffers, Kind, Node,
    exfat::{ExfatReadStorage, ExfatVolume, TreeExfat},
    fat::{CatalogBlock, EXTRA_BLOCKS, FatStorage, FatVolume, ReadOnlyFat, Workspace},
    foreign::{
        self, Entry, Format, ID_BASE, Layout, LookupError, MOUNT_PREFIX, Name,
        VOLUME_SLOTS as DISKS, volume_path,
    },
    fs::{self, Store},
    ntfs::{NtfsReadStorage, NtfsVolume, ReadOnlyNtfs},
    storage::{Block, Error, PatchBytes, ReplacementSource},
};
use deados_kernel::memory::{FrameRun, PhysicalMemory};
#[path = "cache.rs"]
mod cache;
pub(crate) use cache::Cache;
pub(crate) struct DataVolume {
    // The stopped BSP owns disk transport and independent staging.
    pub(crate) store: RefCell<Stores>,
    pub(crate) cache: Cache,
    pub(crate) scratch: &'static mut [u8; fs::STAGING_BYTES],
}
impl DataVolume {
    pub(crate) fn new(
        store: Stores,
        cache: Cache,
        scratch: &'static mut [u8; fs::STAGING_BYTES],
    ) -> Self {
        Self {
            store: RefCell::new(store),
            cache,
            scratch,
        }
    }
    pub(crate) fn lookup_lazy(
        &mut self,
        files: &mut SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        path: &[u16],
        insensitive: bool,
        canonical: &mut [u16; 512],
    ) -> Result<Option<(Node<'static>, usize)>, u32> {
        let Some((entry, len, allocation, writable)) = self
            .store
            .get_mut()
            .lookup_lazy(path, insensitive, canonical)
            .map_err(|e| match e {
                LookupError::MissingName => 0xc0000034,
                LookupError::MissingPath => 0xc000003a,
                LookupError::NotDirectory => 0xc0000103,
                LookupError::InvalidName => 0xc0000033,
                LookupError::Storage(e) => crate::syscall::file::storage_error(e),
            })?
        else {
            return Ok(None);
        };
        let path = &canonical[..len];
        let kind = if entry.basic.attributes & 16 != 0 {
            Kind::Directory
        } else {
            Kind::File
        };
        if let Ok(node) = files.lookup(None, path, false) {
            if node.identifier() != entry.id {
                return Err(0xc0000185);
            }
            files.touch(node);
            return Ok(Some((node, len)));
        }
        if let Some(node) = files.lazy_node_by_id(entry.id) {
            let info = files
                .info(node)
                .map_err(crate::syscall::file::lookup_error)?;
            // All names of a hard-linked file must converge on exactly
            // the same node for share checks, pages and section lifetime.
            if entry.links <= 1
                || kind != Kind::File
                || node.kind() != kind
                || info.basic != entry.basic
                || info.links != entry.links
                || info.length != Some(entry.length as u64)
                || files.capacity(node).ok() != Some(allocation)
            {
                return Err(0xc0000185);
            }
            files.touch(node);
            return Ok(Some((node, len)));
        }
        // exFAT directories record their stream length; a namespace
        // directory has none.
        let length = if kind == Kind::Directory {
            0
        } else {
            entry.length
        };
        self.install_lazy(
            files, memory, path, kind, entry, length, allocation, writable,
        )
        .map(|node| Some((node, len)))
    }
    /// Publish an on-demand node, retiring an idle one when all are in use.
    /// A writable node's capacity is the writable file limit.
    fn install_lazy(
        &mut self,
        files: &mut SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        path: &[u16],
        kind: Kind,
        entry: Entry,
        length: usize,
        allocation: usize,
        writable: bool,
    ) -> Result<Node<'static>, u32> {
        if files.lazy_count() >= foreign::LAZY_NODES {
            let idle = files.idle_lazy().ok_or(0xc000009au32)?;
            files
                .retire_lazy(idle)
                .map_err(crate::syscall::file::lookup_error)?;
            self.cache.retire_lazy(idle, memory);
            self.store.get_mut().forget_lazy(idle.identifier());
        }
        let limit = if writable && kind == Kind::File {
            allocation.max(foreign::MAX_FILE_BYTES)
        } else {
            allocation
        };
        files
            .install_lazy(
                path,
                kind,
                entry.basic,
                length,
                limit,
                entry.id,
                entry.links,
                writable,
            )
            .map_err(crate::syscall::file::lookup_error)
    }
    /// Publish a file or directory just created on a writable on-demand
    /// volume under the canonical `path`.
    pub(crate) fn install_created(
        &mut self,
        files: &mut SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        path: &[u16],
        kind: Kind,
        basic: Basic,
        id: u64,
    ) -> Result<Node<'static>, u32> {
        let leaf = path.rsplit(|&u| u == 92).next().unwrap_or(path);
        let entry = Entry {
            name: foreign::Name::new(leaf).map_err(crate::syscall::file::storage_error)?,
            id,
            links: 1,
            length: 0,
            basic,
        };
        self.install_lazy(files, memory, path, kind, entry, 0, 0, true)
    }
    pub(crate) fn ensure_lazy_file(
        &mut self,
        files: &SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
    ) -> Result<(), u32> {
        if node.kind() != Kind::File
            || !files
                .is_lazy(node)
                .map_err(crate::syscall::file::lookup_error)?
            || self.cache.registered(node)
        {
            return Ok(());
        }
        let length = files
            .info(node)
            .map_err(crate::syscall::file::lookup_error)?
            .length;
        self.cache.forget_stale(files, memory);
        self.store
            .get_mut()
            .with_reader(node.identifier(), |bytes, _| {
                if length != Some(bytes as u64) {
                    return Err(Error::Corrupt);
                }
                self.cache.register_read_only(memory, node, bytes)
            })
            .map_err(crate::syscall::file::storage_error)
    }
    /// Read published data into independent write/read staging. Shared user
    /// backing is overlaid by the section owner, not by the disk cache.
    pub(crate) fn stage_published(
        &mut self,
        files: &SystemVolume,
        memory: Option<&mut PhysicalMemory<'_>>,
        node: Node<'static>,
        offset: usize,
        bytes: usize,
    ) -> Result<(), u32> {
        self.stage_range(files, memory, node, offset, 0, bytes)
    }
    pub(crate) fn stage_range(
        &mut self,
        files: &SystemVolume,
        memory: Option<&mut PhysicalMemory<'_>>,
        node: Node<'static>,
        offset: usize,
        target: usize,
        bytes: usize,
    ) -> Result<(), u32> {
        let end = target.checked_add(bytes).ok_or(0xc000000du32)?;
        let output = self.scratch.get_mut(target..end).ok_or(0xc000000du32)?;
        if let Ok(source) = files.data(node) {
            let range = source
                .get(offset..offset.checked_add(bytes).ok_or(0xc000000du32)?)
                .ok_or(0xc000000du32)?;
            output.copy_from_slice(range);
            return Ok(());
        }
        let linked = files
            .info(node)
            .map_err(crate::syscall::file::lookup_error)?
            .linked;
        // A large I/O snapshot is already a consumer-owned copy of these
        // bytes. Under pressure, do not allocate a second set of PFNs for
        // otherwise cold cache pages. Both paths validate cold disk bytes.
        match memory {
            Some(memory) => {
                self.cache
                    .read(self.store.get_mut(), node, linked, offset, output, memory)
            }
            None => self
                .cache
                .copy(self.store.get_mut(), node, linked, offset, output),
        }
        .map_err(crate::syscall::file::storage_error)
    }
    /// Only the caller's captured patch occupies staging. Unchanged pages
    /// are streamed from the committed cache or the backend's old extent.
    pub(crate) fn commit_range(
        &mut self,
        files: &SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
        size: usize,
        basic: Basic,
        offset: usize,
        bytes: usize,
        overlay: &dyn Fn(usize, &mut [u8]) -> bool,
    ) -> Result<(), u32> {
        let patch = self.scratch.get(..bytes).ok_or(0xc000000du32)?;
        self.cache.commit_range(
            self.store.get_mut(),
            files,
            memory,
            node,
            size,
            basic,
            offset,
            patch,
            overlay,
        )
    }
    /// Large transfers are captured in independently owned physical pages.
    pub(crate) fn commit_patch(
        &mut self,
        files: &SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
        size: usize,
        basic: Basic,
        offset: usize,
        patch: &(impl PatchBytes + ?Sized),
        overlay: &dyn Fn(usize, &mut [u8]) -> bool,
    ) -> Result<(), u32> {
        self.cache.commit_range(
            self.store.get_mut(),
            files,
            memory,
            node,
            size,
            basic,
            offset,
            patch,
            overlay,
        )
    }
    pub(crate) fn preserve_unlinked(
        &mut self,
        files: &SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
    ) -> Result<(), u32> {
        let info = files
            .info(node)
            .map_err(crate::syscall::file::lookup_error)?;
        if info.descriptions != 0 {
            self.cache.pin(
                self.store.get_mut(),
                files,
                memory,
                node,
                info.length.unwrap() as usize,
            )?;
        }
        Ok(())
    }
    /// Non-reentrant resource parsing reuses the I/O staging buffer. Its
    /// decoded image is staged separately by the resource loader.
    pub(crate) fn stage_source(
        &mut self,
        files: &SystemVolume,
        node: Node<'static>,
    ) -> Result<usize, Error> {
        let info = files.info(node).map_err(|_| Error::Missing)?;
        let len = info.length.ok_or(Error::Range)? as usize;
        let output = self.scratch.get_mut(..len).ok_or(Error::Range)?;
        self.cache
            .copy(self.store.get_mut(), node, info.linked, 0, output)?;
        Ok(len)
    }
    /// Discover the PE decoder's requested raw pages in the existing I/O
    /// staging area. The bitset (not unmarked scratch contents) grants reads.
    /// No complete-source PFN allocation or cache admission is involved.
    pub(crate) fn stage_image_metadata(
        &mut self,
        node: Node<'static>,
        length: usize,
        bitmap: &mut [u8],
    ) -> Result<usize, u32> {
        let output = self.scratch.get_mut(..length).ok_or(8u32)?;
        Self::discover_image_metadata(&self.cache, self.store.get_mut(), node, output, bitmap)
    }

    /// The loader may provide separately owned temporary staging for a file
    /// larger than the ordinary I/O arena. The same checked discovery runs.
    pub(crate) fn stage_large_image_metadata(
        &mut self,
        node: Node<'static>,
        output: &mut [u8],
        bitmap: &mut [u8],
    ) -> Result<usize, u32> {
        Self::discover_image_metadata(&self.cache, self.store.get_mut(), node, output, bitmap)
    }

    fn discover_image_metadata(
        cache: &Cache,
        store: &mut Stores,
        node: Node<'static>,
        output: &mut [u8],
        bitmap: &mut [u8],
    ) -> Result<usize, u32> {
        use deados_pe::DiscoveryError;
        let length = output.len();
        bitmap.fill(0);
        loop {
            match deados_pe::discover_metadata(output, bitmap) {
                Ok(bytes) => return Ok(bytes),
                Err(DiscoveryError::Need {
                    offset,
                    length: count,
                }) => {
                    let end = offset
                        .checked_add(count)
                        .filter(|end| *end <= length)
                        .ok_or(193u32)?;
                    let mut progress = false;
                    for page in offset / 4096..end.div_ceil(4096) {
                        let bit = 1 << (page % 8);
                        if bitmap[page / 8] & bit != 0 {
                            continue;
                        }
                        let start = page * 4096;
                        let end = (start + 4096).min(length);
                        cache
                            .direct_read(store, node, start, &mut output[start..end])
                            .map_err(|_| 126u32)?;
                        bitmap[page / 8] |= bit;
                        progress = true;
                    }
                    if !progress {
                        return Err(193);
                    }
                }
                Err(DiscoveryError::Imports(_)) => return Err(127),
                Err(_) => return Err(193),
            }
        }
    }
    pub(crate) fn copy_published(
        &self,
        files: &SystemVolume,
        node: Node<'static>,
        output: &mut [u8],
    ) -> Result<(), Error> {
        let info = files.info(node).map_err(|_| Error::Missing)?;
        if info.length != Some(output.len() as u64) {
            return Err(Error::Corrupt);
        }
        self.copy_range(files, node, 0, output)
    }
    pub(crate) fn copy_range(
        &self,
        files: &SystemVolume,
        node: Node<'static>,
        offset: usize,
        output: &mut [u8],
    ) -> Result<(), Error> {
        if let Ok(bytes) = files.data(node) {
            let end = offset.checked_add(output.len()).ok_or(Error::Range)?;
            output.copy_from_slice(bytes.get(offset..end).ok_or(Error::Range)?);
            return Ok(());
        }
        let linked = files.info(node).map_err(|_| Error::Missing)?.linked;
        self.cache.copy(
            &mut *self.store.try_borrow_mut().map_err(|_| Error::Device)?,
            node,
            linked,
            offset,
            output,
        )
    }
    pub(crate) fn read_direct(
        &self,
        node: Node<'static>,
        offset: usize,
        output: &mut [u8],
    ) -> Result<(), Error> {
        self.cache.direct_read(
            &mut *self.store.try_borrow_mut().map_err(|_| Error::Device)?,
            node,
            offset,
            output,
        )
    }
    pub(crate) fn read_direct_run(
        &self,
        node: Node<'static>,
        offset: usize,
        output: &mut [u8],
    ) -> Result<(), Error> {
        self.cache.direct_read_run(
            &mut *self.store.try_borrow_mut().map_err(|_| Error::Device)?,
            node,
            offset,
            output,
        )
    }
}
enum External {
    Detected(MountDisk, Layout),
    Mounted {
        fs: Filesystem,
        writable: bool,
        partition: Option<DeviceId>,
    },
}
enum Filesystem {
    Fat(FatVolume<'static, MountDisk>),
    FatReadOnly(ReadOnlyFat<'static, MountDisk>),
    Exfat(ExfatVolume<MountDisk>),
    ExfatTree(TreeExfat<'static, MountDisk>),
    Ntfs(NtfsVolume<MountDisk>),
    NtfsReadOnly(ReadOnlyNtfs<'static, MountDisk>),
}
macro_rules! backend {
    ($this:expr, $volume:ident => $call:expr) => {
        match $this {
            Filesystem::Fat($volume) => $call,
            Filesystem::FatReadOnly($volume) => $call,
            Filesystem::Exfat($volume) => $call,
            Filesystem::ExfatTree($volume) => $call,
            Filesystem::Ntfs($volume) => $call,
            Filesystem::NtfsReadOnly($volume) => $call,
        }
    };
}
macro_rules! mutable_backend {
    ($this:expr, $volume:ident => $call:expr) => {
        match $this {
            Filesystem::Fat($volume) => $call,
            Filesystem::FatReadOnly(_) => Err(Error::Unsupported),
            Filesystem::Exfat($volume) => $call,
            Filesystem::ExfatTree(_) => Err(Error::Unsupported),
            Filesystem::Ntfs($volume) => $call,
            Filesystem::NtfsReadOnly(_) => Err(Error::Unsupported),
        }
    };
}
impl Filesystem {
    fn layout(&self) -> Layout {
        backend!(self, v => v.layout)
    }
    fn healthy(&self) -> bool {
        backend!(self, v => v.healthy())
    }
    fn into_device(self) -> MountDisk {
        backend!(self, v => v.into_device())
    }
    fn device_mut(&mut self) -> Result<&mut MountDisk, Error> {
        mutable_backend!(self, v => Ok(v.device_mut()))
    }
    fn stop(&mut self) -> Result<(), Error> {
        let disk = self.device_mut()?;
        let flush = disk.flush();
        let stop = disk.stop();
        flush.and(stop)
    }
    fn count(&self) -> usize {
        match self {
            Self::Fat(v) => v.count(),
            Self::FatReadOnly(_) => 0,
            Self::Exfat(v) => v.entries().count(),
            Self::ExfatTree(_) => 0,
            Self::Ntfs(v) => v.entries().count(),
            Self::NtfsReadOnly(_) => 0,
        }
    }
    fn record(&self, index: usize, letter: u16, path: &mut [u16; 512]) -> Option<(Entry, usize)> {
        let entry = match self {
            Self::Fat(v) => return v.record(index, path),
            Self::FatReadOnly(_) => return None,
            Self::Exfat(v) => v.entries().nth(index),
            Self::ExfatTree(_) => return None,
            Self::Ntfs(v) => v.entries().nth(index),
            Self::NtfsReadOnly(_) => return None,
        }?;
        let length = entry.name.path(letter, path);
        Some((entry, length))
    }
    fn with_reader<T>(
        &mut self,
        id: u64,
        action: impl FnOnce(
            usize,
            &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
        ) -> Result<T, Error>,
    ) -> Result<T, Error> {
        backend!(self, v => v.with_reader(id, action))
    }
    fn read_at(&mut self, id: u64, offset: usize, output: &mut [u8]) -> Result<usize, Error> {
        backend!(self, v => v.read_at(id, offset, output))
    }
    fn create(&mut self, path: &[u16], kind: Kind, basic: Basic) -> Result<u64, Error> {
        if (kind == Kind::Directory) != (basic.attributes & 16 != 0) {
            return Err(Error::Unsupported);
        }
        if let Self::Fat(v) = self {
            return v.create_path(path, basic);
        }
        if let Self::ExfatTree(v) = self {
            return v.create(path, kind == Kind::Directory, basic);
        }
        if kind != Kind::File {
            return Err(Error::Unsupported);
        }
        mutable_backend!(self, v => v.create(Name::new(path)?, basic))
    }
    fn replace_from(
        &mut self,
        id: u64,
        length: usize,
        basic: Basic,
        source: &mut impl ReplacementSource,
    ) -> Result<(), Error> {
        if let Self::ExfatTree(v) = self {
            return v.replace_from(id, length, basic, source);
        }
        mutable_backend!(self, v => v.replace_from(id, length, basic, source))
    }
    fn remove(&mut self, id: u64) -> Result<(), Error> {
        if let Self::ExfatTree(v) = self {
            return v.remove(id);
        }
        mutable_backend!(self, v => v.remove(id))
    }
    fn rename(&mut self, id: u64, path: &[u16]) -> Result<(), Error> {
        if let Self::Fat(v) = self {
            return v.rename_path(id, path);
        }
        if let Self::ExfatTree(v) = self {
            return v.rename(id, path, None);
        }
        mutable_backend!(self, v => v.rename(id, Name::new(path)?))
    }
    fn replace_file(&mut self, src: u64, dst: u64, backup: &[u16]) -> Result<Basic, Error> {
        if let Self::Fat(v) = self {
            return v.replace_path(src, dst, backup);
        }
        mutable_backend!(self, v => v.replace_file(src, dst, Name::new(backup)?))
    }
    fn flush(&mut self) -> Result<(), Error> {
        backend!(self, v => v.flush())
    }
}
impl External {
    fn layout(&self) -> Layout {
        match self {
            Self::Detected(_, l) => *l,
            Self::Mounted { fs, .. } => fs.layout(),
        }
    }
    fn mounted(&self) -> bool {
        matches!(self,Self::Mounted{fs,..} if fs.healthy())
    }
    fn writable(&self) -> bool {
        self.mounted() && matches!(self, Self::Mounted { writable: true, .. })
    }
}
#[derive(Default)]
struct FatLoans {
    map: Option<FrameRun>,
    blocks: [Option<FrameRun>; EXTRA_BLOCKS],
}

impl FatLoans {
    fn empty(&self) -> bool {
        self.map.is_none() && self.blocks.iter().all(Option::is_none)
    }
}

// Only the mount and create paths construct this donor. The per-drive
// slot retains all runs until the corresponding filesystem has been
// consumed, including when a mount is rejected before publication.
struct FatWorkspace<'m, 'p> {
    loans: &'m mut FatLoans,
    memory: &'m mut PhysicalMemory<'p>,
    letter: u16,
}

impl Workspace<'static> for FatWorkspace<'_, '_> {
    fn bitmap(&mut self, bytes: usize) -> Result<&'static mut [u8], Error> {
        assert!(self.loans.map.is_none());
        let pages = bytes.div_ceil(4096);
        let run = self.memory.allocate_run(pages).map_err(|_| Error::Full)?;
        let ptr = crate::arch::physical::window::<u8>(run.address());
        self.loans.map = Some(run);
        // SAFETY: the exclusively allocated RAM covers the whole slice.
        // Initialize it before borrowing. The slot retains the run above.
        let map = unsafe {
            core::ptr::write_bytes(ptr, 0, bytes);
            core::slice::from_raw_parts_mut(ptr, bytes)
        };
        let _ = writeln!(
            crate::drivers::serial::Serial::emergency(),
            "deados: FAT map {} bytes={bytes} pages={pages}",
            self.letter as u8 as char,
        );
        Ok(map)
    }

    fn block(&mut self) -> Result<&'static mut CatalogBlock, Error> {
        const _: () = assert!(core::mem::align_of::<CatalogBlock>() <= 4096);
        let slot = self
            .loans
            .blocks
            .iter_mut()
            .find(|r| r.is_none())
            .ok_or(Error::Full)?;
        let pages = core::mem::size_of::<CatalogBlock>().div_ceil(4096);
        let run = self.memory.allocate_run(pages).map_err(|_| Error::Full)?;
        let ptr = crate::arch::physical::window::<CatalogBlock>(run.address());
        *slot = Some(run);
        // SAFETY: this new page-aligned run covers a complete block.
        // Initialize the Option values before forming the only reference.
        Ok(unsafe {
            ptr.write(CatalogBlock::new());
            &mut *ptr
        })
    }
}

pub(crate) struct Stores {
    boot: Option<Store<'static, BootDisk>>,
    external: [Option<External>; DISKS],
    fat_loans: [FatLoans; DISKS],
    mount_namespace: bool,
    offline: u8,
}
const ROOTS: [[u16; 28]; DISKS] = {
    let mut roots = [deados_abi::ascii_wide::<28>("\\Device\\BootVolume\\Volumes\\D"); DISKS];
    let mut i = 0;
    while i < DISKS {
        roots[i][27] = b'D' as u16 + i as u16;
        i += 1;
    }
    roots
};
// Only namespace names are donated. File bytes use on-demand physical pages.
static mut NAMES: [[u16; 1024]; foreign::NAMESPACE_SLOTS] = [[0; 1024]; foreign::NAMESPACE_SLOTS];

static mut FAT_STORAGE: [FatStorage; DISKS] = [const { FatStorage::new() }; DISKS];
static mut EXFAT_READ_STORAGE: [ExfatReadStorage; DISKS] =
    [const { ExfatReadStorage::new() }; DISKS];
static mut NTFS_READ_STORAGE: [NtfsReadStorage; DISKS] = [const { NtfsReadStorage::new() }; DISKS];

fn letter_from_id(id: u64) -> Option<usize> {
    if id & 0xff00_0000_0000_0000 != ID_BASE {
        return None;
    }
    let i = ((id >> 48) & 0xff) as usize;
    i.checked_sub(b'D' as usize).filter(|i| *i < DISKS)
}
/// A validated read-only owner keeps no bitmap loan after mount. Reuse
/// the boot I/O arena or borrow a physical run and return it on either outcome.
fn mount_with_claims(
    mut disk: MountDisk,
    layout: Layout,
    letter: u16,
    memory: &mut PhysicalMemory<'_>,
    scratch: &mut [u8],
    claim_bytes: impl FnOnce(&mut MountDisk, Layout) -> Result<usize, Error>,
    mount: impl FnOnce(MountDisk, &mut [u8]) -> Result<Filesystem, (MountDisk, Error)>,
    format: &str,
) -> Result<Filesystem, (MountDisk, Error)> {
    let bytes = match claim_bytes(&mut disk, layout) {
        Ok(bytes) => bytes,
        Err(error) => return Err((disk, error)),
    };
    if let Some(claims) = scratch.get_mut(..bytes) {
        return mount(disk, claims);
    }
    const PAGE: usize = 4096;
    let free_before = memory.statistics().free_pages;
    let run = match memory.allocate_run(bytes.div_ceil(PAGE)) {
        Ok(run) => run,
        Err(_) => return Err((disk, Error::Full)),
    };
    let pages = run.pages();
    let result = {
        // SAFETY: the physical-memory owner has exclusively allocated
        // this ordinary RAM run (not DMA or user memory), reached through
        // the kernel physical window.
        // Initialize it before creating the slice, which cannot outlive
        // mount; release the run only after the loan ends.
        let claims = unsafe {
            let ptr = crate::arch::physical::window::<u8>(run.address());
            core::ptr::write_bytes(ptr, 0, bytes);
            core::slice::from_raw_parts_mut(ptr, bytes)
        };
        mount(disk, claims)
    };
    memory
        .release_run(run)
        .expect("temporary filesystem allocation bitmap");
    let free_after = memory.statistics().free_pages;
    debug_assert_eq!(free_before, free_after);
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: {} validation {} claim_bytes={} temporary_pages={} free_before={} free_after={} released=true",
        format,
        letter as u8 as char,
        bytes,
        pages,
        free_before,
        free_after
    );
    result
}

impl Stores {
    /// Called once before any user process is published. Import writable raw
    /// files or publish a validated read-only root; no eager partition children.
    pub(crate) unsafe fn mount(
        boot: Option<Store<'static, BootDisk>>,
        disks: [Option<MountDisk>; DISKS],
        partitions: &mut PartitionDisks,
        manager: &mut Manager<DEVICE_CAPACITY>,
        volume: &mut SystemVolume,
        cache: &mut Cache,
        memory: &mut PhysicalMemory<'_>,
        scratch: &mut [u8],
    ) -> Self {
        let names = unsafe { &mut *(&raw mut NAMES) };
        for name in names.iter_mut() {
            volume
                .donate(Buffers {
                    name,
                    data: &mut [],
                })
                .expect("foreign cache donation");
        }
        let mount_namespace = volume.mount_directory(&MOUNT_PREFIX, false).is_ok();
        if !mount_namespace {
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: foreign mount namespace unavailable"
            );
        }
        let mut stores = Self {
            boot,
            external: core::array::from_fn(|_| None),
            fat_loans: core::array::from_fn(|_| FatLoans::default()),
            mount_namespace,
            offline: 0,
        };
        stores.attach(disks, partitions, manager, volume, cache, memory, scratch);
        stores
    }

    fn release_fat_loan(&mut self, index: usize, memory: &mut PhysicalMemory<'_>) {
        assert!(self.external[index].is_none());
        let loans = &mut self.fat_loans[index];
        let mut blocks = 0;
        for run in loans.blocks.iter_mut().filter_map(Option::take) {
            memory.release_run(run).expect("retire FAT catalog block");
            blocks += 1;
        }
        if blocks != 0 {
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: FAT catalog {} released blocks={blocks}",
                (b'D' + index as u8) as char,
            );
        }
        if let Some(run) = loans.map.take() {
            let pages = run.pages();
            memory.release_run(run).expect("retire FAT ownership map");
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: FAT map {} released pages={pages}",
                (b'D' + index as u8) as char,
            );
        }
    }

    /// The terminal device shutdown has already stopped whole disks
    /// and dropped partition views. End any remaining filesystem loans.
    pub(crate) fn release_fat_loans(&mut self, memory: &mut PhysicalMemory<'_>) {
        for index in 0..DISKS {
            if !self.fat_loans[index].empty() {
                drop(self.external[index].take());
                self.release_fat_loan(index, memory);
            }
        }
    }

    fn fat32_limit(&self, index: usize) -> usize {
        foreign::fat32_limit(
            self.external
                .iter()
                .enumerate()
                .filter_map(|(i, slot)| match slot {
                    Some(External::Mounted {
                        fs: Filesystem::Fat(v),
                        ..
                    }) if i != index => Some(v.count()),
                    _ => None,
                }),
        )
    }

    pub(super) fn occupied(&self) -> u8 {
        self.external
            .iter()
            .enumerate()
            .fold(0, |mask, (i, slot)| mask | (u8::from(slot.is_some()) << i))
    }

    /// The one Stores owner can mount into an empty slot at boot or
    /// after all views of the previous occupant have been retired.
    pub(super) fn attach(
        &mut self,
        disks: [Option<MountDisk>; DISKS],
        partitions: &mut PartitionDisks,
        manager: &mut Manager<DEVICE_CAPACITY>,
        volume: &mut SystemVolume,
        cache: &mut Cache,
        memory: &mut PhysicalMemory<'_>,
        scratch: &mut [u8],
    ) -> u8 {
        let mut attached = 0;
        for (index, disk) in disks.into_iter().enumerate() {
            let Some(mut disk) = disk else { continue };
            assert!(self.external[index].is_none() && self.fat_loans[index].empty());
            // SAFETY: index is bounded by DISKS. An empty slot has no
            // live filesystem borrowing its buffers. Form references to
            // this slot only, since other volumes may still be mounted.
            let (fat_buffer, exfat_buffer, ntfs_buffer) = unsafe {
                (
                    &mut *(&raw mut FAT_STORAGE[index]),
                    &mut *(&raw mut EXFAT_READ_STORAGE[index]),
                    &mut *(&raw mut NTFS_READ_STORAGE[index]),
                )
            };
            let layout = foreign::probe(&mut disk).unwrap_or(Layout {
                format: Format::Unknown,
                sectors: disk.sectors(),
                serial: 0,
                label: [0; 32],
            });
            let letter = b'D' as u16 + index as u16;
            let partition = disk.partition();
            use crate::drivers::storage::Disk;
            let usb = matches!(
                &disk,
                MountDisk::Whole(Disk::Usb(_) | Disk::Ehci(_))
                    | MountDisk::UsbPartition { .. }
            );
            let removable = usb || matches!(disk, MountDisk::Whole(Disk::Sd(_)));
            if matches!(disk, MountDisk::UsbPartition { .. }) && layout.format != Format::Fat32 {
                continue;
            }
            if self.mount_namespace
                && layout.format == Format::Fat32
                && let MountDisk::Whole(d) = &mut disk
            {
                d.enable_usb_writes();
            }
            let mut writable = disk.writable();
            let item = if self.mount_namespace
                && (layout.fat() || matches!(layout.format, Format::Exfat | Format::Ntfs))
                && (writable || partition.is_some() || removable)
            {
                let mounted = if layout.fat() {
                    let mut read_only = |disk, buffer, memory: &mut PhysicalMemory<'_>| {
                        mount_with_claims(
                            disk,
                            layout,
                            letter,
                            memory,
                            scratch,
                            ReadOnlyFat::claim_bytes,
                            |disk, claims| {
                                ReadOnlyFat::mount(disk, layout, letter, buffer, claims)
                                    .map(Filesystem::FatReadOnly)
                            },
                            "FAT",
                        )
                    };
                    if writable {
                        match FatVolume::try_mount_with_workspace(
                            disk,
                            layout,
                            letter,
                            fat_buffer,
                            self.fat32_limit(index),
                            &mut FatWorkspace {
                                loans: &mut self.fat_loans[index],
                                memory,
                                letter,
                            },
                        ) {
                            Ok(fs) => Ok(Filesystem::Fat(fs)),
                            // Files beyond the writable profile, such as
                            // large ones, can still be read.
                            Err((mut disk, Error::Unsupported | Error::Full, buffer)) => {
                                if usb
                                    && let MountDisk::Whole(d)
                                    | MountDisk::UsbPartition { view: d, .. } = &mut disk
                                {
                                    d.restrict_usb();
                                }
                                self.release_fat_loan(index, memory);
                                writable = false;
                                read_only(disk, buffer, memory)
                            }
                            Err((disk, error, _)) => {
                                self.release_fat_loan(index, memory);
                                Err((disk, error))
                            }
                        }
                    } else {
                        read_only(disk, fat_buffer, memory)
                    }
                } else if layout.format == Format::Exfat {
                    let mut read_only = |disk, buffer, memory: &mut PhysicalMemory<'_>| {
                        mount_with_claims(
                            disk,
                            layout,
                            letter,
                            memory,
                            scratch,
                            TreeExfat::claim_bytes,
                            |disk, claims| {
                                TreeExfat::mount(disk, layout, letter, buffer, claims)
                                    .map(Filesystem::ExfatTree)
                            },
                            "exFAT",
                        )
                    };
                    if writable && partition.is_some() {
                        // The tree owner keeps its checked allocation bitmap.
                        let map = TreeExfat::claim_bytes(&mut disk, layout).and_then(|bytes| {
                            FatWorkspace {
                                loans: &mut self.fat_loans[index],
                                memory,
                                letter,
                            }
                            .bitmap(bytes)
                        });
                        let result = match map {
                            Ok(map) => {
                                TreeExfat::mount_writable(disk, layout, letter, exfat_buffer, map)
                                    .map(Filesystem::ExfatTree)
                            }
                            Err(error) => Err((disk, error)),
                        };
                        match result {
                            Ok(fs) => Ok(fs),
                            Err((disk, error)) => {
                                let _ = writeln!(
                                    crate::drivers::serial::Serial::emergency(),
                                    "deados: exFAT {} stays read-only: {error:?}",
                                    letter as u8 as char
                                );
                                self.release_fat_loan(index, memory);
                                writable = false;
                                // SAFETY: the failed mount returned its borrow of
                                // this slot's storage; nothing else holds it.
                                let buffer = unsafe { &mut *(&raw mut EXFAT_READ_STORAGE[index]) };
                                read_only(disk, buffer, memory)
                            }
                        }
                    } else if writable {
                        match ExfatVolume::mount(disk, layout, letter) {
                            Ok(fs) => Ok(Filesystem::Exfat(fs)),
                            Err((mut disk, Error::Unsupported | Error::Full)) => {
                                if usb
                                    && let MountDisk::Whole(d)
                                    | MountDisk::UsbPartition { view: d, .. } = &mut disk
                                {
                                    d.restrict_usb();
                                }
                                writable = false;
                                read_only(disk, exfat_buffer, memory)
                            }
                            Err(error) => Err(error),
                        }
                    } else {
                        read_only(disk, exfat_buffer, memory)
                    }
                } else {
                    if writable {
                        NtfsVolume::mount(disk, layout, letter).map(Filesystem::Ntfs)
                    } else {
                        mount_with_claims(
                            disk,
                            layout,
                            letter,
                            memory,
                            scratch,
                            ReadOnlyNtfs::claim_bytes,
                            |disk, claims| {
                                ReadOnlyNtfs::mount(disk, layout, letter, ntfs_buffer, claims)
                                    .map(Filesystem::NtfsReadOnly)
                            },
                            "NTFS",
                        )
                    }
                };
                match mounted {
                    Ok(mut fs) => {
                        if let Filesystem::FatReadOnly(v) = &fs {
                            let _ = writeln!(
                                crate::drivers::serial::Serial::emergency(),
                                "deados: FAT lazy {} entries={} boot_file_stamps=0",
                                letter as u8 as char,
                                v.count()
                            );
                        }
                        if let Filesystem::ExfatTree(v) = &fs {
                            let _ = writeln!(
                                crate::drivers::serial::Serial::emergency(),
                                "deados: exFAT lazy {} entries={} boot_file_stamps=0",
                                letter as u8 as char,
                                v.count()
                            );
                        }
                        if let Filesystem::NtfsReadOnly(v) = &fs {
                            let _ = writeln!(
                                crate::drivers::serial::Serial::emergency(),
                                "deados: NTFS lazy {} entries={} boot_file_stamps=0",
                                letter as u8 as char,
                                v.count()
                            );
                        }
                        let count = fs.count();
                        let mut installed = [None; foreign::FAT32_FILES];
                        let result = (|| {
                            if count > installed.len() {
                                return Err(Error::Full);
                            }
                            for (i, node) in installed[..count].iter_mut().enumerate() {
                                let mut path = [0; 512];
                                let (record, len) =
                                    fs.record(i, letter, &mut path).ok_or(Error::Corrupt)?;
                                if !writable {
                                    return Err(Error::Unsupported);
                                }
                                let directory = record.basic.attributes & 16 != 0;
                                if directory && !matches!(fs, Filesystem::Fat(_)) {
                                    return Err(Error::Unsupported);
                                }
                                let installed_node = volume
                                    .install_persistent(
                                        &path[..len],
                                        if directory { Kind::Directory } else { Kind::File },
                                        record.basic,
                                        record.length,
                                        layout.format.file_limit(),
                                        record.id,
                                    )
                                    .map_err(|_| Error::Full)?;
                                *node = Some(installed_node);
                                if directory {
                                    continue;
                                }
                                fs.with_reader(record.id, |length, read| {
                                    if length != record.length {
                                        return Err(Error::Corrupt);
                                    }
                                    cache.register_from(memory, installed_node, length, read)
                                })?;
                            }
                            volume
                                .mount_directory(&ROOTS[index], writable)
                                .map_err(|_| Error::Full)?;
                            Ok::<(), Error>(())
                        })();
                        if let Err(error) = result {
                            for node in installed.into_iter().rev().flatten() {
                                volume
                                    .discard_import(node)
                                    .expect("unpublished foreign node");
                                cache.discard_import(memory, node);
                            }
                            let _ = writeln!(
                                crate::drivers::serial::Serial::emergency(),
                                "deados: filesystem mount {} rejected {error:?}",
                                letter as u8 as char
                            );
                            // Retain the disk for orderly device shutdown, but
                            // never publish a writable root for partial import.
                            let disk = fs.into_device();
                            self.release_fat_loan(index, memory);
                            if partition.is_some() {
                                continue;
                            }
                            External::Detected(disk, layout)
                        } else {
                            if let Some(id) = partition {
                                partitions.mounted(id, letter, manager);
                            }
                            External::Mounted {
                                fs,
                                writable,
                                partition,
                            }
                        }
                    }
                    Err((disk, error)) => {
                        let _ = writeln!(
                            crate::drivers::serial::Serial::emergency(),
                            "deados: filesystem mount {} rejected {error:?}",
                            letter as u8 as char
                        );
                        if partition.is_some() {
                            continue;
                        }
                        External::Detected(disk, layout)
                    }
                }
            } else {
                if partition.is_some() {
                    continue;
                }
                External::Detected(disk, layout)
            };
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: disk {}: format={:?} sectors={} mounted={} writable={} partition={}",
                letter as u8 as char,
                layout.format,
                layout.sectors,
                item.mounted(),
                item.writable(),
                partition.is_some()
            );
            self.external[index] = Some(item);
            attached |= 1 << index;
        }
        attached
    }

    /// Do not change any name or permission until all sibling volumes
    /// are idle. The desktop BSP serializes this with opens and removal.
    pub(super) fn prepare_eject(&mut self, letters: u8, files: &SystemVolume) -> Result<(), u32> {
        if self.offline & letters != 0 {
            return Err(21);
        }
        for (i, root) in ROOTS.iter().enumerate() {
            if letters & (1 << i) == 0 {
                continue;
            }
            match &self.external[i] {
                Some(External::Mounted { fs, .. }) => {
                    if !fs.healthy() {
                        return Err(1117);
                    }
                    if files.mount_busy(root).map_err(|_| 32u32)? {
                        return Err(32);
                    }
                }
                Some(External::Detected(..)) => (),
                None => return Err(21),
            }
        }
        for (i, slot) in self.external.iter_mut().enumerate() {
            if letters & (1 << i) != 0
                && let Some(External::Mounted {
                    writable: true, fs, ..
                }) = slot
            {
                fs.flush().map_err(|_| 1117u32)?;
            }
        }
        Ok(())
    }

    /// Hide all letters together. Keep the corresponding slots reserved
    /// while old handles and mapped files are still pinned.
    fn withdraw_names(
        &mut self,
        letters: u8,
        files: &mut SystemVolume,
        cache: &mut Cache,
        memory: &mut PhysicalMemory<'_>,
    ) -> bool {
        self.offline |= letters;
        let mut ready = true;
        for (i, root) in ROOTS.iter().enumerate() {
            if letters & (1 << i) == 0 {
                continue;
            }
            if matches!(self.external[i], Some(External::Mounted { .. })) {
                match files.withdraw_mount(root) {
                    // Another partition on this disk may have taken longer to drain.
                    Ok(true) | Err(deados_kernel::io::Error::MissingPath) => (),
                    _ => ready = false,
                }
            }
        }
        cache.forget_stale(files, memory);
        ready
    }

    /// Whole fixed disks with an existing filesystem retain their normal
    /// mount until Setup has validated the target and checked for open files.
    pub(super) fn fixed_disk(&mut self, slot: usize) -> Result<&mut MountDisk, Error> {
        let disk = match self.external.get_mut(slot).and_then(Option::as_mut) {
            Some(External::Detected(disk, _)) => disk,
            Some(External::Mounted {
                fs,
                partition: None,
                writable: true,
            }) => fs.device_mut()?,
            _ => return Err(Error::Absent),
        };
        use crate::drivers::storage::Disk;
        if matches!(disk, MountDisk::Whole(Disk::Virtio(_) | Disk::Ahci(_))) && disk.writable() {
            Ok(disk)
        } else {
            Err(Error::Unsupported)
        }
    }

    pub(super) fn take_fixed(
        &mut self,
        slot: usize,
        files: &mut SystemVolume,
        cache: &mut Cache,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<crate::drivers::storage::Disk, Error> {
        self.fixed_disk(slot)?;
        let letters = 1 << slot;
        if !self.withdraw_names(letters, files, cache, memory) {
            return Err(Error::Device);
        }
        let disk = match self.external[slot].take().unwrap() {
            External::Mounted { fs, .. } => fs.into_device(),
            External::Detected(disk, _) => disk,
        };
        self.release_fat_loan(slot, memory);
        self.offline &= !letters;
        let MountDisk::Whole(disk) = disk else {
            unreachable!()
        };
        Ok(disk)
    }

    pub(super) fn withdraw(
        &mut self,
        letters: u8,
        files: &mut SystemVolume,
        cache: &mut Cache,
        memory: &mut PhysicalMemory<'_>,
    ) -> bool {
        let ready = self.withdraw_names(letters, files, cache, memory);
        if ready {
            for i in 0..DISKS {
                if letters & (1 << i) != 0 {
                    // Surprise removal cannot flush the vanished device.
                    // All submitted transfers are synchronous. Drop this
                    // loan without issuing I/O to a replacement on the port.
                    let disk = match self.external[i].take() {
                        Some(External::Mounted {
                            fs,
                            partition: None,
                            ..
                        }) => fs.into_device(),
                        Some(External::Detected(disk, _)) => disk,
                        other => {
                            drop(other);
                            self.release_fat_loan(i, memory);
                            continue;
                        }
                    };
                    self.release_fat_loan(i, memory);
                    use crate::drivers::storage::Disk;
                    let MountDisk::Whole(mut loan @ (Disk::Usb(_) | Disk::Ehci(_) | Disk::Sd(_))) = disk else {
                        unreachable!("only removable disk loans can be withdrawn");
                    };
                    loan.stop().expect("retire removable disk loan");
                }
            }
            self.offline &= !letters;
        }
        ready
    }
    fn resident_fat(&self, index: usize) -> Option<&FatVolume<'static, MountDisk>> {
        if self.offline & (1 << index) != 0 {
            return None;
        }
        match self.external[index].as_ref()? {
            External::Mounted {
                fs: Filesystem::Fat(v),
                ..
            } => Some(v),
            _ => None,
        }
    }

    pub(crate) fn expand_fat_aliases(
        &self,
        path: &[u16],
        insensitive: bool,
        output: &mut [u16; 512],
    ) -> Result<Option<usize>, Error> {
        let Ok(Some((i, relative))) = volume_path(path) else {
            return Ok(None);
        };
        let Some(fat) = self.resident_fat(i) else {
            return Ok(None);
        };
        let prefix = path.len() - relative.len();
        let Some(len) = fat.expand_aliases(relative, insensitive, &mut output[prefix..])? else {
            return Ok(None);
        };
        output[..prefix].copy_from_slice(&path[..prefix]);
        Ok(Some(prefix + len))
    }

    pub(crate) fn short_name(&self, id: u64) -> Result<[u16; 12], deados_kernel::io::FileError> {
        let Some(fat) = letter_from_id(id).and_then(|i| self.resident_fat(i)) else {
            return Ok([0; 12]);
        };
        fat.short_name(id)
            .map_err(|_| deados_kernel::io::FileError::Io)
    }

    /// Recognize on-demand read-only partition roots, even with uncached parents.
    pub(crate) fn lazy_path<'a>(&self, path: &'a [u16]) -> Option<(usize, &'a [u16])> {
        if path.len() < 28
            || !path
                .iter()
                .zip(MOUNT_PREFIX)
                .all(|(&a, b)| a <= 127 && (a as u8).eq_ignore_ascii_case(&(b as u8)))
            || path[26] != 92
            || path[27] > 127
        {
            return None;
        }
        let i = (path[27] as u8).to_ascii_uppercase().checked_sub(b'D')? as usize;
        if i >= DISKS || self.offline & (1 << i) != 0 { return None; }
        if !matches!(
            self.external.get(i)?.as_ref()?,
            External::Mounted {
                fs: Filesystem::FatReadOnly(_)
                    | Filesystem::ExfatTree(_)
                    | Filesystem::NtfsReadOnly(_),
                ..
            }
        ) {
            return None;
        }
        let rest = &path[28..];
        if rest.is_empty() {
            Some((i, rest))
        } else if rest[0] == 92 {
            Some((i, &rest[1..]))
        } else {
            None
        }
    }
    fn lookup_lazy(
        &mut self,
        path: &[u16],
        insensitive: bool,
        canonical: &mut [u16; 512],
    ) -> Result<Option<(Entry, usize, usize, bool)>, LookupError> {
        let Some((i, relative)) = self.lazy_path(path) else {
            return Ok(None);
        };
        if relative.is_empty() {
            return Ok(None);
        }
        // A case-sensitive native lookup must also match the mount prefix.
        if !insensitive && path[..28] != ROOTS[i] {
            return Err(LookupError::MissingPath);
        }
        let Some(External::Mounted { fs, writable, .. }) = self.external[i].as_mut() else {
            unreachable!()
        };
        let writable = *writable;
        match fs {
            Filesystem::FatReadOnly(v) => {
                let (entry, len) = v.lookup(relative, insensitive, canonical)?;
                Ok(Some((entry, len, v.allocation(entry), false)))
            }
            Filesystem::ExfatTree(v) => {
                let (entry, len) = v.lookup(relative, insensitive, canonical)?;
                Ok(Some((entry, len, v.allocation(entry), writable)))
            }
            Filesystem::NtfsReadOnly(v) => v
                .lookup(relative, insensitive, canonical)
                .map(|(entry, len, allocation)| Some((entry, len, allocation, false))),
            _ => unreachable!(),
        }
    }
    /// Whether an on-demand volume path can be changed.
    pub(crate) fn lazy_writable(&self, path: &[u16]) -> Option<bool> {
        let (i, _) = self.lazy_path(path)?;
        Some(matches!(
            self.external[i],
            Some(External::Mounted { writable: true, .. })
        ))
    }
    /// The namespace retired the node with this identity.
    pub(crate) fn forget_lazy(&mut self, id: u64) {
        if let Some(i) = letter_from_id(id)
            && let Some(External::Mounted {
                fs: Filesystem::ExfatTree(v),
                ..
            }) = self.external[i].as_mut()
        {
            v.forget(id);
        }
    }
    /// Whether a directory on an on-demand volume has no entries. Other
    /// volumes keep every child in the namespace and answer `None`.
    pub(crate) fn directory_empty(&mut self, id: u64) -> Result<Option<bool>, Error> {
        match letter_from_id(id).map(|i| self.fat(i)) {
            Some(Ok(Filesystem::ExfatTree(v))) if v.writable() => v.directory_empty(id).map(Some),
            _ => Ok(None),
        }
    }
    pub(crate) fn lazy_directory_item(
        &mut self,
        path: &[u16],
        id: u64,
        cursor: usize,
    ) -> Result<Option<deados_kernel::io::directory::Item>, deados_kernel::io::FileError> {
        use deados_kernel::io::{FileError, directory::Item};
        let (i, relative) = self.lazy_path(path).ok_or(FileError::Stale)?;
        let Some(External::Mounted { fs, .. }) = self.external[i].as_mut() else {
            unreachable!()
        };
        let directory = (!relative.is_empty()).then_some(id);
        let result = match fs {
            Filesystem::FatReadOnly(v) => v.directory_next_with_short(directory, cursor),
            Filesystem::ExfatTree(v) => v.directory_next(directory, cursor).map(|item| {
                item.map(|(entry, next, allocation)| (entry, next, allocation, [0; 12]))
            }),
            Filesystem::NtfsReadOnly(v) => v.directory_next_with_short(directory, cursor),
            _ => unreachable!(),
        };
        let Some((entry, next, allocation, short)) = result.map_err(|_| FileError::Io)? else {
            return Ok(None);
        };
        let mut units = [0; 255];
        let len = entry.name.unit_len();
        for (out, unit) in units.iter_mut().zip(entry.name.units()) {
            *out = unit;
        }
        Item::new(
            &units[..len],
            entry.basic,
            entry.length as u64,
            allocation,
            next,
        )
        .and_then(|item| {
            item.with_short_name(
                &short[..short.iter().position(|&u| u == 0).unwrap_or(short.len())],
            )
        })
        .map(Some)
    }
    pub(crate) fn external_space(&self, letter: u16) -> Result<[u64; 3], u32> {
        let index = usize::from(letter.checked_sub(u16::from(b'D')).ok_or(3u32)?);
        let slot = self
            .external
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(3u32)?;
        if self.offline & (1 << index) != 0 {
            return Err(3);
        }
        let External::Mounted { fs, .. } = slot else {
            return Err(1005);
        };
        if !fs.healthy() {
            return Err(1117);
        }
        let (total, free, spc) = backend!(fs, v => v.space());
        Ok([u64::from(total), u64::from(free), u64::from(spc)])
    }
    pub(crate) fn boot_space(&self) -> Result<(u64, u64), Error> {
        let Some(store) = &self.boot else { return Ok((0, 0)) };
        let sectors = (store.file_limit() / 512) as u64;
        Ok((store.slots() as u64 * sectors, store.free_slots()? as u64 * sectors))
    }
    pub(crate) fn has_boot(&self) -> bool {
        self.boot.is_some()
    }
    fn boot(&mut self) -> Result<&mut Store<'static, BootDisk>, Error> {
        self.boot.as_mut().ok_or(Error::Unsupported)
    }
    fn fat(&mut self, index: usize) -> Result<&mut Filesystem, Error> {
        if index >= DISKS || self.offline & (1 << index) != 0 { return Err(Error::Absent); }
        match self.external.get_mut(index).and_then(Option::as_mut) {
            Some(External::Mounted { fs, .. }) => Ok(fs),
            _ => Err(Error::Unsupported),
        }
    }
    fn writable_fs(&mut self, index: usize) -> Result<&mut Filesystem, Error> {
        self.writable_slot(index).map(|(fs, _)| fs)
    }
    fn writable_slot(&mut self, index: usize) -> Result<(&mut Filesystem, &mut FatLoans), Error> {
        if index >= DISKS || self.offline & (1 << index) != 0 {
            return Err(Error::Absent);
        }
        match self.external.get_mut(index).and_then(Option::as_mut) {
            Some(External::Mounted {
                fs, writable: true, ..
            }) => Ok((fs, &mut self.fat_loans[index])),
            _ => Err(Error::Unsupported),
        }
    }
    pub(crate) fn mounted(&self, letter: u16) -> bool {
        self.info(letter).is_some_and(|(_, mounted, _)| mounted)
    }
    pub(crate) fn info(&self, letter: u16) -> Option<(Layout, bool, bool)> {
        let index = usize::from(letter.checked_sub(b'D' as u16)?);
        let ext = self.external.get(index)?.as_ref()?;
        if self.offline & (1 << index) != 0 { return None; }
        Some((ext.layout(), ext.mounted(), ext.writable()))
    }
    pub(crate) fn create(
        &mut self,
        path: &[u16],
        kind: Kind,
        basic: Basic,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<u64, Error> {
        if let Some((i, relative)) = volume_path(path)? {
            let limit = self.fat32_limit(i);
            let (fs, loans) = self.writable_slot(i)?;
            if let Filesystem::Fat(v) = fs {
                if v.count() >= limit {
                    return Err(Error::Full);
                }
                v.reserve_create(&mut FatWorkspace {
                    loans,
                    memory,
                    letter: b'D' as u16 + i as u16,
                })?;
            }
            fs.create(relative, kind, basic)
        } else {
            self.boot()?.create(path, kind, basic)
        }
    }
    pub(crate) fn supersede(&mut self, id: u64, basic: Basic) -> Result<u64, Error> {
        if letter_from_id(id).is_some() {
            return Err(Error::Unsupported);
        }
        self.boot()?.supersede(id, basic)
    }
    pub(crate) fn replace_from(
        &mut self,
        id: u64,
        length: usize,
        basic: Basic,
        source: &mut impl ReplacementSource,
    ) -> Result<(), Error> {
        if let Some(i) = letter_from_id(id) {
            self.writable_fs(i)?.replace_from(id, length, basic, source)
        } else {
            self.boot()?.replace_from(id, length, basic, source)
        }
    }
    pub(crate) fn with_reader<T>(
        &mut self,
        id: u64,
        action: impl FnOnce(
            usize,
            &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
        ) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if let Some(i) = letter_from_id(id) {
            self.fat(i)?.with_reader(id, action)
        } else {
            self.boot()?.with_reader(id, action)
        }
    }
    pub(crate) fn file_limit(&self, path: &[u16]) -> Result<usize, Error> {
        Ok(if let Some((index, _)) = volume_path(path)? {
            let external = self.external[index].as_ref().ok_or(Error::Absent)?;
            if let External::Mounted {
                fs: Filesystem::ExfatTree(v),
                ..
            } = external
                && v.writable()
            {
                return Ok(foreign::MAX_FILE_BYTES);
            }
            external.layout().format.file_limit()
        } else {
            // Without a data volume the creation itself is refused.
            self.boot.as_ref().map_or(fs::STAGING_BYTES, Store::file_limit)
        })
    }
    pub(crate) fn read_file_at(
        &mut self,
        id: u64,
        offset: usize,
        output: &mut [u8],
    ) -> Result<usize, Error> {
        if let Some(i) = letter_from_id(id) {
            self.fat(i)?.read_at(id, offset, output)
        } else {
            self.boot()?.read_at(id, offset, output)
        }
    }
    pub(crate) fn remove(&mut self, id: u64) -> Result<(), Error> {
        if let Some(i) = letter_from_id(id) {
            self.writable_fs(i)?.remove(id)
        } else {
            self.boot()?.remove(id)
        }
    }
    /// The boot store also records `basic` with the new name. External
    /// volumes keep their stored attributes.
    pub(crate) fn rename_over(
        &mut self,
        id: u64,
        path: &[u16],
        target: Option<u64>,
        basic: Basic,
    ) -> Result<(), Error> {
        match (letter_from_id(id), volume_path(path)?) {
            (Some(i), Some((j, name))) if i == j => {
                match (self.writable_fs(i)?, target) {
                    (fs, None) => fs.rename(id, name),
                    (Filesystem::Fat(v), Some(dst)) if letter_from_id(dst) == Some(i) => {
                        v.rename_over_path(id, name, dst)
                    }
                    (Filesystem::ExfatTree(v), Some(dst)) if letter_from_id(dst) == Some(i) => {
                        v.rename(id, name, Some(dst))
                    }
                    _ => Err(Error::Unsupported),
                }
            }
            (None, None) if target.and_then(letter_from_id).is_none() => {
                self.boot()?.rename_over(id, path, target, basic)
            }
            _ => Err(Error::Unsupported),
        }
    }
    /// The stored object `id` and the path name the same volume.
    pub(crate) fn same_volume(id: u64, path: &[u16]) -> Result<bool, Error> {
        Ok(letter_from_id(id) == volume_path(path)?.map(|(index, _)| index))
    }
    /// The object lives on an external volume.
    pub(crate) fn external(id: u64) -> bool {
        letter_from_id(id).is_some()
    }
    pub(crate) fn fat32_file(&self, id: u64) -> bool {
        letter_from_id(id).is_some_and(|i| {
            matches!(&self.external[i], Some(External::Mounted { fs: Filesystem::Fat(v), .. })
                if v.layout.format == Format::Fat32)
        })
    }
    /// Update the directory entry independently of the file data.
    pub(crate) fn set_basic(&mut self, id: u64, basic: Basic) -> Result<(), Error> {
        if let Some(i) = letter_from_id(id) {
            return match self.writable_fs(i)? {
                Filesystem::Fat(v) => v.set_basic(id, basic),
                Filesystem::ExfatTree(v) => v.set_basic(id, basic),
                _ => Err(Error::Unsupported),
            };
        }
        self.boot()?.set_basic(id, basic)
    }
    pub(crate) fn replace_file(
        &mut self,
        source: u64,
        destination: u64,
        path: &[u16],
        backup: Option<&[u16]>,
        old: Option<u64>,
    ) -> Result<Basic, Error> {
        let (src, dst) = (letter_from_id(source), letter_from_id(destination));
        let backup_path = backup.map(volume_path).transpose()?.flatten();
        if let (Some(i), Some(j)) = (src, dst)
            && i == j
            && old.is_none()
            && let Filesystem::ExfatTree(v) = self.writable_fs(i)?
        {
            fn within(i: usize, p: &[u16]) -> Result<&[u16], Error> {
                match volume_path(p)? {
                    Some((k, name)) if k == i => Ok(name),
                    _ => Err(Error::Unsupported),
                }
            }
            let path = within(i, path)?;
            let backup = backup.map(|b| within(i, b)).transpose()?;
            return v.replace_file(source, destination, path, backup);
        }
        match (src, dst, backup_path) {
            (Some(i), Some(j), Some((k, name))) if i == j && j == k && old.is_none() => {
                self.writable_fs(i)?.replace_file(source, destination, name)
            }
            (None, None, None) if old.and_then(letter_from_id).is_none() => {
                self.boot()?.replace_file(source, destination, backup, old)
            }
            _ => Err(Error::Unsupported),
        }
    }
    /// Drop any partition loan before stopping its physical transport.
    pub(crate) fn retire_boot(&mut self) -> Result<(), Error> {
        self.boot.take().ok_or(Error::Absent)?.flush()
    }
    pub(crate) fn flush_boot(&mut self) -> Result<(), Error> {
        self.boot()?.flush()
    }
    /// A removable disk can disappear while polling is suspended.
    /// Complete device writes without surrendering the live mounts.
    pub(crate) fn flush_writable(&mut self) -> Result<(), Error> {
        if let Some(boot) = self.boot.as_mut() {
            boot.flush()?;
        }
        for volume in self.external.iter_mut().flatten() {
            if let External::Mounted { writable: true, fs, .. } = volume {
                fs.flush()?;
            }
        }
        Ok(())
    }

    /// Mark writable exFAT volumes clean after a second without changes.
    pub(crate) fn settle(&mut self, now: u64) {
        for slot in &mut self.external {
            if let Some(External::Mounted {
                fs: Filesystem::ExfatTree(fs),
                ..
            }) = slot
            {
                fs.settle(now, 1000);
            }
        }
    }
    pub(crate) fn flush_id(&mut self, id: u64) -> Result<(), Error> {
        if let Some(i) = letter_from_id(id) {
            self.fat(i)?.flush()
        } else {
            self.flush_boot()
        }
    }
    /// Final user/section retirement precedes this operation. Release all
    /// logical views first; PartitionDisks then revokes/stops physical owners.
    pub(crate) fn retire_partitions(&mut self) -> usize {
        let mut count = 0;
        for slot in &mut self.external {
            if matches!(
                slot,
                Some(External::Mounted {
                    partition: Some(_),
                    ..
                })
            ) {
                if let Some(External::Mounted {
                    writable: true, fs, ..
                }) = slot
                    && let Err(error) = fs.flush()
                {
                    let _ = writeln!(
                        crate::drivers::serial::Serial::emergency(),
                        "deados: partition shutdown flush failed {error:?}"
                    );
                }
                drop(slot.take());
                count += 1;
            }
        }
        count
    }
    pub(crate) fn stop_external(&mut self, index: usize) -> Result<(), Error> {
        let slot = self.external.get_mut(index).ok_or(Error::Missing)?;
        // A whole-device read-only filesystem has no dirty state.
        // Retire its disk loan before the host controller is stopped.
        if matches!(
            slot,
            Some(External::Mounted {
                partition: None,
                writable: false,
                ..
            })
        ) {
            let Some(External::Mounted { fs, .. }) = slot.take() else {
                unreachable!()
            };
            return fs.into_device().stop();
        }
        let disk = match slot.as_mut().ok_or(Error::Missing)? {
            External::Mounted {
                fs,
                partition: None,
                ..
            } => return fs.stop(),
            External::Mounted {
                partition: Some(_), ..
            } => return Err(Error::Unsupported),
            External::Detected(d, _) => d,
        };
        let flush = disk.flush();
        let stop = disk.stop();
        flush.and(stop)
    }
}
