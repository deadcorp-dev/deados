//! ACPI 6.6 MADT processor inventory for the initial xAPIC profile.
//! Reference approach: LiberNT hal/halx86/acpi/madt.c, revision
//! 8987d721ced02111ca356d3199dc5979a975d9db. This parser independently
//! implements the published firmware table format with DeadOS bounds.
use super::{Catalog, Error, Physical};

pub const MAX_PROCESSORS: usize = 16;
const HEADER: usize = 44;
const MAX_TABLE: u32 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Processor {
    pub uid: u32,
    pub apic_id: u8,
}
const EMPTY: Processor = Processor { uid: 0, apic_id: 0 };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Topology {
    pub local_apic: u64,
    entries: [Processor; MAX_PROCESSORS],
    count: usize,
}
impl Topology {
    pub fn processors(&self) -> &[Processor] {
        &self.entries[..self.count]
    }

    /// Only currently enabled, addressable xAPIC processors are admitted.
    /// The BSP is slot zero irrespective of firmware enumeration order.
    pub fn discover(catalog: &Catalog, physical: &impl Physical, bsp: u8) -> Result<Self, Error> {
        if !catalog.initialized() {
            return Err(Error::Geometry);
        }
        let mut entries = catalog.tables().iter().filter(|t| t.signature == *b"APIC");
        let table = entries.next().ok_or(Error::Geometry)?;
        if entries.next().is_some() || table.length < HEADER as u32 || table.length > MAX_TABLE {
            return Err(Error::Geometry);
        }
        let mut header = [0; HEADER];
        physical.read(table.physical, &mut header)?;
        if &header[..4] != b"APIC"
            || u32::from_le_bytes(header[4..8].try_into().unwrap()) != table.length
        {
            return Err(Error::Geometry);
        }
        let mut topology = Self {
            local_apic: u64::from(u32::from_le_bytes(header[36..40].try_into().unwrap())),
            entries: [EMPTY; MAX_PROCESSORS],
            count: 0,
        };
        let mut override_seen = false;
        let mut at = HEADER as u64;
        let end = u64::from(table.length);
        // Catalog already checked each table checksum and retains immutable
        // physical memory during capture. Every record is length delimited.
        while at < end {
            if end - at < 2 {
                return Err(Error::Geometry);
            }
            let mut prefix = [0; 2];
            let address = table.physical.checked_add(at).ok_or(Error::Geometry)?;
            physical.read(address, &mut prefix)?;
            let len = u64::from(prefix[1]);
            if len < 2 || len > end - at {
                return Err(Error::Geometry);
            }
            let mut fields = [0; 16];
            match prefix[0] {
                0 => {
                    if len != 8 {
                        return Err(Error::Geometry);
                    }
                    physical.read(address, &mut fields[..8])?;
                    if u32::from_le_bytes(fields[4..8].try_into().unwrap()) & 1 != 0 {
                        topology.add(u32::from(fields[2]), u32::from(fields[3]))?;
                    }
                }
                5 => {
                    if len != 12 || override_seen {
                        return Err(Error::Geometry);
                    }
                    physical.read(address, &mut fields[..12])?;
                    if fields[2..4] != [0; 2] {
                        return Err(Error::Geometry);
                    }
                    topology.local_apic = u64::from_le_bytes(fields[4..12].try_into().unwrap());
                    override_seen = true;
                }
                9 => {
                    if len != 16 {
                        return Err(Error::Geometry);
                    }
                    physical.read(address, &mut fields)?;
                    if fields[2..4] != [0; 2] {
                        return Err(Error::Geometry);
                    }
                    if u32::from_le_bytes(fields[8..12].try_into().unwrap()) & 1 != 0 {
                        topology.add(
                            u32::from_le_bytes(fields[12..16].try_into().unwrap()),
                            u32::from_le_bytes(fields[4..8].try_into().unwrap()),
                        )?;
                    }
                }
                _ => {} // Interrupt-routing structures remain owned by firmware in this profile.
            }
            at += len;
        }
        if topology.local_apic == 0
            || topology.local_apic & 4095 != 0
            || topology.local_apic > (1u64 << 32) - 4096
        {
            return Err(Error::Geometry);
        }
        let index = topology
            .processors()
            .iter()
            .position(|p| p.apic_id == bsp)
            .ok_or(Error::Geometry)?;
        topology.entries.swap(0, index);
        Ok(topology)
    }
    fn add(&mut self, uid: u32, id: u32) -> Result<(), Error> {
        if id >= 255 || self.count >= MAX_PROCESSORS {
            return Err(Error::Capacity);
        }
        if self
            .processors()
            .iter()
            .any(|p| p.apic_id == id as u8 || p.uid == uid)
        {
            return Err(Error::Geometry);
        }
        self.entries[self.count] = Processor {
            uid,
            apic_id: id as u8,
        };
        self.count += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Memory([u8; 4096]);
    impl Physical for Memory {
        fn read(&self, address: u64, out: &mut [u8]) -> Result<(), Error> {
            let start = address as usize;
            out.copy_from_slice(self.0.get(start..start + out.len()).ok_or(Error::Read)?);
            Ok(())
        }
    }
    fn checksum(bytes: &mut [u8], offset: usize) {
        bytes[offset] = 0;
        bytes[offset] = 0u8.wrapping_sub(bytes.iter().copied().fold(0u8, u8::wrapping_add));
    }
    fn record(uid: u8, id: u8, flags: u32) -> [u8; 8] {
        let mut b = [0, 8, uid, id, 0, 0, 0, 0];
        b[4..8].copy_from_slice(&flags.to_le_bytes());
        b
    }
    fn from_records(records: &[u8], bsp: u8) -> Result<Topology, Error> {
        let mut mem = Memory([0; 4096]);
        let madt = &mut mem.0[0x800..0x800 + HEADER + records.len()];
        madt[..4].copy_from_slice(b"APIC");
        madt[4..8].copy_from_slice(&((HEADER + records.len()) as u32).to_le_bytes());
        madt[36..40].copy_from_slice(&0xfee00000u32.to_le_bytes());
        madt[44..].copy_from_slice(records);
        checksum(madt, 9);
        let root = &mut mem.0[0x400..0x428];
        root[..4].copy_from_slice(b"RSDT");
        root[4..8].copy_from_slice(&40u32.to_le_bytes());
        root[36..40].copy_from_slice(&0x800u32.to_le_bytes());
        checksum(root, 9);
        let mut rsdp = [0; 20];
        rsdp[..8].copy_from_slice(b"RSD PTR ");
        rsdp[16..20].copy_from_slice(&0x400u32.to_le_bytes());
        checksum(&mut rsdp, 8);
        let mut cat = Catalog::empty();
        cat.load(&mem, &rsdp)?;
        Topology::discover(&cat, &mem, bsp)
    }
    #[test]
    fn sparse_madt_ids_and_disabled_processors() {
        let records = [
            record(1, 10, 1),
            record(2, 4, 0),
            record(0, 3, 1),
            record(3, 7, 2),
        ];
        let topology = from_records(records.as_flattened(), 3).unwrap();
        assert_eq!(
            topology.processors(),
            &[
                Processor { uid: 0, apic_id: 3 },
                Processor {
                    uid: 1,
                    apic_id: 10
                }
            ]
        );
        assert_eq!(topology.local_apic, 0xfee00000);
        assert_eq!(
            from_records(records.as_flattened(), 4),
            Err(Error::Geometry)
        );
    }
    #[test]
    fn malformed_and_duplicate_entries_are_rejected() {
        let records = [record(0, 0, 1), record(1, 0, 1)];
        assert_eq!(
            from_records(records.as_flattened(), 0),
            Err(Error::Geometry)
        );
        let mut broken = record(0, 0, 1);
        broken[1] = 0;
        assert_eq!(from_records(&broken, 0), Err(Error::Geometry));
        let mut x2 = [0u8; 16];
        x2[0] = 9;
        x2[1] = 16;
        x2[4..8].copy_from_slice(&256u32.to_le_bytes());
        x2[8..12].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(from_records(&x2, 0), Err(Error::Capacity));
    }
}
