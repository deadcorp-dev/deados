//! Native Rust NTFS owner. The initial profile is deliberately small:
//! clean NTFS 3.1 whole-device test volumes, 4 KiB clusters, 1 KiB FILE
//! records, a single root index leaf, and ordinary ASCII root files.
//! No journal replay, attribute lists, hard links or named data streams.
//!
//! A mutation sets $Volume's dirty flag and flushes before changing
//! allocation or index ownership. An uncertain result poisons the mount;
//! it never clears the dirty flag merely to make a failed write look clean.
mod format;
mod journal;
mod readonly;
mod security;
use super::{
    Basic,
    foreign::{Entry, FILES, Format, ID_BASE, Layout, Name},
    storage::{
        Block, Error, ReplacementSource, SECTOR, StreamError, read_old_extent, stream_replacement,
    },
};
use format::*;
pub use readonly::{NtfsReadStorage, ReadOnlyNtfs};

const MAX_RECORDS: u32 = 4096;
const MAX_READ_RECORDS: u32 = 262_144;
const MAX_STREAM_RUNS: usize = 64;
const MAX_SECURITY_IDS: usize = 32;
const MAX_READ_SECURITY_IDS: usize = 1024;
const FIRST_USER_RECORD: u32 = 24;
const RESIDENT_LIMIT: usize = 192;

fn bit(bitmap: &[u8], n: u32) -> bool {
    bitmap[n as usize / 8] & (1 << (n % 8)) != 0
}
fn set(bitmap: &mut [u8], n: u32, value: bool) {
    let mask = 1 << (n % 8);
    if value {
        bitmap[n as usize / 8] |= mask;
    } else {
        bitmap[n as usize / 8] &= !mask;
    }
}
fn read_extent<D: Block>(device: &mut D, extent: Extent) -> Result<[u8; CLUSTER], Error> {
    if extent.clusters != 1 {
        return Err(Error::Unsupported);
    }
    let mut result = [0; CLUSTER];
    read_at(device, extent.offset(), &mut result)?;
    Ok(result)
}
// The writable owner keeps one physical extent. The read-only owner
// resolves record numbers through a validated logical MFT run map.
trait RecordAddress {
    fn record_offset(self, number: u32) -> Result<u64, Error>;
}
impl RecordAddress for Extent {
    fn record_offset(self, number: u32) -> Result<u64, Error> {
        let offset = u64::from(number) * RECORD as u64;
        if offset + RECORD as u64 > self.bytes() {
            return Err(Error::Corrupt);
        }
        Ok(self.offset() + offset)
    }
}

#[derive(Clone, Copy)]
struct RunMap {
    runs: [Extent; MAX_STREAM_RUNS],
    count: usize,
    size: u64,
}
impl RunMap {
    fn from_extent(extent: Extent) -> Self {
        let mut runs = [Extent {
            lcn: 0,
            clusters: 0,
        }; MAX_STREAM_RUNS];
        runs[0] = extent;
        Self {
            runs,
            count: 1,
            size: extent.bytes(),
        }
    }

    fn admit(attr: Attr<'_>, clusters: u32) -> Result<Self, Error> {
        if !attr.nonresident
            || attr.flags() != 0
            || w(attr.bytes, 34) != 0
            || attr.initialized() != attr.size()
            || attr.size() == 0
        {
            return Err(Error::Unsupported);
        }
        let mut map = Self {
            runs: [Extent {
                lcn: 0,
                clusters: 0,
            }; MAX_STREAM_RUNS],
            count: 0,
            size: attr.size(),
        };
        let mut allocated = 0u64;
        for run in attr.runs(clusters)? {
            let extent = run?.ok_or(Error::Unsupported)?;
            if map.runs[..map.count]
                .iter()
                .any(|r| r.lcn < extent.end() && extent.lcn < r.end())
            {
                return Err(Error::Corrupt);
            }
            *map.runs.get_mut(map.count).ok_or(Error::Unsupported)? = extent;
            map.count += 1;
            allocated = allocated
                .checked_add(extent.bytes())
                .ok_or(Error::Corrupt)?;
        }
        if map.count == 0 || allocated != q(attr.bytes, 40) || map.size > allocated {
            return Err(Error::Corrupt);
        }
        Ok(map)
    }

    fn first(&self) -> Extent {
        self.runs[0]
    }

    fn single(&self) -> Result<Extent, Error> {
        if self.count == 1 {
            Ok(self.first())
        } else {
            Err(Error::Unsupported)
        }
    }
}
impl RunMap {
    // A FILE record or INDX block is a fixed aligned slice of one run.
    // Refuse a partial range rather than reading across a physical gap.
    fn physical_offset(&self, mut offset: u64, length: usize) -> Result<u64, Error> {
        if offset
            .checked_add(length as u64)
            .is_none_or(|end| end > self.size)
            || length == 0
        {
            return Err(Error::Corrupt);
        }
        for run in &self.runs[..self.count] {
            if offset < run.bytes() {
                if length as u64 > run.bytes() - offset {
                    return Err(Error::Corrupt);
                }
                return Ok(run.offset() + offset);
            }
            offset -= run.bytes();
        }
        Err(Error::Corrupt)
    }
}
impl RecordAddress for &RunMap {
    fn record_offset(self, number: u32) -> Result<u64, Error> {
        self.physical_offset(u64::from(number) * RECORD as u64, RECORD)
    }
}
fn raw_record<D: Block>(
    device: &mut D,
    mft: impl RecordAddress,
    number: u32,
) -> Result<[u8; RECORD], Error> {
    let mut result = [0; RECORD];
    read_at(device, mft.record_offset(number)?, &mut result)?;
    Ok(result)
}
fn read_record<D: Block>(
    device: &mut D,
    mft: impl RecordAddress,
    number: u32,
) -> Result<[u8; RECORD], Error> {
    let mut record = raw_record(device, mft, number)?;
    decode(&mut record, b"FILE")?;
    if d(&record, 44) != number {
        return Err(Error::Corrupt);
    }
    Ok(record)
}
fn write_record<D: Block>(
    device: &mut D,
    mft: Extent,
    mirror: Extent,
    number: u32,
    record: &mut [u8; RECORD],
) -> Result<(), Error> {
    if u64::from(number) * RECORD as u64 + RECORD as u64 > mft.bytes() {
        return Err(Error::Corrupt);
    }
    let bytes = protect(record)?;
    write_at(
        device,
        mft.offset() + u64::from(number) * RECORD as u64,
        &bytes,
    )?;
    if number < 4 {
        write_at(
            device,
            mirror.offset() + u64::from(number) * RECORD as u64,
            &bytes,
        )?;
    }
    Ok(())
}
fn reference(number: u32, record: &[u8; RECORD]) -> u64 {
    (u64::from(w(record, 16)) << 48) | u64::from(number)
}
fn update_number(record: &[u8; RECORD]) -> u16 {
    w(record, w(record, 4) as usize)
}

