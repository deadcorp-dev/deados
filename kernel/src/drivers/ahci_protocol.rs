//! SATA register FIS, AHCI DMA descriptors and ATA IDENTIFY validation.
//! AHCI 1.3.1 sections 3, 4 and 5; ATA/ATAPI command set (48-bit LBA).
use crate::io::storage::{Error, SECTOR};

pub const PORTS: usize = 32;
pub const GLOBAL_BYTES: u64 = 0x100;
pub const PORT_BYTES: u64 = 0x80;
pub const DATA_BYTES: usize = 32 * 1024;
pub const ATA: u32 = 0x00000101;
pub const ATAPI: u32 = 0xeb140101;

pub fn extent(cap: u32, pi: u32) -> Option<u64> {
    // CAP.NP is a count minus one, not the highest implemented port index.
    if cap == u32::MAX || pi == 0 || pi.count_ones() > (cap & 31) + 1 {
        return None;
    }
    Some(GLOBAL_BYTES + u64::from(32 - pi.leading_zeros()) * PORT_BYTES)
}
pub fn port_offset(index: usize) -> Option<u64> {
    (index < PORTS).then(|| GLOBAL_BYTES + index as u64 * PORT_BYTES)
}

#[derive(Clone, Copy)]
pub struct Command {
    pub fis: [u8; 64],
    pub bytes: usize,
    pub write: bool,
}
impl Command {
    fn new(opcode: u8, bytes: usize, write: bool) -> Self {
        let mut fis = [0; 64];
        fis[0] = 0x27; // Register H2D FIS
        fis[1] = 0x80; // command, direct-attached device (PMP zero)
        fis[2] = opcode;
        Self { fis, bytes, write }
    }
    pub fn identify() -> Self {
        Self::new(0xec, SECTOR, false)
    }
    pub fn flush() -> Self {
        Self::new(0xea, 0, false)
    }
    pub fn transfer(lba: u64, bytes: usize, write: bool) -> Result<Self, Error> {
        if bytes == 0 || bytes > DATA_BYTES || bytes % SECTOR != 0 {
            return Err(Error::Range);
        }
        let sectors = (bytes / SECTOR) as u16;
        if lba
            .checked_add(u64::from(sectors))
            .is_none_or(|end| end > (1 << 48))
        {
            return Err(Error::Range);
        }
        let mut out = Self::new(if write { 0x35 } else { 0x25 }, bytes, write);
        let lba = lba.to_le_bytes();
        out.fis[4..7].copy_from_slice(&lba[..3]);
        out.fis[7] = 1 << 6; // LBA mode
        out.fis[8..11].copy_from_slice(&lba[3..6]);
        out.fis[12..14].copy_from_slice(&sectors.to_le_bytes());
        Ok(out)
    }
    pub fn header(self, table: u64) -> Option<[u32; 8]> {
        if table & 127 != 0 {
            return None;
        }
        let flags = 5 | (u32::from(self.write) << 6) | (u32::from(self.bytes != 0) << 16);
        Some([flags, 0, table as u32, (table >> 32) as u32, 0, 0, 0, 0])
    }
    pub fn prd(self, address: u64) -> Option<[u32; 4]> {
        if self.bytes == 0 {
            return Some([0; 4]);
        }
        if address & 1 != 0
            || self.bytes > (1 << 22)
            || self.bytes & 1 != 0
            || address.checked_add(self.bytes as u64).is_none()
        {
            return None;
        }
        Some([
            address as u32,
            (address >> 32) as u32,
            0,
            self.bytes as u32 - 1,
        ])
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identify {
    pub sectors: u64,
    pub flush: bool,
    pub model: [u8; 40],
}
impl Identify {
    pub fn parse(bytes: &[u8; SECTOR]) -> Result<Self, Error> {
        let word = |i: usize| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]);
        // Require an ATA device, DMA + LBA, valid command support and LBA48.
        if word(0) & 0x8004 != 0 || word(49) & 0x300 != 0x300 || word(83) & 0xc400 != 0x4400 {
            return Err(Error::Unsupported);
        }
        if bytes[510] == 0xa5 && bytes.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) != 0 {
            return Err(Error::Corrupt);
        }
        // No implicit translation of 4Kn or other non-512-byte sectors.
        if word(106) & 0xd000 == 0x5000
            && (u32::from(word(117)) | (u32::from(word(118)) << 16)) != 256
        {
            return Err(Error::Unsupported);
        }
        let sectors = u64::from_le_bytes(bytes[200..208].try_into().unwrap());
        if sectors == 0 || sectors > (1 << 48) {
            return Err(Error::Unsupported);
        }
        let mut model = [0; 40];
        for (pair, src) in model.chunks_exact_mut(2).zip(bytes[54..94].chunks_exact(2)) {
            for (dst, b) in pair.iter_mut().zip(src.iter().rev()) {
                *dst = if b.is_ascii_graphic() || *b == b' ' {
                    *b
                } else {
                    b'?'
                };
            }
        }
        Ok(Self {
            sectors,
            flush: word(83) & (1 << 13) != 0,
            model,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_port_extent_and_invalid_geometry() {
        assert_eq!(extent(5, 0x3f), Some(0x400));
        assert_eq!(extent(1, 0x80000001), Some(0x1100));
        assert_eq!(extent(0, 3), None);
        assert_eq!(extent(31, 0), None);
        assert_eq!(port_offset(31), Some(0x1080));
        assert_eq!(port_offset(32), None);
    }
    #[test]
    fn exact_fis_and_descriptors() {
        let cmd = Command::transfer(0x123456789abc, DATA_BYTES, true).unwrap();
        assert_eq!(
            &cmd.fis[..16],
            &[
                0x27, 0x80, 0x35, 0, 0xbc, 0x9a, 0x78, 0x40, 0x56, 0x34, 0x12, 0, 64, 0, 0, 0
            ]
        );
        assert_eq!(
            cmd.header(0x1234567800),
            Some([0x10045, 0, 0x34567800, 0x12, 0, 0, 0, 0])
        );
        assert_eq!(cmd.prd(0x100000002), Some([2, 1, 0, 32767]));
        assert_eq!(cmd.header(1), None);
        assert_eq!(cmd.prd(3), None);
        assert!(Command::transfer((1 << 48) - 1, 1024, false).is_err());
        assert!(Command::transfer(0, 0, false).is_err());
        assert!(Command::transfer(0, 513, false).is_err());
        assert!(Command::transfer(0, DATA_BYTES + 512, false).is_err());
        assert_eq!(
            Command::flush().header(0x800),
            Some([5, 0, 0x800, 0, 0, 0, 0, 0])
        );
        assert_eq!(Command::identify().prd(0x4000), Some([0x4000, 0, 0, 511]));
    }
    fn identify_bytes() -> [u8; SECTOR] {
        let mut b = [0; SECTOR];
        b[98..100].copy_from_slice(&0x300u16.to_le_bytes());
        b[166..168].copy_from_slice(&0x6400u16.to_le_bytes());
        b[200..208].copy_from_slice(&12345678900u64.to_le_bytes());
        b[54..58].copy_from_slice(b"ETTS");
        b
    }
    #[test]
    fn identify_admission() {
        let mut b = identify_bytes();
        b[0] = 4; // IDENTIFY response incomplete; never use partial capacity.
        assert_eq!(Identify::parse(&b), Err(Error::Unsupported));
        b[0] = 0;
        let d = Identify::parse(&b).unwrap();
        assert_eq!(d.sectors, 12345678900);
        assert!(d.flush);
        assert_eq!(&d.model[..4], b"TEST");
        b[166..168].copy_from_slice(&0x4400u16.to_le_bytes());
        assert!(!Identify::parse(&b).unwrap().flush);
        b[212..214].copy_from_slice(&0x5000u16.to_le_bytes());
        b[234..238].copy_from_slice(&2048u32.to_le_bytes());
        assert_eq!(Identify::parse(&b), Err(Error::Unsupported));
        b[234..238].copy_from_slice(&256u32.to_le_bytes());
        assert!(Identify::parse(&b).is_ok());
        b[510] = 0xa5;
        b[511] = 0u8.wrapping_sub(b.iter().fold(0u8, |s, b| s.wrapping_add(*b)));
        assert!(Identify::parse(&b).is_ok());
        b[300] ^= 1;
        assert_eq!(Identify::parse(&b), Err(Error::Corrupt));
    }
}
