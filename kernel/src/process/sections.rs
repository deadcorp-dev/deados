//! Section objects retain shared physical backing separately from mapped views.
//! All object/page-table ownership stays on the stopped BSP dispatcher.
use super::*;
use deados_kernel::{
    io::{Node, SectionLease, foreign, storage::PatchBytes},
    memory::{Access, RegionKind, SharedCommitment},
    objects::{Error as ObjectError, HandleTable},
};

const PAGES: usize = foreign::CAPACITY / 4096;
// This milestone expands file-backed sections only.
const ANONYMOUS_LIMIT: u64 = 1024 * 1024;
const INVALID: u32 = 0xc000000d;
const FAULT: u32 = 0xc0000005;
const HANDLE: u32 = 0xc0000008;
const TYPE: u32 = 0xc0000024;
const DENIED: u32 = 0xc0000022;
const NO_MEMORY: u32 = 0xc000009a;
const UNSUPPORTED: u32 = 0xc00000bb;
const NOT_FOUND: u32 = 0xc0000034;
const COLLISION: u32 = 0xc0000035;
const EXISTS: u32 = 0x40000000;
const ALIGN: u32 = 0xc0000220;
const CONFLICT: u32 = 0xc0000018;
const VIEW_SIZE: u32 = 0xc000001f;
const NOT_MAPPED: u32 = 0xc0000019;
const SECTION_PROTECTION: u32 = 0xc000004e;
const MAP_READ: u32 = 4;
const MAP_WRITE: u32 = 2;
const ALL_ACCESS: u32 = 0x000f001f;

const SECTION_MAPPING: GenericMapping = GenericMapping {
    read: 0x20000 | 1 | MAP_READ,
    write: 0x20000 | MAP_WRITE,
    execute: 0x20000 | 8,
    all: ALL_ACCESS,
};

#[derive(Debug)]
pub(super) struct Section {
    pub(super) name: [u16; 260],
    handles: usize,
    owner: Sid,
    maximum: Protection,
    backing: Reference,
    pages: usize,
    file: Option<SectionLease<'static>>,
}
/// A single backing object per local file. Pending pages retain a charge
/// and a shared record reservation, but do not own a physical frame.
#[derive(Debug)]
enum BackingPage {
    Pending(SharedCommitment),
    Resident(SharedFrame),
}
impl BackingPage {
    fn resident(&self) -> Option<&SharedFrame> {
        match self {
            Self::Resident(frame) => Some(frame),
            Self::Pending(_) => None,
        }
    }
}
#[derive(Debug)]
pub(super) struct Backing {
    file: Option<Node<'static>>,
    bytes: usize,
    frames: [Option<BackingPage>; PAGES],
}

fn release_pages(memory: &mut PhysicalMemory<'_>, pages: &mut [Option<BackingPage>]) {
    for page in pages.iter_mut().filter_map(Option::take) {
        match page {
            BackingPage::Pending(charge) => memory
                .release_shared_commit(charge)
                .expect("owned shared charge"),
            BackingPage::Resident(frame) => {
                memory.release_shared(frame).expect("owned backing page")
            }
        }
    }
}
fn reserve_pages(
    memory: &mut PhysicalMemory<'_>,
    pages: &mut [Option<BackingPage>],
) -> Result<(), u32> {
    if pages.len() > memory.commit_available() || pages.len() > memory.shared_available() {
        return Err(NO_MEMORY);
    }
    for page in pages {
        assert!(page.is_none());
        *page = Some(BackingPage::Pending(
            memory
                .reserve_shared_commit()
                .expect("admitted backing charge"),
        ));
    }
    Ok(())
}
enum CapturedPatch<'a> {
    Small(usize),
    Large(&'a crate::io::Transfer),
}
impl CapturedPatch<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Small(bytes) => *bytes,
            Self::Large(patch) => patch.len(),
        }
    }
    fn copy_at(&self, mounted: &crate::io::DataVolume, offset: usize, output: &mut [u8]) {
        match self {
            Self::Small(_) => {
                output.copy_from_slice(&mounted.scratch[offset..offset + output.len()])
            }
            Self::Large(patch) => patch.copy_at(offset, output).expect("captured patch"),
        }
    }
}
impl Backing {
    fn new(
        file: Option<Node<'static>>,
        bytes: usize,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<Self, u32> {
        let pages = bytes.div_ceil(4096);
        if pages > PAGES {
            return Err(NO_MEMORY);
        }
        let mut backing = Self {
            file,
            bytes,
            frames: core::array::from_fn(|_| None),
        };
        reserve_pages(memory, &mut backing.frames[..pages])?;
        Ok(backing)
    }
    fn matches(&self, node: Node<'static>) -> bool {
        self.file.is_some_and(|file| file.same_file(node))
    }
    fn resident(&self, page: usize) -> Option<&SharedFrame> {
        self.frames.get(page)?.as_ref()?.resident()
    }
    /// Snapshot the coherent file range into independent staging. Dirty
    /// resident aliases take precedence; only missing pages need storage.
    fn stage(
        &self,
        files: &crate::init::files::SystemVolume,
        mounted: &mut crate::io::DataVolume,
        mut memory: Option<&mut PhysicalMemory<'_>>,
        offset: usize,
        bytes: usize,
    ) -> Result<(), u32> {
        let node = self.file.ok_or(INVALID)?;
        assert!(
            offset
                .checked_add(bytes)
                .is_some_and(|end| end <= self.bytes)
        );
        let mut copied = 0;
        while copied < bytes {
            let at = offset + copied;
            let within = at % 4096;
            let count = (4096 - within).min(bytes - copied);
            if let Some(frame) = self.resident(at / 4096) {
                physical::read_shared(frame, within, &mut mounted.scratch[copied..copied + count]);
                copied += count;
            } else {
                // Resolve the filesystem's allocation once for a cold run,
                // not once per page of a large untouched view.
                let mut run = count;
                while copied + run < bytes && self.resident((at + run) / 4096).is_none() {
                    run += (bytes - copied - run).min(4096);
                }
                mounted.stage_range(files, memory.as_deref_mut(), node, at, copied, run)?;
                copied += run;
            }
        }
        Ok(())
    }

    /// Materialize one logical page at most once for all views and processes.
    /// The caller captured and checked the exact page prefix before taking
    /// the commitment. A failed disk read has not changed backing ownership.
    fn ensure(
        &mut self,
        index: usize,
        prefix: &[u8],
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<&SharedFrame, u32> {
        if !matches!(self.frames[index], Some(BackingPage::Resident(_))) {
            let Some(BackingPage::Pending(charge)) = self.frames[index].take() else {
                unreachable!()
            };
            let frame = match memory.materialize_shared_commit(charge) {
                Ok(frame) => frame,
                Err((_, charge)) => {
                    self.frames[index] = Some(BackingPage::Pending(charge));
                    return Err(NO_MEMORY);
                }
            };
            if Physical.initialize(frame.address(), prefix).is_err() {
                memory
                    .release_shared(frame)
                    .expect("unpublished backing frame");
                self.frames[index] = Some(BackingPage::Pending(
                    memory.reserve_shared_commit().expect("restore charge"),
                ));
                return Err(NO_MEMORY);
            }
            self.frames[index] = Some(BackingPage::Resident(frame));
        }
        Ok(self.resident(index).unwrap())
    }

    /// A file page is discardable only when its authoritative bytes have
    /// already been published and no user leaf still owns a shared reference.
    /// The RAM commitment remains reserved; the physical PFN becomes free.
    fn clean_pages(
        &self,
        offset: u64,
        bytes: u64,
        compare: impl Fn(usize, &[u8]) -> bool,
    ) -> [bool; PAGES] {
        let start = (offset as usize / 4096 * 4096).min(self.bytes);
        let end = ((offset + bytes).div_ceil(4096) as usize * 4096).min(self.bytes);
        let mut clean = [false; PAGES];
        let mut page = [0u8; 4096];
        for at in (start..end).step_by(4096) {
            let index = at / 4096;
            let count = (end - at).min(4096);
            let Some(frame) = self.resident(index) else {
                continue;
            };
            physical::read_shared(frame, 0, &mut page);
            // Refault zero-fills the end of a partial page. Do not discard
            // any transient nonzero padding that a live alias can observe,
            // even though writeback itself stops at the logical EOF.
            clean[index] =
                compare(index, &page[..count]) && page[count..].iter().all(|&byte| byte == 0);
        }
        clean
    }

    /// The stopped backing owner proved these pages clean since the last
    /// possible user write. No user aliases may be executing in between.
    fn reclaim_selected(
        &mut self,
        selected: &[bool; PAGES],
        memory: &mut PhysicalMemory<'_>,
    ) -> usize {
        let mut reclaimed = 0;
        for (index, selected) in selected.iter().copied().enumerate() {
            if !selected {
                continue;
            }
            let Some(BackingPage::Resident(frame)) = self.frames[index].take() else {
                unreachable!()
            };
            self.frames[index] = Some(match memory.dematerialize_shared(frame) {
                Ok(charge) => {
                    reclaimed += 1;
                    BackingPage::Pending(charge)
                }
                // Another process or view still owns the same physical page.
                Err((_, frame)) => BackingPage::Resident(frame),
            });
        }
        reclaimed
    }

    /// Commit a staged coherent file image. Newly needed frames are reserved
    /// before disk I/O; dirty data in existing aliases and the published
    /// volume remain untouched if allocation or storage fails. Once disk
    /// publication succeeds, all old views still point at the same pages.
    fn commit(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        files: &mut crate::init::files::SystemVolume,
        mounted: &mut crate::io::DataVolume,
        lease: &SectionLease<'static>,
        size: usize,
        basic: deados_kernel::io::Basic,
        patch_offset: usize,
        patch: CapturedPatch<'_>,
        mapped_writer: bool,
    ) -> Result<(), u32> {
        let node = lease.node();
        assert!(self.matches(node));
        assert!(size >= self.bytes);
        if size > PAGES * 4096 {
            return Err(NO_MEMORY);
        }
        if mapped_writer {
            files.can_publish_section(lease, size)
        } else {
            files.can_publish_cached_write(lease, size)
        }
        .map_err(crate::syscall::file::lookup_error)?;
        let old_pages = self.bytes.div_ceil(4096);
        let pages = size.div_ceil(4096);
        let mut staged: [Option<BackingPage>; PAGES] = core::array::from_fn(|_| None);
        reserve_pages(memory, &mut staged[old_pages..pages])?;
        let overlay = |index, output: &mut [u8]| {
            if let Some(frame) = self.resident(index) {
                physical::read_shared(frame, 0, output);
                true
            } else {
                false
            }
        };
        let result = match &patch {
            CapturedPatch::Small(bytes) => mounted.commit_range(
                files,
                memory,
                node,
                size,
                basic,
                patch_offset,
                *bytes,
                &overlay,
            ),
            CapturedPatch::Large(bytes) => mounted.commit_patch(
                files,
                memory,
                node,
                size,
                basic,
                patch_offset,
                *bytes,
                &overlay,
            ),
        };
        if let Err(status) = result {
            release_pages(memory, &mut staged);
            return Err(status);
        }
        files
            .publish_persistent_section(lease, size, basic, mapped_writer)
            .expect("preflighted coherent cache publication");
        // Existing shared PFNs already contain all their original dirty
        // bytes. Only the new zero extension and captured patch can change
        // them. Do this after durable commit, never on a failed transaction.
        let patch_end = patch_offset + patch.len();
        let zero = [0u8; 4096];
        let mut data = [0u8; 4096];
        for i in 0..old_pages {
            let at = i * 4096;
            let end = (at + 4096).min(size);
            if let Some(frame) = self.resident(i) {
                let gap = self.bytes.max(at);
                if gap < end {
                    physical::write_shared(frame, gap - at, &zero[..end - gap]);
                }
                let left = patch_offset.max(at);
                let right = patch_end.min(end);
                if left < right {
                    let out = &mut data[..right - left];
                    patch.copy_at(mounted, left - patch_offset, out);
                    physical::write_shared(frame, left - at, out);
                }
            }
        }
        for i in old_pages..pages {
            self.frames[i] = staged[i].take();
        }
        self.bytes = size;
        Ok(())
    }
}

impl Secured for Section {
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.owner,
            dacl: None,
        }
    }
    fn mapping(&self) -> GenericMapping {
        SECTION_MAPPING
    }
    fn valid_access(&self) -> u32 {
        ALL_ACCESS
    }
}
#[derive(Debug)]
pub(super) struct View {
    base: u64,
    bytes: u64,
    offset: u64,
    pub(super) section: Reference,
}
impl View {
    fn contains(&self, address: u64) -> bool {
        self.base <= address && address < self.base + self.bytes
    }
}
fn object_error(error: ObjectError) -> u32 {
    match error {
        ObjectError::AccessDenied | ObjectError::Security(_) => DENIED,
        ObjectError::Capacity | ObjectError::CounterExhausted => NO_MEMORY,
        ObjectError::ForeignOwner => TYPE,
        _ => HANDLE,
    }
}
fn protection(raw: u32) -> Result<Protection, u32> {
    match raw {
        2 => Ok(Protection::Read),
        4 => Ok(Protection::ReadWrite),
        8 => Ok(Protection::WriteCopy),
        0 | 1 => Err(0xc0000045),
        _ => Err(UNSUPPORTED),
    }
}
fn intersects(a: u64, b: u64) -> bool {
    a < b.saturating_add(8) && b < a.saturating_add(8)
}

