//! Firmware-owned, checksummed ACPI root inventory for one boot.
//!
//! RSDP/RSDT/XSDT layouts follow ACPI 6.6 (also represented by Tianocore's
//! `MdePkg/Include/IndustryStandard/Acpi66.h`). WPBT bytes stay opaque here;
//! their platform-binary interpretation belongs to a separate owner.
use core::fmt;
pub mod madt;
pub mod mcfg;

/// Local inventory capacity, not an ACPI format limit.
pub const MAX_TABLES: usize = 128;
/// Owned WPBT storage, including its SDT header and arguments.
pub const MAX_WPBT_BYTES: usize = 69_632;
/// Local RSDP extension admission limit, not an ACPI format limit.
pub const MAX_RSDP_BYTES: usize = 4_096;
/// Local total physical-read budget, including headers and repeated entries.
pub const MAX_READ_BYTES: usize = 16 * 1_024 * 1_024;
const HEADER_BYTES: usize = 36;
const CHUNK_BYTES: usize = 256;

/// A failure leaves the catalog unpublished, rather than proving WPBT absent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The physical owner could not read the complete requested extent.
    Read,
    /// An RSDP or complete SDT checksum did not sum to zero.
    Checksum,
    /// Signature, length, entry stride, null address or address range is invalid.
    Geometry,
    /// A local RSDP, inventory, WPBT or total-read budget was exceeded.
    Capacity,
    /// A complete catalog has already been published for this boot.
    AlreadyInitialized,
    /// Multiple WPBT entries are not an admitted platform-binary selection.
    DuplicateWpbt,
}

/// Read-only ownership of physical memory used during capture.
///
/// The addressed memory must remain immutable for the entire `Catalog::load`
/// call. Reads must either fill all of `out` or return an error. The catalog
/// issues no read larger than 256 bytes and retains no physical references.
pub trait Physical {
    /// Copy the requested physical bytes into caller-owned storage.
    ///
    /// # Errors
    /// Return a typed failure if the complete range cannot be read.
    fn read(&self, address: u64, out: &mut [u8]) -> Result<(), Error>;
}

/// One root-listed SDT; order and duplicate entries are preserved.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Table {
    /// Original physical address, without an assumed identity mapping.
    pub physical: u64,
    /// Four signature bytes copied from the SDT header.
    pub signature: [u8; 4],
    /// Complete checksummed table extent, including the header.
    pub length: u32,
    /// Original SDT header revision byte.
    pub revision: u8,
}

impl Table {
    const EMPTY: Self = Self {
        physical: 0,
        signature: [0; 4],
        length: 0,
        revision: 0,
    };
}

/// In-place boot catalog; intended to be initialized directly in static BSS.
///
/// `None` from `wpbt()` proves absence only when `initialized()` is true.
/// No metadata or partial copied WPBT becomes visible after capture failure.
pub struct Catalog {
    tables: [Table; MAX_TABLES],
    wpbt_bytes: [u8; MAX_WPBT_BYTES],
    count: usize,
    wpbt_length: usize,
    root: Option<(u64, [u8; 4])>,
    initialized: bool,
}

impl fmt::Debug for Catalog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Catalog")
            .field("initialized", &self.initialized)
            .field("root", &self.root)
            .field("tables", &self.tables())
            .field("wpbt_length", &self.wpbt_length)
            .finish_non_exhaustive()
    }
}

impl Catalog {
    /// Const storage initialization; `load` never replaces this large value.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            tables: [Table::EMPTY; MAX_TABLES],
            wpbt_bytes: [0; MAX_WPBT_BYTES],
            count: 0,
            wpbt_length: 0,
            root: None,
            initialized: false,
        }
    }

    /// Validate an RSDP, its selected root and every root-listed SDT in place.
    ///
    /// A revision >= 2, nonzero XSDT address selects XSDT. Otherwise RSDT is
    /// selected. A corrupt selected XSDT fails; it does not silently fall back.
    /// A failed attempt can be retried, but a published catalog is immutable.
    ///
    /// # Errors
    /// Unreadable memory, malformed geometry/checksums, local capacity limits,
    /// duplicate WPBT entries or a previously published catalog.
    pub fn load(&mut self, physical: &impl Physical, rsdp: &[u8]) -> Result<(), Error> {
        if self.initialized {
            return Err(Error::AlreadyInitialized);
        }
        let (root_address, signature, stride) = root_address(rsdp)?;
        let mut reader = Reader {
            physical,
            remaining: MAX_READ_BYTES,
        };
        let root = header(&mut reader, root_address)?;
        if root.signature != signature {
            return Err(Error::Geometry);
        }
        let root_length = usize::try_from(root.length).map_err(|_| Error::Capacity)?;
        let entry_bytes = root_length - HEADER_BYTES;
        if entry_bytes % stride != 0 {
            return Err(Error::Geometry);
        }
        let count = entry_bytes / stride;
        if count > MAX_TABLES {
            return Err(Error::Capacity);
        }
        checksum_table(&mut reader, root_address, root_length, None)?;

        let mut wpbt_length = 0;
        for index in 0..count {
            let offset =
                u64::try_from(HEADER_BYTES + index * stride).map_err(|_| Error::Geometry)?;
            let at = root_address.checked_add(offset).ok_or(Error::Geometry)?;
            let mut pointer = [0; 8];
            reader.read(at, &mut pointer[..stride])?;
            let address = u64::from_le_bytes(pointer);
            let table = header(&mut reader, address)?;
            let length = usize::try_from(table.length).map_err(|_| Error::Capacity)?;
            if table.signature == *b"WPBT" {
                if wpbt_length != 0 {
                    return Err(Error::DuplicateWpbt);
                }
                if length > MAX_WPBT_BYTES {
                    return Err(Error::Capacity);
                }
                checksum_table(
                    &mut reader,
                    address,
                    length,
                    Some(&mut self.wpbt_bytes[..length]),
                )?;
                wpbt_length = length;
            } else {
                checksum_table(&mut reader, address, length, None)?;
            }
            self.tables[index] = table;
        }

        // Only these small metadata fields publish the completed in-place copy.
        self.count = count;
        self.wpbt_length = wpbt_length;
        self.root = Some((root_address, signature));
        self.initialized = true;
        Ok(())
    }

    /// Whether the selected root and every listed SDT were fully validated.
    #[must_use]
    pub const fn initialized(&self) -> bool {
        self.initialized
    }

    /// Complete root entry order, excluding the separately reported root itself.
    #[must_use]
    pub fn tables(&self) -> &[Table] {
        &self.tables[..self.count]
    }

    /// Owned complete WPBT bytes, available only after complete validation.
    #[must_use]
    pub fn wpbt(&self) -> Option<&[u8]> {
        if self.initialized && self.wpbt_length != 0 {
            Some(&self.wpbt_bytes[..self.wpbt_length])
        } else {
            None
        }
    }

    /// Selected root physical address and its validated RSDT/XSDT signature.
    #[must_use]
    pub const fn root(&self) -> Option<(u64, [u8; 4])> {
        self.root
    }
}

