//! Published file pages owned independently of namespace nodes and user PFNs.
//! Every resident has one ordinary physical-frame capability. Disk bytes
//! are validated against the current publication, never against dirty views.
use super::Stores;
use crate::{
    arch::physical::{self, Physical},
    init::files::SystemVolume,
};
use core::fmt::Write;
use deados_kernel::{
    io::{
        Basic, Node, foreign, fs,
        storage::{
            Error, PatchBytes, READ_GROUP_PAGES, RangeEdit, ReplacementSource, read_checked_pages,
        },
    },
    memory::{Frame, FrameRun, PageInitializer, PhysicalMemory},
};

const PAGE: usize = 4096;
const GROUP: usize = PAGE * READ_GROUP_PAGES;
const SMALL_BYTES: usize = 1 << 20;
const SMALL: usize = SMALL_BYTES / PAGE;
const PAGES: usize = foreign::MAX_FILE_BYTES / PAGE;
// A file's logical page budget is independent of the system's resident
// cache budget. Compact indexes avoid a full Frame capability for every
// possible page of every mounted file.
const RESIDENT_SLOTS: usize = 4096;
struct FramePool {
    frames: [Option<Frame>; RESIDENT_SLOTS],
    hint: usize,
    available: usize,
}
impl FramePool {
    const fn new() -> Self {
        Self {
            frames: [const { None }; RESIDENT_SLOTS],
            hint: 0,
            available: RESIDENT_SLOTS,
        }
    }
    fn frame(&self, slot: u16) -> Option<&Frame> {
        if slot == 0 {
            None
        } else {
            Some(
                self.frames[slot as usize - 1]
                    .as_ref()
                    .expect("live cache slot"),
            )
        }
    }
    fn install(&mut self, prefix: &[u8], memory: &mut PhysicalMemory<'_>) -> Option<u16> {
        // Linked reads can stream beyond the entire pool. Avoid scanning
        // a full table again for every remaining page of a large file.
        if self.available == 0 {
            return None;
        }
        let hint = self.hint.min(RESIDENT_SLOTS);
        let index = if hint < RESIDENT_SLOTS && self.frames[hint].is_none() {
            hint
        } else if let Some(off) = self.frames[hint..].iter().position(Option::is_none) {
            hint + off
        } else {
            self.frames[..hint].iter().position(Option::is_none)?
        };
        let frame = memory.allocate().ok()?;
        if Physical.initialize(frame.address(), prefix).is_err() {
            memory.release(frame).expect("unpublished cache frame");
            return None;
        }
        self.frames[index] = Some(frame);
        self.available -= 1;
        self.hint = if index + 1 == RESIDENT_SLOTS {
            0
        } else {
            index + 1
        };
        Some((index + 1) as u16)
    }
    fn release(&mut self, slot: u16, memory: &mut PhysicalMemory<'_>) {
        let index = slot as usize - 1;
        let frame = self.frames[index].take().expect("live cache slot");
        memory.release(frame).expect("retired published cache PFN");
        self.available += 1;
        self.hint = index;
    }
}

const FILES: usize = fs::MAX_FILES + foreign::NAMESPACE_SLOTS;
const NO_MEMORY: u32 = 0xc000009a;
// Keep page metadata for the first `SMALL_BYTES` inline per identity.
// Larger files borrow an additional physical allocation. Indices contain
// frame-pool slot numbers, never independent owners of resident frames.
struct Index<const N: usize> {
    stamps: [u32; N],
    frames: [u16; N],
    touched: [bool; N],
}
/// A file-sized index in one physical run: stamps, then frames, then
/// touched bits. Writable files keep room for the writable limit.
struct Extended {
    stamps: &'static mut [u32],
    frames: &'static mut [u16],
    touched: &'static mut [bool],
    run: FrameRun,
}
struct Record {
    node: Option<Node<'static>>,
    length: usize,
    small: Index<SMALL>,
    large: Option<Extended>,
    resident: usize,
    /// Pages carry stamps from registration. Read-only volume files skip
    /// them: the kernel owns that media exclusively and never writes it,
    /// so registration need not read the whole file first.
    checked: bool,
}
impl Record {
    const fn new() -> Self {
        Self {
            node: None,
            length: 0,
            small: Index {
                stamps: [0; SMALL],
                frames: [0; SMALL],
                touched: [false; SMALL],
            },
            large: None,
            resident: 0,
            checked: true,
        }
    }