impl World {
    /// Counted native UNICODE_STRING under the supported session namespaces.
    /// Names are case-sensitive, like CreateFileMappingW.
    fn section_name(&self, slot: usize, attributes: u64) -> Result<([u16; 260], bool), u32> {
        if attributes == 0 {
            return Ok(([0; 260], false));
        }
        let a: [u64; 6] = self.read(slot, attributes).map_err(|_| FAULT)?;
        let flags = a[3] as u32;
        if a[0] as u32 != 48 {
            return Err(INVALID);
        }
        if a[1] != 0 || a[4] != 0 || a[5] != 0 || flags & !0x80 != 0 {
            return Err(UNSUPPORTED);
        }
        if a[2] == 0 {
            return Ok(([0; 260], flags & 0x80 != 0));
        }
        let d: [u64; 2] = self.read(slot, a[2]).map_err(|_| FAULT)?;
        let length = (d[0] & 0xffff) as usize;
        let maximum = ((d[0] >> 16) & 0xffff) as usize;
        if length == 0 || length & 1 != 0 || maximum < length || length > 1024 || d[1] & 1 != 0 {
            return Err(0xc0000033);
        }
        let units = self.text(slot, d[1], length / 2).map_err(|_| FAULT)?;
        let path = &units[..length / 2];
        const SESSION: [u16; 29] = abi::ascii_wide("\\Sessions\\1\\BaseNamedObjects\\");
        const BASE: [u16; 18] = abi::ascii_wide("\\BaseNamedObjects\\");
        const GLOBAL: [u16; 7] = abi::ascii_wide("Global\\");
        let mut name = [0u16; 260];
        let (leaf, prefix) = if let Some(leaf) = path.strip_prefix(&SESSION) {
            (leaf, 0)
        } else if let Some(leaf) = path.strip_prefix(&BASE) {
            name[..GLOBAL.len()].copy_from_slice(&GLOBAL);
            (leaf, GLOBAL.len())
        } else {
            return Err(0xc000003a);
        };
        if leaf.is_empty()
            || leaf.len() + prefix >= name.len()
            || leaf.contains(&92)
            || leaf.contains(&0)
        {
            return Err(0xc0000033);
        }
        name[prefix..prefix + leaf.len()].copy_from_slice(leaf);
        Ok((name, flags & 0x80 != 0))
    }

    fn output(&mut self, slot: usize, pointer: u64) -> Result<(), u32> {
        if pointer & 7 != 0 {
            return Err(0x80000002);
        }
        self.prepare_user_write(slot, pointer, 8).map_err(|_| FAULT)
    }

    fn release_backing(&mut self, reference: Reference) {
        if let Some(mut backing) = self
            .section_backings
            .release(reference)
            .expect("retained backing reference")
        {
            release_pages(&mut self.memory, &mut backing.frames);
        }
    }
    fn destroy_section(&mut self, section: Section) {
        assert_eq!(section.handles, 0);
        self.release_backing(section.backing);
        if let Some(lease) = section.file {
            self.files
                .release_section(lease)
                .expect("retained section file");
        }
    }

    pub(super) fn release_section(&mut self, reference: Reference) {
        if let Some(section) = self
            .section_objects
            .release(reference)
            .expect("retained section reference")
        {
            self.destroy_section(section);
        }
    }

    pub(super) fn close_section(
        &mut self,
        book: &mut HandleTable<HANDLES>,
        handle: Handle,
    ) -> Result<(), u32> {
        let reference = self
            .section_objects
            .retain(book.reference(handle, 0).map_err(object_error)?)
            .map_err(object_error)?;
        let result = book
            .close(&mut self.section_objects, handle)
            .map_err(object_error);
        if result.is_ok() {
            assert!(result.unwrap().is_none(), "temporary close reference");
            let section = self.section_objects.inspect_mut(&reference).unwrap();
            section.handles -= 1;
            // The NT namespace name disappears after the last handle closes;
            // views still retain the otherwise unnamed section and its frames.
            if section.handles == 0 {
                section.name.fill(0);
            }
            self.release_section(reference);
            Ok(())
        } else {
            self.release_section(reference);
            Err(result.unwrap_err())
        }
    }

