//! Bounded read-only directory owner for clean NTFS 3.1. Links are followed
//! through the actual $I30 tree and the base record's attribute list, never
//! by guessing a hierarchy from unrelated FILE_NAME records.
use super::super::{
    Basic,
    foreign::{self, Entry, ID_BASE, Layout, LookupError, MOUNT_PREFIX, Name, resolve_path},
    storage::{Block, Error},
};
use super::{
    FIRST_USER_RECORD, MAX_READ_RECORDS, MAX_READ_SECURITY_IDS, Metadata, ReadAdmission, RunMap,
    admit_metadata, bit, format::*, geometry, read_record, reference, set,
};

const RECORD_SET: usize = 4; // one base record and up to three extensions
pub(super) const INDEX_BLOCKS: usize = 256;
pub(super) const INDEX_BITMAP: usize = INDEX_BLOCKS.div_ceil(8);
const INDEX_CACHE_BLOCKS: usize = 8;
pub(super) const INDEX_DEPTH: usize = 4;
const DIRECTORY_DEPTH: usize = 64;
const RECORD_BITMAP: usize = (MAX_READ_RECORDS as usize).div_ceil(8);
// The admission bitmap tracks remaining on-disk FILE_NAME keys per base
// record, up to 15. No eager catalog of hard-link paths is retained.
const MAX_NAMES: u8 = 15;
const PENDING_BYTES: usize = (MAX_READ_RECORDS as usize).div_ceil(2);

const UPCASE_UNITS: usize = 1 << 16;

fn validate_upcase(table: &[u16; UPCASE_UNITS]) -> Result<(), Error> {
    // Preserve the writable profile's ASCII invariant, require stable
    // mappings and never fold surrogate halves into other code units.
    for (i, &unit) in table.iter().enumerate() {
        if i < 128 && unit != u16::from((i as u8).to_ascii_uppercase())
            || (0xd800..0xe000).contains(&i) && unit as usize != i
            || table[unit as usize] != unit
            || !(0xd800..0xe000).contains(&i) && (0xd800..0xe000).contains(&unit)
        {
            return Err(Error::Unsupported);
        }
    }
    Ok(())
}

fn load_upcase(
    device: &mut impl Block,
    meta: &Metadata,
    table: &mut [u16; UPCASE_UNITS],
) -> Result<(), Error> {
    let record = read_record(device, &meta.mft, 10)?;
    let data = find(&record, DATA, "")?;
    plain_stream(data, meta.cluster_count)?;
    if data.size() != (UPCASE_UNITS * 2) as u64 || data.initialized() != data.size() {
        return Err(Error::Unsupported);
    }
    let mut block = [0; CLUSTER];
    for (i, part) in table.chunks_exact_mut(CLUSTER / 2).enumerate() {
        data.read(device, meta.cluster_count, (i * CLUSTER) as u64, &mut block)?;
        for (out, unit) in part.iter_mut().zip(key_units(&block)) {
            *out = unit;
        }
    }
    validate_upcase(table)
}

fn wide_name(key: &[u8]) -> Result<Name, Error> {
    let name = wide_key(key)?;
    let mut units = [0; 255];
    for (out, unit) in units.iter_mut().zip(key_units(name)) {
        *out = unit;
    }
    Name::unicode(&units[..name.len() / 2])
}

fn compare_keys(
    a: &[u8],
    b: &[u8],
    upcase: &[u16; UPCASE_UNITS],
) -> Result<core::cmp::Ordering, Error> {
    Ok(key_units(wide_key(a)?)
        .map(|u| upcase[u as usize])
        .cmp(key_units(wide_key(b)?).map(|u| upcase[u as usize])))
}

pub(super) fn plain_stream(attr: Attr<'_>, clusters: u32) -> Result<(), Error> {
    if attr.flags() != 0 {
        return Err(Error::Unsupported);
    }
    if !attr.nonresident {
        attr.resident()?;
        return Ok(());
    }
    if w(attr.bytes, 34) != 0 || attr.initialized() > attr.size() {
        return Err(Error::Unsupported);
    }
    let mut allocated = 0u64;
    for run in attr.runs(clusters)? {
        let extent = run?.ok_or(Error::Unsupported)?;
        allocated = allocated
            .checked_add(extent.bytes())
            .ok_or(Error::Corrupt)?;
    }
    if allocated != q(attr.bytes, 40) || attr.size() > allocated {
        return Err(Error::Corrupt);
    }
    Ok(())
}

fn number_of(reference: u64, records: u32, bitmap: &[u8]) -> Result<u32, Error> {
    let number = u32::try_from(reference & REF_MASK).map_err(|_| Error::Unsupported)?;
    if number >= records || !bit(bitmap, number) || reference >> 48 == 0 {
        return Err(Error::Corrupt);
    }
    Ok(number)
}
fn attr_name(a: Attr<'_>) -> &[u8] {
    let count = usize::from(a.bytes[9]);
    if count == 0 {
        &[]
    } else {
        let start = usize::from(w(a.bytes, 10));
        &a.bytes[start..start + count * 2]
    }
}

/// An attribute list is admitted only for a directory and only when every
/// attribute resides wholly in one base/extension record (no split VCNs).
/// Every listed attribute must match type, name, instance and sequence, and
/// every real attribute in the set (except the list itself) must be listed.
struct RecordSet {
    records: [[u8; RECORD]; RECORD_SET],
    numbers: [u32; RECORD_SET],
    count: usize,
}
impl RecordSet {
    fn load(
        device: &mut impl Block,
        mft: &RunMap,
        clusters: u32,
        record_count: u32,
        bitmap: &[u8],
        number: u32,
    ) -> Result<Self, Error> {
        if number >= record_count || !bit(bitmap, number) {
            return Err(Error::Corrupt);
        }
        let base = read_record(device, mft, number)?;
        let base_ref = reference(number, &base);
        if q(&base, 32) != 0 || !matches!(w(&base, 22), 1 | 3) || base_ref >> 48 == 0 {
            return Err(Error::Corrupt);
        }
        let mut list = None;
        for a in attributes(&base)? {
            let a = a?;
            if a.kind == ATTRIBUTE_LIST {
                if list.is_some() || !a.named("") || w(&base, 22) != 3 {
                    return Err(Error::Unsupported);
                }
                list = Some(a);
            }
        }
        let mut set = Self {
            records: [[0; RECORD]; RECORD_SET],
            numbers: [0; RECORD_SET],
            count: 1,
        };
        set.records[0] = base;
        set.numbers[0] = number;
        let Some(list) = list else {
            return Ok(set);
        };
        plain_stream(list, clusters)?;
        if list.initialized() != list.size() || list.size() == 0 || list.size() > CLUSTER as u64 {
            return Err(Error::Unsupported);
        }
        let mut data = [0; CLUSTER];
        let size = list.size() as usize;
        list.read(device, clusters, 0, &mut data[..size])?;
        let mut seen = [0u64; RECORD_SET];
        let mut at = 0;
        while at < size {
            let rest = &data[at..size];
            if rest.len() < 26 {
                return Err(Error::Corrupt);
            }
            let len = usize::from(w(rest, 4));
            if len < 26 || len & 7 != 0 || len > rest.len() {
                return Err(Error::Corrupt);
            }
            let item = &rest[..len];
            if q(item, 8) != 0 || d(item, 0) == ATTRIBUTE_LIST {
                return Err(Error::Unsupported);
            }
            let name_len = usize::from(item[6]) * 2;
            let name_at = usize::from(item[7]);
            let name = if name_len == 0 {
                &[][..]
            } else {
                if name_at < 26 || name_at + name_len > len {
                    return Err(Error::Corrupt);
                }
                &item[name_at..name_at + name_len]
            };
            let target_ref = q(item, 16);
            let target = number_of(target_ref, record_count, bitmap)?;
            let slot = match set.numbers[..set.count].iter().position(|&n| n == target) {
                Some(i) => i,
                None => {
                    if set.count == RECORD_SET {
                        return Err(Error::Full);
                    }
                    let extension = read_record(device, mft, target)?;
                    if q(&extension, 32) != base_ref
                        || w(&extension, 22) != 1
                        || w(&extension, 18) != 0
                    {
                        return Err(Error::Corrupt);
                    }
                    let slot = set.count;
                    set.records[slot] = extension;
                    set.numbers[slot] = target;
                    set.count += 1;
                    slot
                }
            };
            let r = &set.records[slot];
            if reference(target, r) != target_ref {
                return Err(Error::Corrupt);
            }
            let mut matched = None;
            for (i, a) in attributes_of(r)?.enumerate() {
                let a = a?;
                if a.kind == d(item, 0) && w(a.bytes, 14) == w(item, 24) && attr_name(a) == name {
                    if matched.is_some() || a.nonresident && q(a.bytes, 16) != 0 {
                        return Err(Error::Corrupt);
                    }
                    matched = Some(i);
                }
            }
            let index = matched.ok_or(Error::Corrupt)?;
            // A FILE record's minimum attribute size is 24 bytes.
            let mask = 1u64 << index;
            if seen[slot] & mask != 0 {
                return Err(Error::Corrupt);
            }
            seen[slot] |= mask;
            at += len;
        }
        for (slot, r) in set.records[..set.count].iter().enumerate() {
            for (i, a) in attributes_of(r)?.enumerate() {
                let a = a?;
                if a.kind == ATTRIBUTE_LIST {
                    if slot != 0 {
                        return Err(Error::Unsupported);
                    }
                } else if seen[slot] & (1u64 << i) == 0 {
                    return Err(Error::Corrupt);
                }
            }
        }
        Ok(set)
    }
    fn base(&self) -> &[u8; RECORD] {
        &self.records[0]
    }
    fn visit(&self, mut action: impl FnMut(Attr<'_>) -> Result<(), Error>) -> Result<(), Error> {
        for record in &self.records[..self.count] {
            for attr in attributes_of(record)? {
                action(attr?)?;
            }
        }
        Ok(())
    }
    fn find(&self, kind: u32, name: &str) -> Result<Option<Attr<'_>>, Error> {
        let mut found = None;
        for record in &self.records[..self.count] {
            for attr in attributes_of(record)? {
                let attr = attr?;
                if attr.kind == kind && attr.named(name) {
                    if found.is_some() {
                        return Err(Error::Corrupt);
                    }
                    found = Some(attr);
                }
            }
        }
        Ok(found)
    }
}

