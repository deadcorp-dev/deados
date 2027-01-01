//! Sector transport contract; filesystem code owns names and transactions.
pub const SECTOR: usize = 512;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Absent,
    Unsupported,
    Range,
    Timeout,
    Device,
    Corrupt,
    Full,
    Missing,
    Duplicate,
    Poisoned,
}
pub trait Block {
    fn sectors(&self) -> u64;
    /// Absolute media LBA of this logical range. Filesystem addresses remain
    /// volume-relative; this only validates media-relative boot metadata.
    fn media_offset(&self) -> u64 {
        0
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error>;
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error>;
    /// Exact contiguous sector transfer. Transports may combine requests;
    /// the default preserves compatibility with single-sector devices.
    fn read_sectors(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
        check_sectors(self.sectors(), sector, output.len())?;
        for (i, bytes) in output.chunks_exact_mut(SECTOR).enumerate() {
            self.read(sector + i as u64, bytes.try_into().unwrap())?;
        }
        Ok(())
    }
    /// A failed transfer may have written part of the range. Publication and flush
    /// ordering remain the responsibility of the caller.
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        check_sectors(self.sectors(), sector, input.len())?;
        for (i, bytes) in input.chunks_exact(SECTOR).enumerate() {
            self.write(sector + i as u64, bytes.try_into().unwrap())?;
        }
        Ok(())
    }
    /// Preferred number of logical pages to group before submitting
    /// adjacent candidate sectors and reading retained file data.
    fn replacement_pages(&self) -> usize {
        1
    }
    /// Admit a write into a bounded transport-owned staging area. The
    /// transport must copy the input before returning; completion and
    /// durability are guaranteed only by a subsequent successful flush.
    /// The fallback completes the write synchronously.
    fn stage_write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        self.write_sectors(sector, input)
    }
    /// Complete all staged writes without a durability barrier. A source
    /// reader must distinguish a candidate write failure from an old-data
    /// read failure; neither may be silently treated as the other.
    fn complete_staged_writes(&mut self) -> Result<(), Error> {
        Ok(())
    }
    /// Discard any unsubmitted writes. All submitted requests must already
    /// have been drained or the device stopped. Previously completed writes
    /// remain on the device; the caller owns publication/rollback.
    fn abort_staged_writes(&mut self) {}
    fn flush(&mut self) -> Result<(), Error>;
}

/// Validate the complete range before submitting the first request.
pub fn check_sectors(capacity: u64, sector: u64, bytes: usize) -> Result<(), Error> {
    if bytes % SECTOR != 0
        || sector
            .checked_add((bytes / SECTOR) as u64)
            .is_none_or(|end| end > capacity)
    {
        Err(Error::Range)
    } else {
        Ok(())
    }
}

/// The transaction asks for one ordered logical page at a time. The
/// source may read the still-published old extent, but cannot publish
/// metadata or access the newly allocated extent through that reader.
pub const STREAM_PAGE: usize = 4096;
pub trait ReplacementSource {
    /// The CRC-32 of the page at `offset`, if the replacement keeps its
    /// published length and bytes. A volume that already has such a page in
    /// the new extent need not read or write it. None is always safe.
    fn unchanged(&mut self, _offset: usize) -> Option<u32> {
        None
    }

    /// Compose adjacent pages in the existing staging window. Sources that
    /// can validate an unchanged run may read it in one request.
    fn fill_window(
        &mut self,
        offset: usize,
        output: &mut [u8],
        old: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        for (i, page) in output.chunks_mut(STREAM_PAGE).enumerate() {
            self.fill(offset + i * STREAM_PAGE, page, old)?;
        }
        Ok(())
    }