    fn section_file(
        &self,
        slot: usize,
        handle: u64,
        maximum: Protection,
    ) -> Result<(Node<'static>, u64), u32> {
        let handle = Handle::from_raw(u32::try_from(handle).map_err(|_| HANDLE)?);
        let book = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .handles();
        let rights = if maximum.writable() { 3 } else { 1 };
        let reference = book.reference(handle, rights).map_err(object_error)?;
        let file = self.file_objects.inspect(reference).map_err(object_error)?;
        let node = file.node();
        let size = self
            .files
            .info(node)
            .map_err(|_| DENIED)?
            .length
            .ok_or(DENIED)?;
        let info = self.files.info(node).map_err(|_| DENIED)?;
        if maximum.writable() && !info.writable {
            return Err(DENIED);
        }
        if (maximum.writable() && info.images != 0) || info.deleted || !info.linked {
            return Err(0xc0000043);
        }
        Ok((node, size))
    }

    fn create_backing(
        &mut self,
        name: [u16; 260],
        owner: Sid,
        maximum: Protection,
        bytes: u64,
        file: Option<Node<'static>>,
    ) -> Result<Reference, u32> {
        let pages = bytes.div_ceil(4096) as usize;
        let old_len = match file {
            Some(node) => self
                .files
                .info(node)
                .map_err(|_| DENIED)?
                .length
                .ok_or(DENIED)? as usize,
            None => 0,
        };
        let backing_bytes = old_len.max(bytes as usize);
        if pages == 0
            || backing_bytes > PAGES * 4096
            || self.section_objects.statistics().objects == 8
        {
            return Err(NO_MEMORY);
        }
        let lease = match file {
            Some(node) => Some(
                self.files
                    .retain_section(node, maximum.writable())
                    .map_err(crate::syscall::file::lookup_error)?,
            ),
            None => None,
        };
        // Acquire one backing object, not a second array of frame references.
        let result = (|| {
            if let Some(node) = file {
                if let Some(reference) = self
                    .section_backings
                    .retain_where(|b| b.matches(node))
                    .map_err(object_error)?
                {
                    assert_eq!(
                        self.section_backings.inspect(&reference).unwrap().bytes,
                        old_len
                    );
                    return Ok(reference);
                }
            }
            let initial = if file.is_some() {
                old_len
            } else {
                backing_bytes
            };
            let required = initial.div_ceil(4096);
            if required <= self.memory.shared_available() {
                self.reclaim_cache_for(required, 0, None);
            }
            let backing = Backing::new(file, initial, &mut self.memory)?;
            match self.section_backings.create(backing) {
                Ok(reference) => Ok(reference),
                Err((_, mut backing)) => {
                    release_pages(&mut self.memory, &mut backing.frames);
                    Err(NO_MEMORY)
                }
            }
        })();
        let reference = match result {
            Ok(reference) => reference,
            Err(status) => {
                if let Some(lease) = lease {
                    self.files
                        .release_section(lease)
                        .expect("failed section creation");
                }
                return Err(status);
            }
        };
        let result = (|| {
            if let Some(lease) = lease.as_ref() {
                if backing_bytes > old_len {
                    let node = lease.node();
                    let required = backing_bytes.div_ceil(4096) - old_len.div_ceil(4096);
                    if required <= self.memory.shared_available() {
                        self.reclaim_cache_for(required, 0, None);
                    }
                    let mut basic = self.files.info(node).unwrap().basic;
                    let time = self.clock.file_time().ok_or(0xc0000185u32)?;
                    basic.times[2] = time;
                    basic.times[3] = time;
                    basic.attributes |= 32;
                    self.section_backings
                        .inspect_mut(&reference)
                        .unwrap()
                        .commit(
                            &mut self.memory,
                            &mut self.files,
                            self.storage.as_mut().ok_or(UNSUPPORTED)?,
                            lease,
                            backing_bytes,
                            basic,
                            0,
                            CapturedPatch::Small(0),
                            true,
                        )?;
                    self.retire_deferred_file(node);
                }
            }
            Ok(())
        })();
        let section = Section {
            name,
            owner,
            maximum,
            pages,
            handles: 0,
            file: lease,
            backing: reference,
        };
        if let Err(status) = result {
            self.destroy_section(section);
            return Err(status);
        }
        match self.section_objects.create(section) {
            Ok(reference) => Ok(reference),
            Err((_, section)) => {
                self.destroy_section(section);
                Err(NO_MEMORY)
            }
        }
    }

    pub(crate) fn preserve_unlinked_file(&mut self, node: Node<'static>) -> Result<(), u32> {
        let info = self.files.info(node).map_err(crate::syscall::file::lookup_error)?;
        if info.descriptions != 0 {
            self.reclaim_for_pin(node, info.length.ok_or(INVALID)? as usize, 0)?;
        }
        self.storage.as_mut().ok_or(UNSUPPORTED)?.preserve_unlinked(
            &self.files,
            &mut self.memory,
            node,
        )
    }

    fn reclaim_for_pin(&mut self, node: Node<'static>, size: usize, extra: usize) -> Result<(), u32> {
        let needed = self.storage.as_ref().ok_or(UNSUPPORTED)?.cache.pin_need(node, size)?;
        // Pinning has already admitted its current resident frames. Do
        // not evict those frames to satisfy the capacity they requested.
        self.reclaim_cache_for(needed.saturating_add(extra), needed, Some(node));
        Ok(())
    }

    fn reclaim_for_file_growth(
        &mut self,
        node: Node<'static>,
        size: usize,
        extra: usize,
    ) -> Result<(), u32> {
        let info = self.files.info(node).map_err(crate::syscall::file::lookup_error)?;
        if info.linked {
            self.reclaim_cache_for(extra, 0, None);
        } else {
            self.reclaim_for_pin(node, size, extra)?;
        }
        Ok(())
    }

    pub(crate) fn commit_persistent_file(
        &mut self,
        node: Node<'static>,
        size: usize,
        basic: deados_kernel::io::Basic,
        offset: usize,
        bytes: usize,
    ) -> Result<(), u32> {
        self.files
            .can_publish_persistent(node, size)
            .map_err(crate::syscall::file::lookup_error)?;
        self.reclaim_for_file_growth(node, size, 0)?;
        self.storage.as_mut().ok_or(UNSUPPORTED)?.commit_range(
            &self.files,
            &mut self.memory,
            node,
            size,
            basic,
            offset,
            bytes,
            &|_, _| false,
        )?;
        self.files
            .publish_persistent(node, size, basic)
            .expect("admitted persistent publication");
        Ok(())
    }

    /// Capture every byte before initiating a durable replacement,
    /// including when the source aliases this file's shared backing.
    pub(crate) fn write_large_file(
        &mut self,
        slot: usize,
        node: Node<'static>,
        size: usize,
        basic: deados_kernel::io::Basic,
        offset: usize,
        bytes: usize,
        source: u64,
    ) -> Result<(), u32> {
        let mut snapshot = crate::io::Transfer::new(bytes)?;
        self.reclaim_cache_for(bytes.div_ceil(4096), 0, None);
        let result = (|| {
            let mut page = [0; 4096];
            for at in (0..bytes).step_by(page.len()) {
                let count = (bytes - at).min(page.len());
                self.capture_user(slot, source + at as u64, &mut page[..count])
                    .map_err(|_| FAULT)?;
                snapshot.push(&mut self.memory, &page[..count])?;
            }
            if !self.commit_cached_patch(
                node,
                size,
                basic,
                offset,
                CapturedPatch::Large(&snapshot),
            )? {
                self.files
                    .can_publish_persistent(node, size)
                    .map_err(crate::syscall::file::lookup_error)?;
                self.reclaim_for_file_growth(node, size, 0)?;
                self.storage.as_mut().ok_or(UNSUPPORTED)?.commit_patch(
                    &self.files,
                    &mut self.memory,
                    node,
                    size,
                    basic,
                    offset,
                    &snapshot,
                    &|_, _| false,
                )?;
                self.files
                    .publish_persistent(node, size, basic)
                    .expect("admitted persistent publication");
            }
            Ok(())
        })();
        snapshot.release(&mut self.memory);
        result
    }

