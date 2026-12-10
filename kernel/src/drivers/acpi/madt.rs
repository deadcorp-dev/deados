//! ACPI 6.6 MADT processor inventory for the initial xAPIC profile.
//! Reference approach: LiberNT hal/halx86/acpi/madt.c, revision
//! 8987d721ced02111ca356d3199dc5979a975d9db. This parser independently
//! implements the published firmware table format with DeadOS bounds.
use super::{Catalog, Error, Physical};
use crate::drivers::interrupt::GsiRoute;

pub const MAX_PROCESSORS: usize = 16;
pub const MAX_IO_APICS: usize = 8;
const MAX_NMI_SOURCES: usize = 16;
const HEADER: usize = 44;
const MAX_TABLE: u32 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Processor {
    pub uid: u32,
    pub apic_id: u8,
}
const EMPTY: Processor = Processor { uid: 0, apic_id: 0 };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoApic {
    pub id: u8,
    pub physical: u64,
    pub gsi_base: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Topology {
    pub local_apic: u64,
    entries: [Processor; MAX_PROCESSORS],
    count: usize,
    pub legacy_pic: bool,
    io_apics: [Option<IoApic>; MAX_IO_APICS],
    overrides: [Option<GsiRoute>; 16],
    nmi_sources: [Option<u32>; MAX_NMI_SOURCES],
}
impl Topology {
    pub fn processors(&self) -> &[Processor] {
        &self.entries[..self.count]
    }

    pub fn io_apics(&self) -> impl Iterator<Item = IoApic> + '_ {
        self.io_apics.iter().flatten().copied()
    }
    pub fn isa_route(&self, irq: u8) -> Option<GsiRoute> {
        let route = self
            .overrides
            .get(irq as usize)?
            .unwrap_or(GsiRoute::isa(u32::from(irq), 0)?);
        (!self.nmi_gsi(route.gsi)).then_some(route)
    }
    pub fn nmi_gsi(&self, gsi: u32) -> bool {
        self.nmi_sources.contains(&Some(gsi))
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
            legacy_pic: u32::from_le_bytes(header[40..44].try_into().unwrap()) & 1 != 0,
            io_apics: [None; MAX_IO_APICS],
            overrides: [None; 16],
            nmi_sources: [None; MAX_NMI_SOURCES],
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
                1 => {
                    if len != 12 {
                        return Err(Error::Geometry);
                    }
                    physical.read(address, &mut fields[..12])?;
                    let io = IoApic {
                        id: fields[2],
                        physical: u64::from(u32::from_le_bytes(fields[4..8].try_into().unwrap())),
                        gsi_base: u32::from_le_bytes(fields[8..12].try_into().unwrap()),
                    };
                    if fields[3] != 0
                        || io.physical == 0
                        || io.physical & 4095 != 0
                        || topology.io_apics().any(|old| {
                            old.id == io.id
                                || old.physical == io.physical
                                || old.gsi_base == io.gsi_base
                        })
                    {
                        return Err(Error::Geometry);
                    }
                    *topology
                        .io_apics
                        .iter_mut()
                        .find(|e| e.is_none())
                        .ok_or(Error::Capacity)? = Some(io);
                }
                2 => {
                    if len != 10 {
                        return Err(Error::Geometry);
                    }
                    physical.read(address, &mut fields[..10])?;
                    let route = GsiRoute::isa(
                        u32::from_le_bytes(fields[4..8].try_into().unwrap()),
                        u16::from_le_bytes(fields[8..10].try_into().unwrap()),
                    )
                    .ok_or(Error::Geometry)?;
                    if fields[2] != 0
                        || fields[3] >= 16
                        || topology
                            .overrides
                            .iter()
                            .flatten()
                            .any(|r| r.gsi == route.gsi)
                    {
                        return Err(Error::Geometry);
                    }
                    let slot = &mut topology.overrides[fields[3] as usize];
                    if slot.replace(route).is_some() {
                        return Err(Error::Geometry);
                    }
                }
                3 => {
                    if len != 8 {
                        return Err(Error::Geometry);
                    }
                    physical.read(address, &mut fields[..8])?;
                    let gsi = u32::from_le_bytes(fields[4..8].try_into().unwrap());
                    GsiRoute::isa(gsi, u16::from_le_bytes(fields[2..4].try_into().unwrap()))
                        .ok_or(Error::Geometry)?;
                    if topology.nmi_gsi(gsi) {
                        return Err(Error::Geometry);
                    }
                    *topology
                        .nmi_sources
                        .iter_mut()
                        .find(|e| e.is_none())
                        .ok_or(Error::Capacity)? = Some(gsi);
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
                _ => {} // Unhandled controller/NMI formats remain firmware-owned.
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
    fn io_apic_and_isa_override_and_nmi_reservation() {
        let mut records = [0u8; 48];
        records[..8].copy_from_slice(&record(0, 0, 1));
        records[8..20].copy_from_slice(&[1, 12, 2, 0, 0, 0, 0xc0, 0xfe, 0, 0, 0, 0]);
        records[20..30].copy_from_slice(&[2, 10, 0, 0, 2, 0, 0, 0, 0, 0]);
        records[30..40].copy_from_slice(&[2, 10, 0, 9, 9, 0, 0, 0, 15, 0]);
        records[40..48].copy_from_slice(&[3, 8, 0, 0, 8, 0, 0, 0]);
        let t = from_records(&records, 0).unwrap();
        assert_eq!(
            t.io_apics().next(),
            Some(IoApic {
                id: 2,
                physical: 0xfec00000,
                gsi_base: 0
            })
        );
        assert_eq!(t.isa_route(0), GsiRoute::isa(2, 0));
        assert_eq!(t.isa_route(9), GsiRoute::isa(9, 15));
        assert_eq!(t.isa_route(8), None);
        assert_eq!(t.isa_route(7), GsiRoute::isa(7, 0));
        records[38] = 2;
        assert_eq!(from_records(&records, 0), Err(Error::Geometry));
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
