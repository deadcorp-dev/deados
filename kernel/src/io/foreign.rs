//! Whole-device filesystem recognition and bounded mount names.
use super::{
    Basic,
    storage::{Block, Error, SECTOR},
};

// Allocation bitmaps can be sector-aligned and have padding bits set.
// Only count the logical bits admitted by the filesystem geometry.
pub(super) fn used_clusters(map: &[u8], bits: u32) -> u32 {
    let n = (bits / 8) as usize;
    let mut used = map[..n].iter().map(|byte| byte.count_ones()).sum::<u32>();
    if bits % 8 != 0 {
        used += (map[n] & ((1 << (bits % 8)) - 1)).count_ones();
    }
    used
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Format {
    Unknown = 0,
    Fat12 = 1,
    Fat16 = 2,
    Fat32 = 3,
    Ntfs = 4,
    Exfat = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub format: Format,
    pub sectors: u64,
    pub serial: u32,
    pub label: [u16; 32],
}
impl Format {
    pub fn file_limit(self) -> usize {
        if self == Format::Fat32 {
            MAX_FILE_BYTES
        } else {
            CAPACITY
        }
    }
}
impl Layout {
    pub fn fat(self) -> bool {
        matches!(self.format, Format::Fat12 | Format::Fat16 | Format::Fat32)
    }
}
fn word(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}
fn dword(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}
fn qword(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

/// Recognize whole-device volumes only. Neither OEM-name recognition nor a
/// valid boot record is sufficient to advertise a mounted NTFS/exFAT driver.
pub fn probe(device: &mut impl Block) -> Result<Layout, Error> {
    let mut b = [0; SECTOR];
    device.read(0, &mut b)?;
    let unknown = Layout {
        format: Format::Unknown,
        sectors: device.sectors(),
        serial: 0,
        label: [0; 32],
    };
    if b[510..] != [0x55, 0xaa] {
        return Ok(unknown);
    }
    if &b[3..11] == b"NTFS    " {
        let sectors = qword(&b, 40);
        return Ok(
            if word(&b, 11) == 512
                && sectors != 0
                && sectors <= device.sectors()
                && b[13].is_power_of_two()
            {
                Layout {
                    format: Format::Ntfs,
                    sectors,
                    serial: dword(&b, 72),
                    ..unknown
                }
            } else {
                unknown
            },
        );
    }
    if &b[3..11] == b"EXFAT   " {
        let sectors = qword(&b, 72);
        let fat = u64::from(dword(&b, 80));
        let fat_len = u64::from(dword(&b, 84));
        let heap = u64::from(dword(&b, 88));
        let clusters = u64::from(dword(&b, 92));
        return Ok(
            if b[11..64].iter().all(|&x| x == 0)
                && b[108] == 9
                && b[109] <= 16
                && sectors <= device.sectors()
                && fat >= 24
                && fat_len != 0
                && fat + fat_len <= heap
                && clusters != 0
                && heap + (clusters << b[109]) <= sectors
                && (2..=clusters + 1).contains(&u64::from(dword(&b, 96)))
            {
                Layout {
                    format: Format::Exfat,
                    sectors,
                    serial: dword(&b, 100),
                    ..unknown
                }
            } else {
                unknown
            },
        );
    }
    let spc = u64::from(b[13]);
    let reserved = u64::from(word(&b, 14));
    let copies = u64::from(b[16]);
    let entries = u64::from(word(&b, 17));
    let sectors = u64::from(if word(&b, 19) == 0 {
        dword(&b, 32)
    } else {
        u32::from(word(&b, 19))
    });
    let fat = u64::from(if word(&b, 22) == 0 {
        dword(&b, 36)
    } else {
        u32::from(word(&b, 22))
    });
    let data = reserved + copies * fat + (entries * 32).div_ceil(512);
    if word(&b, 11) != 512
        || !spc.is_power_of_two()
        || spc > 128
        || reserved == 0
        || !(1..=2).contains(&copies)
        || fat == 0
        || sectors <= data
        || sectors > device.sectors()
    {
        return Ok(unknown);
    }
    let clusters = (sectors - data) / spc;
    let format = if clusters < 4085 {
        Format::Fat12
    } else if clusters < 65_525 {
        Format::Fat16
    } else {
        Format::Fat32
    };
    let bits = match format {
        Format::Fat12 => 12,
        Format::Fat16 => 16,
        _ => 32,
    };
    if clusters == 0
        || clusters > 0x0fff_fff5
        || fat * 512 * 8 < (clusters + 2) * bits
        || (format == Format::Fat32) != (entries == 0 && word(&b, 22) == 0)
        || (format == Format::Fat32 && !(2..=clusters + 1).contains(&u64::from(dword(&b, 44))))
    {
        return Ok(unknown);
    }
    let (id, label_offset) = if format == Format::Fat32 {
        (67, 71)
    } else {
        (39, 43)
    };
    let raw = &b[label_offset..label_offset + 11];
    let end = raw
        .iter()
        .rposition(|&unit| unit != b' ')
        .map_or(0, |i| i + 1);
    let mut label = [0; 32];
    for (out, &unit) in label.iter_mut().zip(&raw[..end]) {
        *out = u16::from(unit);
    }
    Ok(Layout {
        format,
        sectors,
        serial: dword(&b, id),
        label,
    })
}

/// Logical drive slots D: through K:, independent of physical transport slots.
pub const VOLUME_SLOTS: usize = 8;
pub const FILES: usize = 8;
// A read-only mount may borrow this much RAM to prove cluster ownership.
// No volume-sized bitmap is retained after publishing the mount.
pub const MAX_VALIDATION_BITMAP: usize = 64 * 1024 * 1024;
// Every drive retains its original writable quota. FAT32 volumes share
// extra namespace and cache records without consuming read-only nodes.
pub const FAT32_FILES: usize = 2048;
const EXTRA_FILES: usize = FAT32_FILES;
pub const LAZY_NODES: usize = 16;
pub const NAMESPACE_SLOTS: usize = VOLUME_SLOTS * FILES + EXTRA_FILES + LAZY_NODES;

/// Called before mount and creation. Count pinned and offline siblings
/// until their namespace and cache records have actually been released.
pub fn fat32_limit(siblings: impl Iterator<Item = usize>) -> usize {
    let extra = siblings.fold(EXTRA_FILES, |free, count| {
        free.saturating_sub(count.saturating_sub(FILES))
    });
    FAT32_FILES.min(FILES + extra)
}
// The mounted foreign-volume profile can use larger native extents without
// changing the DOSFS v1 bank geometry. Allocation can still fail earlier
// when a disk has insufficient free space for the replacement extent.
pub const CAPACITY: usize = 8 * 1024 * 1024;
/// Upper bound for transfer snapshots and cache metadata. Only FAT32
/// currently admits a file larger than the other foreign formats.
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;
/// Upper bound for a file on a read-only volume. Its cache index takes
/// seven bytes per page in one physical run.
pub const READ_ONLY_FILE_BYTES: usize = 16 << 30;
pub const ID_BASE: u64 = 0xf000_0000_0000_0000;
pub const MOUNT_PREFIX: [u16; 26] = deados_abi::ascii_wide("\\Device\\BootVolume\\Volumes");

/// Split a native path below an external volume root.
pub fn volume_path(path: &[u16]) -> Result<Option<(usize, &[u16])>, Error> {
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
        .filter(|i| usize::from(*i) < VOLUME_SLOTS)
        .ok_or(Error::Unsupported)?;
    Ok(Some((index as usize, &rest[3..])))
}
#[derive(Clone, Copy, Debug)]
pub struct Name {
    bytes: [u8; 255 * 3],
    len: usize,
}
impl Name {
    pub fn new(units: &[u16]) -> Result<Self, Error> {
        if units.is_empty()
            || units.len() > 255
            || units.iter().any(|u| {
                !(32..127).contains(u) || matches!(*u, 34 | 42 | 47 | 58 | 60 | 62 | 63 | 92 | 124)
            })
            || matches!(units.last(), Some(32 | 46))
        {
            return Err(Error::Unsupported);
        }
        let mut bytes = [0; 255 * 3];
        for (out, &unit) in bytes.iter_mut().zip(units) {
            *out = unit as u8;
        }
        Ok(Self {
            bytes,
            len: units.len(),
        })
    }
    /// Unicode components retain their exact Unicode scalar
    /// sequence; no normalization or locale-dependent case conversion.
    pub(super) fn unicode(units: &[u16]) -> Result<Self, Error> {
        if units.is_empty()
            || units.len() > 255
            || units
                .iter()
                .any(|u| *u < 32 || matches!(*u, 34 | 42 | 47 | 58 | 60 | 62 | 63 | 92 | 124))
            || matches!(units.last(), Some(32 | 46))
        {
            return Err(Error::Unsupported);
        }
        let mut bytes = [0; 255 * 3];
        let mut len = 0;
        for c in core::char::decode_utf16(units.iter().copied()) {
            let c = c.map_err(|_| Error::Unsupported)?;
            let mut encoded = [0; 4];
            let text = c.encode_utf8(&mut encoded);
            bytes[len..len + text.len()].copy_from_slice(text.as_bytes());
            len += text.len();
        }
        Ok(Self { bytes, len })
    }
    pub(super) fn eq_insensitive(&self, other: &Self) -> bool {
        let a = self.as_str();
        let b = other.as_str();
        if a.is_ascii() && b.is_ascii() {
            return a.eq_ignore_ascii_case(b);
        }
        self.units()
            .map(deados_filename::upper)
            .eq(other.units().map(deados_filename::upper))
    }
    pub fn units(&self) -> impl Iterator<Item = u16> + '_ {
        self.as_str().encode_utf16()
    }
    pub fn unit_len(&self) -> usize {
        self.units().count()
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
    pub fn path(&self, letter: u16, output: &mut [u16; 512]) -> usize {
        let at = MOUNT_PREFIX.len();
        output[..at].copy_from_slice(&MOUNT_PREFIX);
        output[at..at + 3].copy_from_slice(&[92, letter, 92]);
        let mut length = at + 3;
        for unit in self.units() {
            output[length] = unit;
            length += 1;
        }
        length
    }
}
/// Validated foreign filesystem metadata; the filesystem owner supplies
/// the enclosing directory path independently of a single component name.
#[derive(Clone, Copy)]
pub struct Entry {
    pub name: Name,
    pub id: u64,
    pub links: u32,
    pub length: usize,
    pub basic: Basic,
}

/// Relative lookup errors must distinguish the final component from its
/// ancestors, independently of whether a namespace node is resident.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LookupError {
    MissingName,
    MissingPath,
    NotDirectory,
    InvalidName,
    Storage(Error),
}
impl From<Error> for LookupError {
    fn from(error: Error) -> Self {
        Self::Storage(error)
    }
}

/// Resolve one component at a time. Indexed filesystems can search a
/// directory directly; linear entry-set providers use the adapter below.
pub(crate) fn resolve_path<D: Copy, T>(
    letter: u16,
    mut directory: D,
    path: &[u16],
    insensitive: bool,
    canonical: &mut [u16; 512],
    parse: impl Fn(&[u16]) -> Result<Name, Error>,
    mut find: impl FnMut(D, Name, bool) -> Result<Option<(Entry, Option<D>, T)>, Error>,
) -> Result<(Entry, usize, T), LookupError> {
    let mut length = MOUNT_PREFIX.len();
    canonical[..length].copy_from_slice(&MOUNT_PREFIX);
    canonical[length..length + 2].copy_from_slice(&[92, letter]);
    length += 2;
    let mut parts = path.split(|&unit| unit == 92).peekable();
    while let Some(part) = parts.next() {
        let name = parse(part).map_err(|_| LookupError::InvalidName)?;
        let final_part = parts.peek().is_none();
        let Some((entry, child, extra)) = find(directory, name, insensitive)? else {
            return Err(if final_part {
                LookupError::MissingName
            } else {
                LookupError::MissingPath
            });
        };
        let end = length + 1 + entry.name.unit_len();
        if end > canonical.len() {
            return Err(LookupError::InvalidName);
        }
        canonical[length] = 92;
        for (out, unit) in canonical[length + 1..end]
            .iter_mut()
            .zip(entry.name.units())
        {
            *out = unit;
        }
        length = end;
        if final_part {
            return Ok((entry, length, extra));
        }
        directory = child.ok_or(LookupError::NotDirectory)?;
    }
    Err(LookupError::InvalidName)
}
pub(crate) fn lookup_path<D: Copy>(
    letter: u16,
    directory: D,
    path: &[u16],
    insensitive: bool,
    canonical: &mut [u16; 512],
    parse: impl Fn(&[u16]) -> Result<Name, Error>,
    mut next: impl FnMut(D, usize) -> Result<Option<(Entry, usize, Option<D>)>, Error>,
) -> Result<(Entry, usize), LookupError> {
    let (entry, length, ()) = resolve_path(
        letter,
        directory,
        path,
        insensitive,
        canonical,
        parse,
        |directory, name, insensitive| {
            let mut cursor = 0;
            while let Some((entry, continuation, child)) = next(directory, cursor)? {
                let actual = entry.name.as_str();
                if if insensitive {
                    entry.name.eq_insensitive(&name)
                } else {
                    actual == name.as_str()
                } {
                    return Ok(Some((entry, child, ())));
                }
                if continuation <= cursor {
                    return Err(Error::Corrupt);
                }
                cursor = continuation;
            }
            Ok(None)
        },
    )?;
    Ok((entry, length))
}