    fn reserve(
        &mut self,
        length: usize,
        limit: usize,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<(), Error> {
        let needed = length.div_ceil(PAGE);
        if length > limit || self.large.as_ref().is_some_and(|l| l.frames.len() < needed) {
            return Err(Error::Range);
        }
        if length <= SMALL_BYTES || self.large.is_some() {
            return Ok(());
        }
        let n = PAGES.max(needed);
        let pages = (7 * n).div_ceil(PAGE);
        let run = memory.allocate_run(pages).map_err(|_| Error::Full)?;
        // SAFETY: this exclusive page-aligned RAM run holds 4n stamp bytes,
        // 2n frame bytes and n touched bytes, each suitably aligned. Zero
        // initializes every element. The slices are private to the record
        // and end before `trim` returns the run.
        let (stamps, frames, touched) = unsafe {
            let base = physical::window::<u8>(run.address());
            core::ptr::write_bytes(base, 0, pages * PAGE);
            (
                core::slice::from_raw_parts_mut(base.cast::<u32>(), n),
                core::slice::from_raw_parts_mut(base.add(4 * n).cast::<u16>(), n),
                core::slice::from_raw_parts_mut(base.add(6 * n).cast::<bool>(), n),
            )
        };
        stamps[..SMALL].copy_from_slice(&self.small.stamps);
        frames[..SMALL].copy_from_slice(&self.small.frames);
        touched[..SMALL].copy_from_slice(&self.small.touched);
        self.large = Some(Extended {
            stamps,
            frames,
            touched,
            run,
        });
        Ok(())
    }

    // After shrinking or rolling back, the caller has already released
    // all resident pages outside the retained range.
    fn trim(&mut self, memory: &mut PhysicalMemory<'_>) {
        if self.length <= SMALL_BYTES
            && let Some(Extended {
                stamps,
                frames,
                touched,
                run,
            }) = self.large.take()
        {
            assert!(frames[SMALL..].iter().all(|&slot| slot == 0));
            self.small.stamps.copy_from_slice(&stamps[..SMALL]);
            self.small.frames.copy_from_slice(&frames[..SMALL]);
            self.small.touched.copy_from_slice(&touched[..SMALL]);
            memory.release_run(run).expect("retire file cache index");
        }
    }

    fn retire(&mut self, memory: &mut PhysicalMemory<'_>) {
        assert_eq!(self.resident, 0);
        self.node = None;
        self.length = 0;
        self.checked = true;
        self.trim(memory);
    }

    fn frames(&self) -> &[u16] {
        match &self.large {
            Some(large) => &large.frames[..],
            None => &self.small.frames,
        }
    }

    fn frames_mut(&mut self) -> &mut [u16] {
        match &mut self.large {
            Some(large) => &mut large.frames[..],
            None => &mut self.small.frames,
        }
    }

    fn touched_mut(&mut self) -> &mut [bool] {
        match &mut self.large {
            Some(large) => &mut large.touched[..],
            None => &mut self.small.touched,
        }
    }

    fn stamps(&self) -> &[u32] {
        match &self.large {
            Some(large) => &large.stamps[..],
            None => &self.small.stamps,
        }
    }

    fn stamps_mut(&mut self) -> &mut [u32] {
        match &mut self.large {
            Some(large) => &mut large.stamps[..],
            None => &mut self.small.stamps,
        }
    }
    fn stamp(&mut self, node: Node<'static>, data: &[u8]) {
        assert!(data.len() <= SMALL_BYTES);
        self.node = Some(node);
        self.length = data.len();
        for (index, chunk) in data.chunks(PAGE).enumerate() {
            self.stamps_mut()[index] = fs::checksum(chunk);
        }
    }
    fn matches(&self, node: Node<'static>) -> bool {
        self.node.is_some_and(|n| n.same_file(node))
    }
    fn count(&self, page: usize) -> usize {
        self.length.saturating_sub(page * PAGE).min(PAGE)
    }
    fn frame<'a>(&self, pool: &'a FramePool, page: usize) -> Option<&'a Frame> {
        pool.frame(*self.frames().get(page)?)
    }
    fn remove(
        &mut self,
        pool: &mut FramePool,
        page: usize,
        memory: &mut PhysicalMemory<'_>,
    ) -> bool {
        let slot = core::mem::replace(&mut self.frames_mut()[page], 0);
        if slot != 0 {
            pool.release(slot, memory);
            self.resident -= 1;
            self.touched_mut()[page] = false;
            true
        } else {
            false
        }
    }
    fn release_all(&mut self, pool: &mut FramePool, memory: &mut PhysicalMemory<'_>) -> usize {
        let pages = self.resident;
        if pages != 0 {
            for i in 0..self.frames().len() {
                if self.remove(pool, i, memory) && self.resident == 0 {
                    break;
                }
            }
        }
        pages
    }
    fn install(
        &mut self,
        pool: &mut FramePool,
        page: usize,
        prefix: &[u8],
        memory: &mut PhysicalMemory<'_>,
    ) -> bool {
        assert_eq!(self.frames()[page], 0);
        let Some(slot) = pool.install(prefix, memory) else {
            return false;
        };
        self.frames_mut()[page] = slot;
        self.touched_mut()[page] = true;
        self.resident += 1;
        true
    }
    fn read_disk_page_with(
        &self,
        page: usize,
        output: &mut [u8; PAGE],
        read: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
    ) -> Result<usize, Error> {
        let count = self.count(page);
        if count == 0 {
            return Err(Error::Range);
        }
        self.read_pages(page, &mut output[..count], |out| {
            read(page * PAGE, out)?;
            Ok(out.len())
        })?;
        Ok(count)
    }
    /// Read whole pages from disk, checking their stamps when the record
    /// has them.
    fn read_pages(
        &self,
        first: usize,
        output: &mut [u8],
        fetch: impl FnOnce(&mut [u8]) -> Result<usize, Error>,
    ) -> Result<(), Error> {
        let pages = output.len().div_ceil(PAGE);
        if self.checked {
            let stamps = self
                .stamps()
                .get(first..first + pages)
                .ok_or(Error::Range)?;
            return read_checked_pages(stamps, output, fetch);
        }
        if output.is_empty() || pages > READ_GROUP_PAGES {
            return Err(Error::Range);
        }
        if fetch(output)? != output.len() {
            return Err(Error::Corrupt);
        }
        Ok(())
    }
    fn cold_run(&self, first: usize, end: usize) -> usize {
        self.frames()[first..end.min(first + READ_GROUP_PAGES)]
            .iter()
            .take_while(|&&slot| slot == 0)
            .count()
    }
    fn read_disk_run_with(
        &self,
        first: usize,
        pages: usize,
        output: &mut [u8],
        read: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
    ) -> Result<usize, Error> {
        if !(1..=READ_GROUP_PAGES).contains(&pages)
            || first
                .checked_add(pages)
                .is_none_or(|end| end > self.length.div_ceil(PAGE))
        {
            return Err(Error::Range);
        }
        let offset = first * PAGE;
        let count = (self.length - offset).min(pages * PAGE);
        let out = output.get_mut(..count).ok_or(Error::Range)?;
        self.read_pages(first, out, |out| {
            read(offset, out)?;
            Ok(out.len())
        })?;
        Ok(count)
    }
    fn read_disk_page(
        &self,
        store: &mut Stores,
        page: usize,
        output: &mut [u8; PAGE],
    ) -> Result<usize, Error> {
        let count = self.count(page);
        if count == 0 {
            return Err(Error::Range);
        }
        let node = self.node.ok_or(Error::Missing)?;
        self.read_pages(page, &mut output[..count], |out| {
            store.read_file_at(node.identifier(), page * PAGE, out)
        })?;
        Ok(count)
    }
    fn disk_range(
        &self,
        pool: &FramePool,
        store: &mut Stores,
        at: usize,
        output: &mut [u8],
    ) -> Result<(), Error> {
        let page = at / PAGE;
        let within = at % PAGE;
        assert!(within + output.len() <= self.count(page));
        if let Some(frame) = self.frame(pool, page) {
            // When the exact baseline is still resident we need only the
            // requested sectors. Never substitute the cached bytes.
            let mut expected = [0u8; PAGE];
            physical::read_cache(frame, within, &mut expected[..output.len()]);
            return deados_kernel::io::storage::read_published_range(
                &expected[..output.len()],
                output,
                |out| store.read_file_at(self.node.unwrap().identifier(), at, out),
            );
        }
        // Without an exact baseline, validate the complete published page
        // before returning even a small requested fragment. The CRC is an
        // accidental-corruption check, NOT proof that a dirty PFN is clean.
        let mut data = [0u8; PAGE];
        self.read_disk_page(store, page, &mut data)?;
        output.copy_from_slice(&data[within..within + output.len()]);
        Ok(())
    }
}
/// A one-transaction source. Stamps and the changed-page mask are private
/// until the backend has durably switched to the candidate allocation.
struct EditSource<'a, 'p, P: PatchBytes + ?Sized> {
    record: &'a Record,
    pool: &'a FramePool,
    edit: &'a RangeEdit<'p, P>,
    overlay: &'a dyn Fn(usize, &mut [u8]) -> bool,
    stamps: [u32; PAGES],
    changed: [bool; PAGES],
    disk_bytes: usize,
}
impl<P: PatchBytes + ?Sized> ReplacementSource for EditSource<'_, '_, P> {
    fn unchanged(&mut self, offset: usize) -> Option<u32> {
        if !self.record.checked || !self.edit.keeps_page(offset) {
            return None;
        }
        let index = offset / PAGE;
        let mut page = [0; PAGE];
        let page = &mut page[..self.record.count(index)];
        if (self.overlay)(index, page) {
            // A mapped page may be dirty. Only its exact baseline can show
            // that it is not.
            let mut baseline = [0; PAGE];
            let baseline = &mut baseline[..page.len()];
            physical::read_cache(self.record.frame(self.pool, index)?, 0, baseline);
            if page != baseline {
                return None;
            }
        }
        self.stamps[index] = self.record.stamps()[index];
        Some(self.stamps[index])
    }

