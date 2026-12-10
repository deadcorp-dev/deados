//! NTFS 3.1 on-disk records for the bounded 512-byte-sector profile.
//! References: Microsoft FILE_RECORD_SEGMENT_HEADER and MS-FSCC attribute
//! types; public Linux-NTFS format documentation (attributes, run lists,
//! multi-sector fixups and directory index records).
use super::super::{
    Basic,
    foreign::Name,
    storage::{Block, Error, SECTOR},
};
use core::{cmp::Ordering, ops::Range};

pub(super) const CLUSTER: usize = 4096;
pub(super) const RECORD: usize = 1024;
pub(super) const INDEX: usize = 4096;
pub(super) const STANDARD: u32 = 0x10;
pub(super) const ATTRIBUTE_LIST: u32 = 0x20;
pub(super) const FILE_NAME: u32 = 0x30;
pub(super) const OBJECT_ID: u32 = 0x40;
pub(super) const SECURITY_DESCRIPTOR: u32 = 0x50;
pub(super) const VOLUME_NAME: u32 = 0x60;
pub(super) const VOLUME_INFO: u32 = 0x70;
pub(super) const DATA: u32 = 0x80;
pub(super) const INDEX_ROOT: u32 = 0x90;
pub(super) const INDEX_ALLOCATION: u32 = 0xa0;
pub(super) const BITMAP: u32 = 0xb0;
pub(super) const END: u32 = 0xffff_ffff;
pub(super) const REF_MASK: u64 = (1 << 48) - 1;
pub(super) const FILENAME_MAX: usize = 66 + 255 * 2;