#[derive(Clone, Copy)]
struct File {
    entry: Entry,
    reference: u64,
    security: u32,
    extent: Option<Extent>,
}
impl File {
    fn number(self) -> u32 {
        (self.reference & REF_MASK) as u32
    }
    fn allocation(self) -> u64 {
        self.extent
            .map_or(align8(self.entry.length) as u64, Extent::bytes)
    }
    fn key(self, parent: u64) -> ([u8; FILENAME_MAX], usize) {
        filename(
            self.entry.name,
            parent,
            self.entry.basic,
            self.allocation(),
            self.entry.length as u64,
        )
    }
}
struct State {
    cluster_count: u32,
    mft: Extent,
    records: u32,
    mirror: Extent,
    mft_record: [u8; RECORD],
    mft_bitmap_location: Extent,
    mft_bitmap_bytes: usize,
    mft_bitmap: [u8; CLUSTER],
    bitmap_location: Extent,
    bitmap: [u8; CLUSTER],
    root_reference: u64,
    root_location: Extent,
    index: [u8; INDEX],
    default_security: u32,
    files: [Option<File>; FILES],
}
pub struct NtfsVolume<D> {
    device: D,
    pub layout: Layout,
    letter: u16,
    state: State,
    sequence: u64,
    poisoned: bool,
}

fn security_ids(
    device: &mut impl Block,
    secure: &[u8; RECORD],
    clusters: u32,
) -> Result<[u32; MAX_SECURITY_IDS], Error> {
    let sds = find(secure, DATA, "$SDS")?;
    if !sds.nonresident || sds.initialized() != sds.size() || sds.size() > 2 * 1024 * 1024 {
        return Err(Error::Unsupported);
    }
    let mut ids = [0; MAX_SECURITY_IDS];
    let mut count = 0;
    let mut at = 0u64;
    // This profile uses the first 256 KiB primary SDS segment and its
    // duplicate, rather than adding security descriptors or index entries.
    while at + 20 <= sds.size().min(0x40000) {
        let mut header = [0; 20];
        sds.read(device, clusters, at, &mut header)?;
        let length = u64::from(d(&header, 16));
        if length == 0 {
            break;
        }
        let id = d(&header, 4);
        if id < 0x100
            || ids.contains(&id)
            || length < 40
            || q(&header, 8) != at
            || at + length > 0x40000
            || at + 0x40000 + length > sds.size()
            || count == ids.len()
        {
            return Err(Error::Corrupt);
        }
        let mut other = [0; 20];
        sds.read(device, clusters, at + 0x40000, &mut other)?;
        if header != other {
            return Err(Error::Corrupt);
        }
        let mut descriptor = [0; 20];
        sds.read(device, clusters, at + 20, &mut descriptor)?;
        if descriptor[0] != 1
            || w(&descriptor, 2) & 0x8000 == 0
            || (4..20)
                .step_by(4)
                .any(|i| u64::from(d(&descriptor, i)) >= length - 20)
        {
            return Err(Error::Corrupt);
        }
        ids[count] = id;
        count += 1;
        at = (at + length + 15) & !15;
    }
    if count == 0 {
        return Err(Error::Corrupt);
    }
    Ok(ids)
}
fn validate_log(
    device: &mut impl Block,
    mft: &RunMap,
    clusters: u32,
    read_only: bool,
) -> Result<journal::JournalState, Error> {
    let logfile = read_record(device, mft, 2)?;
    let data = find(&logfile, DATA, "")?;
    readonly::plain_stream(data, clusters)?;
    if data.initialized() != data.size() {
        return Err(Error::Unsupported);
    }
    journal::validate(data.size(), read_only, |offset, buffer| {
        data.read(device, clusters, offset, buffer)
    })
}
fn check_index_root(data: &[u8]) -> Result<(), Error> {
    if data.len() < 32
        || d(data, 0) != FILE_NAME
        || d(data, 4) != 1
        || d(data, 8) != INDEX as u32
        || data[12] != 1
        || data[28] != 1
    {
        return Err(Error::Unsupported);
    }
    let entry = 16usize
        .checked_add(d(data, 16) as usize)
        .ok_or(Error::Corrupt)?;
    let end = 16usize
        .checked_add(d(data, 20) as usize)
        .ok_or(Error::Corrupt)?;
    // Exactly one child pointer in the resident root; the leaf has no
    // descendants. Never flatten a real multi-level directory B-tree.
    if entry < 32
        || entry + 24 != end
        || end > data.len()
        || w(data, entry + 8) != 24
        || w(data, entry + 10) != 0
        || w(data, entry + 12) != 3
        || q(data, entry + 16) != 0
    {
        return Err(Error::Unsupported);
    }
    Ok(())
}
fn parse_file(
    record: &[u8; RECORD],
    reference: u64,
    key: &[u8],
    parent: u64,
    clusters: u32,
    security_ids: &[u32],
    id: u64,
) -> Result<File, Error> {
    if w(record, 22) != 1 || w(record, 18) != 1 || reference >> 48 != u64::from(w(record, 16)) {
        return Err(Error::Unsupported);
    }
    let mut count = 0;
    let mut si = None;
    let mut fname = None;
    let mut stream = None;
    for attr in attributes(record)? {
        let attr = attr?;
        count += 1;
        if !attr.named("") || attr.flags() != 0 {
            return Err(Error::Unsupported);
        }
        match attr.kind {
            STANDARD if si.is_none() => si = Some(attr.resident()?),
            FILE_NAME if fname.is_none() => fname = Some(attr.resident()?),
            DATA if stream.is_none() => stream = Some(attr),
            _ => return Err(Error::Unsupported),
        }
    }
    if count != 3 {
        return Err(Error::Unsupported);
    }
    let si = si.ok_or(Error::Corrupt)?;
    let mut basic = basic_from_si(si)?;
    // The writer regenerates STANDARD_INFORMATION from the supported fields.
    // Do not admit records whose versioning, owner/quota or journal metadata
    // it cannot preserve.
    if si[36..52].iter().chain(&si[56..72]).any(|&b| b != 0) {
        return Err(Error::Unsupported);
    }
    if basic.attributes & !0xa0 != 0 {
        return Err(Error::Unsupported);
    }
    basic.attributes = 32;
    let security = d(si, 52);
    if security == 0 || !security_ids.contains(&security) {
        return Err(Error::Unsupported);
    }
    let fname = fname.ok_or(Error::Corrupt)?;
    let name = name_from_key(fname)?;
    if q(fname, 0) != parent
        || q(key, 0) != parent
        || key_cmp(fname, key)? != core::cmp::Ordering::Equal
        || !matches!(fname[65], 0 | 1 | 3)
        || fname[65] != key[65]
    {
        return Err(Error::Corrupt);
    }
    let data = stream.ok_or(Error::Corrupt)?;
    let length = usize::try_from(data.size()).map_err(|_| Error::Unsupported)?;
    if length > super::foreign::CAPACITY || data.initialized() != data.size() {
        return Err(Error::Unsupported);
    }
    let extent = if data.nonresident {
        Some(data.extent(clusters)?)
    } else {
        None
    };
    let file = File {
        entry: Entry {
            links: 1,
            name,
            id,
            length,
            basic,
        },
        reference,
        security,
        extent,
    };
    // FILE_NAME and its parent index key contain cached metadata, which
    // another NTFS implementation may leave stale after updating $DATA.
    // Identity and namespace were checked above; actual sizes/allocation
    // come exclusively from the validated unnamed data stream. The next
    // mutation regenerates both cached copies from that stream.
    Ok(file)
}

