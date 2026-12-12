//! Disk ownership and routing between the immutable boot namespace, DOSFS
//! data disk and independently discovered foreign block volumes.
use super::{DEVICE_CAPACITY, MountDisk, PartitionDisks};
use crate::{drivers::storage::Ata, init::files::SystemVolume};
use core::{cell::RefCell, fmt::Write};
use deados_kernel::io::pnp::{DeviceId, Manager};
use deados_kernel::io::{
    Basic, Buffers, Kind, Node,
    exfat::{ExfatReadStorage, ExfatVolume, ReadOnlyExfat},
    fat::{FatStorage, FatVolume, ReadOnlyFat},
    foreign::{
        self, Entry, Format, ID_BASE, Layout, LookupError, MOUNT_PREFIX, Name,
        VOLUME_SLOTS as DISKS,
    },
    fs::{self, Store},
    ntfs::{NtfsReadStorage, NtfsVolume, ReadOnlyNtfs},
    storage::{Block, Error, PatchBytes, ReplacementSource},
};
use deados_kernel::memory::PhysicalMemory;
#[path = "cache.rs"]
mod cache;
pub(crate) use cache::Cache;
pub(crate) struct DataVolume {
    // The stopped BSP owns disk transport and independent staging.
    pub(crate) store: RefCell<Stores>,
    pub(crate) cache: Cache,
    pub(crate) scratch: &'static mut [u8; fs::CAPACITY],
}
impl DataVolume {
    pub(crate) fn new(
        store: Stores,
        cache: Cache,
        scratch: &'static mut [u8; fs::CAPACITY],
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
        let Some((entry, len, allocation)) = self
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
            return Ok(Some((node, len)));
        }
        if files.lazy_count() >= foreign::LAZY_NODES {
            let idle = files.idle_lazy().ok_or(0xc000009au32)?;
            files
                .retire_lazy(idle)
                .map_err(crate::syscall::file::lookup_error)?;
            self.cache.retire_lazy(idle, memory);
        }
        files
            .install_lazy_read_only(
                path,
                kind,
                entry.basic,
                entry.length,
                allocation,
                entry.id,
                entry.links,
            )
            .map(|node| Some((node, len)))
            .map_err(crate::syscall::file::lookup_error)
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
            .with_reader(node.identifier(), |bytes, read| {
                if length != Some(bytes as u64) {
                    return Err(Error::Corrupt);
                }
                self.cache.register_from(node, bytes, read)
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
    ExfatReadOnly(ReadOnlyExfat<'static, MountDisk>),
    Ntfs(NtfsVolume<MountDisk>),
    NtfsReadOnly(ReadOnlyNtfs<'static, MountDisk>),
}
macro_rules! backend {
    ($this:expr, $volume:ident => $call:expr) => {
        match $this {
            Filesystem::Fat($volume) => $call,
            Filesystem::FatReadOnly($volume) => $call,
            Filesystem::Exfat($volume) => $call,
            Filesystem::ExfatReadOnly($volume) => $call,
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
            Filesystem::ExfatReadOnly(_) => Err(Error::Unsupported),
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
    fn stop(&mut self) -> Result<(), Error> {
        let disk = match self {
            Self::Fat(v) => v.device_mut(),
            Self::FatReadOnly(_) => return Err(Error::Unsupported),
            Self::Exfat(v) => v.device_mut(),
            Self::ExfatReadOnly(_) => return Err(Error::Unsupported),
            Self::Ntfs(v) => v.device_mut(),
            Self::NtfsReadOnly(_) => return Err(Error::Unsupported),
        };
        let flush = disk.flush();
        let stop = disk.stop();
        flush.and(stop)
    }
    fn count(&self) -> usize {
        match self {
            Self::Fat(v) => v.entries().count(),
            Self::FatReadOnly(_) => 0,
            Self::Exfat(v) => v.entries().count(),
            Self::ExfatReadOnly(_) => 0,
            Self::Ntfs(v) => v.entries().count(),
            Self::NtfsReadOnly(_) => 0,
        }
    }
    fn record(&self, index: usize, letter: u16, path: &mut [u16; 512]) -> Option<(Entry, usize)> {
        let entry = match self {
            Self::Fat(v) => v.entries().nth(index),
            Self::FatReadOnly(_) => return None,
            Self::Exfat(v) => v.entries().nth(index),
            Self::ExfatReadOnly(_) => return None,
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
    fn create(&mut self, name: Name, basic: Basic) -> Result<u64, Error> {
        mutable_backend!(self, v => v.create(name, basic))
    }
    fn replace_from(
        &mut self,
        id: u64,
        length: usize,
        basic: Basic,
        source: &mut impl ReplacementSource,
    ) -> Result<(), Error> {
        mutable_backend!(self, v => v.replace_from(id, length, basic, source))
    }
    fn remove(&mut self, id: u64) -> Result<(), Error> {
        mutable_backend!(self, v => v.remove(id))
    }
    fn rename(&mut self, id: u64, name: Name) -> Result<(), Error> {
        mutable_backend!(self, v => v.rename(id, name))
    }
    fn replace_file(&mut self, src: u64, dst: u64, backup: Name) -> Result<Basic, Error> {
        mutable_backend!(self, v => v.replace_file(src, dst, backup))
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
pub(crate) struct Stores {
    boot: Option<Store<'static, Ata>>,
    external: [Option<External>; DISKS],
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
fn volume_path(path: &[u16]) -> Result<Option<(usize, &[u16])>, Error> {
    let prefix = &MOUNT_PREFIX;
    let eq = |a: u16, b: u16| a <= 127 && (a as u8).eq_ignore_ascii_case(&(b as u8));
    if path.len() < prefix.len() || !path.iter().zip(prefix).all(|(&a, &b)| eq(a, b)) {
        return Ok(None);
    }
    if path.len() > prefix.len() && path[prefix.len()] != 92 {
        return Ok(None);
    }
    let rest = &path[prefix.len()..];
    if rest.len() <= 3 || rest[0] != 92 || rest[2] != 92 {
        return Err(Error::Unsupported);
    }
    if rest[1] > 127 {
        return Err(Error::Unsupported);
    }
    let index = (rest[1] as u8)
        .to_ascii_uppercase()
        .checked_sub(b'D')
        .filter(|i| usize::from(*i) < DISKS)
        .ok_or(Error::Unsupported)?;
    Ok(Some((index as usize, &rest[3..])))
}
fn path_index(path: &[u16]) -> Result<Option<(usize, Name)>, Error> {
    volume_path(path)?
        .map(|(index, name)| Ok((index, Name::new(name)?)))
        .transpose()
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
        boot: Option<Store<'static, Ata>>,
        disks: [Option<MountDisk>; DISKS],
        partitions: &mut PartitionDisks,
        manager: &mut Manager<DEVICE_CAPACITY>,
        volume: &mut SystemVolume,
        cache: &mut Cache,
        memory: &mut PhysicalMemory<'_>,
        scratch: &mut [u8],
    ) -> Self {
        let mut stores = Self {
            boot,
            external: core::array::from_fn(|_| None),
        };
        if disks.iter().all(Option::is_none) {
            return stores;
        }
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
        // Each FAT volume exclusively borrows a disjoint static cache for
        // its lifetime; this is the same one-time owner as the node cache.
        let fat_buffers = unsafe { &mut *(&raw mut FAT_STORAGE) };
        let exfat_buffers = unsafe { &mut *(&raw mut EXFAT_READ_STORAGE) };
        let ntfs_buffers = unsafe { &mut *(&raw mut NTFS_READ_STORAGE) };
        for (index, (((disk, fat_buffer), exfat_buffer), ntfs_buffer)) in disks
            .into_iter()
            .zip(fat_buffers.iter_mut())
            .zip(exfat_buffers.iter_mut())
            .zip(ntfs_buffers.iter_mut())
            .enumerate()
        {
            let Some(mut disk) = disk else { continue };
            let layout = foreign::probe(&mut disk).unwrap_or(Layout {
                format: Format::Unknown,
                sectors: disk.sectors(),
                serial: 0,
                label: [0; 32],
            });
            let letter = b'D' as u16 + index as u16;
            let partition = disk.partition();
            let writable = disk.writable();
            let item = if mount_namespace
                && (layout.fat() || matches!(layout.format, Format::Exfat | Format::Ntfs))
                && (writable || partition.is_some())
            {
                let mounted = if layout.fat() {
                    if writable {
                        FatVolume::mount(disk, layout, letter, fat_buffer).map(Filesystem::Fat)
                    } else {
                        mount_with_claims(
                            disk,
                            layout,
                            letter,
                            memory,
                            scratch,
                            ReadOnlyFat::claim_bytes,
                            |disk, claims| {
                                ReadOnlyFat::mount(disk, layout, letter, fat_buffer, claims)
                                    .map(Filesystem::FatReadOnly)
                            },
                            "FAT",
                        )
                    }
                } else if layout.format == Format::Exfat {
                    if writable {
                        ExfatVolume::mount(disk, layout, letter).map(Filesystem::Exfat)
                    } else {
                        mount_with_claims(
                            disk,
                            layout,
                            letter,
                            memory,
                            scratch,
                            ReadOnlyExfat::claim_bytes,
                            |disk, claims| {
                                ReadOnlyExfat::mount(disk, layout, letter, exfat_buffer, claims)
                                    .map(Filesystem::ExfatReadOnly)
                            },
                            "exFAT",
                        )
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
                        if let Filesystem::ExfatReadOnly(v) = &fs {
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
                        let mut installed = [None; foreign::FILES];
                        let result = (|| {
                            if count > installed.len() {
                                return Err(Error::Full);
                            }
                            for (i, node) in installed[..count].iter_mut().enumerate() {
                                let mut path = [0; 512];
                                let (record, len) =
                                    fs.record(i, letter, &mut path).ok_or(Error::Corrupt)?;
                                if !writable || record.basic.attributes & 16 != 0 {
                                    return Err(Error::Unsupported);
                                }
                                let installed_node = volume
                                    .install_persistent(
                                        &path[..len],
                                        Kind::File,
                                        record.basic,
                                        record.length,
                                        foreign::CAPACITY,
                                        record.id,
                                    )
                                    .map_err(|_| Error::Full)?;
                                *node = Some(installed_node);
                                fs.with_reader(record.id, |length, read| {
                                    if length != record.length {
                                        return Err(Error::Corrupt);
                                    }
                                    cache.register_from(installed_node, length, read)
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
                                cache.discard_import(node);
                            }
                            let _ = writeln!(
                                crate::drivers::serial::Serial::emergency(),
                                "deados: filesystem mount {} rejected {error:?}",
                                letter as u8 as char
                            );
                            // Retain the disk for orderly device shutdown, but
                            // never publish a writable root for partial import.
                            if partition.is_some() {
                                continue;
                            }
                            External::Detected(fs.into_device(), layout)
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
            stores.external[index] = Some(item);
        }
        stores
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
        if !matches!(
            self.external.get(i)?.as_ref()?,
            External::Mounted {
                fs: Filesystem::FatReadOnly(_)
                    | Filesystem::ExfatReadOnly(_)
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
    ) -> Result<Option<(Entry, usize, usize)>, LookupError> {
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
        let Some(External::Mounted { fs, .. }) = self.external[i].as_mut() else {
            unreachable!()
        };
        match fs {
            Filesystem::FatReadOnly(v) => {
                let (entry, len) = v.lookup(relative, insensitive, canonical)?;
                Ok(Some((entry, len, v.allocation(entry))))
            }
            Filesystem::ExfatReadOnly(v) => {
                let (entry, len) = v.lookup(relative, insensitive, canonical)?;
                Ok(Some((entry, len, v.allocation(entry))))
            }
            Filesystem::NtfsReadOnly(v) => v.lookup(relative, insensitive, canonical).map(Some),
            _ => unreachable!(),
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
            Filesystem::FatReadOnly(v) => v.directory_next(directory, cursor).map(|item| {
                item.map(|(entry, next, allocation)| (entry, next, allocation, [0; 12]))
            }),
            Filesystem::ExfatReadOnly(v) => v.directory_next(directory, cursor).map(|item| {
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
    pub(crate) fn boot_space(&self) -> Result<(u64, u64), Error> {
        let Some(store) = &self.boot else { return Ok((0, 0)) };
        let sectors = (fs::CAPACITY / 512) as u64;
        Ok((fs::FILES as u64 * sectors, store.free_slots()? as u64 * sectors))
    }
    pub(crate) fn has_boot(&self) -> bool {
        self.boot.is_some()
    }
    fn boot(&mut self) -> Result<&mut Store<'static, Ata>, Error> {
        self.boot.as_mut().ok_or(Error::Unsupported)
    }
    fn fat(&mut self, index: usize) -> Result<&mut Filesystem, Error> {
        match self.external.get_mut(index).and_then(Option::as_mut) {
            Some(External::Mounted { fs, .. }) => Ok(fs),
            _ => Err(Error::Unsupported),
        }
    }
    fn writable_fs(&mut self, index: usize) -> Result<&mut Filesystem, Error> {
        match self.external.get_mut(index).and_then(Option::as_mut) {
            Some(External::Mounted {
                fs, writable: true, ..
            }) => Ok(fs),
            _ => Err(Error::Unsupported),
        }
    }
    pub(crate) fn mounted(&self, letter: u16) -> bool {
        letter
            .checked_sub(b'D' as u16)
            .and_then(|i| self.external.get(i as usize))
            .and_then(Option::as_ref)
            .is_some_and(External::mounted)
    }
    pub(crate) fn info(&self, letter: u16) -> Option<(Layout, bool, bool)> {
        let ext = self
            .external
            .get(letter.checked_sub(b'D' as u16)? as usize)?
            .as_ref()?;
        Some((ext.layout(), ext.mounted(), ext.writable()))
    }
    pub(crate) fn create(&mut self, path: &[u16], kind: Kind, basic: Basic) -> Result<u64, Error> {
        if let Some((i, name)) = path_index(path)? {
            if kind != Kind::File {
                return Err(Error::Unsupported);
            }
            self.writable_fs(i)?.create(name, basic)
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
    pub(crate) fn file_limit(path: &[u16]) -> Result<usize, Error> {
        Ok(if volume_path(path)?.is_some() {
            foreign::CAPACITY
        } else {
            fs::CAPACITY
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
        match (letter_from_id(id), path_index(path)?) {
            (Some(i), Some((j, name))) if i == j && target.is_none() => {
                self.writable_fs(i)?.rename(id, name)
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
    /// Times and attributes of a boot-store file or directory. External
    /// volumes store only the archive attribute, which changes with data.
    pub(crate) fn set_basic(&mut self, id: u64, basic: Basic) -> Result<(), Error> {
        if letter_from_id(id).is_some() {
            return Err(Error::Unsupported);
        }
        self.boot()?.set_basic(id, basic)
    }
    pub(crate) fn replace_file(
        &mut self,
        source: u64,
        destination: u64,
        backup: Option<&[u16]>,
        old: Option<u64>,
    ) -> Result<Basic, Error> {
        let (src, dst) = (letter_from_id(source), letter_from_id(destination));
        let backup_path = backup.map(path_index).transpose()?.flatten();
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
    pub(crate) fn flush_boot(&mut self) -> Result<(), Error> {
        self.boot()?.flush()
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
                drop(slot.take());
                count += 1;
            }
        }
        count
    }
    pub(crate) fn stop_external(&mut self, index: usize) -> Result<(), Error> {
        let Some(ext) = self.external.get_mut(index).and_then(Option::as_mut) else {
            return Err(Error::Missing);
        };
        let disk = match ext {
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
