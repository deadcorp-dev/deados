//! Disk ownership and routing between the immutable boot namespace, DOSFS
//! data disk and independently discovered foreign block volumes.
use crate::{
    drivers::{
        storage::Ata,
        virtblk::{DATA_DISKS as DISKS, Disk},
    },
    init::files::SystemVolume,
};
use core::{cell::RefCell, fmt::Write};
use deados_kernel::io::{
    Basic, Buffers, Kind, Node,
    exfat::ExfatVolume,
    fat::{FatStorage, FatVolume},
    foreign::{self, Entry, Format, ID_BASE, Layout, MOUNT_PREFIX, Name},
    fs::{self, Store},
    ntfs::NtfsVolume,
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
            Some(memory) => self.cache.read(
                self.store.get_mut(), node, linked, offset, output, memory,
            ),
            None => self.cache.copy(self.store.get_mut(), node, linked, offset, output),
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
        &mut self, node: Node<'static>, length: usize, bitmap: &mut [u8],
    ) -> Result<usize, u32> {
        use deados_pe::DiscoveryError;
        let output = self.scratch.get_mut(..length).ok_or(8u32)?;
        bitmap.fill(0);
        loop {
            match deados_pe::discover_metadata(output, bitmap) {
                Ok(bytes) => return Ok(bytes),
                Err(DiscoveryError::Need { offset, length: count }) => {
                    let end = offset.checked_add(count).filter(|end| *end <= length).ok_or(193u32)?;
                    let mut progress = false;
                    for page in offset / 4096..end.div_ceil(4096) {
                        let bit = 1 << (page % 8);
                        if bitmap[page / 8] & bit != 0 { continue; }
                        let start = page * 4096;
                        let end = (start + 4096).min(length);
                        self.cache.direct_read(self.store.get_mut(), node, start, &mut output[start..end]).map_err(|_| 126u32)?;
                        bitmap[page / 8] |= bit;
                        progress = true;
                    }
                    if !progress { return Err(193); }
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
    Detected(Disk, Layout),
    Mounted(Writable),
}
enum Writable {
    Fat(FatVolume<'static, Disk>),
    Exfat(ExfatVolume<Disk>),
    Ntfs(NtfsVolume<Disk>),
}
macro_rules! backend {
    ($this:expr, $volume:ident => $call:expr) => {
        match $this {
            Writable::Fat($volume) => $call,
            Writable::Exfat($volume) => $call,
            Writable::Ntfs($volume) => $call,
        }
    };
}
impl Writable {
    fn layout(&self) -> Layout {
        backend!(self, v => v.layout)
    }
    fn healthy(&self) -> bool {
        backend!(self, v => v.healthy())
    }
    fn into_device(self) -> Disk {
        backend!(self, v => v.into_device())
    }
    fn stop(&mut self) -> Result<(), Error> {
        let disk = match self {
            Self::Fat(v) => v.device_mut(),
            Self::Exfat(v) => v.device_mut(),
            Self::Ntfs(v) => v.device_mut(),
        };
        let flush = disk.flush();
        let stop = disk.stop();
        flush.and(stop)
    }
    fn entries(&self) -> [Option<Entry>; foreign::FILES] {
        let mut entries = [None; foreign::FILES];
        backend!(self, v => { for (out, record) in entries.iter_mut().zip(v.entries()) { *out = Some(record); } });
        entries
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
        backend!(self, v => v.create(name, basic))
    }
    fn replace_from(
        &mut self,
        id: u64,
        length: usize,
        basic: Basic,
        source: &mut impl ReplacementSource,
    ) -> Result<(), Error> {
        backend!(self, v => v.replace_from(id, length, basic, source))
    }
    fn remove(&mut self, id: u64) -> Result<(), Error> {
        backend!(self, v => v.remove(id))
    }
    fn rename(&mut self, id: u64, name: Name) -> Result<(), Error> {
        backend!(self, v => v.rename(id, name))
    }
    fn replace_file(&mut self, src: u64, dst: u64, backup: Name) -> Result<Basic, Error> {
        backend!(self, v => v.replace_file(src, dst, backup))
    }
    fn flush(&mut self) -> Result<(), Error> {
        backend!(self, v => v.flush())
    }
}
impl External {
    fn layout(&self) -> Layout {
        match self {
            Self::Detected(_, l) => *l,
            Self::Mounted(volume) => volume.layout(),
        }
    }
    fn mounted(&self) -> bool {
        matches!(self, Self::Mounted(volume) if volume.healthy())
    }
}
pub(crate) struct Stores {
    boot: Option<Store<'static, Ata>>,
    external: [Option<External>; DISKS],
}
const ROOTS: [[u16; 28]; DISKS] = [
    deados_abi::ascii_wide("\\Device\\BootVolume\\Volumes\\D"),
    deados_abi::ascii_wide("\\Device\\BootVolume\\Volumes\\E"),
    deados_abi::ascii_wide("\\Device\\BootVolume\\Volumes\\F"),
    deados_abi::ascii_wide("\\Device\\BootVolume\\Volumes\\G"),
];
// Only namespace names are donated. File bytes use on-demand physical pages.
static mut NAMES: [[u16; 1024]; DISKS * foreign::FILES] = [[0; 1024]; DISKS * foreign::FILES];

static mut FAT_STORAGE: [FatStorage; DISKS] = [const { FatStorage::new() }; DISKS];

fn letter_from_id(id: u64) -> Option<usize> {
    if id & 0xff00_0000_0000_0000 != ID_BASE {
        return None;
    }
    let i = ((id >> 48) & 0xff) as usize;
    i.checked_sub(b'D' as usize).filter(|i| *i < DISKS)
}
fn path_index(path: &[u16]) -> Result<Option<(usize, Name)>, Error> {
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
    Ok(Some((index as usize, Name::new(&rest[3..])?)))
}

impl Stores {
    /// Called once before any user process is published. Import only the
    /// admitted foreign root subset; rejected filesystems remain detected disks.
    pub(crate) unsafe fn mount(
        boot: Option<Store<'static, Ata>>,
        disks: [Option<Disk>; DISKS],
        volume: &mut SystemVolume,
        cache: &mut Cache,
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
        for (index, (disk, fat_buffer)) in disks.into_iter().zip(fat_buffers.iter_mut()).enumerate()
        {
            let Some(mut disk) = disk else { continue };
            let layout = foreign::probe(&mut disk).unwrap_or(Layout {
                format: Format::Unknown,
                sectors: disk.sectors(),
                serial: 0,
                label: [0; 32],
            });
            let letter = b'D' as u16 + index as u16;
            let item = if mount_namespace
                && (layout.fat() || matches!(layout.format, Format::Exfat | Format::Ntfs))
                && disk.writable()
            {
                let mounted = if layout.fat() {
                    FatVolume::mount(disk, layout, letter, fat_buffer).map(Writable::Fat)
                } else if layout.format == Format::Exfat {
                    ExfatVolume::mount(disk, layout, letter).map(Writable::Exfat)
                } else {
                    NtfsVolume::mount(disk, layout, letter).map(Writable::Ntfs)
                };
                match mounted {
                    Ok(mut fs) => {
                        let entries = fs.entries();
                        let mut installed = [None; foreign::FILES];
                        let result = (|| {
                            for (node, record) in
                                installed.iter_mut().zip(entries.into_iter().flatten())
                            {
                                let mut path = [0; 512];
                                let len = record.name.path(letter, &mut path);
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
                                .mount_directory(&ROOTS[index], true)
                                .map_err(|_| Error::Full)?;
                            Ok::<(), Error>(())
                        })();
                        if let Err(error) = result {
                            for node in installed.into_iter().flatten() {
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
                            External::Detected(fs.into_device(), layout)
                        } else {
                            External::Mounted(fs)
                        }
                    }
                    Err((disk, error)) => {
                        let _ = writeln!(
                            crate::drivers::serial::Serial::emergency(),
                            "deados: filesystem mount {} rejected {error:?}",
                            letter as u8 as char
                        );
                        External::Detected(disk, layout)
                    }
                }
            } else {
                External::Detected(disk, layout)
            };
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: disk {}: format={:?} sectors={} mounted={}",
                letter as u8 as char,
                layout.format,
                layout.sectors,
                item.mounted()
            );
            stores.external[index] = Some(item);
        }
        stores
    }
    pub(crate) fn has_boot(&self) -> bool {
        self.boot.is_some()
    }
    fn boot(&mut self) -> Result<&mut Store<'static, Ata>, Error> {
        self.boot.as_mut().ok_or(Error::Unsupported)
    }
    fn fat(&mut self, index: usize) -> Result<&mut Writable, Error> {
        match self.external.get_mut(index).and_then(Option::as_mut) {
            Some(External::Mounted(volume)) => Ok(volume),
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
    pub(crate) fn info(&self, letter: u16) -> Option<(Layout, bool)> {
        let ext = self
            .external
            .get(letter.checked_sub(b'D' as u16)? as usize)?
            .as_ref()?;
        Some((ext.layout(), ext.mounted()))
    }
    pub(crate) fn create(&mut self, path: &[u16], kind: Kind, basic: Basic) -> Result<u64, Error> {
        if let Some((i, name)) = path_index(path)? {
            if kind != Kind::File {
                return Err(Error::Unsupported);
            }
            self.fat(i)?.create(name, basic)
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
            self.fat(i)?.replace_from(id, length, basic, source)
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
        Ok(if path_index(path)?.is_some() {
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
            self.fat(i)?.remove(id)
        } else {
            self.boot()?.remove(id)
        }
    }
    pub(crate) fn rename_over(
        &mut self,
        id: u64,
        path: &[u16],
        target: Option<u64>,
    ) -> Result<(), Error> {
        match (letter_from_id(id), path_index(path)?) {
            (Some(i), Some((j, name))) if i == j && target.is_none() => {
                self.fat(i)?.rename(id, name)
            }
            (None, None) if target.and_then(letter_from_id).is_none() => {
                self.boot()?.rename_over(id, path, target)
            }
            _ => Err(Error::Unsupported),
        }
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
                self.fat(i)?.replace_file(source, destination, name)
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
    pub(crate) fn stop_external(&mut self, index: usize) -> Result<(), Error> {
        let Some(ext) = self.external.get_mut(index).and_then(Option::as_mut) else {
            return Err(Error::Missing);
        };
        let disk = match ext {
            External::Mounted(v) => return v.stop(),
            External::Detected(d, _) => d,
        };
        let flush = disk.flush();
        let stop = disk.stop();
        flush.and(stop)
    }
}