pub(super) fn validate_record_owner(
    device: &mut impl Block,
    mft: &RunMap,
    clusters: u32,
    count: u32,
    bitmap: &[u8],
    n: u32,
    record: &[u8; RECORD],
) -> Result<(), Error> {
    let owner = q(record, 32);
    if owner != 0 {
        let number = number_of(owner, count, bitmap)?;
        let set = RecordSet::load(device, mft, clusters, count, bitmap, number)?;
        if reference(number, set.base()) != owner
            || n == number
            || !set.numbers[1..set.count].contains(&n)
        {
            return Err(Error::Corrupt);
        }
    } else {
        for a in attributes(record)? {
            if a?.kind == ATTRIBUTE_LIST {
                RecordSet::load(device, mft, clusters, count, bitmap, n)?;
                break;
            }
        }
    }
    Ok(())
}

pub(super) struct IndexNode {
    pub start: usize,
    pub end: usize,
    pub internal: bool,
}
pub(super) fn index_node(data: &[u8], header: usize, minimum: usize) -> Result<IndexNode, Error> {
    if data.len() < header + 16 {
        return Err(Error::Corrupt);
    }
    let add = |at| {
        header
            .checked_add(d(data, at) as usize)
            .ok_or(Error::Corrupt)
    };
    let start = add(header)?;
    let end = add(header + 4)?;
    let capacity = add(header + 8)?;
    let internal = match data[header + 12] {
        0 => false,
        1 => true,
        _ => return Err(Error::Corrupt),
    };
    if start < minimum
        || start & 7 != 0
        || start.checked_add(16).is_none_or(|n| n > end)
        || end > capacity
        || capacity > data.len()
    {
        return Err(Error::Corrupt);
    }
    Ok(IndexNode {
        start,
        end,
        internal,
    })
}

// A key has at least 16 bytes of entry header and 68 of filename
// information, aligned to eight bytes. This bound includes the root.
const INDEX_KEYS: usize = (INDEX_BLOCKS * INDEX + RECORD) / 88;
/// One directory working set: compact in-order key locations and only
/// eight decoded blocks. Large indexes never retain their full allocation.
struct CachedIndexBlock {
    vcn: Option<usize>,
    data: [u8; INDEX],
}
impl CachedIndexBlock {
    const fn new() -> Self {
        Self {
            vcn: None,
            data: [0; INDEX],
        }
    }
}

struct IndexCache {
    directory: Option<u64>,
    root: [u8; RECORD],
    root_len: usize,
    allocation: Option<RunMap>,
    blocks: [CachedIndexBlock; INDEX_CACHE_BLOCKS],
    next_block: usize,
    keys: [u32; INDEX_KEYS],
    count: usize,
}
impl IndexCache {
    const fn new() -> Self {
        Self {
            directory: None,
            root: [0; RECORD],
            root_len: 0,
            allocation: None,
            blocks: [const { CachedIndexBlock::new() }; INDEX_CACHE_BLOCKS],
            next_block: 0,
            keys: [0; INDEX_KEYS],
            count: 0,
        }
    }
    fn begin(&mut self, root: &[u8], allocation: Option<RunMap>) -> Result<(), Error> {
        self.directory = None;
        self.root
            .get_mut(..root.len())
            .ok_or(Error::Corrupt)?
            .copy_from_slice(root);
        self.root_len = root.len();
        self.allocation = allocation;
        for block in &mut self.blocks {
            block.vcn = None;
        }
        self.next_block = 0;
        self.count = 0;
        Ok(())
    }
    fn read_block(
        &self,
        device: &mut impl Block,
        vcn: usize,
        block: &mut [u8; INDEX],
    ) -> Result<(), Error> {
        let allocation = self.allocation.as_ref().ok_or(Error::Corrupt)?;
        let offset = allocation.physical_offset(vcn as u64 * INDEX as u64, INDEX)?;
        read_at(device, offset, block)?;
        decode(block, b"INDX")?;
        if q(block, 16) != vcn as u64 {
            return Err(Error::Corrupt);
        }
        Ok(())
    }
    fn remember(&mut self, vcn: usize, data: &[u8; INDEX]) -> usize {
        let slot = self.next_block;
        self.next_block = (slot + 1) % INDEX_CACHE_BLOCKS;
        self.blocks[slot].data.copy_from_slice(data);
        self.blocks[slot].vcn = Some(vcn);
        slot
    }
    fn key(&mut self, block: usize, offset: usize) -> Result<(), Error> {
        if block > INDEX_BLOCKS || offset >= INDEX {
            return Err(Error::Corrupt);
        }
        *self.keys.get_mut(self.count).ok_or(Error::Corrupt)? = ((block << 12) | offset) as u32;
        self.count += 1;
        Ok(())
    }
    fn at(
        &mut self,
        device: &mut impl Block,
        cursor: usize,
    ) -> Result<Option<(u64, &[u8])>, Error> {
        if cursor >= self.count {
            return Ok(None);
        }
        let location = self.keys[cursor] as usize;
        let block = location >> 12;
        let offset = location & 0xfff;
        let data = if block == 0 {
            &self.root[..self.root_len]
        } else {
            let vcn = block - 1;
            let slot = if let Some(slot) = self.blocks.iter().position(|b| b.vcn == Some(vcn)) {
                slot
            } else {
                let mut data = [0; INDEX];
                self.read_block(device, vcn, &mut data)?;
                self.remember(vcn, &data)
            };
            &self.blocks[slot].data[..]
        };
        let header = data.get(offset..offset + 16).ok_or(Error::Corrupt)?;
        let size = usize::from(w(header, 10));
        let key = data
            .get(offset + 16..offset + 16 + size)
            .ok_or(Error::Corrupt)?;
        Ok(Some((q(header, 0), key)))
    }
    /// Upcase table and strictly sorted keys were checked during mount.
    /// Only the matching key needs its FILE record read for metadata.
    fn find(
        &mut self,
        device: &mut impl Block,
        name: Name,
        insensitive: bool,
        upcase: &[u16; UPCASE_UNITS],
    ) -> Result<Option<usize>, Error> {
        let mut low = 0;
        let mut high = self.count;
        while low < high {
            let mid = low + (high - low) / 2;
            let (_, key) = self.at(device, mid)?.ok_or(Error::Corrupt)?;
            let actual = wide_key(key)?;
            match key_units(actual)
                .map(|u| upcase[u as usize])
                .cmp(name.units().map(|u| upcase[u as usize]))
            {
                core::cmp::Ordering::Less => low = mid + 1,
                core::cmp::Ordering::Greater => high = mid,
                core::cmp::Ordering::Equal => {
                    return Ok((insensitive || key_units(actual).eq(name.units())).then_some(mid));
                }
            }
        }
        Ok(None)
    }
}