    fn read_large_file(
        &mut self,
        slot: usize,
        node: Node<'static>,
        offset: usize,
        bytes: usize,
        destination: u64,
    ) -> Result<(), u32> {
        use deados_kernel::io::{fs, storage::PatchBytes};
        let mut snapshot = crate::io::Transfer::new(bytes)?;
        // Snapshot PFNs are mandatory even if the output aliases the file.
        // Ordinary commitments already exclude the reserved destination
        // pages. Only warm cold file pages if a worst-case second copy
        // plus ordinary headroom fits alongside the complete snapshot.
        let pages = bytes.div_ceil(4096);
        self.reclaim_cache_for(pages, 0, None);
        let available = self.memory.commit_available();
        let warm = available >= pages.saturating_mul(2).saturating_add(256);
        if !warm {
            let _ = writeln!(
                Serial::emergency(),
                "deados: large read nonwarming snapshot pages={pages} ordinary={available}"
            );
        }
        let result = (|| {
            let backing = self.section_backings.bodies().find(|b| b.matches(node));
            let mounted = self.storage.as_mut().ok_or(UNSUPPORTED)?;
            for at in (0..bytes).step_by(fs::CAPACITY) {
                let count = (bytes - at).min(fs::CAPACITY);
                let memory = if warm { Some(&mut self.memory) } else { None };
                if let Some(backing) = backing {
                    backing.stage(&self.files, mounted, memory, offset + at, count)?;
                } else {
                    mounted.stage_published(
                        &self.files,
                        memory,
                        node,
                        offset + at,
                        count,
                    )?;
                }
                for page in mounted.scratch[..count].chunks(4096) {
                    snapshot.push(&mut self.memory, page)?;
                }
            }
            self.prepare_user_write(slot, destination, bytes as u64)
                .map_err(|_| FAULT)?;
            let space = self.task(slot).space.as_ref().unwrap();
            let mut page = [0; 4096];
            for at in (0..bytes).step_by(page.len()) {
                let count = (bytes - at).min(page.len());
                snapshot
                    .copy_at(at, &mut page[..count])
                    .expect("captured read snapshot");
                physical::write_user(space, destination + at as u64, &page[..count])
                    .map_err(|_| FAULT)?;
            }
            Ok(())
        })();
        snapshot.release(&mut self.memory);
        result
    }

    /// Snapshot a cached read before touching the destination: an output
    /// buffer can alias the same file's mapped frames at a different offset.
    /// Immutable files without a storage owner can still use Volume.read_at.
    pub(crate) fn read_file_cache(
        &mut self,
        slot: usize,
        node: Node<'static>,
        offset: u64,
        bytes: usize,
        destination: u64,
    ) -> Result<bool, u32> {
        if bytes == 0 {
            return Ok(false);
        }
        let backing = self.section_backings.bodies().find(|b| b.matches(node));
        let persistent = self
            .files
            .persistent(node)
            .map_err(crate::syscall::file::lookup_error)?;
        if !persistent && backing.is_none() {
            return Ok(false);
        }
        if bytes > deados_kernel::io::fs::CAPACITY {
            self.read_large_file(slot, node, offset as usize, bytes, destination)?;
            return Ok(true);
        }
        let Some(mounted) = self.storage.as_mut() else {
            return if !persistent {
                Ok(false)
            } else {
                Err(UNSUPPORTED)
            };
        };
        if let Some(backing) = backing {
            backing.stage(
                &self.files,
                mounted,
                Some(&mut self.memory),
                offset as usize,
                bytes,
            )?;
        } else {
            mounted.stage_published(&self.files, Some(&mut self.memory), node, offset as usize, bytes)?;
        }
        self.prepare_user_write(slot, destination, bytes as u64)
            .map_err(|_| FAULT)?;
        let data = &self.storage.as_ref().unwrap().scratch[..bytes];
        physical::write_user(self.task(slot).space.as_ref().unwrap(), destination, data)
            .map_err(|_| FAULT)?;
        Ok(true)
    }

    /// A normal handle write has already passed FileDescription admission.
    /// Read-only section handles are not a restriction on an independent
    /// writer's ability to update the underlying file.
    pub(crate) fn commit_cached_file_write(
        &mut self,
        node: Node<'static>,
        size: usize,
        basic: deados_kernel::io::Basic,
        offset: usize,
        bytes: usize,
    ) -> Result<bool, u32> {
        self.commit_cached_patch(node, size, basic, offset, CapturedPatch::Small(bytes))
    }

    fn commit_cached_patch(
        &mut self,
        node: Node<'static>,
        size: usize,
        basic: deados_kernel::io::Basic,
        offset: usize,
        patch: CapturedPatch<'_>,
    ) -> Result<bool, u32> {
        let Some(section) = self
            .section_objects
            .bodies()
            .find(|s| s.file.as_ref().is_some_and(|f| f.node().same_file(node)))
        else {
            return Ok(false);
        };
        let old = self.section_backings.inspect(&section.backing).unwrap().bytes;
        let required = size.div_ceil(4096).saturating_sub(old.div_ceil(4096));
        if required <= self.memory.shared_available() {
            self.reclaim_for_file_growth(node, size, required)?;
        }
        let section = self.section_objects.bodies()
            .find(|s| s.file.as_ref().is_some_and(|f| f.node().same_file(node)))
            .expect("cache reclamation does not retire section owners");
        self.section_backings
            .inspect_mut(&section.backing)
            .unwrap()
            .commit(
                &mut self.memory,
                &mut self.files,
                self.storage.as_mut().ok_or(UNSUPPORTED)?,
                section.file.as_ref().unwrap(),
                size,
                basic,
                offset,
                patch,
                false,
            )?;
        self.retire_deferred_file(node);
        Ok(true)
    }

    fn retire_deferred_file(&mut self, node: Node<'static>) {
        // A successful full-cache publication includes all deferred dirty
        // bytes, so no stale lease needs to pin the backing until shutdown.
        for i in 0..self.deferred_sections.len() {
            if self.deferred_sections[i].as_ref().is_some_and(|reference| {
                self.section_objects
                    .inspect(reference)
                    .unwrap()
                    .file
                    .as_ref()
                    .is_some_and(|f| f.node().same_file(node))
            }) {
                let reference = self.deferred_sections[i].take().unwrap();
                self.release_section(reference);
            }
        }
    }
    pub(crate) fn flush_cached_file(&mut self, node: Node<'static>) -> Result<(), u32> {
        let Some(reference) = self
            .section_objects
            .retain_where(|s| s.file.as_ref().is_some_and(|f| f.node().same_file(node)))
            .map_err(object_error)?
        else {
            return Ok(());
        };
        let bytes = self.backing_bytes(&reference) as u64;
        let result = self.flush_section_range(&reference, 0, bytes);
        if result.is_ok() {
            self.reclaim_file_range(&reference, 0, bytes);
        }
        self.release_section(reference);
        if result.is_ok() {
            self.retire_deferred_file(node);
        }
        result
    }

    fn backing_bytes(&self, reference: &Reference) -> usize {
        let section = self.section_objects.inspect(reference).unwrap();
        self.section_backings
            .inspect(&section.backing)
            .unwrap()
            .bytes
    }