    fn fill(
        &mut self,
        offset: usize,
        output: &mut [u8],
        old: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error>;
}
impl ReplacementSource for &[u8] {
    fn fill(
        &mut self,
        offset: usize,
        output: &mut [u8],
        _: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let end = offset.checked_add(output.len()).ok_or(Error::Range)?;
        output.copy_from_slice(self.get(offset..end).ok_or(Error::Range)?);
        Ok(())
    }
}

/// A captured write or resize. Source bytes are independent of the file's
/// committed cache and any mapped aliases. New gaps are initialized to zero.
pub trait PatchBytes {
    fn len(&self) -> usize;
    fn copy_at(&self, offset: usize, output: &mut [u8]) -> Result<(), Error>;
}
impl PatchBytes for [u8] {
    fn len(&self) -> usize {
        <[u8]>::len(self)
    }
    fn copy_at(&self, offset: usize, output: &mut [u8]) -> Result<(), Error> {
        let end = offset.checked_add(output.len()).ok_or(Error::Range)?;
        output.copy_from_slice(self.get(offset..end).ok_or(Error::Range)?);
        Ok(())
    }
}
impl<const N: usize> PatchBytes for [u8; N] {
    fn len(&self) -> usize {
        N
    }
    fn copy_at(&self, offset: usize, output: &mut [u8]) -> Result<(), Error> {
        self.as_slice().copy_at(offset, output)
    }
}
pub struct RangeEdit<'a, P: PatchBytes + ?Sized = [u8]> {
    old: usize,
    new: usize,
    offset: usize,
    patch: &'a P,
}
impl<'a, P: PatchBytes + ?Sized> RangeEdit<'a, P> {
    pub fn new(old: usize, new: usize, offset: usize, patch: &'a P) -> Result<Self, Error> {
        if offset.checked_add(patch.len()).is_none_or(|end| end > new) {
            return Err(Error::Range);
        }
        Ok(Self {
            old,
            new,
            offset,
            patch,
        })
    }
    /// Only complete old pages outside the patch can reuse their stamps.
    pub fn unchanged_pages(&self, at: usize, bytes: usize) -> bool {
        at % STREAM_PAGE == 0
            && bytes % STREAM_PAGE == 0
            && at.checked_add(bytes).is_some_and(|end| {
                end <= self.old.min(self.new)
                    && (self.patch.len() == 0
                        || end <= self.offset
                        || at >= self.offset + self.patch.len())
            })
    }
    /// Whether the page at `at` keeps its length and lies outside the patch.
    /// This includes a partial last page.
    pub fn keeps_page(&self, at: usize) -> bool {
        let count = |length: usize| length.saturating_sub(at).min(STREAM_PAGE);
        at % STREAM_PAGE == 0
            && count(self.new) != 0
            && count(self.old) == count(self.new)
            && (self.patch.len() == 0
                || at + count(self.new) <= self.offset
                || at >= self.offset + self.patch.len())
    }
    /// Return whether this page was edited (or resized). Read the old
    /// *complete* logical page when a retained fragment needs validation.
    /// Fully overwritten old bytes never require a storage read.
    pub fn compose(
        &self,
        at: usize,
        output: &mut [u8],
        old: impl FnOnce(usize, &mut [u8]) -> Result<(), Error>,
        overlay: impl FnOnce(usize, &mut [u8]) -> bool,
    ) -> Result<bool, Error> {
        if at % STREAM_PAGE != 0
            || output.is_empty()
            || output.len() != self.new.saturating_sub(at).min(STREAM_PAGE)
        {
            return Err(Error::Range);
        }
        let count = output.len();
        let old_count = self.old.saturating_sub(at).min(STREAM_PAGE);
        let retained = old_count.min(count);
        let end = at + count;
        let patch_end = self.offset + self.patch.len();
        let left = at.max(self.offset);
        let right = end.min(patch_end);
        let intersects = left < right;
        let covered = retained == 0 || (self.offset <= at && patch_end >= at + retained);
        output.fill(0);
        let mut overlaid = false;
        if !covered {
            overlaid = overlay(at / STREAM_PAGE, &mut output[..retained]);
            if !overlaid {
                if retained == old_count {
                    old(at, &mut output[..retained])?;
                } else {
                    let mut page = [0; STREAM_PAGE];
                    old(at, &mut page[..old_count])?;
                    output[..retained].copy_from_slice(&page[..retained]);
                }
            }
        }
        if intersects {
            self.patch
                .copy_at(left - self.offset, &mut output[left - at..right - at])?;
        }
        Ok(intersects || overlaid || old_count != count)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamError {
    /// Source admission/read failed; no allocation metadata has changed.
    Source(Error),
    /// Candidate storage write/flush failed; the mount owner decides its
    /// recovery policy.
    Device(Error),
}

/// Compose one logical page at a time. For transports that benefit from
/// larger requests, stage contiguous runs across page boundaries. No
/// partial group escapes on a source error.
/// The destination mapping must address disjoint, unallocated sectors.
/// All allocation/namespace publication remains the caller's transaction.
/// Zero-pad the final sector and any unused tail of the allocated clusters.
pub fn stream_replacement<D: Block>(
    device: &mut D,
    length: usize,
    sectors: usize,
    mut read_old: impl FnMut(&mut D, usize, &mut [u8]) -> Result<(), Error>,
    mut destination: impl FnMut(usize) -> Result<u64, Error>,
    source: &mut impl ReplacementSource,
    mut observe: impl FnMut(&[u8]),
) -> Result<(), StreamError> {
    if sectors
        .checked_mul(SECTOR)
        .is_none_or(|bytes| bytes < length)
    {
        return Err(StreamError::Source(Error::Range));
    }
    const MAX_PAGES: usize = 8;
    let per_group = device.replacement_pages().clamp(1, MAX_PAGES) * (STREAM_PAGE / SECTOR);
    let mut group = [0; MAX_PAGES * STREAM_PAGE];
    for first in (0..sectors).step_by(per_group) {
        let count = (sectors - first).min(per_group);
        let window = &mut group[..count * SECTOR];
        let at = first * SECTOR;
        let logical = length.saturating_sub(at).min(window.len());
        window[logical..].fill(0);
        if logical != 0 {
            let mut write_error = None;
            let result = source.fill_window(at, &mut window[..logical], &mut |offset, output| {
                // The transport may otherwise complete pending writes as
                // part of a read. Attribute that failure to the candidate,
                // not to the independently published old extent.
                if let Err(error) = device.complete_staged_writes() {
                    write_error = Some(error);
                    return Err(error);
                }
                read_old(device, offset, output)
            });
            if let Some(error) = write_error {
                device.abort_staged_writes();
                return Err(StreamError::Device(error));
            }
            if let Err(error) = result {
                // Retire any already staged candidate writes before the
                // owner can cleanly abort and continue using the old file.
                if first != 0 {
                    if let Err(error) = device.flush() {
                        device.abort_staged_writes();
                        return Err(StreamError::Device(error));
                    }
                }
                return Err(StreamError::Source(error));
            }
            for page in window[..logical].chunks(STREAM_PAGE) {
                observe(page);
            }
        }
        let mut lbas = [0; MAX_PAGES * STREAM_PAGE / SECTOR];
        let result = (|| {
            for (index, lba) in lbas[..count].iter_mut().enumerate() {
                *lba = destination(first + index)?;
            }
            let mut start = 0;
            while start < count {
                let mut end = start + 1;
                while end < count && lbas[end - 1].checked_add(1) == Some(lbas[end]) {
                    end += 1;
                }
                device.stage_write_sectors(lbas[start], &window[start * SECTOR..end * SECTOR])?;
                start = end;
            }
            Ok(())
        })();
        if let Err(error) = result {
            device.abort_staged_writes();
            return Err(StreamError::Device(error));
        }
    }
    device.flush().map_err(|error| {
        device.abort_staged_writes();
        StreamError::Device(error)
    })
}

/// Exact old extent reader used only before its allocation is retired.
pub fn read_old_extent(
    device: &mut impl Block,
    base: u64,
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
    if output.is_empty() {
        return Ok(());
    }
    read_bytes(
        device,
        base.checked_add(offset as u64).ok_or(Error::Range)?,
        output,
    )
}

/// Append cluster `index` of a chain to runs of physically contiguous
/// clusters. Runs are pairs of the logical cluster count at the run's end
/// and its first cluster; `used` counts runs. Unsupported when full.
pub fn push_run(
    runs: &mut [u32],
    used: &mut usize,
    index: usize,
    cluster: u32,
) -> Result<(), Error> {
    let end = u32::try_from(index + 1).map_err(|_| Error::Unsupported)?;
    if let Some(r) = used.checked_sub(1) {
        let (last, first) = (runs[2 * r], runs[2 * r + 1]);
        if last + 1 == end && first.checked_add(last - prior_end(runs, r)) == Some(cluster) {
            runs[2 * r] = end;
            return Ok(());
        }
    }
    let pair = runs
        .get_mut(2 * *used..2 * *used + 2)
        .ok_or(Error::Unsupported)?;
    pair.copy_from_slice(&[end, cluster]);
    *used += 1;
    Ok(())
}

fn prior_end(runs: &[u32], run: usize) -> u32 {
    if run == 0 { 0 } else { runs[2 * run - 2] }
}

/// Read `output.len()` bytes at `offset` of a chain stored by `push_run`.
/// `lba` maps and checks a cluster; each piece of a run is one read.
pub fn read_runs(
    device: &mut impl Block,
    runs: &[u32],
    cluster_bytes: usize,
    lba: impl Fn(u32) -> Result<u64, Error>,
    offset: usize,
    output: &mut [u8],
) -> Result<(), Error> {
    let total = runs.len().checked_sub(2).map_or(0, |i| runs[i] as usize);
    if offset
        .checked_add(output.len())
        .is_none_or(|end| end > total * cluster_bytes)
    {
        return Err(Error::Range);
    }
    let mut done = 0;
    while done < output.len() {
        let position = offset + done;
        let (cluster, within) = (position / cluster_bytes, position % cluster_bytes);
        // The first run whose end lies past the cluster.
        let (mut run, mut high) = (0, runs.len() / 2);
        while run < high {
            let middle = (run + high) / 2;
            if runs[2 * middle] as usize <= cluster {
                run = middle + 1;
            } else {
                high = middle;
            }
        }
        let first = runs[2 * run + 1] + (cluster - prior_end(runs, run) as usize) as u32;
        let available = (runs[2 * run] as usize - cluster) * cluster_bytes - within;
        let chunk = available.min(output.len() - done);
        // The piece's last cluster must lie on the volume as well.
        lba(first + ((within + chunk - 1) / cluster_bytes) as u32)?;
        let at = lba(first)? * SECTOR as u64 + within as u64;
        read_bytes(device, at, &mut output[done..done + chunk])?;
        done += chunk;
    }
    Ok(())
}

/// Read an exact byte range from the transport, including unaligned first
/// and final sectors. Filesystem owners must first admit the file extent.
/// A failed transport read never reports a successful short transfer.
pub fn read_bytes(device: &mut impl Block, offset: u64, output: &mut [u8]) -> Result<(), Error> {
    if offset
        .checked_add(output.len() as u64)
        .is_none_or(|end| end > device.sectors().saturating_mul(SECTOR as u64))
    {
        return Err(Error::Range);
    }
    let mut done = 0;
    let mut sector = [0; SECTOR];
    while done < output.len() {
        let position = offset + done as u64;
        let within = (position % SECTOR as u64) as usize;
        let remaining = output.len() - done;
        if within == 0 && remaining >= SECTOR {
            let count = remaining / SECTOR * SECTOR;
            device.read_sectors(position / SECTOR as u64, &mut output[done..done + count])?;
            done += count;
            continue;
        }
        let count = (SECTOR - within).min(output.len() - done);
        device.read(position / SECTOR as u64, &mut sector)?;
        output[done..done + count].copy_from_slice(&sector[within..within + count]);
        done += count;
    }
    Ok(())
}

/// A persistent section read must agree with the last successful file
/// publication. Never fill missing or corrupt bytes from that snapshot:
/// it is an integrity check, not the page-in source.
pub fn read_published_range(
    expected: &[u8],
    output: &mut [u8],
    fetch: impl FnOnce(&mut [u8]) -> Result<usize, Error>,
) -> Result<(), Error> {
    if expected.len() != output.len() {
        return Err(Error::Range);
    }
    if fetch(output)? != expected.len() || output != expected {
        return Err(Error::Corrupt);
    }
    Ok(())
}

/// Check a complete logical page (including a short final page) when its
/// exact byte baseline has been reclaimed. CRC checks accidental storage
/// corruption; it must never substitute for an exact dirty-page comparison.
pub fn read_checked_page(
    checksum: u32,
    output: &mut [u8],
    fetch: impl FnOnce(&mut [u8]) -> Result<usize, Error>,
) -> Result<(), Error> {
    if output.is_empty() || output.len() > 4096 {
        return Err(Error::Range);
    }
    if fetch(output)? != output.len() || super::fs::checksum(output) != checksum {
        return Err(Error::Corrupt);
    }
    Ok(())
}

/// Validate a bounded group of complete logical file pages, including the
/// actual short final page. All stamps must match before callers publish
/// any candidate bytes. The caller separately validates file identity.
pub const READ_GROUP_PAGES: usize = 8;
pub fn read_checked_pages(
    checksums: &[u32],
    output: &mut [u8],
    fetch: impl FnOnce(&mut [u8]) -> Result<usize, Error>,
) -> Result<(), Error> {
    if output.is_empty()
        || checksums.len() != output.len().div_ceil(STREAM_PAGE)
        || checksums.len() > READ_GROUP_PAGES
    {
        return Err(Error::Range);
    }
    if fetch(output)? != output.len()
        || output
            .chunks(STREAM_PAGE)
            .zip(checksums)
            .any(|(page, &stamp)| super::fs::checksum(page) != stamp)
    {
        return Err(Error::Corrupt);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod test_source {
    use super::*;
    /// The production range composer with a counted old reader and an
    /// optional late refusal. No full-file buffer is available to it.
    pub(crate) struct Patch<'a> {
        edit: RangeEdit<'a>,
        pub fail_at: Option<usize>,
        pub reads: usize,
        pub calls: usize,
    }
    impl<'a> Patch<'a> {
        pub fn new(old: usize, new: usize, offset: usize, bytes: &'a [u8]) -> Self {
            Self {
                edit: RangeEdit::new(old, new, offset, bytes).unwrap(),
                fail_at: None,
                reads: 0,
                calls: 0,
            }
        }
    }
    impl ReplacementSource for Patch<'_> {
        fn fill(
            &mut self,
            at: usize,
            output: &mut [u8],
            old: &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
        ) -> Result<(), Error> {
            self.calls += 1;
            if self.fail_at == Some(at) {
                return Err(Error::Device);
            }
            let reads = &mut self.reads;
            self.edit.compose(
                at,
                output,
                |offset, bytes| {
                    *reads += bytes.len();
                    old(offset, bytes)
                },
                |_, _| false,
            )?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct StagedDisk {
        data: [u8; 32 * SECTOR],
        pending: [u8; 32 * SECTOR],
        mask: u32,
        calls: [(u64, usize); 4],
        count: usize,
        flushes: usize,
        aborted: bool,
        fail_completion: bool,
        group_pages: usize,
    }
    impl StagedDisk {
        fn new() -> Self {
            Self {
                data: [0xa5; 32 * SECTOR],
                pending: [0; 32 * SECTOR],
                mask: 0,
                calls: [(0, 0); 4],
                count: 0,
                flushes: 0,
                aborted: false,
                fail_completion: false,
                group_pages: 1,
            }
        }
    }
    impl Block for StagedDisk {
        fn replacement_pages(&self) -> usize {
            self.group_pages
        }
        fn sectors(&self) -> u64 {
            32
        }
        fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            assert_eq!(
                self.mask, 0,
                "source read must retire candidate writes first"
            );
            let at = n as usize * SECTOR;
            out.copy_from_slice(&self.data[at..at + SECTOR]);
            Ok(())
        }
        fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
            panic!("candidate writes must use staging")
        }
        fn stage_write_sectors(&mut self, n: u64, bytes: &[u8]) -> Result<(), Error> {
            check_sectors(self.sectors(), n, bytes.len())?;
            self.calls[self.count] = (n, bytes.len());
            self.count += 1;
            let at = n as usize * SECTOR;
            self.pending[at..at + bytes.len()].copy_from_slice(bytes);
            for sector in n..n + (bytes.len() / SECTOR) as u64 {
                self.mask |= 1 << sector;
            }
            Ok(())
        }
        fn complete_staged_writes(&mut self) -> Result<(), Error> {
            if self.fail_completion {
                return Err(Error::Device);
            }
            for sector in 0..32 {
                if self.mask & (1 << sector) != 0 {
                    let at = sector * SECTOR;
                    self.data[at..at + SECTOR].copy_from_slice(&self.pending[at..at + SECTOR]);
                }
            }
            self.mask = 0;
            Ok(())
        }
        fn abort_staged_writes(&mut self) {
            self.aborted = true;
            self.mask = 0;
        }
        fn flush(&mut self) -> Result<(), Error> {
            self.flushes += 1;
            self.complete_staged_writes()
        }
    }
    #[test]
    fn only_whole_untouched_pages_of_equal_length_are_kept() {
        const P: usize = STREAM_PAGE;
        let kept = |old, new, offset, bytes: usize| {
            let patch = &[1; P][..bytes];
            let edit = RangeEdit::new(old, new, offset, patch).unwrap();
            [0, P, 2 * P, 3 * P].map(|at| edit.keeps_page(at))
        };
        // No patch: a partial last page keeps its length too.
        assert_eq!(kept(2 * P + 5, 2 * P + 5, 0, 0), [true, true, true, false]);
        // A patch touches each page that it overlaps, and only those.
        assert_eq!(kept(3 * P, 3 * P, P, P), [true, false, true, false]);
        assert_eq!(kept(3 * P, 3 * P, P - 1, 2), [false, false, true, false]);
        assert_eq!(kept(3 * P, 3 * P, 2 * P, 1), [true, true, false, false]);
        // Growth and truncation change the page that holds the old or new end.
        assert_eq!(kept(P + 5, 3 * P, 3 * P, 0), [true, false, false, false]);
        assert_eq!(kept(3 * P, P + 5, 0, 0), [true, false, false, false]);
        assert_eq!(kept(P, 2 * P, 2 * P, 0), [true, false, false, false]);
        let edit = RangeEdit::<[u8]>::new(P, P, 0, &[]).unwrap();
        assert!(!edit.keeps_page(1));
    }

    #[test]
    fn replacement_stages_contiguous_runs_and_zero_pads_the_allocated_tail() {
        let mut disk = StagedDisk::new();
        let data = [0x62; 2 * STREAM_PAGE + 17];
        let lbas: [u64; 17] = [
            2, 3, 4, 9, 10, 11, 12, 13, 20, 21, 22, 23, 24, 25, 26, 27, 31,
        ];
        let mut observed = 0;
        stream_replacement(
            &mut disk,
            data.len(),
            lbas.len(),
            |_, _, _| panic!("full overwrite must not read old data"),
            |i| Ok(lbas[i]),
            &mut &data[..],
            |page| observed += page.len(),
        )
        .unwrap();
        assert_eq!(disk.calls, [(2, 1536), (9, 2560), (20, 4096), (31, 512)]);
        assert_eq!(observed, data.len());
        assert_eq!(disk.flushes, 1);
        assert_eq!(disk.mask, 0);
        for (sector, bytes) in disk.data.chunks_exact(SECTOR).enumerate() {
            match lbas.iter().position(|&n| n == sector as u64) {
                Some(16) => {
                    assert_eq!(&bytes[..17], &[0x62; 17]);
                    assert!(bytes[17..].iter().all(|&b| b == 0));
                }
                Some(_) => assert!(bytes.iter().all(|&b| b == 0x62)),
                None => assert!(bytes.iter().all(|&b| b == 0xa5)),
            }
        }
    }
    #[test]
    fn unchanged_runs_exclude_patch_edges_and_resized_pages() {
        let n = STREAM_PAGE;
        let edit = RangeEdit::new(8 * n, 7 * n + 4, 3 * n - 1, b"ab").unwrap();
        assert!(edit.unchanged_pages(0, 2 * n));
        assert!(edit.unchanged_pages(4 * n, 3 * n));
        assert!(!edit.unchanged_pages(0, 3 * n));
        assert!(!edit.unchanged_pages(3 * n, 2 * n));
        assert!(!edit.unchanged_pages(4 * n, 4 * n));
        assert!(!edit.unchanged_pages(1, n));
        assert!(!edit.unchanged_pages(0, n - 1));
        assert!(!edit.unchanged_pages(n, usize::MAX - n + 1));
        let grow = RangeEdit::new(2 * n - 1, 3 * n, 0, &[]).unwrap();
        assert!(!grow.unchanged_pages(0, 2 * n));
        assert!(grow.unchanged_pages(0, n));
    }

    #[test]
    fn grouped_replacement_combines_pages_and_splits_at_fragment_and_tail() {
        let mut disk = StagedDisk::new();
        disk.group_pages = 2;
        let mut data = [0x62; 2 * STREAM_PAGE + 17];
        data[STREAM_PAGE..].fill(0x71);
        let mut observed = 0;
        stream_replacement(
            &mut disk,
            data.len(),
            18,
            |_, _, _| unreachable!(),
            |i| Ok(if i < 13 { 2 + i as u64 } else { 6 + i as u64 }),
            &mut &data[..],
            |bytes| {
                assert_eq!(bytes.len(), (data.len() - observed).min(STREAM_PAGE));
                observed += bytes.len();
            },
        )
        .unwrap();
        assert_eq!(observed, data.len());
        assert_eq!(disk.count, 3);
        assert_eq!(
            &disk.calls[..3],
            &[(2, 13 * SECTOR), (19, 3 * SECTOR), (22, 2 * SECTOR)]
        );
        assert_eq!(&disk.data[2 * SECTOR..15 * SECTOR], &data[..13 * SECTOR]);
        assert!(
            disk.data[15 * SECTOR..19 * SECTOR]
                .iter()
                .all(|&b| b == 0xa5)
        );
        assert_eq!(
            &disk.data[19 * SECTOR..22 * SECTOR + 17],
            &data[13 * SECTOR..]
        );
        assert!(
            disk.data[22 * SECTOR + 17..24 * SECTOR]
                .iter()
                .all(|&b| b == 0)
        );
        assert_eq!(disk.flushes, 1);
    }

    #[test]
    fn grouped_replacement_discards_incomplete_group_on_source_failure() {
        for (fail_at, submitted) in [(STREAM_PAGE, 0), (2 * STREAM_PAGE, 1)] {
            let mut disk = StagedDisk::new();
            disk.group_pages = 2;
            let bytes = [0x77; 3 * STREAM_PAGE];
            let mut source = test_source::Patch::new(0, bytes.len(), 0, &bytes);
            source.fail_at = Some(fail_at);
            let result = stream_replacement(
                &mut disk,
                bytes.len(),
                24,
                |_, _, _| unreachable!(),
                |i| Ok(i as u64),
                &mut source,
                |_| {},
            );
            assert_eq!(result, Err(StreamError::Source(Error::Device)));
            assert_eq!(disk.count, submitted);
            assert_eq!(disk.flushes, submitted);
            assert_eq!(disk.mask, 0);
            assert!(
                disk.data[submitted * 2 * STREAM_PAGE..]
                    .iter()
                    .all(|&b| b == 0xa5)
            );
        }
    }

    #[test]
    fn replacement_distinguishes_failed_queued_writes_from_source_refusal() {
        let patch = [0x62; STREAM_PAGE];
        // Second page must read the old extent. A write completion error
        // at that boundary must poison the mutation, not cleanly refuse it.
        for fail in [false, true] {
            let mut disk = StagedDisk::new();
            disk.fail_completion = fail;
            let mut source = test_source::Patch::new(2 * STREAM_PAGE, 2 * STREAM_PAGE, 0, &patch);
            let result = stream_replacement(
                &mut disk,
                2 * STREAM_PAGE,
                16,
                |device, offset, out| {
                    assert_eq!(offset, STREAM_PAGE);
                    device.read_sectors(0, out)
                },
                |i| Ok(16 + i as u64),
                &mut source,
                |_| {},
            );
            if fail {
                assert_eq!(result, Err(StreamError::Device(Error::Device)));
                assert!(disk.aborted);
                assert_eq!(source.reads, STREAM_PAGE);
                assert_eq!(disk.count, 1);
            } else {
                assert_eq!(result, Ok(()));
                assert_eq!(disk.count, 2);
                assert_eq!(&disk.data[16 * SECTOR..24 * SECTOR], &patch);
                assert!(disk.data[24 * SECTOR..].iter().all(|&b| b == 0xa5));
            }
            assert_eq!(disk.mask, 0);
        }
        for fail in [false, true] {
            let mut disk = StagedDisk::new();
            disk.fail_completion = fail;
            let mut source = test_source::Patch::new(2 * STREAM_PAGE, 2 * STREAM_PAGE, 0, &patch);
            source.fail_at = Some(STREAM_PAGE);
            let result = stream_replacement(
                &mut disk,
                2 * STREAM_PAGE,
                16,
                |_, _, _| unreachable!(),
                |i| Ok(16 + i as u64),
                &mut source,
                |_| {},
            );
            assert_eq!(
                result,
                Err(if fail {
                    StreamError::Device(Error::Device)
                } else {
                    StreamError::Source(Error::Device)
                })
            );
            assert_eq!(disk.mask, 0);
            assert_eq!(disk.aborted, fail);
            assert_eq!(disk.flushes, 1);
        }
    }
    #[test]
    fn range_composition_preserves_fragments_and_skips_fully_overwritten_pages() {
        let old = [0x35; STREAM_PAGE];
        let patch = [0x72; STREAM_PAGE];
        let mut output = [0; STREAM_PAGE];
        let edit = RangeEdit::new(STREAM_PAGE, STREAM_PAGE, 0, &patch).unwrap();
        assert_eq!(
            edit.compose(
                0,
                &mut output,
                |_, _| panic!("overwritten"),
                |_, _| panic!("overwritten")
            ),
            Ok(true)
        );
        assert_eq!(output, patch);

        let edit = RangeEdit::new(7, 13, 10, b"xyz").unwrap();
        let mut short = [0; 13];
        assert_eq!(
            edit.compose(
                0,
                &mut short,
                |at, out| {
                    assert_eq!((at, out.len()), (0, 7));
                    out.copy_from_slice(&old[..7]);
                    Ok(())
                },
                |_, _| false
            ),
            Ok(true)
        );
        assert_eq!(&short, b"5555555\0\0\0xyz");
        let edit = RangeEdit::new(STREAM_PAGE, 3, 0, &[]).unwrap();
        let mut tail = [0; 3];
        assert_eq!(
            edit.compose(
                0,
                &mut tail,
                |at, out| {
                    assert_eq!((at, out.len()), (0, STREAM_PAGE));
                    out.copy_from_slice(&old);
                    Ok(())
                },
                |_, _| false
            ),
            Ok(true)
        );
        assert_eq!(tail, [0x35; 3]);
        let edit = RangeEdit::new(7, 7, 2, b"xx").unwrap();
        let mut mapped = [0; 7];
        assert_eq!(
            edit.compose(
                0,
                &mut mapped,
                |_, _| panic!("resident overlay"),
                |i, out| {
                    assert_eq!(i, 0);
                    out.fill(0x41);
                    true
                }
            ),
            Ok(true)
        );
        assert_eq!(&mapped, b"AAxxAAA");
        assert!(RangeEdit::new(0, 4, usize::MAX, b"x").is_err());
    }
    #[test]
    fn segmented_patch_crosses_both_source_and_destination_page_boundaries() {
        struct Segmented;
        impl PatchBytes for Segmented {
            fn len(&self) -> usize {
                STREAM_PAGE + 7
            }
            fn copy_at(&self, offset: usize, output: &mut [u8]) -> Result<(), Error> {
                assert!(offset + output.len() <= self.len());
                for (i, byte) in output.iter_mut().enumerate() {
                    *byte = ((offset + i) % 251) as u8;
                }
                Ok(())
            }
        }
        let offset = STREAM_PAGE - 3;
        let end = offset + Segmented.len();
        let edit = RangeEdit::new(STREAM_PAGE, end, offset, &Segmented).unwrap();
        let mut page = [0; STREAM_PAGE];
        for at in (0..end).step_by(STREAM_PAGE) {
            let count = (end - at).min(STREAM_PAGE);
            edit.compose(
                at,
                &mut page[..count],
                |_, bytes| {
                    bytes.fill(0xa5);
                    Ok(())
                },
                |_, _| false,
            )
            .unwrap();
            for i in 0..count {
                let n = at + i;
                assert_eq!(
                    page[i],
                    if n < offset {
                        0xa5
                    } else {
                        ((n - offset) % 251) as u8
                    }
                );
            }
        }
    }
    #[test]
    fn cold_page_crc_checks_full_and_partial_publications() {
        let expected = [0x51, 0xd3, 0xe1];
        let crc = super::super::fs::checksum(&expected);
        let mut page = [0; 3];
        assert_eq!(
            read_checked_page(crc, &mut page, |out| {
                out.copy_from_slice(&expected);
                Ok(3)
            }),
            Ok(())
        );
        assert_eq!(
            read_checked_page(crc, &mut page, |out| {
                out.copy_from_slice(&[0x51, 0xd2, 0xe1]);
                Ok(3)
            }),
            Err(Error::Corrupt)
        );
        assert_eq!(
            read_checked_page(crc, &mut page, |_| Ok(2)),
            Err(Error::Corrupt)
        );
        assert_eq!(
            read_checked_page(crc, &mut page, |_| Err(Error::Device)),
            Err(Error::Device)
        );
    }
    #[test]
    fn grouped_file_checks_every_page_and_short_tail_before_success() {
        let expected = [0x6a; 2 * STREAM_PAGE + 17];
        let stamps = [
            super::super::fs::checksum(&expected[..STREAM_PAGE]),
            super::super::fs::checksum(&expected[STREAM_PAGE..2 * STREAM_PAGE]),
            super::super::fs::checksum(&expected[2 * STREAM_PAGE..]),
        ];
        let mut out = [0; 2 * STREAM_PAGE + 17];
        assert_eq!(
            read_checked_pages(&stamps, &mut out, |out| {
                out.copy_from_slice(&expected);
                Ok(out.len())
            }),
            Ok(())
        );
        assert_eq!(
            read_checked_pages(&stamps, &mut out, |out| {
                out.copy_from_slice(&expected);
                out[STREAM_PAGE + 100] ^= 1;
                Ok(out.len())
            }),
            Err(Error::Corrupt)
        );
        assert_eq!(
            read_checked_pages(&stamps, &mut out, |out| {
                out.copy_from_slice(&expected);
                out[2 * STREAM_PAGE + 16] ^= 1;
                Ok(out.len())
            }),
            Err(Error::Corrupt)
        );
        assert_eq!(
            read_checked_pages(&stamps, &mut out, |out| Ok(out.len() - 1)),
            Err(Error::Corrupt)
        );
        assert_eq!(
            read_checked_pages(&stamps, &mut out, |_| Err(Error::Device)),
            Err(Error::Device)
        );
        assert_eq!(
            read_checked_pages(&stamps[..2], &mut out, |_| panic!(
                "invalid group must not read"
            )),
            Err(Error::Range)
        );
    }
    #[test]
    fn byte_reader_uses_bulk_middle_and_exact_unaligned_edges() {
        struct Bulk {
            calls: [(u64, usize); 3],
            count: usize,
        }
        impl Block for Bulk {
            fn sectors(&self) -> u64 {
                32
            }
            fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
                self.read_sectors(n, out)
            }
            fn read_sectors(&mut self, n: u64, out: &mut [u8]) -> Result<(), Error> {
                check_sectors(self.sectors(), n, out.len())?;
                self.calls[self.count] = (n, out.len());
                self.count += 1;
                for (i, b) in out.iter_mut().enumerate() {
                    *b = ((n as usize * SECTOR + i) % 251) as u8;
                }
                Ok(())
            }
            fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
                unreachable!()
            }
            fn flush(&mut self) -> Result<(), Error> {
                unreachable!()
            }
        }
        let mut disk = Bulk {
            calls: [(0, 0); 3],
            count: 0,
        };
        let mut out = [0; 9 * SECTOR];
        read_bytes(&mut disk, 17, &mut out).unwrap();
        assert_eq!(disk.calls, [(0, SECTOR), (1, 8 * SECTOR), (9, SECTOR)]);
        assert!(
            out.iter()
                .enumerate()
                .all(|(i, &b)| b == ((17 + i) % 251) as u8)
        );
    }
    struct Disk {
        reads: [u64; 4],
        count: usize,
        fail: Option<u64>,
    }
    impl Block for Disk {
        fn sectors(&self) -> u64 {
            4
        }
        fn read(&mut self, sector: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            if self.fail == Some(sector) {
                return Err(Error::Device);
            }
            self.reads[self.count] = sector;
            self.count += 1;
            for (i, byte) in out.iter_mut().enumerate() {
                *byte = ((sector * SECTOR as u64 + i as u64) % 251) as u8;
            }
            Ok(())
        }
        fn write(&mut self, _: u64, _: &[u8; SECTOR]) -> Result<(), Error> {
            unreachable!()
        }
        fn flush(&mut self) -> Result<(), Error> {
            unreachable!()
        }
    }
    #[test]
    fn exact_byte_ranges_read_only_intersecting_sectors_and_propagate_errors() {
        let mut disk = Disk {
            reads: [0; 4],
            count: 0,
            fail: None,
        };
        let mut out = [0u8; 519];
        read_bytes(&mut disk, 700, &mut out).unwrap();
        assert_eq!(disk.count, 2);
        assert_eq!(&disk.reads[..2], &[1, 2]);
        assert!(
            out.iter()
                .enumerate()
                .all(|(i, &b)| b == ((700 + i) % 251) as u8)
        );
        assert_eq!(read_bytes(&mut disk, u64::MAX, &mut out), Err(Error::Range));
        assert_eq!(read_bytes(&mut disk, 2048, &mut []), Ok(()));
        assert_eq!(disk.count, 2);
        disk.fail = Some(2);
        assert_eq!(read_bytes(&mut disk, 1000, &mut out), Err(Error::Device));
    }
    #[test]
    fn multi_sector_fallback_validates_the_entire_range_before_transfer() {
        let mut disk = Disk {
            reads: [0; 4],
            count: 0,
            fail: None,
        };
        let mut out = [0x55; 2 * SECTOR];
        assert_eq!(disk.read_sectors(3, &mut out), Err(Error::Range));
        assert_eq!(disk.read_sectors(u64::MAX, &mut out), Err(Error::Range));
        assert_eq!(
            disk.read_sectors(0, &mut out[..SECTOR + 1]),
            Err(Error::Range)
        );
        assert_eq!(disk.read_sectors(4, &mut []), Ok(()));
        assert_eq!(disk.count, 0);
        assert_eq!(out, [0x55; 2 * SECTOR]);
        disk.read_sectors(2, &mut out).unwrap();
        assert_eq!(&disk.reads[..disk.count], &[2, 3]);
        assert!(
            out.iter()
                .enumerate()
                .all(|(i, &b)| b == ((2 * SECTOR + i) % 251) as u8)
        );
        disk.fail = Some(3);
        assert_eq!(disk.read_sectors(2, &mut out), Err(Error::Device));
        // This fixture's write method panics; invalid writes must never reach it.
        assert_eq!(disk.write_sectors(3, &out), Err(Error::Range));
        assert_eq!(disk.write_sectors(0, &out[..SECTOR + 1]), Err(Error::Range));
    }
    #[test]
    fn published_read_rejects_short_stale_or_failed_io_without_cache_fallback() {
        let expected = [1, 2, 3];
        let mut out = [0; 3];
        assert_eq!(
            read_published_range(&expected, &mut out, |out| {
                out.copy_from_slice(&[1, 2, 3]);
                Ok(3)
            }),
            Ok(())
        );
        assert_eq!(
            read_published_range(&expected, &mut out, |out| {
                out.copy_from_slice(&[1, 2, 9]);
                Ok(3)
            }),
            Err(Error::Corrupt)
        );
        assert_eq!(out, [1, 2, 9]);
        assert_eq!(
            read_published_range(&expected, &mut out, |_| Ok(2)),
            Err(Error::Corrupt)
        );
        assert_eq!(
            read_published_range(&expected, &mut out, |_| Err(Error::Device)),
            Err(Error::Device)
        );
        assert_eq!(out, [1, 2, 9]);
    }
}
