//! Checked resource geometry shared by hardware owners and host tests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Extent {
    pub start: u64,
    pub end: u64,
}
impl Extent {
    pub fn new(start: u64, bytes: u64) -> Option<Self> {
        if bytes == 0 {
            return None;
        }
        Some(Self {
            start,
            end: start.checked_add(bytes)?,
        })
    }
    pub fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
    pub fn rounded(self, alignment: u64, limit: u64) -> Option<Self> {
        if !alignment.is_power_of_two() || self.start >= self.end {
            return None;
        }
        let start = self.start & !(alignment - 1);
        let end = self.end.checked_add(alignment - 1)? & !(alignment - 1);
        (end <= limit).then_some(Self { start, end })
    }
    pub fn register(self, offset: u64, width: u64) -> Option<u64> {
        if !matches!(width, 1 | 2 | 4 | 8) {
            return None;
        }
        let address = self.start.checked_add(offset)?;
        (address % width == 0 && address.checked_add(width)? <= self.end).then_some(address)
    }
    pub fn dma_fits(self, alignment: u64, address_bits: u8) -> bool {
        alignment.is_power_of_two()
            && self.start % alignment == 0
            && self.start < self.end
            && (1..=64).contains(&address_bits)
            && (address_bits == 64 || self.end <= 1u64 << address_bits)
    }
}
/// Geometry of a permanent high-half 2 MiB MMIO aperture reservation.
/// This range is separate from the user root and snapshot aperture.
pub const MMIO_APERTURE_BASE: u64 = 0xffff_fe80_0000_0000;
pub const MMIO_APERTURE_BYTES: u64 = 16 << 30;
pub const MMIO_PAGE: u64 = 1 << 21;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HighMmio {
    pub physical: Extent,
    pub virtual_pages: Extent,
    pub virtual_start: u64,
    pub next: u64,
}
impl HighMmio {
    pub fn plan(extent: Extent, used: u64, physical_limit: u64) -> Option<Self> {
        if extent.start < 1 << 32 || used % MMIO_PAGE != 0 {
            return None;
        }
        let physical = extent.rounded(MMIO_PAGE, physical_limit)?;
        let bytes = physical.end - physical.start;
        let next = used.checked_add(bytes)?;
        if next > MMIO_APERTURE_BYTES {
            return None;
        }
        let virtual_pages = Extent::new(MMIO_APERTURE_BASE.checked_add(used)?, bytes)?;
        let virtual_start = virtual_pages
            .start
            .checked_add(extent.start - physical.start)?;
        Some(Self {
            physical,
            virtual_pages,
            virtual_start,
            next,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn high_mmio_preserves_offset_and_rejects_unmapped_physical_bits() {
        let extent = Extent::new(0x1_0020_0120, 0x200000).unwrap();
        let plan = HighMmio::plan(extent, MMIO_PAGE, 1 << 40).unwrap();
        assert_eq!(
            plan.physical,
            Extent::new(0x1_0020_0000, 2 * MMIO_PAGE).unwrap()
        );
        assert_eq!(plan.virtual_start, MMIO_APERTURE_BASE + MMIO_PAGE + 0x120);
        assert_eq!(plan.next, 3 * MMIO_PAGE);
        assert!(HighMmio::plan(extent, 1, 1 << 40).is_none());
        assert!(HighMmio::plan(extent, MMIO_APERTURE_BYTES - MMIO_PAGE, 1 << 40).is_none());
        assert!(HighMmio::plan(extent, 0, 1 << 32).is_none());
    }
    #[test]
    fn extent_rejects_overflow_alignment_and_address_limit() {
        assert!(Extent::new(u64::MAX, 2).is_none());
        let e = Extent::new(0xfee00000, 4096).unwrap();
        assert_eq!(
            e.rounded(1 << 21, 1 << 32),
            Extent::new(0xfee00000, 1 << 21)
        );
        assert_eq!(e.register(4092, 4), Some(0xfee00ffc));
        assert_eq!(e.register(4094, 4), None);
        assert!(Extent::new(0xffff_f000, 4096).unwrap().dma_fits(4096, 32));
        assert!(!Extent::new(0xffff_f000, 8192).unwrap().dma_fits(4096, 32));
        assert!(!Extent::new(0x1001, 4096).unwrap().dma_fits(4096, 32));
    }
}