    fn section_create_open(&mut self, slot: usize, packet: u64, open: bool) -> Result<u32, u32> {
        let (out, attributes, desired, create) = if open {
            let r: abi::SectionOpen = self.read(slot, packet).map_err(|_| FAULT)?;
            if r.reserved != 0 {
                return Err(INVALID);
            }
            (r.output, r.attributes, r.desired, None)
        } else {
            let r: abi::SectionCreate = self.read(slot, packet).map_err(|_| FAULT)?;
            if r.reserved != 0 || r.allocation != 0x08000000 {
                return Err(UNSUPPORTED);
            }
            (r.output, r.attributes, r.desired, Some(r))
        };
        self.output(slot, out)?;
        let (name, open_if) = self.section_name(slot, attributes)?;
        if open && name[0] == 0 {
            return Err(INVALID);
        }
        if name[0] != 0 && self.sync_objects.bodies().any(|s| s.name == name) {
            return Err(TYPE);
        }
        // Capture and validate creation operands before publishing or opening.
        let requested = if let Some(r) = create {
            let maximum = protection(r.protection)?;
            let bytes = if r.maximum_size == 0 {
                0
            } else {
                let v: i64 = self.read(slot, r.maximum_size).map_err(|_| FAULT)?;
                if v <= 0 {
                    return Err(INVALID);
                }
                v as u64
            };
            if r.file == 0 && bytes == 0 {
                return Err(INVALID);
            }
            Some((maximum, bytes, r.file))
        } else {
            None
        };
        let subject = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        if subject.handles().available() == 0 {
            return Err(NO_MEMORY);
        }
        let token = subject.token().clone();
        let found = if name[0] != 0 {
            self.section_objects
                .retain_where(|s| s.name == name)
                .map_err(object_error)?
        } else {
            None
        };
        let existing = found.is_some();
        let reference = if let Some(reference) = found {
            if !open && !open_if {
                self.release_section(reference);
                return Err(COLLISION);
            }
            reference
        } else {
            if open {
                return Err(NOT_FOUND);
            }
            let (maximum, bytes, file) = requested.unwrap();
            let (node, bytes) = if file == 0 {
                (None, bytes)
            } else {
                let (node, length) = self.section_file(slot, file, maximum)?;
                let bytes = if bytes == 0 { length } else { bytes };
                if bytes == 0 {
                    return Err(0xc000011e);
                }
                if bytes > length && !maximum.writable() {
                    return Err(DENIED);
                }
                (Some(node), bytes)
            };
            let limit = if node.is_some() {
                foreign::CAPACITY as u64
            } else {
                ANONYMOUS_LIMIT
            };
            if bytes > limit {
                return Err(NO_MEMORY);
            }
            // Reject an ungrantable handle before file extension has side effects.
            deados_kernel::security::check_access(
                &token,
                Descriptor {
                    owner: token.user(),
                    dacl: None,
                },
                desired,
                SECTION_MAPPING,
                ALL_ACCESS,
            )
            .map_err(|_| DENIED)?;
            self.create_backing(name, token.user(), maximum, bytes, node)?
        };
        let granted = self
            .processes
            .inspect_mut(self.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .handles_mut()
            .open(
                &mut self.section_objects,
                &reference,
                &token,
                desired,
                HandleFlags::default(),
            )
            .map_err(object_error);
        if granted.is_ok() {
            self.section_objects
                .inspect_mut(&reference)
                .unwrap()
                .handles += 1;
        }
        self.release_section(reference);
        let handle = granted?;
        self.write(slot, out, &u64::from(handle.raw()))
            .expect("checked section output");
        Ok(if existing && !open { EXISTS } else { 0 })
    }

    fn section_target(&self, caller: usize, handle: u64) -> Result<usize, u32> {
        let reference = self.process_reference(caller, handle, 8)?;
        let pid = self
            .processes
            .inspect(reference)
            .map_err(object_error)?
            .id()
            .raw();
        self.pids
            .iter()
            .position(|p| *p == pid)
            .filter(|&i| self.runtimes[i].is_some())
            .ok_or(0xc000010a)
    }

    fn section_map(&mut self, caller: usize, packet: u64) -> Result<(), u32> {
        let r: abi::SectionMap = self.read(caller, packet).map_err(|_| FAULT)?;
        if r.reserved != 0
            || r.zero_bits != 0
            || r.commit_size != 0
            || r.inherit != 2
            || r.allocation != 0
        {
            return Err(UNSUPPORTED);
        }
        let protection = protection(r.protection)?;
        if intersects(r.base, r.size)
            || (r.offset != 0 && (intersects(r.base, r.offset) || intersects(r.size, r.offset)))
        {
            return Err(INVALID);
        }
        self.output(caller, r.base)?;
        self.output(caller, r.size)?;
        if r.offset != 0 {
            self.output(caller, r.offset)?;
        }
        let base: u64 = self.read(caller, r.base).map_err(|_| FAULT)?;
        let size: u64 = self.read(caller, r.size).map_err(|_| FAULT)?;
        let offset = if r.offset == 0 {
            0
        } else {
            self.read::<i64>(caller, r.offset).map_err(|_| FAULT)?
        };
        if offset < 0 {
            return Err(INVALID);
        }
        if offset as u64 & 65535 != 0 || base & 65535 != 0 {
            return Err(ALIGN);
        }
        let target = self.section_target(caller, r.process)?;
        let handle = Handle::from_raw(u32::try_from(r.section).map_err(|_| HANDLE)?);
        let rights = if protection.writable() {
            MAP_WRITE
        } else {
            MAP_READ
        };
        let book = self
            .processes
            .inspect(self.process_refs[caller].as_ref().unwrap())
            .unwrap()
            .handles();
        let reference = book.reference(handle, rights).map_err(object_error)?;
        let object = self
            .section_objects
            .inspect(reference)
            .map_err(object_error)?;
        if protection.writable() && !object.maximum.writable() {
            return Err(SECTION_PROTECTION);
        }
        let total = object.pages as u64 * 4096;
        let offset = offset as u64;
        if offset >= total {
            return Err(VIEW_SIZE);
        }
        let bytes = if size == 0 {
            total - offset
        } else {
            size.checked_add(4095).ok_or(VIEW_SIZE)? & !4095
        };
        if bytes == 0 || bytes > total - offset {
            return Err(VIEW_SIZE);
        }
        let vacant = self.section_views[target]
            .iter()
            .position(Option::is_none)
            .ok_or(NO_MEMORY)?;
        let mut region = self
            .task(target)
            .regions
            .choose(base, bytes, protection)
            .map_err(|e| match e {
                deados_kernel::memory::RegionError::Conflict => CONFLICT,
                _ => NO_MEMORY,
            })?;
        region.kind = RegionKind::Mapped;
        // Publish committed placeholders, not eager mappings. The section
        // reference below retains the shared backing throughout view lifetime.
        let reference = self
            .section_objects
            .retain(reference)
            .map_err(object_error)?;
        let mut result = self.edit_space(target, |editor| {
            editor.reserve_shared_range(region.base, region.bytes, protection)
        });
        // Placeholder and COW charge admission is transactional, just like
        // private commit. Retry only an ordinary allocation exhaustion.
        if matches!(
            result,
            Err(deados_kernel::memory::SpaceError::Physical(
                deados_kernel::memory::Error::Exhausted
            ))
        ) {
            let charges = if protection == Protection::WriteCopy {
                (region.bytes / 4096) as usize
            } else {
                0
            };
            let required = charges.max(self.memory.commit_available()).saturating_add(32);
            if self.reclaim_cache_for(required, 0, None) != 0 {
                result = self.edit_space(target, |editor| {
                    editor.reserve_shared_range(region.base, region.bytes, protection)
                });
            }
        }
        let result = result.map_err(|_| NO_MEMORY);
        if let Err(error) = result {
            self.release_section(reference);
            return Err(error);
        }
        self.task_mut(target)
            .regions
            .insert(region)
            .expect("checked mapped reservation");
        self.section_views[target][vacant] = Some(View {
            base: region.base,
            bytes: region.bytes,
            offset,
            section: reference,
        });
        self.write(caller, r.base, &region.base)
            .expect("checked map base");
        self.write(caller, r.size, &region.bytes)
            .expect("checked map size");
        if r.offset != 0 {
            self.write(caller, r.offset, &offset)
                .expect("checked map offset");
        }
        Ok(())
    }

    /// Lookup only a genuinely nonresident PTE. The view owns the section
    /// identity and offset; no pointer from a user request can select a PFN.
    fn pending_backing(&self, slot: usize, address: u64) -> Option<(&Reference, &Backing, usize)> {
        if !self.task(slot).space.as_ref()?.is_section_pending(address) {
            return None;
        }
        let view = self.section_views[slot]
            .iter()
            .flatten()
            .find(|v| v.contains(address))?;
        let section = self.section_objects.inspect(&view.section).ok()?;
        let backing = self.section_backings.inspect(&section.backing).ok()?;
        Some((
            &section.backing,
            backing,
            (view.offset + address - view.base) as usize,
        ))
    }

    pub(super) fn read_pending_section(
        &self,
        slot: usize,
        address: u64,
        destination: &mut [u8],
    ) -> Result<(), deados_kernel::memory::SpaceError> {
        let (_, backing, offset) = self
            .pending_backing(slot, address)
            .ok_or(deados_kernel::memory::SpaceError::Initialization)?;
        assert!((offset % 4096) + destination.len() <= 4096);
        // Another alias may already own this backing, with dirty bytes
        // newer than the published file. It always takes precedence.
        if let Some(frame) = backing.resident(offset / 4096) {
            physical::read_shared(frame, offset % 4096, destination);
            return Ok(());
        }
        self.read_nonresident_backing(backing, offset, destination, "capture")
    }

    /// Persistent refaults read actual storage. A resident exact baseline
    /// or the published page checksum validates the result; neither is a
    /// fallback for failed disk reads.
    fn read_nonresident_backing(
        &self,
        backing: &Backing,
        offset: usize,
        output: &mut [u8],
        reason: &str,
    ) -> Result<(), deados_kernel::memory::SpaceError> {
        use deados_kernel::memory::SpaceError;
        let Some(node) = backing.file else {
            output.fill(0);
            return Ok(());
        };
        if self
            .files
            .info(node)
            .map_err(|_| SpaceError::Initialization)?
            .length
            != Some(backing.bytes as u64)
        {
            return Err(SpaceError::Initialization);
        }
        let count = backing.bytes.saturating_sub(offset).min(output.len());
        if count != 0 {
            if let Some(source) = self.files.immutable_bytes(node) {
                output[..count].copy_from_slice(&source[offset..offset + count]);
            } else {
                let storage = self.storage.as_ref().ok_or(SpaceError::PagingIo)?;
                let read = storage.read_direct(node, offset, &mut output[..count]);
                if read.is_err() {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: file page read refused id={:#x} offset={offset} bytes={count} result={read:?}",
                        node.identifier()
                    );
                    return Err(SpaceError::PagingIo);
                }
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: file disk page-in id={:#x} offset={offset} bytes={count} reason={reason}",
                    node.identifier()
                );
            }
        }
        output[count..].fill(0);
        Ok(())
    }

    pub(super) fn persistent_section_pending(&self, slot: usize, address: u64) -> bool {
        self.pending_backing(slot, address)
            .and_then(|(_, backing, _)| backing.file)
            .is_some_and(|node| self.files.immutable_bytes(node).is_none())
    }

    /// Logical aliases must be detected even before either view has a PFN.
    /// Resident translations still use the exact physical byte ranges, not
    /// mere section identity (a COW page may already be private).
    pub(super) fn pending_aliases(
        &self,
        slot: usize,
        a: u64,
        an: usize,
        b: u64,
        bn: usize,
    ) -> bool {
        let pa = self.pending_backing(slot, a);
        let pb = self.pending_backing(slot, b);
        let space = self.task(slot).space.as_ref().unwrap();
        let overlap = |a: u64, b: u64| a < b + bn as u64 && b < a + an as u64;
        match (pa, pb) {
            (Some((ar, _, ao)), Some((br, _, bo))) => ar == br && overlap(ao as u64, bo as u64),
            (Some((_, backing, offset)), None) => backing
                .resident(offset / 4096)
                .zip(space.translate(b, Access::Read))
                .is_some_and(|(f, bp)| overlap(f.address() + (offset % 4096) as u64, bp)),
            (None, Some((_, backing, offset))) => space
                .translate(a, Access::Read)
                .zip(backing.resident(offset / 4096))
                .is_some_and(|(ap, f)| overlap(ap, f.address() + (offset % 4096) as u64)),
            _ => false,
        }
    }

    pub(super) fn resolve_section_page(
        &mut self,
        slot: usize,
        address: u64,
        access: Access,
    ) -> Result<(), u32> {
        if !self
            .task(slot)
            .space
            .as_ref()
            .unwrap()
            .permits(address, 1, access)
        {
            return Err(FAULT);
        }
        let page = address & !4095;
        let view = self.section_views[slot]
            .iter()
            .flatten()
            .find(|v| v.contains(page))
            .ok_or(NOT_MAPPED)?;
        let index = ((view.offset + page - view.base) / 4096) as usize;
        let section = self.section_objects.inspect(&view.section).unwrap();
        let backing = self.section_backings.inspect(&section.backing).unwrap();
        let mut page_bytes = [0u8; 4096];
        // A resident backing already contains the authoritative shared data.
        // Only a nonresident persistent page needs a physical storage read.
        let prefix = if backing.resident(index).is_none() && backing.file.is_some() {
            let offset = index * 4096;
            let count = backing.bytes.saturating_sub(offset).min(4096);
            self.read_nonresident_backing(backing, offset, &mut page_bytes[..count], "attach")
                .map_err(|_| 0xc0000006u32)?;
            if let Some(node) = backing.file {
                if self.files.immutable_bytes(node).is_none() {
                    self.storage.as_mut().unwrap().cache.cache_baseline(
                        node,
                        index,
                        &page_bytes[..count],
                        &mut self.memory,
                    );
                }
            }
            &page_bytes[..count]
        } else {
            &[]
        };
        let backing = self.section_backings.inspect_mut(&section.backing).unwrap();
        let frame = backing.ensure(index, prefix, &mut self.memory)?;
        let loan = self.memory.retain_shared(frame).map_err(|_| NO_MEMORY)?;
        let result = self
            .edit_space(slot, |editor| {
                editor.attach_shared(page, &loan, access, &mut Physical)
            })
            .map_err(|_| NO_MEMORY);
        self.memory
            .release_shared(loan)
            .expect("temporary attachment reference");
        if result.is_ok() {
            self.predict_section_read(slot, page, access);
        }
        result
    }

    /// Read-only speculation on a single stopped view. Dirty aliases and
    /// already resident backing frames terminate the run, never get replaced.
    fn predict_section_read(&mut self, slot: usize, page: u64, access: Access) {
        use deados_kernel::memory::{Direction, PAGE_IN_BATCH, StoredRun};
        let Some(view_index) = self.section_views[slot]
            .iter()
            .position(|v| v.as_ref().is_some_and(|v| v.contains(page)))
        else {
            return;
        };
        let view = self.section_views[slot][view_index].as_ref().unwrap();
        let section = self.section_objects.inspect(&view.section).unwrap();
        let backing = self.section_backings.inspect(&section.backing).unwrap();
        if access != Access::Read
            || backing
                .file
                .is_none_or(|node| self.files.immutable_bytes(node).is_some())
        {
            self.task_mut(slot).file_read_ahead.reset();
            return;
        }
        let view_base = view.base;
        let task = self.task(slot);
        let direction = task.file_read_ahead.direction(view_base, page);
        // Materializing shared charges consumes free PFNs; caching their
        // exact baselines may consume one further ordinary PFN each.
        let budget = (self
            .memory
            .statistics()
            .free_pages
            .saturating_sub(512)
            .min(self.memory.commit_available().saturating_sub(512))
            / 2)
        .min(PAGE_IN_BATCH - 1);
        let space = task.space.as_ref().unwrap();
        let protection = space.protection_run(page, page + 4096).0;
        let mut run = StoredRun {
            base: page,
            pages: 1,
        };
        if let Some(direction) = direction {
            for step in 1..=budget {
                let at = match direction {
                    Direction::Forward => page.checked_add(step as u64 * 4096),
                    Direction::Backward => page.checked_sub(step as u64 * 4096),
                };
                let Some(at) = at else {
                    break;
                };
                if !view.contains(at)
                    || !space.is_section_pending(at)
                    || !space.permits(at, 1, Access::Read)
                    || space.protection_run(at, at + 4096).0 != protection
                {
                    break;
                }
                let index = ((view.offset + at - view.base) / 4096) as usize;
                if index * 4096 >= backing.bytes || backing.resident(index).is_some() {
                    break;
                }
                run.base = run.base.min(at);
                run.pages += 1;
            }
        }
        let extra = if let Some((run, dir)) =
            direction.and_then(|dir| run.neighbors(dir).map(|run| (run, dir)))
        {
            match self.prefetch_section_run(slot, view_index, run.base, run.pages, dir) {
                Ok(attached) => attached,
                Err(status) => {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: file read-ahead refused base={:#x} pages={} status={status:#x}",
                        run.base,
                        run.pages
                    );
                    0
                }
            }
        } else {
            0
        };
        self.task_mut(slot)
            .file_read_ahead
            .record(view_base, page, direction, extra);
    }

    fn prefetch_section_run(
        &mut self,
        slot: usize,
        view_index: usize,
        base: u64,
        pages: usize,
        direction: deados_kernel::memory::Direction,
    ) -> Result<usize, u32> {
        use deados_kernel::memory::{Direction, PAGE_IN_BATCH};
        let view = self.section_views[slot][view_index].as_ref().unwrap();
        let section = self.section_objects.inspect(&view.section).unwrap();
        let backing = self.section_backings.inspect(&section.backing).unwrap();
        let node = backing.file.ok_or(INVALID)?;
        let offset = (view.offset + base - view.base) as usize;
        let count = backing.bytes.saturating_sub(offset).min(pages * 4096);
        if self.files.info(node).map_err(|_| INVALID)?.length != Some(backing.bytes as u64)
            || !(1..PAGE_IN_BATCH).contains(&pages)
            || count.div_ceil(4096) != pages
        {
            return Err(INVALID);
        }
        let mut bytes = [0; PAGE_IN_BATCH * 4096];
        self.storage
            .as_ref()
            .ok_or(UNSUPPORTED)?
            .read_direct_run(node, offset, &mut bytes[..count])
            .map_err(crate::syscall::file::storage_error)?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: file disk page-in group id={:#x} offset={offset} pages={pages} bytes={count} reason=read-ahead",
            node.identifier()
        );
        let mut loans = [const { None }; PAGE_IN_BATCH];
        let result = (|| {
            let backing = self.section_backings.inspect_mut(&section.backing).unwrap();
            for (i, prefix) in bytes[..count].chunks(4096).enumerate() {
                let index = offset / 4096 + i;
                // All source bytes were validated before changing ownership.
                let frame = backing.ensure(index, prefix, &mut self.memory)?;
                loans[i] = Some(self.memory.retain_shared(frame).map_err(|_| NO_MEMORY)?);
                self.storage.as_mut().unwrap().cache.cache_baseline(
                    node,
                    index,
                    prefix,
                    &mut self.memory,
                );
            }
            Ok(())
        })();
        let result = result.and_then(|()| {
            self.edit_space(slot, |editor| {
                let mut attached = 0;
                for ordinal in 0..pages {
                    let i = if direction == Direction::Forward {
                        ordinal
                    } else {
                        pages - 1 - ordinal
                    };
                    if editor
                        .attach_shared(
                            base + i as u64 * 4096,
                            loans[i].as_ref().unwrap(),
                            Access::Read,
                            &mut Physical,
                        )
                        .is_err()
                    {
                        break;
                    }
                    attached += 1;
                }
                Ok(attached)
            })
            .map_err(|_| NO_MEMORY)
        });
        // Only counted temporary attachments retire here; the shared
        // backing remains authoritative if a PTE could not be attached.
        for loan in loans.into_iter().flatten() {
            self.memory
                .release_shared(loan)
                .expect("temporary group attachment");
        }
        result
    }

    fn section_unmap(&mut self, caller: usize, process: u64, address: u64) -> Result<(), u32> {
        let target = self.section_target(caller, process)?;
        let index = self.section_views[target]
            .iter()
            .position(|v| v.as_ref().is_some_and(|v| v.contains(address)))
            .ok_or(NOT_MAPPED)?;
        self.flush_view(target, index, 0, 0)?;
        let view = self.section_views[target][index].as_ref().unwrap();
        let (base, bytes) = (view.base, view.bytes);
        self.edit_space(target, |e| e.unmap_shared_range(base, bytes))
            .map_err(|_| NO_MEMORY)?;
        self.task_mut(target)
            .regions
            .release_image(base)
            .expect("retired view reservation");
        let view = self.section_views[target][index].take().unwrap();
        let reclaimed = self.reclaim_file_range(&view.section, view.offset, view.bytes);
        if reclaimed != 0 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: file cache reclaimed pages={reclaimed} reason=view-unmap"
            );
        }
        self.release_section(view.section);
        Ok(())
    }

    fn reclaim_file_range(&mut self, reference: &Reference, offset: u64, bytes: u64) -> usize {
        let section = self.section_objects.inspect(reference).unwrap();
        let Some(lease) = section.file.as_ref() else {
            return 0;
        };
        let node = lease.node();
        let backing = self.section_backings.inspect(&section.backing).unwrap();
        let selected = backing.clean_pages(offset, bytes, |index, page| {
            self.published_equals(node, index, page, true)
                .unwrap_or(false)
        });
        self.section_backings
            .inspect_mut(&section.backing)
            .unwrap()
            .reclaim_selected(&selected, &mut self.memory)
    }

    /// Dirty-page decisions always compare actual bytes. A missing baseline
    /// never becomes a clean proof merely by matching a checksum.
    fn published_equals(
        &self,
        node: Node<'static>,
        index: usize,
        page: &[u8],
        allow_io: bool,
    ) -> Result<bool, u32> {
        if let Some(source) = self.files.immutable_bytes(node) {
            let at = index * 4096;
            return Ok(source.get(at..at + page.len()) == Some(page));
        }
        let store = self.storage.as_ref().ok_or(UNSUPPORTED)?;
        if let Some(equal) = store.cache.equals(node, index, page) {
            return Ok(equal);
        }
        if !allow_io {
            return Ok(false);
        }
        let mut expected = [0u8; 4096];
        store
            .copy_range(&self.files, node, index * 4096, &mut expected[..page.len()])
            .map_err(crate::syscall::file::storage_error)?;
        Ok(&expected[..page.len()] == page)
    }

    pub(super) fn maintain_volume_cache(&mut self) {
        if let Some(storage) = self.storage.as_mut() {
            storage.cache.reclaim(
                &self.files,
                &mut self.memory,
                self.clock.milliseconds(),
                |node, index| {
                    self.section_backings
                        .bodies()
                        .any(|b| b.matches(node) && b.resident(index).is_some())
                },
            );
        }
    }

    pub(super) fn reclaim_cache_for(
        &mut self,
        ordinary: usize,
        slots: usize,
        excluded: Option<Node<'static>>,
    ) -> usize {
        if slots == 0 && ordinary <= self.memory.commit_available() {
            return 0;
        }
        let Some(storage) = self.storage.as_mut() else {
            return 0;
        };
        storage.cache.reclaim_demand(
            &self.files,
            &mut self.memory,
            ordinary,
            slots,
            excluded,
            |node, index| self.section_backings.bodies()
                .any(|b| b.matches(node) && b.resident(index).is_some()),
        )
    }

    fn file_view_range(
        &self,
        slot: usize,
        index: usize,
        node: Node<'static>,
    ) -> Option<(u64, u64, u64)> {
        let view = self.section_views[slot][index].as_ref()?;
        let section = self.section_objects.inspect(&view.section).unwrap();
        section
            .file
            .as_ref()
            .filter(|lease| lease.node().same_file(node))?;
        Some((view.base, view.bytes, view.offset))
    }

    /// A clock-style pass over a single file backing. Every alias gets a
    /// second chance: one accessed leaf protects the shared PFN, regardless
    /// of which process or section object owns it. Only published clean
    /// bytes can be discarded; automatic maintenance never issues disk I/O.
    fn sweep_file(&mut self, node: Node<'static>, budget: usize) -> (usize, usize) {
        let backing = self
            .section_backings
            .bodies()
            .find(|b| b.matches(node))
            .unwrap();
        let mut selected = backing.clean_pages(0, backing.bytes as u64, |index, page| {
            self.published_equals(node, index, page, false)
                .unwrap_or(false)
        });
        if !selected.iter().any(|&clean| clean) {
            return (0, 0);
        }

        for slot in 0..self.section_views.len() {
            for index in 0..self.section_views[slot].len() {
                let Some((base, bytes, offset)) = self.file_view_range(slot, index, node) else {
                    continue;
                };
                if self
                    .edit_space(slot, |editor| {
                        editor.sample_shared_range(base, bytes, |page| {
                            selected[((offset + page - base) / 4096) as usize] = false;
                        })
                    })
                    .is_err()
                {
                    // If ownership cannot be established for every alias,
                    // do not select any page from this backing this pass.
                    return (0, 0);
                }
            }
        }
        let mut remaining = budget;
        for candidate in &mut selected {
            if *candidate && remaining != 0 {
                remaining -= 1;
            } else {
                *candidate = false;
            }
        }
        if remaining == budget {
            return (0, 0);
        }

        let mut detached = 0;
        for slot in 0..self.section_views.len() {
            for index in 0..self.section_views[slot].len() {
                let Some((base, bytes, offset)) = self.file_view_range(slot, index, node) else {
                    continue;
                };
                if let Ok(count) = self.edit_space(slot, |editor| {
                    editor.trim_shared_range_if(base, bytes, |page| {
                        selected[((offset + page - base) / 4096) as usize]
                    })
                }) {
                    detached += count;
                }
            }
        }
        let backing = self
            .section_backings
            .bodies_mut()
            .find(|b| b.matches(node))
            .unwrap();
        // Retained references independently guard against reclaiming a PFN
        // if even one alias could not be detached.
        let reclaimed = backing.reclaim_selected(&selected, &mut self.memory);
        (detached, reclaimed)
    }

    /// Invoked only by the stopped BSP pump. Account unique PFNs rather than
    /// aliases, and rotate between files so an early object cannot monopolize
    /// the bounded reclamation budget.
    pub(super) fn maintain_file_cache(&mut self) {
        let now = self.clock.milliseconds();
        if !self.cache_pressure.due(now) {
            return;
        }
        let mut nodes = [None; 8];
        let mut cached = 0;
        for (index, backing) in self.section_backings.bodies().enumerate() {
            if let Some(node) = backing.file {
                let pages = backing
                    .frames
                    .iter()
                    .flatten()
                    .filter(|p| p.resident().is_some())
                    .count();
                if pages != 0 {
                    cached += pages;
                    nodes[index] = Some(node);
                }
            }
        }
        let free = self.memory.statistics().free_pages;
        let budget = self.cache_pressure.budget(now, free, cached);
        if budget == 0 {
            return;
        }
        let start = self.cache_sweep_start;
        let mut detached = 0;
        let mut reclaimed = 0;
        for i in 0..nodes.len() {
            let index = (start + i) % nodes.len();
            self.cache_sweep_start = (index + 1) % nodes.len();
            if let Some(node) = nodes[index] {
                let (leaves, pages) = self.sweep_file(node, budget - reclaimed);
                detached += leaves;
                reclaimed += pages;
                if reclaimed >= budget {
                    break;
                }
            }
        }
        if detached != 0 || reclaimed != 0 {
            let _ = writeln!(
                Serial::emergency(),
                "deados: cache pressure detached={detached} reclaimed={reclaimed} resident={cached} free={free} budget={budget}"
            );
        }
    }

    /// Trim ordinary file-backed shared aliases and, with an admitted
    /// paging device, resident private VirtualAlloc pages; reconstructible
    /// images need no backing writes. Changed image pages, stacks, COW
    /// copies and anonymous shared data remain pinned. Preflight dirty
    /// file writeback before changing shared leaves.
    pub(crate) fn trim_working_set(
        &mut self,
        caller: usize,
        handle: u64,
        query_required: bool,
    ) -> Result<(), u32> {
        let reference = self.process_reference(caller, handle, 0x100)?; // PROCESS_SET_QUOTA
        let pid = self
            .processes
            .inspect(reference)
            .map_err(object_error)?
            .id()
            .raw();
        if query_required {
            self.process_reference(caller, handle, 0x400 | 0x1000)?;
        }
        let target = self
            .pids
            .iter()
            .position(|p| *p == pid)
            .filter(|&i| self.runtimes[i].is_some())
            .ok_or(0xc000010au32)?;
        for index in 0..self.section_views[target].len() {
            let file = self.section_views[target][index]
                .as_ref()
                .is_some_and(|view| {
                    self.section_objects
                        .inspect(&view.section)
                        .unwrap()
                        .file
                        .is_some()
                });
            if file {
                self.flush_view(target, index, 0, 0)?;
            }
        }
        let mut detached = 0;
        let mut reclaimed = 0;
        for index in 0..self.section_views[target].len() {
            let Some(view) = self.section_views[target][index].as_ref() else {
                continue;
            };
            if self
                .section_objects
                .inspect(&view.section)
                .unwrap()
                .file
                .is_none()
            {
                continue;
            }
            let (base, bytes, offset) = (view.base, view.bytes, view.offset);
            let reference = self
                .section_objects
                .retain(&view.section)
                .map_err(object_error)?;
            let result = self.edit_space(target, |editor| editor.trim_shared_range(base, bytes));
            if let Ok(count) = result {
                detached += count;
                reclaimed += self.reclaim_file_range(&reference, offset, bytes);
            }
            self.release_section(reference);
            result.map_err(|_| NO_MEMORY)?;
        }
        let private = self.trim_private_pages(target).map_err(|error| {
            if error == deados_kernel::memory::SpaceError::PagingIo {
                0xc0000185u32
            } else {
                NO_MEMORY
            }
        })?;
        let (images, image_frames) = self.trim_image_pages(target, usize::MAX, false)
            .map_err(|_| NO_MEMORY)?;
        let _ = writeln!(
            Serial::emergency(),
            "deados: working set trimmed pid={pid} detached={detached} reclaimed={reclaimed} private_paged={private} image_detached={images} image_reclaimed={image_frames}"
        );
        Ok(())
    }

    /// Write back exactly the dirty pages covered by a flush request. Comparing
    /// stopped physical aliases against the last published file bytes also
    /// detects writes made by other views or by kernel user-buffer copies.
    fn flush_section_range(
        &mut self,
        reference: &Reference,
        offset: u64,
        bytes: u64,
    ) -> Result<(), u32> {
        let section = self.section_objects.inspect(reference).unwrap();
        let Some(lease) = section.file.as_ref() else {
            return Ok(());
        };
        let node = lease.node();
        let backing = self.section_backings.inspect(&section.backing).unwrap();
        let start = (offset as usize / 4096 * 4096).min(backing.bytes);
        let end = ((offset + bytes).div_ceil(4096) as usize * 4096).min(backing.bytes);
        let old = self
            .files
            .info(node)
            .map_err(crate::syscall::file::lookup_error)?
            .length
            .ok_or(INVALID)? as usize;
        assert_eq!(old, backing.bytes);
        let mut page = [0u8; 4096];
        let mut dirty = false;
        // Immutable boot files need no writable volume or staging buffer.
        for at in (start..end).step_by(4096) {
            let count = (end - at).min(4096);
            let Some(frame) = backing.resident(at / 4096) else {
                continue;
            };
            physical::read_shared(frame, 0, &mut page[..count]);
            if !self.published_equals(node, at / 4096, &page[..count], true)? {
                dirty = true;
                break;
            }
        }
        if !dirty {
            return Ok(());
        }
        self.files
            .can_publish_section(lease, old)
            .map_err(crate::syscall::file::lookup_error)?;
        let basic = self.files.info(node).unwrap().basic;
        let mounted = self.storage.as_mut().ok_or(UNSUPPORTED)?;
        mounted.commit_range(
            &self.files,
            &mut self.memory,
            node,
            old,
            basic,
            0,
            0,
            &|index, output| {
                if (start..end).contains(&(index * 4096)) {
                    if let Some(frame) = backing.resident(index) {
                        physical::read_shared(frame, 0, output);
                        return true;
                    }
                }
                false
            },
        )?;
        self.files
            .publish_persistent_section(lease, old, basic, true)
            .expect("admitted mapped-file writeback");
        Ok(())
    }

    fn flush_view(
        &mut self,
        slot: usize,
        index: usize,
        relative: u64,
        bytes: u64,
    ) -> Result<(), u32> {
        let view = self.section_views[slot][index].as_ref().unwrap();
        let offset = view.offset + relative;
        let bytes = if bytes == 0 {
            view.bytes - relative
        } else {
            bytes
        };
        let reference = self
            .section_objects
            .retain(&view.section)
            .map_err(object_error)?;
        let result = self.flush_section_range(&reference, offset, bytes);
        self.release_section(reference);
        result
    }

    fn section_flush(&mut self, caller: usize, address: u64, bytes: u64) -> Result<(), u32> {
        let index = self.section_views[caller]
            .iter()
            .position(|v| v.as_ref().is_some_and(|v| v.contains(address)))
            .ok_or(NOT_MAPPED)?;
        let view = self.section_views[caller][index].as_ref().unwrap();
        if bytes != 0
            && address
                .checked_add(bytes)
                .is_none_or(|end| end > view.base + view.bytes)
        {
            return Err(INVALID);
        }
        self.flush_view(caller, index, address - view.base, bytes)
    }

    /// Forced process exit cannot return an I/O error to the dead process.
    /// Preserve a single owned reference per failed section for later retry.
    pub(super) fn retire_section_views(&mut self, slot: usize) {
        for index in 0..self.section_views[slot].len() {
            if let Some(view) = self.section_views[slot][index].take() {
                if let Err(status) =
                    self.flush_section_range(&view.section, view.offset, view.bytes)
                {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: mapped file writeback deferred status={status:#x}"
                    );
                    if !self
                        .deferred_sections
                        .iter()
                        .flatten()
                        .any(|r| r == &view.section)
                    {
                        let entry = self
                            .deferred_sections
                            .iter_mut()
                            .find(|r| r.is_none())
                            .expect("one deferred reference per section");
                        *entry = Some(view.section);
                        continue;
                    }
                } else {
                    self.reclaim_file_range(&view.section, view.offset, view.bytes);
                }
                self.release_section(view.section);
            }
        }
    }

    /// Called before committing to shutdown while all user roots are retired.
    /// A failed write leaves the system running with all dirty backing intact.
    pub(super) fn flush_all_sections(&mut self) -> Result<(), u32> {
        for slot in 0..self.section_views.len() {
            for index in 0..self.section_views[slot].len() {
                if self.section_views[slot][index].is_some() {
                    self.flush_view(slot, index, 0, 0)?;
                }
            }
        }
        for index in 0..self.deferred_sections.len() {
            if let Some(reference) = self.deferred_sections[index].take() {
                let bytes = self.backing_bytes(&reference) as u64;
                if let Err(status) = self.flush_section_range(&reference, 0, bytes) {
                    self.deferred_sections[index] = Some(reference);
                    return Err(status);
                }
                self.release_section(reference);
            }
        }
        Ok(())
    }

    pub(crate) fn section_call(&mut self, slot: usize, op: u64, a: u64, b: u64, _c: u64) -> u32 {
        let status = match op {
            0 | 1 => self.section_create_open(slot, a, op == 1),
            2 => self.section_map(slot, a).map(|_| 0),
            3 => self.section_unmap(slot, a, b).map(|_| 0),
            4 => self.section_flush(slot, a, b).map(|_| 0),
            _ => Err(INVALID),
        }
        .unwrap_or_else(|e| e);
        status
    }
}