struct Reader<'a, P> {
    physical: &'a P,
    remaining: usize,
}

impl<P: Physical> Reader<'_, P> {
    fn read(&mut self, address: u64, out: &mut [u8]) -> Result<(), Error> {
        let length = u64::try_from(out.len()).map_err(|_| Error::Geometry)?;
        address.checked_add(length).ok_or(Error::Geometry)?;
        self.remaining = self
            .remaining
            .checked_sub(out.len())
            .ok_or(Error::Capacity)?;
        self.physical.read(address, out)
    }
}

fn root_address(rsdp: &[u8]) -> Result<(u64, [u8; 4], usize), Error> {
    if rsdp.len() < 20 || &rsdp[..8] != b"RSD PTR " {
        return Err(Error::Geometry);
    }
    if sum(&rsdp[..20]) != 0 {
        return Err(Error::Checksum);
    }
    if rsdp[15] >= 2 {
        if rsdp.len() < 36 {
            return Err(Error::Geometry);
        }
        let length = usize::try_from(little32(rsdp, 20)).map_err(|_| Error::Capacity)?;
        if length < 36 || length > rsdp.len() {
            return Err(Error::Geometry);
        }
        if length > MAX_RSDP_BYTES {
            return Err(Error::Capacity);
        }
        if sum(&rsdp[..length]) != 0 {
            return Err(Error::Checksum);
        }
        let xsdt = little64(rsdp, 24);
        if xsdt != 0 {
            return Ok((xsdt, *b"XSDT", 8));
        }
    }
    let rsdt = u64::from(little32(rsdp, 16));
    if rsdt == 0 {
        return Err(Error::Geometry);
    }
    Ok((rsdt, *b"RSDT", 4))
}

fn header(reader: &mut Reader<'_, impl Physical>, address: u64) -> Result<Table, Error> {
    if address == 0 {
        return Err(Error::Geometry);
    }
    let mut bytes = [0; HEADER_BYTES];
    reader.read(address, &mut bytes)?;
    let length = little32(&bytes, 4);
    if length < HEADER_BYTES as u32 || address.checked_add(u64::from(length)).is_none() {
        return Err(Error::Geometry);
    }
    Ok(Table {
        physical: address,
        signature: [bytes[0], bytes[1], bytes[2], bytes[3]],
        length,
        revision: bytes[8],
    })
}

fn checksum_table(
    reader: &mut Reader<'_, impl Physical>,
    address: u64,
    length: usize,
    mut copy: Option<&mut [u8]>,
) -> Result<(), Error> {
    if length > reader.remaining {
        return Err(Error::Capacity);
    }
    let mut chunk = [0; CHUNK_BYTES];
    let mut checksum = 0_u8;
    let mut offset = 0;
    while offset < length {
        let count = (length - offset).min(CHUNK_BYTES);
        let at = address
            .checked_add(u64::try_from(offset).map_err(|_| Error::Geometry)?)
            .ok_or(Error::Geometry)?;
        reader.read(at, &mut chunk[..count])?;
        checksum = checksum.wrapping_add(sum(&chunk[..count]));
        if let Some(destination) = copy.as_deref_mut() {
            destination[offset..offset + count].copy_from_slice(&chunk[..count]);
        }
        offset += count;
    }
    if checksum != 0 {
        return Err(Error::Checksum);
    }
    Ok(())
}

fn sum(bytes: &[u8]) -> u8 {
    bytes.iter().copied().fold(0, u8::wrapping_add)
}

fn little32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn little64(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes([
        bytes[at],
        bytes[at + 1],
        bytes[at + 2],
        bytes[at + 3],
        bytes[at + 4],
        bytes[at + 5],
        bytes[at + 6],
        bytes[at + 7],
    ])
}