struct Metadata {
    cluster_count: u32,
    mft: RunMap,
    records: u32,
    mirror: Extent,
    mft_record: [u8; RECORD],
    mft_allocation: Option<(Extent, usize, [u8; CLUSTER])>,
    allocation: Option<(Extent, [u8; CLUSTER])>,
    ids: [u32; MAX_SECURITY_IDS],
    read_id_count: usize,
}

struct ReadAdmission<'a> {
    claims: &'a mut [u8],
    mft_bitmap: &'a mut [u8],
    security_ids: &'a mut [u32],
}
// The same checked boot geometry sizes the temporary read-only loan and
// admits the volume. The writable profile retains its fixed bitmap.
fn geometry(
    device: &mut impl Block,
    layout: Layout,
    read_only: bool,
) -> Result<(u32, u32, u32), Error> {
    if layout.format != Format::Ntfs || layout.sectors < 64 || layout.sectors >= device.sectors() {
        return Err(Error::Unsupported);
    }
    let mut boot = [0; SECTOR];
    let mut backup = [0; SECTOR];
    device.read(0, &mut boot)?;
    device.read(layout.sectors, &mut backup)?;
    let count = u32::try_from(layout.sectors / (CLUSTER / SECTOR) as u64)
        .map_err(|_| Error::Unsupported)?;
    if &boot[3..11] != b"NTFS    "
        || w(&boot, 11) != 512
        || boot[13] != 8
        || boot[64] as i8 != -10
        || boot[68] != 1
        || q(&boot, 40) != layout.sectors
        || count == 0
        || (count as usize).div_ceil(8)
            > if read_only {
                super::foreign::MAX_VALIDATION_BITMAP
            } else {
                CLUSTER
            }
        || backup[510..] != [0x55, 0xaa]
        || boot[3..84] != backup[3..84]
    {
        return Err(Error::Unsupported);
    }
    let mft_lcn = u32::try_from(q(&boot, 48)).map_err(|_| Error::Corrupt)?;
    let mirror_lcn = u32::try_from(q(&boot, 56)).map_err(|_| Error::Corrupt)?;
    if mft_lcn >= count || mirror_lcn >= count {
        return Err(Error::Corrupt);
    }
    Ok((count, mft_lcn, mirror_lcn))
}

fn claim_extent(claimed: &mut [u8], extent: Extent) -> Result<(), Error> {
    let start = extent.lcn as usize;
    let end = extent.end() as usize;
    // One mask per covered byte, so a large extent doesn't require
    // touching each cluster individually.
    for byte in start / 8..end.div_ceil(8) {
        let lo = start.saturating_sub(byte * 8).min(8);
        let hi = (end - byte * 8).min(8);
        let mask = (((1u16 << hi) - 1) ^ ((1u16 << lo) - 1)) as u8;
        let slot = claimed.get_mut(byte).ok_or(Error::Corrupt)?;
        if *slot & mask != 0 {
            return Err(Error::Corrupt);
        }
        *slot |= mask;
    }
    Ok(())
}

fn verify_allocation(
    device: &mut impl Block,
    count: u32,
    bitmap: Attr<'_>,
    claimed: &mut [u8],
) -> Result<(), Error> {
    let mut buffer = [0; CLUSTER];
    for (i, chunk) in claimed.chunks_mut(CLUSTER).enumerate() {
        bitmap.read(
            device,
            count,
            (i * CLUSTER) as u64,
            &mut buffer[..chunk.len()],
        )?;
        if chunk
            .iter()
            .zip(&buffer)
            .any(|(&wanted, &actual)| wanted & !actual != 0)
        {
            return Err(Error::Corrupt);
        }
        // The temporary claims are no longer needed after comparison.
        // Return the actual bitmap, including allocated but unclaimed bits.
        chunk.copy_from_slice(&buffer[..chunk.len()]);
    }
    Ok(())
}