// Bounded in-order traversal of an $I30 tree. The child before each key
// owns the preceding range; the terminating entry may have the last child.
// Validate ordering across node boundaries and account for every active VCN.
struct IndexWalk<'a> {
    active: [u8; INDEX_BITMAP],
    visited: [u8; INDEX_BITMAP],
    previous: [u8; FILENAME_MAX],
    previous_len: usize,
    leaf_depth: Option<usize>,
    cache: &'a mut IndexCache,
    upcase: &'a [u16; UPCASE_UNITS],
}
impl IndexWalk<'_> {
    fn walk<D: Block>(
        &mut self,
        device: &mut D,
        data: &[u8],
        node: IndexNode,
        depth: usize,
        block_number: usize,
    ) -> Result<(), Error> {
        if !node.internal {
            if self.leaf_depth.is_some_and(|n| n != depth) {
                return Err(Error::Corrupt);
            }
            self.leaf_depth = Some(depth);
        }
        let mut at = node.start;
        loop {
            if at + 16 > node.end {
                return Err(Error::Corrupt);
            }
            let length = usize::from(w(data, at + 8));
            let key_len = usize::from(w(data, at + 10));
            let flags = w(data, at + 12);
            let end = flags & 2 != 0;
            let child = flags & 1 != 0;
            let trailer = if child { 8 } else { 0 };
            if flags & !3 != 0
                || child != node.internal
                || length < 16 + trailer
                || length & 7 != 0
                || at + length > node.end
                || key_len > length - 16 - trailer
                || end && (key_len != 0 || at + length != node.end)
            {
                return Err(Error::Corrupt);
            }
            let key = &data[at + 16..at + 16 + key_len];
            if !end {
                wide_key(key)?;
            }
            if child {
                let vcn = q(data, at + length - 8);
                if depth == INDEX_DEPTH || vcn >= INDEX_BLOCKS as u64 {
                    return Err(Error::Unsupported);
                }
                if !bit(&self.active, vcn as u32) || bit(&self.visited, vcn as u32) {
                    return Err(Error::Corrupt);
                }
                set(&mut self.visited, vcn as u32, true);
                let mut block = [0; INDEX];
                self.cache.read_block(device, vcn as usize, &mut block)?;
                let minimum = usize::from(w(&block, 4)) + 2 * usize::from(w(&block, 6));
                let child_node = index_node(&block, 24, minimum.max(40))?;
                self.cache.remember(vcn as usize, &block);
                self.walk(device, &block, child_node, depth + 1, vcn as usize + 1)?;
            }
            if end {
                return Ok(());
            }
            if self.previous_len != 0
                && compare_keys(&self.previous[..self.previous_len], key, self.upcase)?
                    != core::cmp::Ordering::Less
            {
                return Err(Error::Corrupt);
            }
            self.previous[..key.len()].copy_from_slice(key);
            self.previous_len = key.len();
            self.cache.key(block_number, at)?;
            at += length;
        }
    }
}
fn walk_directory<D: Block>(
    device: &mut D,
    records: &RecordSet,
    clusters: u32,
    cache: &mut IndexCache,
    upcase: &[u16; UPCASE_UNITS],
) -> Result<(), Error> {
    if w(records.base(), 22) != 3 {
        return Err(Error::Corrupt);
    }
    let root = records.find(INDEX_ROOT, "$I30")?.ok_or(Error::Corrupt)?;
    if root.flags() != 0 {
        return Err(Error::Unsupported);
    }
    let root = root.resident()?;
    if root.len() < 32
        || d(root, 0) != FILE_NAME
        || d(root, 4) != 1
        || d(root, 8) as usize != INDEX
        || root[12] != 1
    {
        return Err(Error::Unsupported);
    }
    let node = index_node(root, 16, 32)?;
    let allocation = records.find(INDEX_ALLOCATION, "$I30")?;
    let bitmap = records.find(BITMAP, "$I30")?;
    let (allocation, active) = if node.internal {
        let allocation = allocation.ok_or(Error::Corrupt)?;
        let bitmap = bitmap.ok_or(Error::Corrupt)?;
        plain_stream(bitmap, clusters)?;
        let bytes = allocation.size();
        if bytes == 0
            || bytes % INDEX as u64 != 0
            || bytes > (INDEX_BLOCKS * INDEX) as u64
            || bitmap.size() == 0
            || bitmap.size() > INDEX_BITMAP as u64
            || bitmap.initialized() != bitmap.size()
        {
            return Err(Error::Unsupported);
        }
        let map = RunMap::admit(allocation, clusters)?;
        let mut active = [0; INDEX_BITMAP];
        bitmap.read(device, clusters, 0, &mut active[..bitmap.size() as usize])?;
        let blocks = (bytes / INDEX as u64) as u32;
        if bitmap.size() * 8 < u64::from(blocks)
            || active.iter().all(|&b| b == 0)
            || (blocks..INDEX_BLOCKS as u32).any(|vcn| bit(&active, vcn))
        {
            return Err(Error::Corrupt);
        }
        (Some(map), active)
    } else {
        if allocation.is_some() || bitmap.is_some() {
            return Err(Error::Unsupported);
        }
        (None, [0; INDEX_BITMAP])
    };
    cache.begin(root, allocation)?;
    let mut walk = IndexWalk {
        active,
        visited: [0; INDEX_BITMAP],
        previous: [0; FILENAME_MAX],
        previous_len: 0,
        leaf_depth: None,
        cache,
        upcase,
    };
    walk.walk(device, root, node, 0, 0)?;
    if walk.visited != active {
        return Err(Error::Corrupt);
    }
    Ok(())
}

// These metadata checks do not implement NTFS ACL enforcement. Validate
// the bounded relative descriptor before accepting old-format SI records.
fn legacy_security(device: &mut impl Block, attr: Attr<'_>, clusters: u32) -> Result<(), Error> {
    plain_stream(attr, clusters)?;
    if attr.size() < 20 || attr.size() > CLUSTER as u64 || attr.initialized() != attr.size() {
        return Err(Error::Unsupported);
    }
    let mut descriptor = [0; CLUSTER];
    let data = &mut descriptor[..attr.size() as usize];
    attr.read(device, clusters, 0, data)?;
    validate_security_descriptor(data)
}

pub(super) fn validate_security_descriptor(data: &[u8]) -> Result<(), Error> {
    if data.len() < 20 {
        return Err(Error::Corrupt);
    }
    let control = w(data, 2);
    if data[0] != 1 || control & 0x8000 == 0 {
        return Err(Error::Corrupt);
    }
    for field in [4, 8, 12, 16] {
        let offset = d(data, field) as usize;
        if offset == 0 {
            continue;
        }
        if offset < 20 || offset & 3 != 0 || offset.checked_add(8).is_none_or(|n| n > data.len()) {
            return Err(Error::Corrupt);
        }
        let part = &data[offset..];
        if field <= 8 {
            if part[0] != 1 || part[1] > 15 || 8 + usize::from(part[1]) * 4 > part.len() {
                return Err(Error::Corrupt);
            }
        } else {
            if control & (if field == 12 { 0x10 } else { 4 }) == 0 || !matches!(part[0], 2 | 4) {
                return Err(Error::Corrupt);
            }
            let size = usize::from(w(part, 2));
            if size < 8 || size > part.len() {
                return Err(Error::Corrupt);
            }
            let mut at = 8;
            for _ in 0..w(part, 4) {
                if at + 4 > size {
                    return Err(Error::Corrupt);
                }
                let len = usize::from(w(part, at + 2));
                if len < 4 || len & 3 != 0 || at + len > size {
                    return Err(Error::Corrupt);
                }
                at += len;
            }
        }
    }
    Ok(())
}

