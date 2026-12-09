//! Whole-device filesystem recognition and bounded mount names.
use super::{
    Basic,
    storage::{Block, Error, SECTOR},
};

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

pub const FILES: usize = 8;
// The mounted foreign-volume profile can use larger native extents without
// changing the DOSFS v1 bank geometry. Allocation can still fail earlier
// when a disk has insufficient free space for the replacement extent.
pub const CAPACITY: usize = 8 * 1024 * 1024;
pub const ID_BASE: u64 = 0xf000_0000_0000_0000;
pub const MOUNT_PREFIX: [u16; 26] = deados_abi::ascii_wide("\\Device\\BootVolume\\Volumes");

#[derive(Clone, Copy, Debug)]
pub struct Name {
    bytes: [u8; 255],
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
        let mut bytes = [0; 255];
        for (out, &unit) in bytes.iter_mut().zip(units) {
            *out = unit as u8;
        }
        Ok(Self {
            bytes,
            len: units.len(),
        })
    }
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap()
    }
    pub fn path(&self, letter: u16, output: &mut [u16; 512]) -> usize {
        let at = MOUNT_PREFIX.len();
        output[..at].copy_from_slice(&MOUNT_PREFIX);
        output[at..at + 3].copy_from_slice(&[92, letter, 92]);
        for (out, b) in output[at + 3..].iter_mut().zip(self.as_str().bytes()) {
            *out = u16::from(b);
        }
        at + 3 + self.len
    }
}
/// A mounted volume exposes the bounded root regular-file subset.
/// Boot admission rejects directories, oversized files and unsupported names
/// rather than publish a misleading partial catalog.
#[derive(Clone, Copy)]
pub struct Entry {
    pub name: Name,
    pub id: u64,
    pub length: usize,
    pub basic: Basic,
}