// The meaning of 0x0080 is unresolved: this is an observed read-only profile,
// not a general interpretation of NTFS volume flags.
fn admit_volume_flags(
    flags: u16,
    read_only: bool,
    state: journal::JournalState,
) -> Result<(), Error> {
    if flags == 0 || read_only && flags == 0x0080 && state == journal::JournalState::Clean {
        Ok(())
    } else {
        Err(Error::Unsupported)
    }
}

fn admit_metadata(
    device: &mut impl Block,
    layout: Layout,
    read: Option<ReadAdmission<'_>>,
) -> Result<(Metadata, [u16; 32]), Error> {
    let read_only = read.is_some();
    let (read_claims, read_bitmap, read_ids) = match read {
        Some(read) => (
            Some(read.claims),
            Some(read.mft_bitmap),
            Some(read.security_ids),
        ),
        None => (None, None, None),
    };
    let (count, mft_lcn, mirror_lcn) = geometry(device, layout, read_only)?;

    let provisional = Extent {
        lcn: mft_lcn,
        clusters: 1,
    };
    let mft_record = read_record(device, provisional, 0)?;
    let mft_data = find(&mft_record, DATA, "")?;
    let mft = if read_only {
        RunMap::admit(mft_data, count)?
    } else {
        RunMap::from_extent(mft_data.extent(count)?)
    };
    let records = u32::try_from(mft_data.size() / RECORD as u64).map_err(|_| Error::Unsupported)?;
    if mft.first().lcn != mft_lcn
        || mft_data.size() % RECORD as u64 != 0
        || records < FIRST_USER_RECORD
        || records
            > if read_only {
                MAX_READ_RECORDS
            } else {
                MAX_RECORDS
            }
    {
        return Err(Error::Unsupported);
    }

    let mft_bitmap_attr = find(&mft_record, BITMAP, "")?;
    let mft_bitmap_bytes = usize::try_from(mft_bitmap_attr.size()).map_err(|_| Error::Corrupt)?;
    let mut write_bitmap = [0; CLUSTER];
    let mft_bitmap = read_bitmap.unwrap_or(&mut write_bitmap);
    if mft_bitmap_bytes == 0
        || mft_bitmap_bytes > mft_bitmap.len()
        || mft_bitmap_bytes * 8 < records as usize
    {
        return Err(Error::Unsupported);
    }
    let mft_bitmap_location = if read_only {
        readonly::plain_stream(mft_bitmap_attr, count)?;
        if mft_bitmap_attr.initialized() != mft_bitmap_attr.size() {
            return Err(Error::Unsupported);
        }
        mft_bitmap.fill(0);
        mft_bitmap_attr.read(device, count, 0, &mut mft_bitmap[..mft_bitmap_bytes])?;
        None
    } else {
        let location = mft_bitmap_attr.extent(count)?;
        mft_bitmap.copy_from_slice(&read_extent(device, location)?);
        Some(location)
    };
    for n in records..(mft_bitmap_bytes * 8) as u32 {
        if bit(mft_bitmap, n) {
            return Err(Error::Corrupt);
        }
    }
    for n in 0..16 {
        if !bit(mft_bitmap, n) {
            return Err(Error::Corrupt);
        }
    }

    let mirror_record = read_record(device, &mft, 1)?;
    let mirror = find(&mirror_record, DATA, "")?.extent(count)?;
    if mirror.lcn != mirror_lcn || mirror.clusters != 1 {
        return Err(Error::Unsupported);
    }
    let mut main = [0; CLUSTER];
    let mut mirrored = [0; CLUSTER];
    read_at(device, mft.first().offset(), &mut main)?;
    read_at(device, mirror.offset(), &mut mirrored)?;
    if main != mirrored {
        return Err(Error::Corrupt);
    }

    let volume = read_record(device, &mft, 3)?;
    let info = find(&volume, VOLUME_INFO, "")?.resident()?;
    if info.len() < 12 || info[8] != 3 || info[9] != 1 {
        return Err(Error::Unsupported);
    }
    let flags = w(info, 10);
    // 0x0080 is observed on independently readable Windows 10 samples
    // and is outside the published NTFS-3G status flag mask. Its actual
    // meaning is unresolved. Admit only that exact observed combination,
    // only read-only, and only with a positively verified clean checkpoint.
    if flags != 0 && (!read_only || flags != 0x0080) {
        return Err(Error::Unsupported);
    }
    let mut label = [0u16; 32];
    let volume_name = find(&volume, VOLUME_NAME, "")?.resident()?;
    if volume_name.len() % 2 != 0 || volume_name.len() / 2 > label.len() {
        return Err(Error::Unsupported);
    }
    let units = volume_name.len() / 2;
    for (out, unit) in label.iter_mut().zip(volume_name.chunks_exact(2)) {
        *out = u16::from_le_bytes(unit.try_into().unwrap());
    }
    if label[..units].contains(&0)
        || core::char::decode_utf16(label[..units].iter().copied()).any(|c| c.is_err())
    {
        return Err(Error::Unsupported);
    }

    let journal = validate_log(device, &mft, count, read_only)?;
    admit_volume_flags(flags, read_only, journal)?;

    let bitmap_record = read_record(device, &mft, 6)?;
    let bitmap_attr = find(&bitmap_record, DATA, "")?;
    let bytes = (count as usize).div_ceil(8);
    if bitmap_attr.size() < bytes as u64 {
        return Err(Error::Unsupported);
    }
    let allocation = if read_only {
        readonly::plain_stream(bitmap_attr, count)?;
        if bitmap_attr.initialized() != bitmap_attr.size() {
            return Err(Error::Unsupported);
        }
        None
    } else {
        if bitmap_attr.size() > CLUSTER as u64 {
            return Err(Error::Unsupported);
        }
        let location = bitmap_attr.extent(count)?;
        Some((location, read_extent(device, location)?))
    };
    // Verify ownership of every non-sparse extent in allocated MFT records.
    // In particular a corrupted user record must not free a metadata cluster.
    let mut write_claims = [0u8; CLUSTER];
    let claimed = read_claims
        .unwrap_or(&mut write_claims)
        .get_mut(..bytes)
        .ok_or(Error::Full)?;
    claimed.fill(0);
    for n in 0..records {
        if !bit(mft_bitmap, n) {
            continue;
        }

        let record = read_record(device, &mft, n)?;
        if w(&record, 22) & 1 == 0 {
            return Err(Error::Corrupt);
        }
        let attrs = if read_only {
            // Only the read-only owner can validate bounded directory
            // attribute lists and their extension records.
            readonly::validate_record_owner(device, &mft, count, records, mft_bitmap, n, &record)?;
            attributes_of(&record)?
        } else {
            attributes(&record)?
        };
        for attr in attrs {
            let attr = attr?;
            if attr.kind == ATTRIBUTE_LIST && !read_only {
                return Err(Error::Unsupported);
            }
            if !attr.nonresident {
                continue;
            }
            for run in attr.runs(count)? {
                let Some(extent) = run? else {
                    continue;
                };
                claim_extent(claimed, extent)?;
            }
        }
    }
    // NTFS permits allocated clusters not named by admitted streams, but
    // every claimed cluster must be set in the on-disk allocation bitmap.
    if let Some((_, bitmap)) = &allocation {
        if claimed
            .iter()
            .zip(bitmap)
            .any(|(&wanted, &actual)| wanted & !actual != 0)
        {
            return Err(Error::Corrupt);
        }
    } else {
        verify_allocation(device, count, bitmap_attr, claimed)?;
    }

    let upcase = read_record(device, &mft, 10)?;
    let upcase_data = find(&upcase, DATA, "")?;
    let mut table = [0; 256];
    upcase_data.read(device, count, 0, &mut table)?;
    for i in 0..128 {
        if w(&table, i * 2) != u16::from((i as u8).to_ascii_uppercase()) {
            return Err(Error::Unsupported);
        }
    }

    let secure = read_record(device, &mft, 9)?;
    let (ids, read_id_count) = if let Some(read_ids) = read_ids {
        (
            [0; MAX_SECURITY_IDS],
            security::read_ids(device, &secure, count, read_ids)?,
        )
    } else {
        (security_ids(device, &secure, count)?, 0)
    };

    Ok((
        Metadata {
            cluster_count: count,
            mft,
            records,
            mirror,
            mft_record,
            mft_allocation: mft_bitmap_location
                .map(|location| (location, mft_bitmap_bytes, write_bitmap)),
            allocation,
            ids,
            read_id_count,
        },
        label,
    ))
}