/// Read-only volume metadata needed after admission: a bounded record
/// bitmap, verified security IDs and logical MFT run map. Reachability uses
/// one bit per MFT record, not a catalog of records, paths or parents.
struct ReadMeta<'a> {
    mft: RunMap,
    cluster_count: u32,
    records: u32,
    mft_bitmap: &'a [u8],
    reached: &'a mut [u8],
    ids: &'a [u32],
    upcase: &'a [u16; UPCASE_UNITS],
    root: u64,
}
impl<'a> ReadMeta<'a> {
    fn new(
        device: &mut impl Block,
        meta: &Metadata,
        mft_bitmap: &'a [u8],
        reached: &'a mut [u8],
        ids: &'a [u32],
        upcase: &'a [u16; UPCASE_UNITS],
    ) -> Result<Self, Error> {
        let root = read_record(device, &meta.mft, 5)?;
        if w(&root, 22) != 3 || q(&root, 32) != 0 || w(&root, 16) == 0 {
            return Err(Error::Corrupt);
        }
        reached.fill(0);
        Ok(Self {
            mft: meta.mft,
            cluster_count: meta.cluster_count,
            records: meta.records,
            mft_bitmap,
            reached,
            ids,
            upcase,
            root: reference(5, &root),
        })
    }
    fn number(&self, file_ref: u64) -> Result<u32, Error> {
        number_of(file_ref, self.records, self.mft_bitmap)
    }
    fn load(&self, device: &mut impl Block, file_ref: u64) -> Result<RecordSet, Error> {
        let number = self.number(file_ref)?;
        let records = RecordSet::load(
            device,
            &self.mft,
            self.cluster_count,
            self.records,
            self.mft_bitmap,
            number,
        )?;
        if reference(number, records.base()) != file_ref {
            return Err(Error::Corrupt);
        }
        Ok(records)
    }
    fn visible(&self, file_ref: u64) -> Result<u32, Error> {
        let number = self.number(file_ref)?;
        if number < FIRST_USER_RECORD || !bit(self.reached, number) {
            return Err(Error::Missing);
        }
        Ok(number)
    }
}

/// Pack the actual NTFS record number and sequence into the 48-bit
/// drive-local ID. All admitted MFT record numbers fit in 32 bits.
fn identifier(letter: u16, file_ref: u64) -> u64 {
    ID_BASE | (u64::from(letter) << 48) | ((file_ref >> 48) << 32) | (file_ref & REF_MASK)
}
fn file_reference(letter: u16, id: u64) -> Result<u64, Error> {
    if id >> 48 != (ID_BASE | (u64::from(letter) << 48)) >> 48 {
        return Err(Error::Missing);
    }
    Ok(((id >> 32) & 0xffff) << 48 | u64::from(id as u32))
}

fn load_directory(
    device: &mut impl Block,
    meta: &ReadMeta,
    storage: &mut IndexCache,
    directory: u64,
) -> Result<(), Error> {
    if storage.directory == Some(directory) {
        return Ok(());
    }
    storage.directory = None;
    let records = meta.load(device, directory)?;
    walk_directory(device, &records, meta.cluster_count, storage, meta.upcase)?;
    storage.directory = Some(directory);
    Ok(())
}

/// No allocated ordinary base record may disappear merely because its
/// directory index omitted it. The reserved $Extend subtree is metadata,
/// not a public drive namespace, so follow its parent references separately.
fn check_reachability(device: &mut impl Block, meta: &ReadMeta) -> Result<(), Error> {
    for number in FIRST_USER_RECORD..meta.records {
        if !bit(meta.mft_bitmap, number) || bit(meta.reached, number) {
            continue;
        }

        let first = read_record(device, &meta.mft, number)?;
        if q(&first, 32) != 0 {
            continue;
        }
        let mut current = number;
        let mut record = first;
        let mut reached_metadata = false;
        for _ in 0..DIRECTORY_DEPTH {
            let name = find(&record, FILE_NAME, "")?.resident()?;
            if name.len() < 66 {
                return Err(Error::Corrupt);
            }
            let parent_ref = q(name, 0);
            let parent = meta.number(parent_ref)?;
            if parent == current || parent == 5 || bit(meta.reached, parent) {
                return Err(Error::Corrupt);
            }
            record = read_record(device, &meta.mft, parent)?;
            if q(&record, 32) != 0
                || w(&record, 22) != 3
                || reference(parent, &record) != parent_ref
            {
                return Err(Error::Corrupt);
            }
            if parent == 11 {
                reached_metadata = true;
                break;
            }
            if parent < FIRST_USER_RECORD {
                return Err(Error::Unsupported);
            }
            current = parent;
        }
        if !reached_metadata {
            return Err(Error::Unsupported);
        }
    }
    Ok(())
}
// NTFS namespace 2 is a second directory key for the same link, not
// another logical file. Pair it only with an unambiguous same-parent
// Win32 name; independent non-DOS names are distinct logical links.
fn dos_name(key: &[u8]) -> Result<[u16; 12], Error> {
    let bytes = wide_key(key)?;
    let len = bytes.len() / 2;
    if len > 12 {
        return Err(Error::Corrupt);
    }
    let mut units = [0; 12];
    for (out, unit) in units.iter_mut().zip(key_units(bytes)) {
        if !(33..127).contains(&unit)
            || (97..=122).contains(&unit)
            || matches!(
                unit,
                34 | 42 | 43 | 44 | 47 | 58 | 59 | 60 | 61 | 62 | 63 | 91 | 92 | 93 | 124
            )
        {
            return Err(Error::Unsupported);
        }
        *out = unit;
    }
    let mut parts = units[..len].split(|&unit| unit == 46);
    let base = parts.next().ok_or(Error::Corrupt)?;
    if base.is_empty()
        || base.len() > 8
        || parts
            .next()
            .is_some_and(|ext| ext.is_empty() || ext.len() > 3)
        || parts.next().is_some()
    {
        return Err(Error::Corrupt);
    }
    Ok(units)
}
fn short_units(short: &[u16; 12]) -> &[u16] {
    &short[..short.iter().position(|&u| u == 0).unwrap_or(short.len())]
}

fn select_names(
    records: &RecordSet,
    key: &[u8],
    parent: u64,
    directory: bool,
) -> Result<(Name, [u16; 12], u32, u8), Error> {
    let expected = wide_key(key)?;
    if q(key, 0) != parent || (d(key, 56) & 0x1000_0000 != 0) != directory {
        return Err(Error::Corrupt);
    }
    let mut total = 0;
    let mut links = 0u32;
    let mut in_parent = 0;
    let mut only_long = None;
    let mut namespace = 0;
    let mut short = [0; 12];
    let mut matched = false;
    let mut selected = None;
    records.visit(|attr| {
        if attr.kind != FILE_NAME {
            return Ok(());
        }
        if attr.flags() != 0 || !attr.named("") {
            return Err(Error::Unsupported);
        }
        total += 1;
        if total > MAX_NAMES {
            return Err(Error::Unsupported);
        }
        let fname = attr.resident()?;
        let name = wide_key(fname)?;
        if (d(fname, 56) & 0x1000_0000 != 0) != directory {
            return Err(Error::Corrupt);
        }
        let here = q(fname, 0) == parent;
        let same = here && fname[65] == key[65] && name == expected;
        if same {
            if matched {
                return Err(Error::Corrupt);
            }
            matched = true;
        }
        match fname[65] {
            2 => {
                let alias = dos_name(fname)?;
                if here {
                    if short[0] != 0 {
                        return Err(Error::Unsupported);
                    }
                    short = alias;
                }
            }
            0 | 1 | 3 => {
                links += 1;
                let name = wide_name(fname)?;
                if here {
                    in_parent += 1;
                    if in_parent == 1 {
                        only_long = Some(name);
                        namespace = fname[65];
                    }
                    if same {
                        selected = Some(name);
                    }
                }
            }
            _ => return Err(Error::Unsupported),
        }
        Ok(())
    })?;
    // The on-disk count includes DOS-only names; the public link count
    // counts long-name links. Pair a DOS name only when unambiguous.
    if !matched || links == 0 || w(records.base(), 18) != u16::from(total) {
        return Err(Error::Corrupt);
    }
    if directory && links != 1 || short[0] != 0 && (in_parent != 1 || namespace != 1) {
        return Err(Error::Unsupported);
    }
    let name = if key[65] == 2 { only_long } else { selected }.ok_or(Error::Corrupt)?;
    Ok((name, short, links, total))
}