    fn fill_window(
        &mut self,
        offset: usize,
        output: &mut [u8],
        old: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let first = offset / PAGE;
        let pages = output.len() / PAGE;
        // A run entirely on disk can use one checked read. A resident
        // baseline, mapped writer, patch or partial page needs composition.
        if (2..=READ_GROUP_PAGES).contains(&pages)
            && self.edit.unchanged_pages(offset, output.len())
            && self.record.cold_run(first, first + pages) == pages
            && !output
                .chunks_mut(PAGE)
                .enumerate()
                .any(|(i, page)| (self.overlay)(first + i, page))
        {
            self.disk_bytes += output.len();
            self.record.read_disk_run_with(first, pages, output, old)?;
            self.stamps[first..first + pages]
                .copy_from_slice(&self.record.stamps()[first..first + pages]);
            return Ok(());
        }
        for (i, page) in output.chunks_mut(PAGE).enumerate() {
            self.fill(offset + i * PAGE, page, old)?;
        }
        Ok(())
    }

    fn fill(
        &mut self,
        offset: usize,
        output: &mut [u8],
        old: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let index = offset / PAGE;
        let record = self.record;
        let disk_bytes = &mut self.disk_bytes;
        let changed = self.edit.compose(
            offset,
            output,
            |at, bytes| {
                if let Some(frame) = record.frame(self.pool, index) {
                    physical::read_cache(frame, 0, bytes);
                    Ok(())
                } else if !record.checked {
                    // Writable on-demand volumes keep no page stamps.
                    *disk_bytes += bytes.len();
                    old(at, bytes)
                } else {
                    *disk_bytes += bytes.len();
                    deados_kernel::io::storage::read_checked_page(
                        record.stamps()[index],
                        bytes,
                        |out| {
                            old(at, out)?;
                            Ok(out.len())
                        },
                    )
                }
            },
            self.overlay,
        )?;
        self.changed[index] = changed;
        self.stamps[index] = if changed {
            fs::checksum(output)
        } else {
            record.stamps()[index]
        };
        Ok(())
    }
}

