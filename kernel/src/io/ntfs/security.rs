//! Validate the read-only $Secure:$SII index rather than inferring entries
//! from unallocated or stale bytes in the paired $SDS blocks. This validates
//! descriptor identity and shape; it does not implement NTFS ACL enforcement.
use super::{
    super::storage::{Block, Error},
    RunMap, bit,
    format::*,
    readonly::{
        INDEX_BITMAP, INDEX_BLOCKS, INDEX_DEPTH, IndexNode, index_node, plain_stream,
        validate_security_descriptor,
    },
    set,
};
const SDS_BLOCK: u64 = 0x40000;
const MAX_SDS_BYTES: u64 = 64 * 1024 * 1024;

fn optional<'a>(
    record: &'a [u8; RECORD],
    kind: u32,
    name: &str,
) -> Result<Option<Attr<'a>>, Error> {
    match find(record, kind, name) {
        Ok(a) => Ok(Some(a)),
        Err(Error::Missing) => Ok(None),
        Err(e) => Err(e),
    }
}

struct SecurityWalk<'a> {
    sds: Attr<'a>,
    clusters: u32,
    allocation: Option<RunMap>,
    active: [u8; INDEX_BITMAP],
    visited: [u8; INDEX_BITMAP],
    ids: &'a mut [u32],
    count: usize,
    leaf_depth: Option<usize>,
}
impl SecurityWalk<'_> {
    fn entry(&mut self, device: &mut impl Block, entry: &[u8]) -> Result<(), Error> {
        let id = d(entry, 16);
        let metadata = &entry[20..40];
        let offset = q(metadata, 8);
        let size = u64::from(d(metadata, 16));
        let primary = offset % (SDS_BLOCK * 2);
        if id < 256
            || d(metadata, 4) != id
            || self.count != 0 && self.ids[self.count - 1] >= id
            || offset & 15 != 0
            || primary >= SDS_BLOCK
            || size < 40
            || size > CLUSTER as u64
            || size & 3 != 0
            || primary + size > SDS_BLOCK
            || offset
                .checked_add(SDS_BLOCK + size)
                .is_none_or(|end| end > self.sds.size())
        {
            return Err(Error::Corrupt);
        }
        if self.count == self.ids.len() {
            return Err(Error::Full);
        }
        let mut a = [0; CLUSTER];
        let mut b = [0; CLUSTER];
        let size = size as usize;
        self.sds
            .read(device, self.clusters, offset, &mut a[..size])?;
        self.sds
            .read(device, self.clusters, offset + SDS_BLOCK, &mut b[..size])?;
        if &a[..20] != metadata || a[..size] != b[..size] {
            return Err(Error::Corrupt);
        }
        let descriptor = &a[20..size];
        validate_security_descriptor(descriptor)?;
        let hash = descriptor.chunks_exact(4).fold(0u32, |acc, word| {
            acc.rotate_left(3)
                .wrapping_add(u32::from_le_bytes(word.try_into().unwrap()))
        });
        if hash != d(metadata, 0) {
            return Err(Error::Corrupt);
        }
        self.ids[self.count] = id;
        self.count += 1;
        Ok(())
    }
    fn walk(
        &mut self,
        device: &mut impl Block,
        data: &[u8],
        node: IndexNode,
        depth: usize,
    ) -> Result<(), Error> {
        if !node.internal {
            if self.leaf_depth.is_some_and(|level| level != depth) {
                return Err(Error::Corrupt);
            }
            self.leaf_depth = Some(depth);
        }
        let mut at = node.start;
        loop {
            if at + 16 > node.end {
                return Err(Error::Corrupt);
            }
            let len = usize::from(w(data, at + 8));
            let flags = w(data, at + 12);
            let last = flags & 2 != 0;
            let child = flags & 1 != 0;
            let base = if last { 16 } else { 40 };
            if flags & !3 != 0
                || child != node.internal
                || len != base + if child { 8 } else { 0 }
                || at + len > node.end
                || w(data, at + 10) != if last { 0 } else { 4 }
                || last && at + len != node.end
            {
                return Err(Error::Corrupt);
            }
            let item = &data[at..at + len];
            if !last && (w(item, 0) != 20 || w(item, 2) != 20) {
                return Err(Error::Corrupt);
            }
            if child {
                let vcn = q(item, len - 8);
                if depth == INDEX_DEPTH || vcn >= INDEX_BLOCKS as u64 {
                    return Err(Error::Unsupported);
                }
                if !bit(&self.active, vcn as u32) || bit(&self.visited, vcn as u32) {
                    return Err(Error::Corrupt);
                }
                set(&mut self.visited, vcn as u32, true);
                let mut block = [0; INDEX];
                let map = self.allocation.as_ref().ok_or(Error::Corrupt)?;
                read_at(
                    device,
                    map.physical_offset(vcn * INDEX as u64, INDEX)?,
                    &mut block,
                )?;
                decode(&mut block, b"INDX")?;
                if q(&block, 16) != vcn {
                    return Err(Error::Corrupt);
                }
                let minimum = usize::from(w(&block, 4)) + 2 * usize::from(w(&block, 6));
                let node = index_node(&block, 24, minimum.max(40))?;
                self.walk(device, &block, node, depth + 1)?;
            }
            if last {
                return Ok(());
            }
            self.entry(device, item)?;
            at += len;
        }
    }
}