fn parse_record(
    device: &mut impl Block,
    set: &RecordSet,
    file_ref: u64,
    key: &[u8],
    parent: u64,
    meta: &ReadMeta,
    id: u64,
) -> Result<(Entry, usize, [u16; 12], u8), Error> {
    let record = set.base();
    let directory = w(record, 22) == 3;
    if !matches!(w(record, 22), 1 | 3) || reference(set.numbers[0], record) != file_ref {
        return Err(Error::Unsupported);
    }
    // No alternate streams, reparse points, EAs or other
    // unimplemented attributes in an ordinary published entry.
    set.visit(|a| {
        if a.flags() != 0 {
            return Err(Error::Unsupported);
        }
        match a.kind {
            STANDARD | FILE_NAME | SECURITY_DESCRIPTOR if a.named("") => Ok(()),
            OBJECT_ID if a.named("") => {
                if !matches!(a.resident()?.len(), 16 | 64) {
                    return Err(Error::Corrupt);
                }
                Ok(())
            }
            DATA if !directory && a.named("") => Ok(()),
            ATTRIBUTE_LIST if directory && a.named("") => Ok(()),
            INDEX_ROOT | INDEX_ALLOCATION | BITMAP if directory && a.named("$I30") => Ok(()),
            _ => Err(Error::Unsupported),
        }
    })?;
    set.find(OBJECT_ID, "")?; // reject duplicate object IDs
    let si = set.find(STANDARD, "")?.ok_or(Error::Corrupt)?.resident()?;
    let sd = set.find(SECURITY_DESCRIPTOR, "")?;
    let mut basic = if si.len() == 72 {
        if sd.is_some() || d(si, 52) == 0 || meta.ids.binary_search(&d(si, 52)).is_err() {
            return Err(Error::Unsupported);
        }
        basic_from_si(si)?
    } else if si.len() == 48 {
        legacy_security(device, sd.ok_or(Error::Corrupt)?, meta.cluster_count)?;
        Basic {
            times: [
                q(si, 0) as i64,
                q(si, 24) as i64,
                q(si, 8) as i64,
                q(si, 16) as i64,
            ],
            attributes: d(si, 32),
        }
    } else {
        return Err(Error::Unsupported);
    };
    if basic.attributes & !0x20b7 != 0 || !directory && basic.attributes & 16 != 0 {
        return Err(Error::Unsupported);
    }
    if directory {
        basic.attributes = (basic.attributes & !0x80) | 16;
    } else if basic.attributes == 0 {
        basic.attributes = 0x80;
    }
    let (name, short, links, total) = select_names(set, key, parent, directory)?;
    let (length, allocation) = if directory {
        set.find(INDEX_ROOT, "$I30")?.ok_or(Error::Corrupt)?;
        (0, 0)
    } else {
        let stream = set.find(DATA, "")?.ok_or(Error::Corrupt)?;
        plain_stream(stream, meta.cluster_count)?;
        let length = usize::try_from(stream.size()).map_err(|_| Error::Unsupported)?;
        if length > foreign::CAPACITY {
            return Err(Error::Unsupported);
        }
        let allocation = if stream.nonresident {
            usize::try_from(q(stream.bytes, 40)).map_err(|_| Error::Unsupported)?
        } else {
            align8(length)
        };
        (length, allocation)
    };
    Ok((
        Entry {
            name,
            id,
            links,
            length,
            basic,
        },
        allocation,
        short,
        total,
    ))
}

fn read_entry(
    device: &mut impl Block,
    meta: &ReadMeta,
    letter: u16,
    file_ref: u64,
    key: &[u8],
    parent: u64,
) -> Result<(Entry, usize, [u16; 12], u8), Error> {
    let records = meta.load(device, file_ref)?;
    parse_record(
        device,
        &records,
        file_ref,
        key,
        parent,
        meta,
        identifier(letter, file_ref),
    )
}

#[derive(Clone, Copy)]
struct Frame {
    directory: u64,
    path_len: usize,
    next: usize,
}
// Observe a unique index key. Strict collation and one traversal of
// every directory prove uniqueness; a nonzero remainder proves omission.
fn observe_name(
    reached: &mut [u8],
    pending: &mut [u8],
    record: u32,
    total: u8,
) -> Result<(), Error> {
    if !(1..=MAX_NAMES).contains(&total) {
        return Err(Error::Corrupt);
    }
    let at = record as usize / 2;
    let shift = (record & 1) * 4;
    let old = (pending[at] >> shift) & 15;
    let remaining = if bit(reached, record) {
        old.checked_sub(1).ok_or(Error::Corrupt)?
    } else {
        set(reached, record, true);
        total - 1
    };
    pending[at] = (pending[at] & !(15 << shift)) | (remaining << shift);
    Ok(())
}
fn validate_tree(
    device: &mut impl Block,
    meta: &mut ReadMeta,
    cache: &mut IndexCache,
    pending: &mut [u8],
    letter: u16,
) -> Result<usize, Error> {
    pending.fill(0);
    let mut stack = [Frame {
        directory: meta.root,
        path_len: MOUNT_PREFIX.len() + 2,
        next: 0,
    }; DIRECTORY_DEPTH];
    let mut depth = 1;
    let mut count = 0;
    while depth != 0 {
        let frame = &mut stack[depth - 1];
        load_directory(device, meta, cache, frame.directory)?;
        let Some((child_ref, key)) = cache.at(device, frame.next)? else {
            depth -= 1;
            continue;
        };
        frame.next += 1;
        if q(key, 0) != frame.directory {
            return Err(Error::Corrupt);
        }
        let child = meta.number(child_ref)?;
        if child < FIRST_USER_RECORD {
            // Reserved metadata keys are legal only in the real root.
            if frame.directory != meta.root {
                return Err(Error::Corrupt);
            }
            let record = read_record(device, &meta.mft, child)?;
            if reference(child, &record) != child_ref || q(&record, 32) != 0 {
                return Err(Error::Corrupt);
            }
            continue;
        }
        let is_alias = key[65] == 2;
        let (entry, _, short, total) =
            read_entry(device, meta, letter, child_ref, key, frame.directory)?;
        if short[0] != 0 {
            let (other_name, namespace) = if is_alias {
                (entry.name, 1)
            } else {
                (Name::new(short_units(&short))?, 2)
            };
            let cursor = cache
                .find(device, other_name, false, meta.upcase)?
                .ok_or(Error::Corrupt)?;
            let (other_ref, other_key) = cache.at(device, cursor)?.ok_or(Error::Corrupt)?;
            if other_ref != child_ref
                || other_key[65] != namespace
                || q(other_key, 0) != frame.directory
            {
                return Err(Error::Corrupt);
            }
        }
        observe_name(meta.reached, pending, child, total)?;
        if is_alias {
            // Only the long name owns the logical child and recursive walk.
            continue;
        }
        let path_len = frame.path_len + 1 + entry.name.unit_len();
        if path_len > 512 {
            return Err(Error::Unsupported);
        }
        count += 1;
        if entry.basic.attributes & 16 != 0 {
            if depth == DIRECTORY_DEPTH {
                return Err(Error::Unsupported);
            }
            stack[depth] = Frame {
                directory: child_ref,
                path_len,
                next: 0,
            };
            depth += 1;
        }
    }
    if pending.iter().any(|&b| b != 0) {
        return Err(Error::Corrupt);
    }
    check_reachability(device, meta)?;
    Ok(count)
}

pub struct NtfsReadStorage {
    index: IndexCache,
    mft_bitmap: [u8; RECORD_BITMAP],
    reached: [u8; RECORD_BITMAP],
    pending: [u8; PENDING_BYTES],
    security_ids: [u32; MAX_READ_SECURITY_IDS],
    upcase: [u16; UPCASE_UNITS],
}
impl NtfsReadStorage {
    pub const fn new() -> Self {
        Self {
            index: IndexCache::new(),
            mft_bitmap: [0; RECORD_BITMAP],
            reached: [0; RECORD_BITMAP],
            pending: [0; PENDING_BYTES],
            security_ids: [0; MAX_READ_SECURITY_IDS],
            upcase: [0; UPCASE_UNITS],
        }
    }
}
pub struct ReadOnlyNtfs<'a, D> {
    free: u32,
    device: D,
    pub layout: Layout,
    meta: ReadMeta<'a>,
    index: &'a mut IndexCache,
    count: usize,
    letter: u16,
}
impl<'a, D: Block> ReadOnlyNtfs<'a, D> {
    pub fn claim_bytes(device: &mut D, layout: Layout) -> Result<usize, Error> {
        let (count, _, _) = geometry(device, layout, true)?;
        Ok((count as usize).div_ceil(8))
    }