pub(super) fn w(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
pub(super) fn d(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
pub(super) fn q(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
pub(super) fn pw(b: &mut [u8], o: usize, n: u16) {
    b[o..o + 2].copy_from_slice(&n.to_le_bytes());
}
pub(super) fn pd(b: &mut [u8], o: usize, n: u32) {
    b[o..o + 4].copy_from_slice(&n.to_le_bytes());
}
pub(super) fn pq(b: &mut [u8], o: usize, n: u64) {
    b[o..o + 8].copy_from_slice(&n.to_le_bytes());
}
pub(super) fn align8(n: usize) -> usize {
    (n + 7) & !7
}

pub(super) use super::super::storage::read_bytes as read_at;
pub(super) fn write_at(device: &mut impl Block, offset: u64, input: &[u8]) -> Result<(), Error> {
    if offset
        .checked_add(input.len() as u64)
        .is_none_or(|n| n > device.sectors().saturating_mul(SECTOR as u64))
    {
        return Err(Error::Range);
    }
    let mut done = 0;
    let mut sector = [0; SECTOR];
    while done < input.len() {
        let pos = offset + done as u64;
        let at = (pos % SECTOR as u64) as usize;
        let remaining = input.len() - done;
        let n = (SECTOR - at).min(remaining);
        if at == 0 && remaining >= SECTOR {
            let count = remaining / SECTOR * SECTOR;
            device.write_sectors(pos / SECTOR as u64, &input[done..done + count])?;
            done += count;
            continue;
        } else {
            device.read(pos / SECTOR as u64, &mut sector)?;
            sector[at..at + n].copy_from_slice(&input[done..done + n]);
            device.write(pos / SECTOR as u64, &sector)?;
        }
        done += n;
    }
    Ok(())
}

fn usa<const N: usize>(record: &[u8; N]) -> Result<(usize, usize), Error> {
    if N < SECTOR || N % SECTOR != 0 {
        return Err(Error::Corrupt);
    }
    let offset = usize::from(w(record, 4));
    let count = usize::from(w(record, 6));
    if offset < 8 || offset & 1 != 0 || count != N / SECTOR + 1 || offset + count * 2 > SECTOR - 2 {
        return Err(Error::Corrupt);
    }
    Ok((offset, count))
}
pub(super) fn decode<const N: usize>(
    record: &mut [u8; N],
    signature: &[u8; 4],
) -> Result<(), Error> {
    if &record[..4] != signature {
        return Err(Error::Corrupt);
    }
    let (offset, count) = usa(record)?;
    let sequence = w(record, offset);
    if sequence == 0 || sequence == u16::MAX {
        return Err(Error::Corrupt);
    }
    // Validate all sectors before restoring any trailer.
    for i in 1..count {
        if w(record, i * SECTOR - 2) != sequence {
            return Err(Error::Corrupt);
        }
    }
    for i in 1..count {
        let value = w(record, offset + i * 2);
        pw(record, i * SECTOR - 2, value);
    }
    Ok(())
}
pub(super) fn protect<const N: usize>(record: &mut [u8; N]) -> Result<[u8; N], Error> {
    let (offset, count) = usa(record)?;
    let sequence = match w(record, offset).wrapping_add(1) {
        0 | u16::MAX => 1,
        n => n,
    };
    pw(record, offset, sequence);
    for i in 1..count {
        let tail = w(record, i * SECTOR - 2);
        pw(record, offset + i * 2, tail);
    }
    let mut disk = *record;
    for i in 1..count {
        pw(&mut disk, i * SECTOR - 2, sequence);
    }
    Ok(disk)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Extent {
    pub lcn: u32,
    pub clusters: u32,
}
impl Extent {
    pub fn offset(self) -> u64 {
        u64::from(self.lcn) * CLUSTER as u64
    }
    pub fn bytes(self) -> u64 {
        u64::from(self.clusters) * CLUSTER as u64
    }
    pub fn end(self) -> u32 {
        self.lcn + self.clusters
    }
}
#[derive(Clone, Copy)]
pub(super) struct Attr<'a> {
    pub at: usize,
    pub bytes: &'a [u8],
    pub kind: u32,
    pub nonresident: bool,
}
impl<'a> Attr<'a> {
    pub fn flags(self) -> u16 {
        w(self.bytes, 12)
    }
    pub fn named(self, name: &str) -> bool {
        let count = self.bytes[9] as usize;
        let off = w(self.bytes, 10) as usize;
        count == name.len()
            && (count == 0
                || self.bytes[off..off + 2 * count]
                    .chunks_exact(2)
                    .zip(name.bytes())
                    .all(|(u, b)| u == [b, 0]))
    }
    pub fn resident(self) -> Result<&'a [u8], Error> {
        if self.nonresident {
            return Err(Error::Unsupported);
        }
        let off = w(self.bytes, 20) as usize;
        Ok(&self.bytes[off..off + d(self.bytes, 16) as usize])
    }
    pub fn value_at(self) -> Result<usize, Error> {
        self.resident()?;
        Ok(self.at + usize::from(w(self.bytes, 20)))
    }
    pub fn size(self) -> u64 {
        if self.nonresident {
            q(self.bytes, 48)
        } else {
            u64::from(d(self.bytes, 16))
        }
    }
    pub fn initialized(self) -> u64 {
        if self.nonresident {
            q(self.bytes, 56)
        } else {
            self.size()
        }
    }
    pub fn runs(self, cluster_count: u32) -> Result<Runs<'a>, Error> {
        if !self.nonresident || q(self.bytes, 16) != 0 {
            return Err(Error::Unsupported);
        }
        let last = q(self.bytes, 24);
        let off = w(self.bytes, 32) as usize;
        // Windows can retain an empty nonresident stream with HighestVcn = -1.
        let count = if last == u64::MAX {
            if q(self.bytes, 40) != 0
                || self.size() != 0
                || self.initialized() != 0
                || self.flags() != 0
                || self.bytes.get(off) != Some(&0)
            {
                return Err(Error::Corrupt);
            }
            0
        } else {
            last.checked_add(1).ok_or(Error::Corrupt)?
        };
        Ok(Runs {
            remaining: count,
            bytes: &self.bytes[off..],
            lcn: 0,
            cluster_count,
            done: false,
        })
    }
    pub fn extent(self, cluster_count: u32) -> Result<Extent, Error> {
        if self.flags() != 0 || self.initialized() != self.size() {
            return Err(Error::Unsupported);
        }
        let mut runs = self.runs(cluster_count)?;
        let extent = runs
            .next()
            .ok_or(Error::Corrupt)??
            .ok_or(Error::Unsupported)?;
        if runs.next().transpose()?.is_some()
            || extent.bytes() != q(self.bytes, 40)
            || self.size() > extent.bytes()
        {
            return Err(Error::Unsupported);
        }
        Ok(extent)
    }
    pub fn read(
        self,
        device: &mut impl Block,
        cluster_count: u32,
        offset: u64,
        output: &mut [u8],
    ) -> Result<(), Error> {
        if offset
            .checked_add(output.len() as u64)
            .is_none_or(|x| x > self.initialized())
        {
            return Err(Error::Range);
        }
        if !self.nonresident {
            let at = usize::try_from(offset).map_err(|_| Error::Range)?;
            output.copy_from_slice(&self.resident()?[at..at + output.len()]);
            return Ok(());
        }
        if self.flags() != 0 {
            return Err(Error::Unsupported);
        }
        let mut logical = 0;
        let mut done = 0;
        for run in self.runs(cluster_count)? {
            let extent = run?.ok_or(Error::Unsupported)?;
            let end = logical + extent.bytes();
            if offset + (done as u64) < end && done < output.len() {
                let at = (offset + done as u64)
                    .checked_sub(logical)
                    .ok_or(Error::Corrupt)?;
                let n = (output.len() - done).min((extent.bytes() - at) as usize);
                read_at(device, extent.offset() + at, &mut output[done..done + n])?;
                done += n;
                if done == output.len() {
                    return Ok(());
                }
            }
            logical = end;
        }
        if done == output.len() {
            Ok(())
        } else {
            Err(Error::Corrupt)
        }
    }
}
pub(super) struct Attrs<'a> {
    record: &'a [u8; RECORD],
    next: usize,
    used: usize,
    done: bool,
}
pub(super) fn attributes(record: &[u8; RECORD]) -> Result<Attrs<'_>, Error> {
    if q(record, 32) != 0 {
        return Err(Error::Corrupt);
    }
    attributes_of(record)
}
/// Parse a base or extent record; the caller of this variant must prove
/// the extent's base reference against its actual attribute list.
pub(super) fn attributes_of(record: &[u8; RECORD]) -> Result<Attrs<'_>, Error> {
    let used = d(record, 24) as usize;
    let at = w(record, 20) as usize;
    let (off, count) = usa(record)?;
    if &record[..4] != b"FILE"
        || d(record, 28) as usize != RECORD
        || at < off + count * 2
        || at & 7 != 0
        || used > RECORD
        || at + 4 > used
    {
        return Err(Error::Corrupt);
    }
    Ok(Attrs {
        record,
        next: at,
        used,
        done: false,
    })
}
impl<'a> Iterator for Attrs<'a> {
    type Item = Result<Attr<'a>, Error>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let result = (|| {
            let at = self.next;
            if at + 4 > self.used {
                return Err(Error::Corrupt);
            }
            let kind = d(self.record, at);
            if kind == END {
                self.done = true;
                return Ok(None);
            }
            if at + 24 > self.used {
                return Err(Error::Corrupt);
            }
            let len = d(self.record, at + 4) as usize;
            let end = at
                .checked_add(len)
                .filter(|&n| n <= self.used)
                .ok_or(Error::Corrupt)?;
            if len < 24 || len & 7 != 0 {
                return Err(Error::Corrupt);
            }
            let bytes = &self.record[at..end];
            let nonresident = match bytes[8] {
                0 => false,
                1 => true,
                _ => return Err(Error::Corrupt),
            };
            let min = if nonresident { 64 } else { 24 };
            if len < min {
                return Err(Error::Corrupt);
            }
            let name_count = bytes[9] as usize;
            let name_off = w(bytes, 10) as usize;
            if name_count != 0 && (name_off < min || name_off + 2 * name_count > len) {
                return Err(Error::Corrupt);
            }
            if nonresident {
                let off = w(bytes, 32) as usize;
                if off < 64 || off >= len || q(bytes, 56) > q(bytes, 48) {
                    return Err(Error::Corrupt);
                }
            } else {
                let off = w(bytes, 20) as usize;
                if off < 24
                    || off
                        .checked_add(d(bytes, 16) as usize)
                        .is_none_or(|n| n > len)
                {
                    return Err(Error::Corrupt);
                }
            }
            self.next = end;
            Ok(Some(Attr {
                at,
                bytes,
                kind,
                nonresident,
            }))
        })();
        match result {
            Ok(Some(a)) => Some(Ok(a)),
            Ok(None) => None,
            Err(e) => {
                self.done = true;
                Some(Err(e))
            }
        }
    }
}
pub(super) fn find<'a>(record: &'a [u8; RECORD], kind: u32, name: &str) -> Result<Attr<'a>, Error> {
    for attr in attributes(record)? {
        let a = attr?;
        if a.kind == kind && a.named(name) {
            return Ok(a);
        }
    }
    Err(Error::Missing)
}