// Metadata only, no donated file-content storage. Static to avoid copying
// the index through the BSP's boot stack. The one-time mount owns it.
static mut TABLE: [Record; FILES] = [const { Record::new() }; FILES];
static mut POOL: FramePool = FramePool::new();

pub(crate) struct Cache {
    records: &'static mut [Record; FILES],
    pool: &'static mut FramePool,
    next_age: u64,
}
impl Cache {
    pub(crate) unsafe fn new() -> Self {
        Self {
            records: unsafe { &mut *(&raw mut TABLE) },
            pool: unsafe { &mut *(&raw mut POOL) },
            next_age: 0,
        }
    }
    pub(crate) fn register(&mut self, node: Node<'static>, data: &[u8]) -> Result<(), Error> {
        let record = self
            .records
            .iter_mut()
            .find(|r| r.node.is_none())
            .ok_or(Error::Full)?;
        record.stamp(node, data);
        Ok(())
    }
    /// Stamp mounted data in one-page windows without a file-sized loan.
    pub(crate) fn register_from(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
        length: usize,
        read: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if length > foreign::MAX_FILE_BYTES {
            return Err(Error::Full);
        }
        let record = self
            .records
            .iter_mut()
            .find(|r| r.node.is_none())
            .ok_or(Error::Full)?;
        record.reserve(length, foreign::MAX_FILE_BYTES, memory)?;
        let mut group = [0; GROUP];
        for at in (0..length).step_by(GROUP) {
            let count = (length - at).min(GROUP);
            if let Err(error) = read(at, &mut group[..count]) {
                record.retire(memory);
                return Err(error);
            }
            for (i, page) in group[..count].chunks(PAGE).enumerate() {
                record.stamps_mut()[at / PAGE + i] = fs::checksum(page);
            }
        }
        record.length = length;
        record.node = Some(node);
        Ok(())
    }
    /// Register a file of a read-only volume. Its pages are read on demand
    /// and carry no stamps, so registration reads no file data.
    pub(crate) fn register_read_only(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
        length: usize,
    ) -> Result<(), Error> {
        if length > foreign::READ_ONLY_FILE_BYTES {
            return Err(Error::Full);
        }
        let record = self
            .records
            .iter_mut()
            .find(|r| r.node.is_none())
            .ok_or(Error::Full)?;
        record.reserve(length, foreign::READ_ONLY_FILE_BYTES, memory)?;
        record.length = length;
        record.node = Some(node);
        record.checked = false;
        Ok(())
    }
    pub(crate) fn registered(&self, node: Node<'static>) -> bool {
        self.record_index(node).is_some()
    }
    pub(crate) fn retire_lazy(&mut self, node: Node<'static>, memory: &mut PhysicalMemory<'_>) {
        if let Some(index) = self.record_index(node) {
            let record = &mut self.records[index];
            record.release_all(self.pool, memory);
            record.retire(memory);
        }
    }
    fn record_index(&self, node: Node<'static>) -> Option<usize> {
        self.records.iter().position(|r| r.matches(node))
    }
    pub(crate) fn discard_import(&mut self, memory: &mut PhysicalMemory<'_>, node: Node<'static>) {
        if let Some(r) = self.record_mut(node) {
            assert_eq!(r.resident, 0);
            r.retire(memory);
        }
    }
    fn record(&self, node: Node<'static>) -> Option<&Record> {
        self.records.iter().find(|r| r.matches(node))
    }
    fn record_mut(&mut self, node: Node<'static>) -> Option<&mut Record> {
        self.records.iter_mut().find(|r| r.matches(node))
    }
    pub(crate) fn shutdown(&mut self, memory: &mut PhysicalMemory<'_>) {
        for record in self.records.iter_mut() {
            record.release_all(self.pool, memory);
            record.retire(memory);
        }
        assert_eq!(self.pool.available, RESIDENT_SLOTS);
    }