fn admit(
    device: &mut impl Block,
    layout: Layout,
    letter: u16,
) -> Result<(State, [u16; 32]), Error> {
    let (metadata, label) = admit_metadata(device, layout, None)?;
    let Metadata {
        cluster_count: count,
        mft,
        records,
        mirror,
        mft_record,
        mft_allocation,
        allocation,
        ids,
        read_id_count: _,
    } = metadata;
    let (bitmap_location, bitmap) = allocation.ok_or(Error::Corrupt)?;
    let mft = mft.single()?;
    let (mft_bitmap_location, mft_bitmap_bytes, mft_bitmap) =
        mft_allocation.ok_or(Error::Corrupt)?;
    let mft_si = find(&mft_record, STANDARD, "")?.resident()?;
    let mut default_security = if mft_si.len() == 72 { d(mft_si, 52) } else { 0 };
    if default_security == 0 || !ids.contains(&default_security) {
        return Err(Error::Unsupported);
    }
    let root = read_record(device, mft, 5)?;
    if w(&root, 22) != 3 {
        return Err(Error::Corrupt);
    }
    let root_reference = reference(5, &root);
    check_index_root(find(&root, INDEX_ROOT, "$I30")?.resident()?)?;
    let root_bitmap = find(&root, BITMAP, "$I30")?.resident()?;
    if root_bitmap.first() != Some(&1) || root_bitmap[1..].iter().any(|&b| b != 0) {
        return Err(Error::Unsupported);
    }
    let root_attr = find(&root, INDEX_ALLOCATION, "$I30")?;
    let root_location = root_attr.extent(count)?;
    if root_attr.size() != INDEX as u64 {
        return Err(Error::Unsupported);
    }
    let mut index = read_extent(device, root_location)?;
    decode(&mut index, b"INDX")?;
    let mut files = [None; FILES];
    let mut previous: Option<core::ops::Range<usize>> = None;
    for item in indices(&index)? {
        let item = item?;
        if item.end {
            break;
        }
        let key = &index[item.key.clone()];
        if let Some(previous) = previous.take() {
            if key_cmp(&index[previous], key)? != core::cmp::Ordering::Less {
                return Err(Error::Corrupt);
            }
        }
        previous = Some(item.key.clone());
        if q(key, 0) != root_reference {
            return Err(Error::Corrupt);
        }
        let number = u32::try_from(item.reference & REF_MASK).map_err(|_| Error::Unsupported)?;
        if number >= records || !bit(&mft_bitmap, number) {
            return Err(Error::Corrupt);
        }
        let record = read_record(device, mft, number)?;
        if reference(number, &record) != item.reference {
            return Err(Error::Corrupt);
        }
        if number < FIRST_USER_RECORD {
            continue;
        } // Retain actual NTFS metadata keys unchanged.
        let slot = files.iter().position(Option::is_none).ok_or(Error::Full)?;
        let id = ID_BASE | (u64::from(letter) << 48) | (slot as u64 + 1);
        let file = parse_file(
            &record,
            item.reference,
            key,
            root_reference,
            count,
            &ids,
            id,
        )?;
        if files
            .iter()
            .flatten()
            .any(|other: &File| other.reference == file.reference)
        {
            return Err(Error::Unsupported);
        }
        default_security = file.security; // Reuse a verified on-volume ordinary file descriptor when present.
        files[slot] = Some(file);
    }
    Ok((
        State {
            cluster_count: count,
            mft,
            records,
            mirror,
            mft_record,
            mft_bitmap_location,
            mft_bitmap_bytes,
            mft_bitmap,
            bitmap_location,
            bitmap,
            root_reference,
            root_location,
            index,
            default_security,
            files,
        },
        label,
    ))
}