pub(super) struct Runs<'a> {
    remaining: u64,
    bytes: &'a [u8],
    lcn: i64,
    cluster_count: u32,
    done: bool,
}
impl Iterator for Runs<'_> {
    type Item = Result<Option<Extent>, Error>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let result = (|| {
            let header = *self.bytes.first().ok_or(Error::Corrupt)?;
            if header == 0 {
                self.done = true;
                return if self.remaining == 0 {
                    Ok(None)
                } else {
                    Err(Error::Corrupt)
                };
            }
            let n = usize::from(header & 15);
            let o = usize::from(header >> 4);
            if n == 0 || n > 8 || o > 8 || self.bytes.len() < 1 + n + o {
                return Err(Error::Corrupt);
            }
            let mut length = [0; 8];
            length[..n].copy_from_slice(&self.bytes[1..1 + n]);
            let length = u64::from_le_bytes(length);
            if length == 0 || length > self.remaining {
                return Err(Error::Corrupt);
            }
            self.remaining -= length;
            let extent = if o == 0 {
                None
            } else {
                let delta_bytes = &self.bytes[1 + n..1 + n + o];
                let mut delta = [if delta_bytes[o - 1] & 128 != 0 {
                    255
                } else {
                    0
                }; 8];
                delta[..o].copy_from_slice(delta_bytes);
                self.lcn = self
                    .lcn
                    .checked_add(i64::from_le_bytes(delta))
                    .ok_or(Error::Corrupt)?;
                let lcn = u32::try_from(self.lcn).map_err(|_| Error::Corrupt)?;
                let clusters = u32::try_from(length).map_err(|_| Error::Corrupt)?;
                if lcn
                    .checked_add(clusters)
                    .is_none_or(|n| n > self.cluster_count)
                {
                    return Err(Error::Corrupt);
                }
                Some(Extent { lcn, clusters })
            };
            self.bytes = &self.bytes[1 + n + o..];
            Ok(Some(extent))
        })();
        match result {
            Ok(Some(e)) => Some(Ok(e)),
            Ok(None) => None,
            Err(e) => {
                self.done = true;
                Some(Err(e))
            }
        }
    }
}
fn run_bytes(extent: Extent, out: &mut [u8]) -> Result<usize, Error> {
    let len = extent.clusters.to_le_bytes();
    let lcn = u64::from(extent.lcn).to_le_bytes();
    let n = len.iter().rposition(|&x| x != 0).map_or(1, |i| i + 1);
    let mut o = lcn.iter().rposition(|&x| x != 0).map_or(1, |i| i + 1);
    if lcn[o - 1] & 128 != 0 {
        o += 1;
    }
    if extent.clusters == 0 || out.len() < 2 + n + o {
        return Err(Error::Full);
    }
    out.fill(0);
    out[0] = (n | (o << 4)) as u8;
    out[1..1 + n].copy_from_slice(&len[..n]);
    out[1 + n..1 + n + o].copy_from_slice(&lcn[..o]);
    Ok(2 + n + o)
}
pub(super) fn resize_mft(
    record: &mut [u8; RECORD],
    extent: Extent,
    data_size: u64,
) -> Result<(), Error> {
    let a = find(record, DATA, "")?;
    let at = a.at;
    let len = a.bytes.len();
    let runs = w(a.bytes, 32) as usize;
    let name = find(record, FILE_NAME, "")?.value_at()?;
    run_bytes(extent, &mut record[at + runs..at + len])?;
    pq(record, at + 24, u64::from(extent.clusters - 1));
    pq(record, at + 40, extent.bytes());
    pq(record, at + 48, data_size);
    pq(record, at + 56, data_size);
    pq(record, name + 40, extent.bytes());
    pq(record, name + 48, data_size);
    Ok(())
}