    pub fn mount(
        mut device: D,
        layout: Layout,
        letter: u16,
        storage: &'a mut NtfsReadStorage,
        claims: &mut [u8],
    ) -> Result<Self, (D, Error)> {
        storage.index.directory = None;
        let (metadata, label) = match admit_metadata(
            &mut device,
            layout,
            Some(ReadAdmission {
                claims,
                mft_bitmap: &mut storage.mft_bitmap,
                security_ids: &mut storage.security_ids,
            }),
        ) {
            Ok(value) => value,
            Err(error) => return Err((device, error)),
        };
        if let Err(error) = load_upcase(&mut device, &metadata, &mut storage.upcase) {
            return Err((device, error));
        }
        let mut meta = match ReadMeta::new(
            &mut device,
            &metadata,
            &storage.mft_bitmap,
            &mut storage.reached,
            &storage.security_ids[..metadata.read_id_count],
            &storage.upcase,
        ) {
            Ok(value) => value,
            Err(error) => return Err((device, error)),
        };
        let count = match validate_tree(
            &mut device,
            &mut meta,
            &mut storage.index,
            &mut storage.pending,
            letter,
        ) {
            Ok(value) => value,
            Err(error) => return Err((device, error)),
        };
        Ok(Self {
            device,
            layout: Layout { label, ..layout },
            free: metadata.cluster_count - foreign::used_clusters(claims, metadata.cluster_count),
            meta,
            index: &mut storage.index,
            count,
            letter,
        })
    }
    fn load_directory(&mut self, directory: u64) -> Result<(), Error> {
        if directory != self.meta.root {
            self.meta.visible(directory)?;
        }
        load_directory(&mut self.device, &self.meta, self.index, directory)
    }
    fn metadata_at(
        &mut self,
        directory: u64,
        cursor: usize,
        include_alias: bool,
    ) -> Result<Option<(Entry, usize, u64, [u16; 12])>, Error> {
        let Some((file_ref, key)) = self.index.at(&mut self.device, cursor)? else {
            return Ok(None);
        };
        if (file_ref & REF_MASK) < u64::from(FIRST_USER_RECORD) || !include_alias && key[65] == 2 {
            return Ok(None);
        }
        self.meta.visible(file_ref)?;
        let (entry, allocation, short, _) = read_entry(
            &mut self.device,
            &self.meta,
            self.letter,
            file_ref,
            key,
            directory,
        )?;
        Ok(Some((entry, allocation, file_ref, short)))
    }
    pub fn lookup(
        &mut self,
        path: &[u16],
        insensitive: bool,
        canonical: &mut [u16; 512],
    ) -> Result<(Entry, usize, usize), LookupError> {
        resolve_path(
            self.letter,
            self.meta.root,
            path,
            insensitive,
            canonical,
            Name::unicode,
            |directory, name, insensitive| {
                self.load_directory(directory)?;
                let Some(cursor) =
                    self.index
                        .find(&mut self.device, name, insensitive, self.meta.upcase)?
                else {
                    return Ok(None);
                };
                Ok(self.metadata_at(directory, cursor, true)?.map(
                    |(entry, allocation, file_ref, _)| {
                        (
                            entry,
                            (entry.basic.attributes & 16 != 0).then_some(file_ref),
                            allocation,
                        )
                    },
                ))
            },
        )
    }
    pub fn directory_next(
        &mut self,
        id: Option<u64>,
        cursor: usize,
    ) -> Result<Option<(Entry, usize, u64)>, Error> {
        Ok(self
            .directory_next_with_short(id, cursor)?
            .map(|(entry, next, allocation, _)| (entry, next, allocation)))
    }
    pub fn directory_next_with_short(
        &mut self,
        id: Option<u64>,
        cursor: usize,
    ) -> Result<Option<(Entry, usize, u64, [u16; 12])>, Error> {
        let directory = match id {
            None => self.meta.root,
            Some(id) => file_reference(self.letter, id)?,
        };
        self.load_directory(directory)?;
        for i in cursor..self.index.count {
            // Enumerate the long name once, including its alternate name.
            if let Some((entry, allocation, _, short)) = self.metadata_at(directory, i, false)? {
                return Ok(Some((entry, i + 1, allocation as u64, short)));
            }
        }
        Ok(None)
    }
    pub fn count(&self) -> usize {
        self.count
    }
    pub fn space(&self) -> (u32, u32, u32) {
        (
            self.meta.cluster_count,
            self.free,
            (CLUSTER / super::SECTOR) as u32,
        )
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
        let file_ref = file_reference(self.letter, id)?;
        let number = self.meta.visible(file_ref)?;
        let mft = read_record(&mut self.device, &self.meta.mft, number)?;
        if reference(number, &mft) != file_ref || q(&mft, 32) != 0 {
            return Err(Error::Corrupt);
        }
        if w(&mft, 22) != 1 {
            return Err(Error::Unsupported);
        }
        let attr = find(&mft, DATA, "")?;
        plain_stream(attr, self.meta.cluster_count)?;
        let length = usize::try_from(attr.size()).map_err(|_| Error::Unsupported)?;
        if length > foreign::CAPACITY {
            return Err(Error::Unsupported);
        }
        action(length, &mut |offset, output| {
            if offset
                .checked_add(output.len())
                .is_none_or(|end| end > length)
            {
                return Err(Error::Range);
            }
            let valid = (attr.initialized() as usize)
                .saturating_sub(offset)
                .min(output.len());
            if valid != 0 {
                attr.read(
                    &mut self.device,
                    self.meta.cluster_count,
                    offset as u64,
                    &mut output[..valid],
                )?;
            }
            output[valid..].fill(0);
            Ok(())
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
    pub fn flush(&mut self) -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::super::super::storage::SECTOR;
    use super::super::RecordAddress;
    use super::*;
    fn ascii_upcase() -> std::boxed::Box<[u16; UPCASE_UNITS]> {
        std::vec::Vec::from_iter((0..UPCASE_UNITS).map(|i| {
            if i < 128 {
                u16::from((i as u8).to_ascii_uppercase())
            } else {
                i as u16
            }
        }))
        .into_boxed_slice()
        .try_into()
        .ok()
        .unwrap()
    }
    #[test]
    fn all_names_must_be_observed_and_counts_do_not_overlap() {
        let mut reached = [0; 2];
        let mut pending = [0; 8];
        assert_eq!(observe_name(&mut reached, &mut pending, 2, 3), Ok(()));
        assert_eq!(observe_name(&mut reached, &mut pending, 3, 2), Ok(()));
        assert_eq!(pending[1], 0x12);
        assert_eq!(observe_name(&mut reached, &mut pending, 3, 2), Ok(()));
        assert_eq!(pending[1], 2);
        assert_eq!(
            observe_name(&mut reached, &mut pending, 3, 2),
            Err(Error::Corrupt)
        );
        assert_eq!(observe_name(&mut reached, &mut pending, 2, 3), Ok(()));
        assert_eq!(pending[1], 1);
        assert_eq!(observe_name(&mut reached, &mut pending, 2, 3), Ok(()));
        assert!(pending.iter().all(|&b| b == 0));
    }

    #[test]
    fn upcase_validation_and_unicode_component_boundaries() {
        let mut table = ascii_upcase();
        table[0xe9] = 0xc9;
        assert_eq!(validate_upcase(&table), Ok(()));
        table[0xc9] = 0xe9;
        assert_eq!(validate_upcase(&table), Err(Error::Unsupported));
        table[0xc9] = 0xc9;
        table[0xd800] = 65;
        assert_eq!(validate_upcase(&table), Err(Error::Unsupported));
        table[0xd800] = 0xd800;
        table[0xe9] = 0xd800;
        assert_eq!(validate_upcase(&table), Err(Error::Unsupported));

        let name = Name::unicode(&[0x754c; 255]).unwrap();
        assert_eq!(name.unit_len(), 255);
        assert_eq!(name.as_str().len(), 765);
        assert!(name.units().eq([0x754c; 255]));
        assert!(Name::unicode(&[0x754c; 256]).is_err());
        assert!(Name::unicode(&[0xd800]).is_err());
        assert!(Name::unicode(&[0xdc00]).is_err());
        assert!(Name::unicode(&[0xe9, 92]).is_err());
        assert!(Name::unicode(&[0xe9, 46]).is_err());
        assert!(Name::new(&[0xe9]).is_err()); // other owners remain ASCII
        assert!(
            Name::unicode(&[0xd83d, 0xde42])
                .unwrap()
                .units()
                .eq([0xd83d, 0xde42])
        );
    }

    struct Memory(std::vec::Vec<[u8; SECTOR]>);
    impl Memory {
        fn new() -> Self {
            Self(std::vec![[0; SECTOR]; 32 * CLUSTER / SECTOR])
        }
    }
    impl Block for Memory {
        fn sectors(&self) -> u64 {
            self.0.len() as u64
        }
        fn read(&mut self, n: u64, out: &mut [u8; SECTOR]) -> Result<(), Error> {
            *out = *self.0.get(n as usize).ok_or(Error::Range)?;
            Ok(())
        }
        fn write(&mut self, n: u64, bytes: &[u8; SECTOR]) -> Result<(), Error> {
            *self.0.get_mut(n as usize).ok_or(Error::Range)? = *bytes;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Error> {
            Ok(())
        }
    }
    #[test]
    fn mft_map_reads_records_in_logical_order_across_scrambled_runs() {
        let mut attribute = [0u8; 80];
        attribute[8] = 1;
        pq(&mut attribute, 24, 3);
        pw(&mut attribute, 32, 64);
        pq(&mut attribute, 40, 4 * CLUSTER as u64);
        pq(&mut attribute, 48, 15 * RECORD as u64);
        pq(&mut attribute, 56, 15 * RECORD as u64);
        // Four VCNs: one at LCN4, two at LCN20, one at LCN10.
        attribute[64..74].copy_from_slice(&[0x11, 1, 4, 0x11, 2, 16, 0x11, 1, 246, 0]);
        let stream = |bytes| Attr {
            at: 0,
            bytes,
            kind: DATA,
            nonresident: true,
        };
        let map = RunMap::admit(stream(&attribute), 32).unwrap();
        assert!(map.single().is_err());
        let mut disk = Memory::new();
        for (number, lcn, slot) in [
            (0, 4, 0),
            (3, 4, 3),
            (4, 20, 0),
            (11, 21, 3),
            (12, 10, 0),
            (14, 10, 2),
        ] {
            let mut record = empty_record(number, 7, 0);
            let offset = lcn * CLUSTER as u64 + slot * RECORD as u64;
            write_at(&mut disk, offset, &protect(&mut record).unwrap()).unwrap();
            assert_eq!((&map).record_offset(number), Ok(offset));
            assert_eq!(read_record(&mut disk, &map, number).unwrap(), record);
        }
        assert_eq!(read_record(&mut disk, &map, 15), Err(Error::Corrupt));
        let mut bad = attribute;
        bad[72] = 0; // overlap the preceding run
        assert!(matches!(
            RunMap::admit(stream(&bad), 32),
            Err(Error::Corrupt)
        ));
        let mut bad = attribute;
        bad[67] = 0x01; // sparse records are never a valid MFT map
        assert!(RunMap::admit(stream(&bad), 32).is_err());
        let mut bad = attribute;
        bad[69] = 30; // beyond device cluster count
        assert!(matches!(
            RunMap::admit(stream(&bad), 32),
            Err(Error::Corrupt)
        ));
        let mut bad = attribute;
        pq(&mut bad, 40, 5 * CLUSTER as u64);
        assert!(matches!(
            RunMap::admit(stream(&bad), 32),
            Err(Error::Corrupt)
        ));
    }

    fn index_entry(data: &mut [u8], at: usize, letter: Option<u8>, child: Option<u64>) -> usize {
        let (key, len) = if let Some(letter) = letter {
            filename(
                foreign::Name::new(&[u16::from(letter)]).unwrap(),
                0x1000000000005,
                Basic {
                    times: [0; 4],
                    attributes: 32,
                },
                0,
                0,
            )
        } else {
            ([0; FILENAME_MAX], 0)
        };
        let length = align8(16 + len + if child.is_some() { 8 } else { 0 });
        pq(data, at, 0x1000000000000 | u64::from(letter.unwrap_or(0)));
        pw(data, at + 8, length as u16);
        pw(data, at + 10, len as u16);
        pw(
            data,
            at + 12,
            u16::from(child.is_some()) | if letter.is_none() { 2 } else { 0 },
        );
        data[at + 16..at + 16 + len].copy_from_slice(&key[..len]);
        if let Some(vcn) = child {
            pq(data, at + length - 8, vcn);
        }
        at + length
    }
    fn write_leaf(device: &mut Memory, physical: u32, vcn: u64, letter: u8) {
        let mut block = [0; INDEX];
        block[..4].copy_from_slice(b"INDX");
        pw(&mut block, 4, 40);
        pw(&mut block, 6, 9);
        pq(&mut block, 16, vcn);
        let end = index_entry(&mut block, 64, Some(letter), None);
        let end = index_entry(&mut block, end, None, None);
        pd(&mut block, 24, 40);
        pd(&mut block, 28, (end - 24) as u32);
        pd(&mut block, 32, (INDEX - 24) as u32);
        let bytes = protect(&mut block).unwrap();
        write_at(device, u64::from(physical) * CLUSTER as u64, &bytes).unwrap();
    }
    #[test]
    fn directory_tree_orders_separators_and_children_and_refuses_bad_links() {
        let mut disk = Memory::new();
        let mut attr = [0; 72];
        pd(&mut attr, 0, INDEX_ALLOCATION);
        pd(&mut attr, 4, 72);
        attr[8] = 1;
        pq(&mut attr, 24, 1);
        pw(&mut attr, 32, 64);
        for at in [40, 48, 56] {
            pq(&mut attr, at, 8192);
        }
        attr[64..68].copy_from_slice(&[0x11, 2, 2, 0]);
        let allocation = Attr {
            at: 0,
            bytes: &attr,
            kind: INDEX_ALLOCATION,
            nonresident: true,
        };
        let mut root = [0; 256];
        let end = index_entry(&mut root, 32, Some(b'M'), Some(0));
        let last = index_entry(&mut root, end, None, Some(1));
        pd(&mut root, 16, 16);
        pd(&mut root, 20, (last - 16) as u32);
        pd(&mut root, 24, 240);
        root[28] = 1;
        let upcase = ascii_upcase();
        for case in 0..5 {
            write_leaf(&mut disk, 2, 0, b'A');
            write_leaf(
                &mut disk,
                3,
                if case == 2 { 0 } else { 1 },
                if case == 3 { b'B' } else { b'Z' },
            );
            let mut root = root;
            if case == 1 {
                pq(&mut root, last - 8, 0);
            }
            if case == 4 {
                disk.0[3 * CLUSTER / SECTOR][510] ^= 1;
            }
            let mut cache = IndexCache::new();
            cache
                .begin(&root, Some(RunMap::admit(allocation, 32).unwrap()))
                .unwrap();
            let (result, visited) = {
                let mut walk = IndexWalk {
                    active: core::array::from_fn(|i| if i == 0 { 3 } else { 0 }),
                    visited: [0; INDEX_BITMAP],
                    previous: [0; FILENAME_MAX],
                    previous_len: 0,
                    leaf_depth: None,
                    cache: &mut cache,
                    upcase: &upcase,
                };
                let result = walk.walk(&mut disk, &root, index_node(&root, 16, 32).unwrap(), 0, 0);
                (result, walk.visited)
            };
            if case == 0 {
                assert_eq!(result, Ok(()));
                assert_eq!(visited[0], 3);
                assert!(visited[1..].iter().all(|&b| b == 0));
                assert_eq!(cache.count, 3);
                let actual: std::vec::Vec<_> = (0..cache.count)
                    .map(|i| cache.at(&mut disk, i).unwrap().unwrap().1[66])
                    .collect();
                assert_eq!(actual, b"AMZ");
                assert_eq!(
                    cache.find(&mut disk, Name::new(&[b'm' as u16]).unwrap(), true, &upcase),
                    Ok(Some(1))
                );
                assert_eq!(
                    cache.find(
                        &mut disk,
                        Name::new(&[b'm' as u16]).unwrap(),
                        false,
                        &upcase
                    ),
                    Ok(None)
                );
                assert_eq!(
                    cache.find(&mut disk, Name::new(&[b'N' as u16]).unwrap(), true, &upcase),
                    Ok(None)
                );
            } else {
                assert_eq!(result, Err(Error::Corrupt));
            }
        }
    }
    #[test]
    fn directory_cache_reloads_high_vcn_and_detects_failed_refill() {
        let mut disk = Memory(std::vec![[0; SECTOR]; 258 * CLUSTER / SECTOR]);
        let map = RunMap::from_extent(Extent {
            lcn: 1,
            clusters: 256,
        });
        let mut root = [0; 256];
        let end = index_entry(&mut root, 32, Some(b'M'), Some(0));
        let last = index_entry(&mut root, end, None, Some(255));
        pd(&mut root, 16, 16);
        pd(&mut root, 20, (last - 16) as u32);
        pd(&mut root, 24, 240);
        root[28] = 1;
        write_leaf(&mut disk, 1, 0, b'A');
        write_leaf(&mut disk, 256, 255, b'Z');
        let mut cache = IndexCache::new();
        cache.begin(&root, Some(map)).unwrap();
        let upcase = ascii_upcase();
        let mut active = [0; INDEX_BITMAP];
        set(&mut active, 0, true);
        set(&mut active, 255, true);
        {
            let mut walk = IndexWalk {
                active,
                visited: [0; INDEX_BITMAP],
                previous: [0; FILENAME_MAX],
                previous_len: 0,
                leaf_depth: None,
                cache: &mut cache,
                upcase: &upcase,
            };
            walk.walk(&mut disk, &root, index_node(&root, 16, 32).unwrap(), 0, 0)
                .unwrap();
            assert_eq!(walk.visited, active);
        }
        // Eight additional blocks evict both items; the stored positions
        // still resolve to logical VCNs including the last bitmap bit.
        for vcn in 1..=INDEX_CACHE_BLOCKS {
            write_leaf(&mut disk, vcn as u32 + 1, vcn as u64, b'B');
            let mut data = [0; INDEX];
            cache.read_block(&mut disk, vcn, &mut data).unwrap();
            cache.remember(vcn, &data);
        }
        assert!(cache.blocks.iter().all(|b| b.vcn != Some(255)));
        assert_eq!(cache.at(&mut disk, 0).unwrap().unwrap().1[66], b'A');
        assert_eq!(cache.at(&mut disk, 2).unwrap().unwrap().1[66], b'Z');
        // An I/O/USA failure on a later cache miss must not authenticate
        // data under the new key or retain a failed replacement.
        cache
            .blocks
            .iter_mut()
            .find(|b| b.vcn == Some(255))
            .unwrap()
            .vcn = None;
        disk.0[256 * CLUSTER / SECTOR][510] ^= 1;
        assert!(matches!(cache.at(&mut disk, 2), Err(Error::Corrupt)));
        assert!(cache.blocks.iter().all(|b| b.vcn != Some(255)));
        assert_eq!(cache.at(&mut disk, 0).unwrap().unwrap().1[66], b'A');
    }

    #[test]
    fn reachability_bitmap_and_file_references_reject_omissions_and_stale_sequences() {
        let mut disk = Memory::new();
        let mft = Extent {
            lcn: 1,
            clusters: 8,
        };
        let root = (5u64 << 48) | 5;
        let file_ref = (7u64 << 48) | 24;
        let mut record = file_record(
            file_ref,
            0,
            256,
            root,
            Name::new(&[b'A' as u16]).unwrap(),
            Basic {
                times: [0; 4],
                attributes: 32,
            },
            DataValue::Resident(b"a"),
        )
        .unwrap();
        write_at(
            &mut disk,
            mft.offset() + 24 * RECORD as u64,
            &protect(&mut record).unwrap(),
        )
        .unwrap();
        let mut mft_bitmap = [0; 4];
        let mut reached = [0; 4];
        set(&mut mft_bitmap, 5, true);
        set(&mut mft_bitmap, 24, true);
        let meta = ReadMeta {
            mft: RunMap::from_extent(mft),
            cluster_count: 32,
            records: 32,
            mft_bitmap: &mft_bitmap,
            reached: &mut reached,
            ids: &[256],
            upcase: &ascii_upcase(),
            root,
        };
        assert_eq!(check_reachability(&mut disk, &meta), Err(Error::Corrupt));
        assert_eq!(meta.visible(file_ref), Err(Error::Missing));
        set(meta.reached, 24, true);
        assert_eq!(check_reachability(&mut disk, &meta), Ok(()));
        let id = identifier(b'D' as u16, file_ref);
        assert_eq!(file_reference(b'D' as u16, id), Ok(file_ref));
        assert_eq!(file_reference(b'E' as u16, id), Err(Error::Missing));
        assert_eq!(meta.visible(file_ref), Ok(24));
        assert!(meta.load(&mut disk, file_ref).is_ok());
        assert!(matches!(
            meta.load(&mut disk, file_ref + (1 << 48)),
            Err(Error::Corrupt)
        ));
    }
    fn resident(
        record: &mut [u8; RECORD],
        at: usize,
        kind: u32,
        instance: u16,
        name: &[u8],
        value: &[u8],
    ) -> usize {
        let value_at = align8(24 + name.len());
        let len = align8(value_at + value.len());
        let a = &mut record[at..at + len];
        a.fill(0);
        pd(a, 0, kind);
        pd(a, 4, len as u32);
        a[9] = (name.len() / 2) as u8;
        pw(a, 10, 24);
        pw(a, 14, instance);
        pd(a, 16, value.len() as u32);
        pw(a, 20, value_at as u16);
        a[24..24 + name.len()].copy_from_slice(name);
        a[value_at..value_at + value.len()].copy_from_slice(value);
        pd(record, at + len, END);
        pd(record, 24, (at + len + 8) as u32);
        at + len
    }
    #[test]
    fn directory_attribute_list_requires_unique_complete_sequence_checked_membership() {
        let mft = Extent {
            lcn: 1,
            clusters: 1,
        };
        let base_ref = 1u64 << 48;
        let ext_ref = (2u64 << 48) | 1;
        let i30 = b"$\0I\x003\x000\x00";
        for case in 0..5 {
            let mut device = Memory::new();
            let mut list = [0; 72];
            pd(&mut list, 0, STANDARD);
            pw(&mut list, 4, 32);
            pq(&mut list, 16, base_ref);
            pd(&mut list, 32, INDEX_ROOT);
            pw(&mut list, 36, 40);
            list[38] = 4;
            list[39] = 26;
            pq(
                &mut list,
                48,
                if case == 1 {
                    ext_ref + (1 << 48)
                } else {
                    ext_ref
                },
            );
            pw(&mut list, 56, 3);
            list[58..66].copy_from_slice(i30);
            if case == 2 {
                pd(&mut list, 32, STANDARD);
                list[38] = 0;
                pq(&mut list, 48, base_ref);
                pw(&mut list, 56, 0);
            }
            if case == 4 {
                pq(&mut list, 40, 1);
            }
            let mut base = empty_record(0, 1, 0);
            pw(&mut base, 22, 3);
            pw(&mut base, 18, 1);
            let end = resident(&mut base, 56, STANDARD, 0, &[], &[0; 48]);
            resident(&mut base, end, ATTRIBUTE_LIST, 1, &[], &list);
            let mut ext = empty_record(1, 2, 0);
            pw(&mut ext, 22, 1);
            pq(
                &mut ext,
                32,
                if case == 3 { base_ref + 1 } else { base_ref },
            );
            resident(&mut ext, 56, INDEX_ROOT, 3, i30, &[0; 32]);
            write_at(&mut device, mft.offset(), &protect(&mut base).unwrap()).unwrap();
            write_at(
                &mut device,
                mft.offset() + RECORD as u64,
                &protect(&mut ext).unwrap(),
            )
            .unwrap();
            let result = RecordSet::load(&mut device, &RunMap::from_extent(mft), 32, 2, &[3], 0);
            if case == 0 {
                let set = result.ok().unwrap();
                assert_eq!(set.count, 2);
                assert!(set.find(INDEX_ROOT, "$I30").unwrap().is_some());
            } else {
                assert_eq!(
                    result.err(),
                    Some(if case == 4 {
                        Error::Unsupported
                    } else {
                        Error::Corrupt
                    })
                );
            }
        }
    }
}
