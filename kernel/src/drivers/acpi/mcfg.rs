//! PCI Firmware Specification MCFG allocations. Base is relative to bus zero,
//! even if an allocation decodes only a nonzero slice of the segment.
use super::{Catalog, Error, Physical};
use crate::drivers::{pci_bus::Address, resources::Extent};

pub const CAPACITY: usize = 32;
const HEADER: usize = 44;
const RECORD: usize = 16;
pub const BUS_BYTES: u64 = 1 << 20;
pub const FUNCTION_BYTES: u64 = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Allocation {
    pub base: u64,
    pub segment: u16,
    pub first_bus: u8,
    pub last_bus: u8,
}
impl Allocation {
    pub fn extent(self) -> Option<Extent> {
        if self.base == 0 || self.base & (BUS_BYTES - 1) != 0 || self.first_bus > self.last_bus {
            return None;
        }
        let start = self
            .base
            .checked_add(u64::from(self.first_bus) * BUS_BYTES)?;
        let bytes = (u64::from(self.last_bus) - u64::from(self.first_bus) + 1) * BUS_BYTES;
        Extent::new(start, bytes)
    }
    pub fn contains(self, address: Address) -> bool {
        self.segment == address.segment
            && self.first_bus <= address.bus
            && address.bus <= self.last_bus
            && address.device < 32
            && address.function < 8
    }
    /// Offset into the *mapped decoded span*, not into the bus-zero base.
    pub fn offset(self, address: Address, register: u16, width: u16) -> Option<u64> {
        if !self.contains(address)
            || !matches!(width, 1 | 2 | 4)
            || register % width != 0
            || u64::from(register.checked_add(width)?) > FUNCTION_BYTES
        {
            return None;
        }
        Some(
            (u64::from(address.bus) - u64::from(self.first_bus)) * BUS_BYTES
                + u64::from(address.device) * 8 * FUNCTION_BYTES
                + u64::from(address.function) * FUNCTION_BYTES
                + u64::from(register),
        )
    }
}
#[derive(Clone, Debug)]
pub struct Windows {
    entries: [Option<Allocation>; CAPACITY],
    count: usize,
}
impl Windows {
    pub const fn empty() -> Self {
        Self {
            entries: [None; CAPACITY],
            count: 0,
        }
    }
    pub fn entries(&self) -> impl Iterator<Item = Allocation> + '_ {
        self.entries[..self.count].iter().flatten().copied()
    }
    pub fn discover(catalog: &Catalog, physical: &impl Physical) -> Result<Self, Error> {
        if !catalog.initialized() {
            return Err(Error::Geometry);
        }
        let mut tables = catalog.tables().iter().filter(|t| t.signature == *b"MCFG");
        let Some(table) = tables.next() else {
            return Ok(Self::empty());
        };
        if tables.next().is_some() {
            return Err(Error::Geometry);
        }
        let length = table.length as usize;
        if length < HEADER + RECORD || (length - HEADER) % RECORD != 0 {
            return Err(Error::Geometry);
        }
        let count = (length - HEADER) / RECORD;
        if count > CAPACITY {
            return Err(Error::Capacity);
        }
        let mut header = [0; HEADER];
        physical.read(table.physical, &mut header)?;
        if &header[..4] != b"MCFG"
            || u32::from_le_bytes(header[4..8].try_into().unwrap()) != table.length
            || header[36..44] != [0; 8]
        {
            return Err(Error::Geometry);
        }
        let mut result = Self::empty();
        for i in 0..count {
            let mut bytes = [0; RECORD];
            physical.read(
                table
                    .physical
                    .checked_add((HEADER + i * RECORD) as u64)
                    .ok_or(Error::Geometry)?,
                &mut bytes,
            )?;
            let allocation = Allocation {
                base: u64::from_le_bytes(bytes[..8].try_into().unwrap()),
                segment: u16::from_le_bytes(bytes[8..10].try_into().unwrap()),
                first_bus: bytes[10],
                last_bus: bytes[11],
            };
            if bytes[12..] != [0; 4] {
                return Err(Error::Geometry);
            }
            result.add(allocation)?;
        }
        Ok(result)
    }
    fn add(&mut self, allocation: Allocation) -> Result<(), Error> {
        let extent = allocation.extent().ok_or(Error::Geometry)?;
        if self.entries().any(|old| {
            (old.segment == allocation.segment
                && old.first_bus <= allocation.last_bus
                && allocation.first_bus <= old.last_bus)
                || old.extent().unwrap().overlaps(extent)
        }) {
            return Err(Error::Geometry);
        }
        let entry = self.entries.get_mut(self.count).ok_or(Error::Capacity)?;
        *entry = Some(allocation);
        self.count += 1;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn allocation(base: u64, segment: u16, first_bus: u8, last_bus: u8) -> Allocation {
        Allocation {
            base,
            segment,
            first_bus,
            last_bus,
        }
    }
    struct Memory([u8; 4096]);
    impl Physical for Memory {
        fn read(&self, address: u64, out: &mut [u8]) -> Result<(), Error> {
            let start = usize::try_from(address).map_err(|_| Error::Read)?;
            out.copy_from_slice(
                self.0
                    .get(start..start.checked_add(out.len()).ok_or(Error::Read)?)
                    .ok_or(Error::Read)?,
            );
            Ok(())
        }
    }
    fn checksum(data: &mut [u8], index: usize) {
        data[index] = 0;
        data[index] = 0u8.wrapping_sub(data.iter().copied().fold(0u8, u8::wrapping_add));
    }
    fn table(records: &[[u8; 16]], reserved: bool, checksum_valid: bool) -> Result<Windows, Error> {
        let mut memory = Memory([0; 4096]);
        let table = &mut memory.0[0x800..0x800 + HEADER + records.len() * RECORD];
        table[..4].copy_from_slice(b"MCFG");
        let len = table.len() as u32;
        table[4..8].copy_from_slice(&len.to_le_bytes());
        table[8] = 1;
        if reserved {
            table[36] = 1;
        }
        for (i, record) in records.iter().enumerate() {
            table[HEADER + i * RECORD..HEADER + (i + 1) * RECORD].copy_from_slice(record);
        }
        checksum(table, 9);
        if !checksum_valid {
            table[9] ^= 1;
        }
        let root = &mut memory.0[0x400..0x428];
        root[..4].copy_from_slice(b"RSDT");
        root[4..8].copy_from_slice(&40u32.to_le_bytes());
        root[36..40].copy_from_slice(&0x800u32.to_le_bytes());
        checksum(root, 9);
        let mut rsdp = [0; 20];
        rsdp[..8].copy_from_slice(b"RSD PTR ");
        rsdp[16..20].copy_from_slice(&0x400u32.to_le_bytes());
        checksum(&mut rsdp, 8);
        let mut catalog = Catalog::empty();
        catalog.load(&memory, &rsdp)?;
        Windows::discover(&catalog, &memory)
    }
    fn entry(a: Allocation) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&a.base.to_le_bytes());
        bytes[8..10].copy_from_slice(&a.segment.to_le_bytes());
        bytes[10] = a.first_bus;
        bytes[11] = a.last_bus;
        bytes
    }
    #[test]
    fn checked_mcfg_table_refuses_bad_checksum_reserved_and_range() {
        let a = allocation(0xe0000000, 0, 0, 127);
        let b = allocation(0x1_0000_0000, 5, 32, 63);
        let valid = table(&[entry(a), entry(b)], false, true).unwrap();
        assert!(valid.entries().eq([a, b]));
        assert_eq!(table(&[entry(a)], true, true).err(), Some(Error::Geometry));
        assert_eq!(
            table(&[entry(a)], false, false).err(),
            Some(Error::Checksum)
        );
        assert_eq!(table(&[], false, true).err(), Some(Error::Geometry));
        let mut bad = entry(b);
        bad[12] = 1;
        assert_eq!(table(&[bad], false, true).err(), Some(Error::Geometry));
        assert_eq!(
            table(&[entry(allocation(0x1_0000_0000, 5, 63, 32))], false, true).err(),
            Some(Error::Geometry)
        );
    }
    #[test]
    fn bus_zero_base_and_segment_slice_and_register_bounds() {
        let a = allocation(0x1_0000_0000, 7, 0x40, 0x4f);
        assert_eq!(a.extent(), Extent::new(0x1_0400_0000, 16 * BUS_BYTES));
        let addr = Address {
            segment: 7,
            bus: 0x42,
            device: 3,
            function: 5,
        };
        assert_eq!(a.offset(addr, 0xffc, 4), Some(0x21dffc));
        assert_eq!(a.offset(addr, 0xffe, 4), None);
        assert_eq!(a.offset(addr, 0x1000, 1), None);
        assert_eq!(a.offset(Address { segment: 0, ..addr }, 0, 4), None);
        assert_eq!(a.offset(Address { bus: 0x3f, ..addr }, 0, 4), None);
        assert!(
            allocation(u64::MAX & !(BUS_BYTES - 1), 0, 255, 255)
                .extent()
                .is_none()
        );
    }
    #[test]
    fn overlap_rules_and_nonoverlapping_segments() {
        let mut w = Windows::empty();
        w.add(allocation(0xe0000000, 0, 0, 63)).unwrap();
        w.add(allocation(0xe0000000, 0, 64, 127)).unwrap();
        assert_eq!(
            w.add(allocation(0x1_0000_0000, 0, 63, 65)),
            Err(Error::Geometry)
        );
        assert_eq!(w.add(allocation(0xe0000000, 1, 0, 0)), Err(Error::Geometry));
        w.add(allocation(0x1_0000_0000, 1, 0, 255)).unwrap();
        assert_eq!(w.entries().count(), 3);
    }
}