pub(super) fn filename(
    name: Name,
    parent: u64,
    basic: Basic,
    allocated: u64,
    length: u64,
) -> ([u8; FILENAME_MAX], usize) {
    let mut key = [0; FILENAME_MAX];
    pq(&mut key, 0, parent);
    let times = [
        basic.times[0],
        basic.times[2],
        basic.times[3],
        basic.times[1],
    ];
    for (i, t) in times.into_iter().enumerate() {
        pq(&mut key, 8 + 8 * i, t as u64);
    }
    pq(&mut key, 40, allocated);
    pq(&mut key, 48, length);
    pd(&mut key, 56, basic.attributes);
    let name = name.as_str().as_bytes();
    key[64] = name.len() as u8;
    key[65] = 1; // Win32 namespace; no DOS alias
    for (i, &b) in name.iter().enumerate() {
        pw(&mut key, 66 + 2 * i, u16::from(b));
    }
    (key, 66 + 2 * name.len())
}
pub(super) fn wide_key(key: &[u8]) -> Result<&[u8], Error> {
    if key.len() < 66 || key[64] == 0 || key.len() != 66 + 2 * usize::from(key[64]) || key[65] > 3 {
        return Err(Error::Corrupt);
    }
    let name = &key[66..];
    if key_units(name).any(|u| u == 0)
        || core::char::decode_utf16(key_units(name)).any(|c| c.is_err())
    {
        return Err(Error::Unsupported);
    }
    Ok(name)
}
pub(super) fn key_units(name: &[u8]) -> impl Iterator<Item = u16> + '_ {
    name.chunks_exact(2)
        .map(|u| u16::from_le_bytes([u[0], u[1]]))
}
pub(super) fn key_name(key: &[u8]) -> Result<&[u8], Error> {
    let name = wide_key(key)?;
    if name
        .chunks_exact(2)
        .any(|u| u[1] != 0 || u[0] == 0 || u[0] >= 128)
    {
        return Err(Error::Unsupported);
    }
    Ok(name)
}
pub(super) fn name_from_key(key: &[u8]) -> Result<Name, Error> {
    let bytes = key_name(key)?;
    let mut units = [0; 255];
    for (out, u) in units.iter_mut().zip(bytes.chunks_exact(2)) {
        *out = u16::from_le_bytes(u.try_into().unwrap());
    }
    Name::new(&units[..bytes.len() / 2])
}
pub(super) fn key_cmp(a: &[u8], b: &[u8]) -> Result<Ordering, Error> {
    // All admitted names and the actual volume upcase table were checked.
    let a = key_name(a)?;
    let b = key_name(b)?;
    Ok(a.chunks_exact(2)
        .map(|p| p[0].to_ascii_uppercase())
        .cmp(b.chunks_exact(2).map(|p| p[0].to_ascii_uppercase())))
}
pub(super) fn basic_from_si(si: &[u8]) -> Result<Basic, Error> {
    if si.len() != 72 {
        return Err(Error::Unsupported);
    }
    Ok(Basic {
        times: [
            q(si, 0) as i64,
            q(si, 24) as i64,
            q(si, 8) as i64,
            q(si, 16) as i64,
        ],
        attributes: d(si, 32),
    })
}