impl<D: Block> NtfsVolume<D> {
    pub fn mount(mut device: D, layout: Layout, letter: u16) -> Result<Self, (D, Error)> {
        match admit(&mut device, layout, letter) {
            Ok((state, label)) => Ok(Self {
                device,
                layout: Layout { label, ..layout },
                letter,
                state,
                sequence: FILES as u64 + 1,
                poisoned: false,
            }),
            Err(error) => Err((device, error)),
        }
    }
    pub fn entries(&self) -> impl Iterator<Item = Entry> + '_ {
        self.state.files.iter().flatten().map(|f| f.entry)
    }
    pub fn space(&self) -> (u32, u32, u32) {
        let count = self.state.cluster_count;
        let used = super::foreign::used_clusters(&self.state.bitmap, count);
        (count, count - used, (CLUSTER / SECTOR) as u32)
    }
    pub fn healthy(&self) -> bool {
        !self.poisoned
    }
    pub fn device_mut(&mut self) -> &mut D {
        &mut self.device
    }
    pub fn into_device(self) -> D {
        self.device
    }
    fn slot(&self, id: u64) -> Result<usize, Error> {
        self.state
            .files
            .iter()
            .position(|f| f.is_some_and(|f| f.entry.id == id))
            .ok_or(Error::Missing)
    }
    fn named(&self, name: Name) -> Option<usize> {
        self.state.files.iter().position(|f| {
            f.is_some_and(|f| f.entry.name.as_str().eq_ignore_ascii_case(name.as_str()))
        })
    }
    fn read_file(&mut self, file: File) -> Result<[u8; RECORD], Error> {
        let record = read_record(&mut self.device, self.state.mft, file.number())?;
        if reference(file.number(), &record) != file.reference || w(&record, 22) != 1 {
            return Err(Error::Corrupt);
        }
        Ok(record)
    }
    fn data_value<'a>(&self, file: File, record: &'a [u8; RECORD]) -> Result<DataValue<'a>, Error> {
        let data = find(record, DATA, "")?;
        if data.size() != file.entry.length as u64 {
            return Err(Error::Corrupt);
        }
        match file.extent {
            Some(extent) if data.extent(self.state.cluster_count)? == extent => {
                Ok(DataValue::Nonresident(extent, file.entry.length as u64))
            }
            None => Ok(DataValue::Resident(data.resident()?)),
            _ => Err(Error::Corrupt),
        }
    }
    fn dirty(&mut self, on: bool) -> Result<(), Error> {
        let mut record = read_record(&mut self.device, self.state.mft, 3)?;
        let attr = find(&record, VOLUME_INFO, "")?;
        let at = attr.value_at()?;
        if attr.resident()?.len() < 12 || w(&record, at + 10) != u16::from(!on) {
            return Err(Error::Corrupt);
        }
        pw(&mut record, at + 10, u16::from(on));
        write_record(
            &mut self.device,
            self.state.mft,
            self.state.mirror,
            3,
            &mut record,
        )?;
        self.device.flush()
    }
    fn mutate<T>(
        &mut self,
        action: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        let result = (|| {
            self.dirty(true)?;
            let value = action(self)?;
            self.device.flush()?;
            self.dirty(false)?;
            Ok(value)
        })();
        if result.is_err() {
            self.poisoned = true;
        }
        result
    }
    fn save_index(&mut self, mut index: [u8; INDEX]) -> Result<(), Error> {
        let disk = protect(&mut index)?;
        write_at(&mut self.device, self.state.root_location.offset(), &disk)?;
        self.device.flush()?;
        self.state.index = index;
        Ok(())
    }
    fn save_bitmap(&mut self, bitmap: [u8; CLUSTER]) -> Result<(), Error> {
        write_at(
            &mut self.device,
            self.state.bitmap_location.offset(),
            &bitmap,
        )?;
        self.device.flush()?;
        self.state.bitmap = bitmap;
        Ok(())
    }
    fn save_mft_bitmap(&mut self, bitmap: [u8; CLUSTER]) -> Result<(), Error> {
        write_at(
            &mut self.device,
            self.state.mft_bitmap_location.offset(),
            &bitmap,
        )?;
        self.device.flush()?;
        self.state.mft_bitmap = bitmap;
        Ok(())
    }
    fn vacant(&mut self) -> Result<(u32, u16, u16), Error> {
        if let Some(number) =
            (FIRST_USER_RECORD..self.state.records).find(|&n| !bit(&self.state.mft_bitmap, n))
        {
            let mut raw = raw_record(&mut self.device, self.state.mft, number)?;
            if raw.iter().all(|&b| b == 0) {
                return Ok((number, 1, 0));
            }
            decode(&mut raw, b"FILE")?;
            if w(&raw, 22) & 1 != 0 || !matches!(d(&raw, 44), 0) && d(&raw, 44) != number {
                return Err(Error::Corrupt);
            }
            Ok((
                number,
                w(&raw, 16).wrapping_add(1).max(1),
                update_number(&raw),
            ))
        } else {
            Ok((self.state.records, 1, 1))
        }
    }
    fn growth(&self) -> Result<(Extent, u32, [u8; RECORD]), Error> {
        let limit = ((self.state.mft_bitmap_bytes * 8) as u32).min(MAX_RECORDS);
        let records = (self.state.records + FILES as u32 * 2 + 8)
            .next_multiple_of((CLUSTER / RECORD) as u32)
            .min(limit);
        if records <= self.state.records || records % (CLUSTER / RECORD) as u32 != 0 {
            return Err(Error::Full);
        }
        let extent = Extent {
            lcn: self.state.mft.lcn,
            clusters: self
                .state
                .mft
                .clusters
                .max(records / (CLUSTER / RECORD) as u32),
        };
        if extent.end() > self.state.cluster_count
            || (self.state.mft.end()..extent.end()).any(|n| bit(&self.state.bitmap, n))
        {
            return Err(Error::Full);
        }
        let mut record = self.state.mft_record;
        resize_mft(&mut record, extent, u64::from(records) * RECORD as u64)?;
        Ok((extent, records, record))
    }
    fn grow(
        &mut self,
        extent: Extent,
        records: u32,
        mut record: [u8; RECORD],
    ) -> Result<(), Error> {
        let mut bitmap = self.state.bitmap;
        for n in self.state.mft.end()..extent.end() {
            set(&mut bitmap, n, true);
        }
        self.save_bitmap(bitmap)?;
        for n in self.state.records..records {
            let mut empty = empty_record(n, 0, 0);
            write_record(&mut self.device, extent, self.state.mirror, n, &mut empty)?;
        }
        self.device.flush()?;
        write_record(&mut self.device, extent, self.state.mirror, 0, &mut record)?;
        self.device.flush()?;
        self.state.mft_record = record;
        self.state.mft = extent;
        self.state.records = records;
        // Update the duplicate size data in the real $MFT directory key.
        let mut index = self.state.index;
        let key = indices(&index)?
            .find_map(|r| match r {
                Ok(i) if !i.end && i.reference & REF_MASK == 0 => Some(Ok(i.key)),
                Err(e) => Some(Err(e)),
                _ => None,
            })
            .ok_or(Error::Corrupt)??;
        pq(&mut index, key.start + 40, extent.bytes());
        pq(
            &mut index,
            key.start + 48,
            u64::from(records) * RECORD as u64,
        );
        self.save_index(index)
    }
    fn allocate(&self, length: usize) -> Result<Extent, Error> {
        let count = length.div_ceil(CLUSTER) as u32;
        let mut run = 0u32;
        // Keep the MFT growth area available as long as possible.
        let start = (self.state.cluster_count / 8).max(self.state.mft.end());
        for range in [start..self.state.cluster_count, 1..start] {
            for lcn in range {
                if bit(&self.state.bitmap, lcn) {
                    run = 0;
                } else {
                    run += 1;
                }
                if run == count {
                    return Ok(Extent {
                        lcn: lcn + 1 - count,
                        clusters: count,
                    });
                }
            }
            run = 0;
        }
        Err(Error::Full)
    }
    fn publish_file(
        &mut self,
        file: File,
        mut record: [u8; RECORD],
        index: [u8; INDEX],
    ) -> Result<(), Error> {
        write_record(
            &mut self.device,
            self.state.mft,
            self.state.mirror,
            file.number(),
            &mut record,
        )?;
        self.device.flush()?;
        self.save_index(index)
    }
    fn insert(&self, index: &mut [u8; INDEX], file: File) -> Result<(), Error> {
        let (k, n) = file.key(self.state.root_reference);
        insert_index(index, file.reference, &k[..n])
    }
    pub fn load(&mut self, id: u64, output: &mut [u8]) -> Result<usize, Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        let f = self.state.files[self.slot(id)?].unwrap();
        let out = output.get_mut(..f.entry.length).ok_or(Error::Full)?;
        let record = self.read_file(f)?;
        match self.data_value(f, &record)? {
            DataValue::Resident(data) => out.copy_from_slice(data),
            DataValue::Nonresident(extent, _) => read_at(&mut self.device, extent.offset(), out)?,
        }
        Ok(out.len())
    }
    /// Validate one MFT identity and its current data attribute for a batch.
    pub fn with_reader<T>(
        &mut self,
        id: u64,
        action: impl FnOnce(
            usize,
            &mut dyn FnMut(usize, &mut [u8]) -> Result<(), Error>,
        ) -> Result<T, Error>,
    ) -> Result<T, Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        let file = self.state.files[self.slot(id)?].unwrap();
        let record = self.read_file(file)?;
        let value = self.data_value(file, &record)?;
        action(file.entry.length, &mut |offset, output| match &value {
            DataValue::Resident(data) => {
                let end = offset.checked_add(output.len()).ok_or(Error::Range)?;
                output.copy_from_slice(data.get(offset..end).ok_or(Error::Range)?);
                Ok(())
            }
            DataValue::Nonresident(extent, size) => read_old_extent(
                &mut self.device,
                extent.offset(),
                *size as usize,
                offset,
                output,
            ),
        })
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
        if basic.attributes & !32 != 0 {
            return Err(Error::Unsupported);
        }
        if self.named(name).is_some() {
            return Err(Error::Duplicate);
        }
        let slot = self
            .state
            .files
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Full)?;
        let (number, sequence, update) = self.vacant()?;
        let growth = if number == self.state.records {
            Some(self.growth()?)
        } else {
            None
        };
        let reference = (u64::from(sequence) << 48) | u64::from(number);
        let id = ID_BASE | (u64::from(self.letter) << 48) | self.sequence;
        let next = self
            .sequence
            .checked_add(1)
            .filter(|&n| n < 1 << 48)
            .ok_or(Error::Full)?;
        let file = File {
            entry: Entry {
                links: 1,
                name,
                id,
                length: 0,
                basic,
            },
            reference,
            security: self.state.default_security,
            extent: None,
        };
        let mut index = self.state.index;
        self.insert(&mut index, file)?;
        let mut record = file_record(
            reference,
            update,
            file.security,
            self.state.root_reference,
            name,
            basic,
            DataValue::Resident(&[]),
        )?;
        self.mutate(|s| {
            if let Some((extent, records, mft)) = growth {
                s.grow(extent, records, mft)?;
                index = s.state.index;
                s.insert(&mut index, file)?;
            }
            write_record(
                &mut s.device,
                s.state.mft,
                s.state.mirror,
                number,
                &mut record,
            )?;
            s.device.flush()?;
            let mut bitmap = s.state.mft_bitmap;
            set(&mut bitmap, number, true);
            s.save_mft_bitmap(bitmap)?;
            s.save_index(index)
        })?;
        self.state.files[slot] = Some(file);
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
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        if basic.attributes & !32 != 0 || length > super::foreign::CAPACITY {
            return Err(Error::Unsupported);
        }
        let slot = self.slot(id)?;
        let old = self.state.files[slot].unwrap();
        let old_record = self.read_file(old)?;
        let old_value = self.data_value(old, &old_record)?;
        let read_old = |device: &mut D, offset: usize, out: &mut [u8]| -> Result<(), Error> {
            match &old_value {
                DataValue::Resident(bytes) => {
                    let end = offset.checked_add(out.len()).ok_or(Error::Range)?;
                    out.copy_from_slice(bytes.get(offset..end).ok_or(Error::Range)?);
                    Ok(())
                }
                DataValue::Nonresident(extent, size) => {
                    read_old_extent(device, extent.offset(), *size as usize, offset, out)
                }
            }
        };
        let mut new = old;
        new.entry.length = length;
        new.entry.basic = basic;
        new.extent = if length > RESIDENT_LIMIT {
            Some(self.allocate(length)?)
        } else {
            None
        };
        let mut resident = [0; RESIDENT_LIMIT];
        let value = if let Some(extent) = new.extent {
            DataValue::Nonresident(extent, length as u64)
        } else {
            if length != 0 {
                source.fill(0, &mut resident[..length], &mut |offset, out| {
                    read_old(&mut self.device, offset, out)
                })?;
            }
            DataValue::Resident(&resident[..length])
        };
        let record = file_record(
            new.reference,
            update_number(&old_record),
            new.security,
            self.state.root_reference,
            new.entry.name,
            basic,
            value,
        )?;
        let mut index = self.state.index;
        remove_index(&mut index, old.reference)?;
        self.insert(&mut index, new)?;
        let mut bitmap = self.state.bitmap;
        let mut refused = None;
        self.mutate(|s| {
            if let Some(extent) = new.extent {
                let base = extent.offset() / SECTOR as u64;
                match stream_replacement(
                    &mut s.device,
                    length,
                    extent.clusters as usize * (CLUSTER / SECTOR),
                    read_old,
                    |sector| Ok(base + sector as u64),
                    source,
                    |_| {},
                ) {
                    Ok(()) => {}
                    Err(StreamError::Source(error)) => {
                        refused = Some(error);
                        return Ok(());
                    }
                    Err(StreamError::Device(error)) => return Err(error),
                }
                for n in extent.lcn..extent.end() {
                    set(&mut bitmap, n, true);
                }
                s.save_bitmap(bitmap)?;
            }
            s.publish_file(new, record, index)?;
            if let Some(extent) = old.extent {
                for n in extent.lcn..extent.end() {
                    set(&mut bitmap, n, false);
                }
                s.save_bitmap(bitmap)?;
            }
            Ok(())
        })?;
        if let Some(error) = refused {
            return Err(error);
        }
        self.state.files[slot] = Some(new);
        Ok(())
    }
    fn renamed_record(&mut self, old: File, new: File) -> Result<[u8; RECORD], Error> {
        let old_record = self.read_file(old)?;
        let data = self.data_value(old, &old_record)?;
        file_record(
            new.reference,
            update_number(&old_record),
            new.security,
            self.state.root_reference,
            new.entry.name,
            new.entry.basic,
            data,
        )
    }
    pub fn rename(&mut self, id: u64, name: Name) -> Result<(), Error> {
        let slot = self.slot(id)?;
        if self.named(name).is_some_and(|i| i != slot) {
            return Err(Error::Duplicate);
        }
        let old = self.state.files[slot].unwrap();
        let mut new = old;
        new.entry.name = name;
        let record = self.renamed_record(old, new)?;
        let mut index = self.state.index;
        remove_index(&mut index, old.reference)?;
        self.insert(&mut index, new)?;
        self.mutate(|s| s.publish_file(new, record, index))?;
        self.state.files[slot] = Some(new);
        Ok(())
    }
    pub fn replace_file(
        &mut self,
        source: u64,
        destination: u64,
        backup: Name,
    ) -> Result<Basic, Error> {
        if source == destination || self.named(backup).is_some() {
            return Err(Error::Duplicate);
        }
        let src = self.slot(source)?;
        let dst = self.slot(destination)?;
        let old_a = self.state.files[src].unwrap();
        let old_b = self.state.files[dst].unwrap();
        let mut a = old_a;
        let mut b = old_b;
        a.entry.name = b.entry.name;
        a.entry.basic.times[0] = b.entry.basic.times[0];
        a.security = b.security;
        b.entry.name = backup;
        let mut ra = self.renamed_record(old_a, a)?;
        let mut rb = self.renamed_record(old_b, b)?;
        let mut index = self.state.index;
        remove_index(&mut index, a.reference)?;
        remove_index(&mut index, b.reference)?;
        self.insert(&mut index, a)?;
        self.insert(&mut index, b)?;
        self.mutate(|s| {
            write_record(
                &mut s.device,
                s.state.mft,
                s.state.mirror,
                b.number(),
                &mut rb,
            )?;
            write_record(
                &mut s.device,
                s.state.mft,
                s.state.mirror,
                a.number(),
                &mut ra,
            )?;
            s.device.flush()?;
            s.save_index(index)
        })?;
        self.state.files[src] = Some(a);
        self.state.files[dst] = Some(b);
        Ok(a.entry.basic)
    }
    pub fn remove(&mut self, id: u64) -> Result<(), Error> {
        let slot = self.slot(id)?;
        let file = self.state.files[slot].unwrap();
        let old_record = self.read_file(file)?;
        let mut empty = empty_record(
            file.number(),
            (file.reference >> 48) as u16,
            update_number(&old_record),
        );
        let mut index = self.state.index;
        remove_index(&mut index, file.reference)?;
        self.mutate(|s| {
            s.save_index(index)?;
            write_record(
                &mut s.device,
                s.state.mft,
                s.state.mirror,
                file.number(),
                &mut empty,
            )?;
            s.device.flush()?;
            let mut mft_bitmap = s.state.mft_bitmap;
            set(&mut mft_bitmap, file.number(), false);
            s.save_mft_bitmap(mft_bitmap)?;
            if let Some(extent) = file.extent {
                let mut bitmap = s.state.bitmap;
                for n in extent.lcn..extent.end() {
                    set(&mut bitmap, n, false);
                }
                s.save_bitmap(bitmap)?;
            }
            Ok(())
        })?;
        self.state.files[slot] = None;
        Ok(())
    }
    pub fn flush(&mut self) -> Result<(), Error> {
        if self.poisoned {
            return Err(Error::Poisoned);
        }
        self.device.flush().inspect_err(|_| self.poisoned = true)
    }
}

#[cfg(test)]
mod tests;