    pub(crate) fn forget_stale(&mut self, files: &SystemVolume, memory: &mut PhysicalMemory<'_>) {
        for r in self.records.iter_mut() {
            if r.node.is_some_and(|n| files.info(n).is_err()) {
                r.release_all(self.pool, memory);
                r.retire(memory);
            }
        }
    }
    pub(crate) fn prepare(
        &mut self,
        files: &SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
    ) -> Result<(), u32> {
        let info = files
            .info(node)
            .map_err(crate::syscall::file::lookup_error)?;
        if let Some(record) = self.record(node) {
            if info.length != Some(record.length as u64) {
                return Err(0xc0000185);
            }
        } else {
            if info.length != Some(0) {
                return Err(0xc0000185);
            }
            self.forget_stale(files, memory);
            self.register(node, &[]).map_err(|_| NO_MEMORY)?;
        }
        Ok(())
    }
    /// Read through resident published pages, or validate bounded cold runs.
    /// Linked reads can succeed without a spare cache PFN.
    pub(crate) fn read(
        &mut self,
        store: &mut Stores,
        node: Node<'static>,
        linked: bool,
        offset: usize,
        output: &mut [u8],
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<(), Error> {
        if output.is_empty() {
            return Ok(());
        }
        let index = self.record_index(node).ok_or(Error::Missing)?;
        let record = &mut self.records[index];
        let pool = &mut *self.pool;
        let end = offset
            .checked_add(output.len())
            .filter(|end| *end <= record.length)
            .ok_or(Error::Range)?;
        let cold = record.frames()[offset / PAGE..end.div_ceil(PAGE)].contains(&0);
        if cold && !linked {
            return Err(Error::Corrupt);
        }
        let total_length = record.length;
        let mut fill =
            |length: usize, read: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>| {
                if length != record.length {
                    return Err(Error::Corrupt);
                }
                let mut done = 0;
                let mut group = [0; GROUP];
                while done < output.len() {
                    let at = offset + done;
                    let index = at / PAGE;
                    let within = at % PAGE;
                    let count = (PAGE - within).min(output.len() - done);
                    if let Some(frame) = record.frame(pool, index) {
                        physical::read_cache(frame, within, &mut output[done..done + count]);
                        record.touched_mut()[index] = true;
                        done += count;
                    } else {
                        let pages = record.cold_run(index, end.div_ceil(PAGE));
                        let length = match record.read_disk_run_with(index, pages, &mut group, read)
                        {
                            Ok(length) => length,
                            Err(error) => {
                                let _ = writeln!(
                                    crate::drivers::serial::Serial::emergency(),
                                    "deados: volume cold read refused id={:#x} page={index} error={error:?}",
                                    node.identifier()
                                );
                                return Err(error);
                            }
                        };
                        let count = (length - within).min(output.len() - done);
                        output[done..done + count].copy_from_slice(&group[within..within + count]);
                        // All checksums have passed before installing any
                        // page. Exhausted cache frames remain a read-only fallback.
                        for (i, page) in group[..length].chunks(PAGE).enumerate() {
                            record.install(pool, index + i, page, memory);
                        }
                        done += count;
                    }
                }
                Ok(())
            };
        if cold {
            store.with_reader(node.identifier(), &mut fill)?;
        } else {
            fill(total_length, &mut |_, _| Err(Error::Missing))?;
        }
        Ok(())
    }
    /// Loader/source paths borrow the same resolved read geometry but
    /// never allocate new cache PFNs.
    pub(crate) fn copy(
        &self,
        store: &mut Stores,
        node: Node<'static>,
        linked: bool,
        offset: usize,
        output: &mut [u8],
    ) -> Result<(), Error> {
        if output.is_empty() {
            return Ok(());
        }
        let record = self.record(node).ok_or(Error::Missing)?;
        let end = offset
            .checked_add(output.len())
            .filter(|end| *end <= record.length)
            .ok_or(Error::Range)?;
        let cold = record.frames()[offset / PAGE..end.div_ceil(PAGE)].contains(&0);
        if cold && !linked {
            return Err(Error::Corrupt);
        }
        let mut fill =
            |length: usize, read: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>| {
                if length != record.length {
                    return Err(Error::Corrupt);
                }
                let mut done = 0;
                let mut group = [0; GROUP];
                while done < output.len() {
                    let at = offset + done;
                    let index = at / PAGE;
                    let within = at % PAGE;
                    let count = (PAGE - within).min(output.len() - done);
                    if let Some(frame) = record.frame(self.pool, index) {
                        physical::read_cache(frame, within, &mut output[done..done + count]);
                        done += count;
                    } else {
                        let pages = record.cold_run(index, end.div_ceil(PAGE));
                        let length = record.read_disk_run_with(index, pages, &mut group, read)?;
                        let count = (length - within).min(output.len() - done);
                        output[done..done + count].copy_from_slice(&group[within..within + count]);
                        done += count;
                    }
                }
                Ok(())
            };
        if cold {
            store.with_reader(node.identifier(), &mut fill)
        } else {
            fill(record.length, &mut |_, _| Err(Error::Missing))
        }
    }
    pub(crate) fn direct_read(
        &self,
        store: &mut Stores,
        node: Node<'static>,
        offset: usize,
        output: &mut [u8],
    ) -> Result<(), Error> {
        if output.is_empty() {
            return Ok(());
        }
        let r = self.record(node).ok_or(Error::Missing)?;
        if offset
            .checked_add(output.len())
            .is_none_or(|end| end > r.length)
            || (offset % PAGE) + output.len() > PAGE
        {
            return Err(Error::Range);
        }
        r.disk_range(self.pool, store, offset, output)
    }
    /// Direct backing read: never replace a storage failure with a cached
    /// page. Validate the complete group, including exact resident baselines.
    pub(crate) fn direct_read_run(
        &self,
        store: &mut Stores,
        node: Node<'static>,
        offset: usize,
        output: &mut [u8],
    ) -> Result<(), Error> {
        let record = self.record(node).ok_or(Error::Missing)?;
        let pages = output.len().div_ceil(PAGE);
        if offset % PAGE != 0
            || !(1..=READ_GROUP_PAGES).contains(&pages)
            || offset
                .checked_add(output.len())
                .is_none_or(|end| end > record.length)
            || output.len() != record.length.saturating_sub(offset).min(pages * PAGE)
        {
            return Err(Error::Range);
        }
        store.with_reader(node.identifier(), |length, read| {
            if length != record.length {
                return Err(Error::Corrupt);
            }
            record.read_disk_run_with(offset / PAGE, pages, output, read)?;
            let mut expected = [0; PAGE];
            for (i, page) in output.chunks(PAGE).enumerate() {
                if let Some(frame) = record.frame(self.pool, offset / PAGE + i) {
                    physical::read_cache(frame, 0, &mut expected[..page.len()]);
                    if &expected[..page.len()] != page {
                        return Err(Error::Corrupt);
                    }
                }
            }
            Ok(())
        })
    }
    pub(crate) fn cache_baseline(
        &mut self,
        node: Node<'static>,
        index: usize,
        prefix: &[u8],
        memory: &mut PhysicalMemory<'_>,
    ) {
        let Some(at) = self.record_index(node) else {
            return;
        };
        let r = &mut self.records[at];
        assert_eq!(prefix.len(), r.count(index));
        if r.frames()[index] == 0 {
            let _ = r.install(self.pool, index, prefix, memory);
        } else {
            r.touched_mut()[index] = true;
        }
    }
    /// Exact comparison only. If a baseline is absent, an automatic sweep
    /// cannot prove cleanliness; explicit flush/trim may read the disk.
    pub(crate) fn equals(&self, node: Node<'static>, page: usize, bytes: &[u8]) -> Option<bool> {
        let r = self.record(node)?;
        let frame = r.frame(self.pool, page)?;
        if r.count(page) != bytes.len() {
            return Some(false);
        }
        let mut expected = [0u8; PAGE];
        physical::read_cache(frame, 0, &mut expected[..bytes.len()]);
        Some(&expected[..bytes.len()] == bytes)
    }
    /// Count mandatory cache slots for a pending pin before taking any
    /// frame. The caller excludes this identity from demand reclamation.
    pub(crate) fn pin_need(&self, node: Node<'static>, size: usize) -> Result<usize, u32> {
        let record = self.record(node);
        let pages = size.max(record.map_or(0, |r| r.length)).div_ceil(PAGE);
        if pages > PAGES || pages > RESIDENT_SLOTS {
            return Err(NO_MEMORY);
        }
        Ok(record.map_or(pages, |r| {
            pages
                - r.frames()
                    .iter()
                    .take(pages)
                    .filter(|&&slot| slot != 0)
                    .count()
        }))
    }
    /// A removed file has no reload source. Retain all old bytes before
    /// unlinking a live description, or reserve extra pages before an
    /// unlinked write. Failure rolls back only newly allocated PFNs.
    pub(crate) fn pin(
        &mut self,
        store: &mut Stores,
        files: &SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
        size: usize,
    ) -> Result<(), u32> {
        self.prepare(files, memory, node)?;
        let linked = files
            .info(node)
            .map_err(crate::syscall::file::lookup_error)?
            .linked;
        let index = self.record_index(node).unwrap();
        let rec = &mut self.records[index];
        let pool = &mut *self.pool;
        let pages = size.max(rec.length).div_ceil(PAGE);
        if pages > PAGES || pages > RESIDENT_SLOTS {
            return Err(NO_MEMORY);
        }
        let mut added = [false; PAGES];
        let mut page = [0; PAGE];
        let old_pages = rec.length.div_ceil(PAGE);
        let cold = rec.frames()[..old_pages].contains(&0);
        if cold && !linked {
            return Err(0xc0000185);
        }
        rec.reserve(size, foreign::MAX_FILE_BYTES, memory)
            .map_err(|_| NO_MEMORY)?;
        let length = rec.length;
        let mut fill =
            |actual: usize, read: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>| {
                if actual != length {
                    return Err(Error::Corrupt);
                }
                for i in 0..pages {
                    if rec.frames()[i] != 0 {
                        continue;
                    }
                    let count = rec.count(i);
                    if count != 0 {
                        rec.read_disk_page_with(i, &mut page, read)?;
                    }
                    if !rec.install(pool, i, &page[..count], memory) {
                        return Err(Error::Full);
                    }
                    added[i] = true;
                }
                Ok(())
            };
        let result = if cold {
            store.with_reader(node.identifier(), &mut fill)
        } else {
            fill(length, &mut |_, _| Err(Error::Missing))
        }
        .map_err(|error| {
            if error == Error::Full {
                NO_MEMORY
            } else {
                crate::syscall::file::storage_error(error)
            }
        });
        if result.is_err() {
            for (i, fresh) in added.into_iter().enumerate() {
                if fresh {
                    rec.remove(pool, i, memory);
                }
            }
            rec.trim(memory);
        }
        result
    }
    /// Stream the replacement without materializing unchanged bytes in the
    /// cache. Preserve the old record and baseline PFNs until commit succeeds.
    pub(crate) fn commit_range(
        &mut self,
        store: &mut Stores,
        files: &SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        node: Node<'static>,
        size: usize,
        basic: Basic,
        offset: usize,
        patch: &(impl PatchBytes + ?Sized),
        overlay: &dyn Fn(usize, &mut [u8]) -> bool,
    ) -> Result<(), u32> {
        use crate::syscall::file::{lookup_error, storage_error};
        let info = files.info(node).map_err(lookup_error)?;
        let old = info.length.ok_or(0xc000000du32)? as usize;
        if size > files.capacity(node).map_err(lookup_error)? || size > foreign::MAX_FILE_BYTES {
            return Err(0xc000007fu32);
        }
        let edit = RangeEdit::new(old, size, offset, patch).map_err(storage_error)?;
        self.prepare(files, memory, node)?;
        if !info.linked {
            self.pin(store, files, memory, node, size)?;
        }
        let index = self.record_index(node).expect("prepared cache record");
        let record = &mut self.records[index];
        let pool = &mut *self.pool;
        record
            .reserve(size, foreign::MAX_FILE_BYTES, memory)
            .map_err(|_| NO_MEMORY)?;
        let (stamps, changed) = {
            let mut source = EditSource {
                record,
                pool,
                edit: &edit,
                overlay,
                stamps: [0; PAGES],
                changed: [false; PAGES],
                disk_bytes: 0,
            };
            if info.linked {
                if let Err(error) = store.replace_from(node.identifier(), size, basic, &mut source)
                {
                    let _ = writeln!(
                        crate::drivers::serial::Serial::emergency(),
                        "deados: range publication refused id={:#x} attempted_old_bytes={} error={error:?}",
                        node.identifier(),
                        source.disk_bytes
                    );
                    record.trim(memory);
                    return Err(storage_error(error));
                }
            } else {
                // All source and destination pages were pinned above. A
                // detached description has no on-disk reload path.
                let mut page = [0; PAGE];
                for at in (0..size).step_by(PAGE) {
                    let count = (size - at).min(PAGE);
                    source
                        .fill(at, &mut page[..count], &mut |_, _| Err(Error::Missing))
                        .expect("pinned orphan source");
                }
            }
            (source.stamps, source.changed)
        };
        // The commit is irrevocable. Refresh changed resident baselines from
        // their still-retained old bytes, dirty aliases and captured patch.
        // Cold pages requiring an old disk fragment stay cold; the new CRC
        // and new extent suffice to reload them. No fallible I/O follows.
        let mut page = [0; PAGE];
        for at in (0..size).step_by(PAGE) {
            let index = at / PAGE;
            if !changed[index] {
                continue;
            }
            let count = (size - at).min(PAGE);
            let mut overlaid = false;
            let result = edit.compose(
                at,
                &mut page[..count],
                |_, out| {
                    let frame = record.frame(pool, index).ok_or(Error::Missing)?;
                    physical::read_cache(frame, 0, out);
                    Ok(())
                },
                |index, bytes| {
                    overlaid = overlay(index, bytes);
                    overlaid
                },
            );
            if result.is_err() {
                assert!(
                    info.linked && record.frames()[index] == 0,
                    "resident publication source"
                );
                continue;
            }
            if let Some(frame) = record.frame(pool, index) {
                physical::write_cache(frame, 0, &page[..count]);
                record.touched_mut()[index] = true;
            } else {
                assert!(info.linked, "unlinked publication reserved PFNs");
                // Pure zero-extension pages have no consumer yet. Keep
                // their published stamps but do not warm them in RAM.
                if overlaid || at.max(offset) < (at + count).min(offset + patch.len()) {
                    record.install(pool, index, &page[..count], memory);
                }
            }
        }
        for i in size.div_ceil(PAGE)..record.frames().len() {
            record.remove(pool, i, memory);
        }
        record.length = size;
        let pages = size.div_ceil(PAGE);
        record.stamps_mut()[..pages].copy_from_slice(&stamps[..pages]);
        record.trim(memory);
        // A real UART moves about 11 KiB/s, so only refusals are logged.
        Ok(())
    }
    /// Idle nodes retire immediately. Open linked files get a clock sweep;
    /// live mapped baselines and orphan bytes are excluded from eviction.
    /// This path performs no disk I/O.
    pub(crate) fn reclaim(
        &mut self,
        files: &SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        now: u64,
        protected: impl Fn(Node<'static>, usize) -> bool,
    ) {
        let age = now >= self.next_age;
        if age {
            self.next_age = now.saturating_add(500);
        }
        let pressure = memory.statistics().free_pages < 256 || memory.commit_available() < 256;
        let mut idle = 0;
        let mut active = 0;
        for r in self.records.iter_mut() {
            let Some(node) = r.node else {
                continue;
            };
            let Ok(info) = files.info(node) else {
                idle += r.release_all(self.pool, memory);
                r.retire(memory);
                continue;
            };
            if r.resident == 0 || !info.linked {
                continue;
            }
            if info.descriptions == 0 && info.images == 0 && info.sections == 0 {
                idle += r.release_all(self.pool, memory);
            } else if age || pressure {
                for i in 0..r.frames().len() {
                    if active >= 128 {
                        break;
                    }
                    if r.frames()[i] == 0 || protected(node, i) {
                        continue;
                    }
                    if !core::mem::replace(&mut r.touched_mut()[i], false) || pressure {
                        active += usize::from(r.remove(self.pool, i, memory));
                    }
                }
            }
        }
        if (idle != 0 || active != 0) && crate::init::trace_vm() {
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: volume cache reclaimed pages={} idle={idle} open={active}",
                idle + active
            );
        }
    }

    /// A mandatory ordinary allocation cannot wait for the clock sweep.
    /// Releasing a published cache frame supplies both ordinary RAM and a
    /// cache slot. Never discard unlinked data or an exact mapped baseline;
    /// neither page-table edits nor device I/O are needed on this path.
    pub(crate) fn reclaim_demand(
        &mut self,
        files: &SystemVolume,
        memory: &mut PhysicalMemory<'_>,
        ordinary: usize,
        slots: usize,
        excluded: Option<Node<'static>>,
        protected: impl Fn(Node<'static>, usize) -> bool,
    ) -> usize {
        let slot_deficit = slots.saturating_sub(self.pool.available);
        let need = ordinary
            .saturating_sub(memory.commit_available())
            .max(slot_deficit);
        if need == 0 {
            return 0;
        }
        let mut reclaimed = [0usize; 3];
        let mut remaining = need;
        // Prefer idle/stale identities, then cold open pages, and only
        // then bypass the second chance for still-needed capacity.
        for (pass, count) in reclaimed.iter_mut().enumerate() {
            for r in self.records.iter_mut() {
                let Some(node) = r.node else { continue };
                if r.resident == 0 || excluded.is_some_and(|n| n.same_file(node)) {
                    continue;
                }
                let info = files.info(node).ok();
                if info.as_ref().is_some_and(|i| !i.linked) {
                    continue;
                }
                let idle = info
                    .as_ref()
                    .is_none_or(|i| i.descriptions == 0 && i.images == 0 && i.sections == 0);
                if (pass == 0) != idle {
                    continue;
                }
                for index in 0..r.frames().len() {
                    if remaining == 0 {
                        break;
                    }
                    if r.frames()[index] == 0
                        || (pass == 1 && r.touched_mut()[index])
                        || protected(node, index)
                    {
                        continue;
                    }
                    assert!(r.remove(self.pool, index, memory));
                    *count += 1;
                    remaining -= 1;
                }
                if info.is_none() && r.resident == 0 {
                    r.retire(memory);
                }
                if remaining == 0 {
                    break;
                }
            }
            if remaining == 0 {
                break;
            }
        }
        let pages = need - remaining;
        if pages != 0 {
            let [idle, cold, hot] = reclaimed;
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: volume cache demand reclaimed={pages} idle={idle} cold={cold} hot={hot} requested={need} remaining={remaining} ordinary={}",
                memory.commit_available()
            );
        }
        pages
    }
}