pub(super) enum DataValue<'a> {
    Resident(&'a [u8]),
    Nonresident(Extent, u64),
}
impl DataValue<'_> {
    pub fn length(&self) -> u64 {
        match self {
            Self::Resident(b) => b.len() as u64,
            Self::Nonresident(_, n) => *n,
        }
    }
    pub fn allocation(&self) -> u64 {
        match self {
            Self::Resident(b) => align8(b.len()) as u64,
            Self::Nonresident(e, _) => e.bytes(),
        }
    }
}
pub(super) fn empty_record(number: u32, sequence: u16, update: u16) -> [u8; RECORD] {
    let mut r = [0; RECORD];
    r[..4].copy_from_slice(b"FILE");
    pw(&mut r, 4, 48);
    pw(&mut r, 6, 3);
    pw(&mut r, 16, sequence);
    pw(&mut r, 20, 56);
    pd(&mut r, 24, 64);
    pd(&mut r, 28, RECORD as u32);
    pd(&mut r, 44, number);
    pw(&mut r, 48, update);
    pd(&mut r, 56, END);
    r
}
fn resident_attr(
    record: &mut [u8; RECORD],
    at: usize,
    kind: u32,
    id: u16,
    value: &[u8],
    indexed: bool,
) -> Result<usize, Error> {
    let len = align8(24 + value.len());
    if at + len + 8 > RECORD {
        return Err(Error::Full);
    }
    pd(record, at, kind);
    pd(record, at + 4, len as u32);
    pw(record, at + 14, id);
    pd(record, at + 16, value.len() as u32);
    pw(record, at + 20, 24);
    record[at + 22] = u8::from(indexed);
    record[at + 24..at + 24 + value.len()].copy_from_slice(value);
    Ok(at + len)
}
pub(super) fn file_record(
    reference: u64,
    update: u16,
    security: u32,
    parent: u64,
    name: Name,
    basic: Basic,
    data: DataValue<'_>,
) -> Result<[u8; RECORD], Error> {
    let mut r = empty_record(
        (reference & REF_MASK) as u32,
        (reference >> 48) as u16,
        update,
    );
    // The empty-record END marker is replaced by the first real attribute.
    r[56..].fill(0);
    pw(&mut r, 18, 1);
    pw(&mut r, 22, 1);
    pw(&mut r, 40, 3);
    let mut si = [0; 72];
    for (i, t) in [
        basic.times[0],
        basic.times[2],
        basic.times[3],
        basic.times[1],
    ]
    .into_iter()
    .enumerate()
    {
        pq(&mut si, i * 8, t as u64);
    }
    pd(&mut si, 32, basic.attributes);
    pd(&mut si, 52, security);
    let at = resident_attr(&mut r, 56, STANDARD, 0, &si, false)?;
    let (key, n) = filename(name, parent, basic, data.allocation(), data.length());
    let at = resident_attr(&mut r, at, FILE_NAME, 1, &key[..n], true)?;
    let end = match data {
        DataValue::Resident(bytes) => resident_attr(&mut r, at, DATA, 2, bytes, false)?,
        DataValue::Nonresident(extent, size) => {
            let mut runs = [0; 24];
            let n = run_bytes(extent, &mut runs)?;
            let len = align8(64 + n);
            if at + len + 8 > RECORD || size > extent.bytes() {
                return Err(Error::Full);
            }
            pd(&mut r, at, DATA);
            pd(&mut r, at + 4, len as u32);
            r[at + 8] = 1;
            pw(&mut r, at + 14, 2);
            pq(&mut r, at + 24, u64::from(extent.clusters - 1));
            pw(&mut r, at + 32, 64);
            pq(&mut r, at + 40, extent.bytes());
            pq(&mut r, at + 48, size);
            pq(&mut r, at + 56, size);
            r[at + 64..at + 64 + n].copy_from_slice(&runs[..n]);
            at + len
        }
    };
    pd(&mut r, end, END);
    pd(&mut r, 24, (end + 8) as u32);
    Ok(r)
}
#[derive(Clone)]
pub(super) struct IndexEntry {
    pub at: usize,
    pub length: usize,
    pub reference: u64,
    pub key: Range<usize>,
    pub end: bool,
}
pub(super) struct IndexEntries<'a> {
    bytes: &'a [u8; INDEX],
    next: usize,
    end: usize,
    done: bool,
}
pub(super) fn indices(index: &[u8; INDEX]) -> Result<IndexEntries<'_>, Error> {
    let (usa_at, n) = usa(index)?;
    let start = 24usize
        .checked_add(d(index, 24) as usize)
        .ok_or(Error::Corrupt)?;
    let end = 24usize
        .checked_add(d(index, 28) as usize)
        .ok_or(Error::Corrupt)?;
    let capacity = 24usize
        .checked_add(d(index, 32) as usize)
        .ok_or(Error::Corrupt)?;
    if &index[..4] != b"INDX"
        || q(index, 16) != 0
        || index[36] != 0
        || start < usa_at + n * 2
        || start & 7 != 0
        || start + 16 > end
        || end > capacity
        || capacity > INDEX
    {
        return Err(Error::Unsupported);
    }
    Ok(IndexEntries {
        bytes: index,
        next: start,
        end,
        done: false,
    })
}
impl Iterator for IndexEntries<'_> {
    type Item = Result<IndexEntry, Error>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let result = (|| {
            let at = self.next;
            if at + 16 > self.end {
                return Err(Error::Corrupt);
            }
            let length = usize::from(w(self.bytes, at + 8));
            let key_length = usize::from(w(self.bytes, at + 10));
            let flags = w(self.bytes, at + 12);
            if length < 16
                || length & 7 != 0
                || at + length > self.end
                || key_length > length - 16
                || !matches!(flags, 0 | 2)
            {
                return Err(Error::Corrupt);
            }
            let end = flags == 2;
            if end {
                if key_length != 0 || at + length != self.end {
                    return Err(Error::Corrupt);
                }
                self.done = true;
            } else {
                key_name(&self.bytes[at + 16..at + 16 + key_length])?;
            }
            self.next = at + length;
            Ok(IndexEntry {
                at,
                length,
                reference: q(self.bytes, at),
                key: at + 16..at + 16 + key_length,
                end,
            })
        })();
        if result.is_err() {
            self.done = true;
        }
        Some(result)
    }
}
pub(super) fn insert_index(
    index: &mut [u8; INDEX],
    reference: u64,
    key: &[u8],
) -> Result<(), Error> {
    let mut at = None;
    for item in indices(index)? {
        let item = item?;
        if item.end {
            at = Some(item.at);
            break;
        }
        match key_cmp(key, &index[item.key])? {
            Ordering::Less => {
                at = Some(item.at);
                break;
            }
            Ordering::Equal => return Err(Error::Duplicate),
            _ => {}
        }
    }
    let at = at.ok_or(Error::Corrupt)?;
    let len = align8(16 + key.len());
    let used = d(index, 28) as usize;
    if used + len > d(index, 32) as usize {
        return Err(Error::Full);
    }
    index.copy_within(at..24 + used, at + len);
    index[at..at + len].fill(0);
    pq(index, at, reference);
    pw(index, at + 8, len as u16);
    pw(index, at + 10, key.len() as u16);
    index[at + 16..at + 16 + key.len()].copy_from_slice(key);
    pd(index, 28, (used + len) as u32);
    Ok(())
}
pub(super) fn remove_index(index: &mut [u8; INDEX], reference: u64) -> Result<(), Error> {
    let mut found = None;
    for item in indices(index)? {
        let item = item?;
        if !item.end && item.reference == reference {
            found = Some(item);
            break;
        }
    }
    let item = found.ok_or(Error::Missing)?;
    let used = d(index, 28) as usize;
    index.copy_within(item.at + item.length..24 + used, item.at);
    index[24 + used - item.length..24 + used].fill(0);
    pd(index, 28, (used - item.length) as u32);
    Ok(())
}