pub(super) fn read_ids(
    device: &mut impl Block,
    record: &[u8; RECORD],
    clusters: u32,
    ids: &mut [u32],
) -> Result<usize, Error> {
    let sds = find(record, DATA, "$SDS")?;
    plain_stream(sds, clusters)?;
    if !sds.nonresident || sds.initialized() != sds.size() || sds.size() > MAX_SDS_BYTES {
        return Err(Error::Unsupported);
    }
    let root = find(record, INDEX_ROOT, "$SII")?;
    if root.flags() != 0 {
        return Err(Error::Unsupported);
    }
    let root = root.resident()?;
    if root.len() < 32
        || d(root, 0) != 0
        || d(root, 4) != 0x10
        || d(root, 8) as usize != INDEX
        || root[12] != 1
    {
        return Err(Error::Unsupported);
    }
    let node = index_node(root, 16, 32)?;
    let allocation = optional(record, INDEX_ALLOCATION, "$SII")?;
    let bitmap = optional(record, BITMAP, "$SII")?;
    let mut active = [0; INDEX_BITMAP];
    let map = if node.internal {
        let data = allocation.ok_or(Error::Corrupt)?;
        let bitmap = bitmap.ok_or(Error::Corrupt)?;
        plain_stream(bitmap, clusters)?;
        if data.size() == 0
            || data.size() % INDEX as u64 != 0
            || data.size() > (INDEX_BLOCKS * INDEX) as u64
            || bitmap.size() == 0
            || bitmap.size() > INDEX_BITMAP as u64
            || bitmap.initialized() != bitmap.size()
        {
            return Err(Error::Unsupported);
        }
        bitmap.read(device, clusters, 0, &mut active[..bitmap.size() as usize])?;
        let n = (data.size() / INDEX as u64) as u32;
        if bitmap.size() * 8 < u64::from(n)
            || active.iter().all(|&b| b == 0)
            || (n..INDEX_BLOCKS as u32).any(|vcn| bit(&active, vcn))
        {
            return Err(Error::Corrupt);
        }
        Some(RunMap::admit(data, clusters)?)
    } else {
        if allocation.is_some() || bitmap.is_some() {
            return Err(Error::Unsupported);
        }
        None
    };
    ids.fill(0);
    let mut walk = SecurityWalk {
        sds,
        clusters,
        allocation: map,
        active,
        visited: [0; INDEX_BITMAP],
        ids,
        count: 0,
        leaf_depth: None,
    };
    walk.walk(device, root, node, 0)?;
    if walk.visited != walk.active || walk.count == 0 {
        return Err(Error::Corrupt);
    }
    Ok(walk.count)
}
