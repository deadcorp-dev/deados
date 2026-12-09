//! Virtual reservations are distinct from committed physical-page mappings.
use super::Protection;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionKind {
    Private,
    Image,
    ImageSection,
    Stack,
    ProcessData,
    Mapped,
}
impl RegionKind {
    pub const fn image(self) -> bool {
        matches!(self, Self::Image | Self::ImageSection)
    }
    pub const fn win32(self) -> u32 {
        match self {
            Self::Image | Self::ImageSection => 0x1000000, // MEM_IMAGE
            Self::Mapped => 0x40000,                       // MEM_MAPPED
            _ => 0x20000,                                  // MEM_PRIVATE
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Region {
    pub base: u64,
    pub bytes: u64,
    pub kind: RegionKind,
    pub allocation_protection: Protection,
}
impl Region {
    pub fn private(self) -> bool {
        self.kind == RegionKind::Private
    }
    pub fn end(self) -> u64 {
        self.base.saturating_add(self.bytes)
    }
    pub fn contains(self, base: u64, bytes: u64) -> bool {
        base >= self.base
            && base < self.end()
            && base.checked_add(bytes).is_some_and(|end| end <= self.end())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegionError {
    Invalid,
    Conflict,
    Capacity,
    Missing,
}
#[derive(Clone, Debug)]
pub struct Regions<const N: usize> {
    entries: [Option<Region>; N],
}
impl<const N: usize> Default for Regions<N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<const N: usize> Regions<N> {
    pub const fn new() -> Self {
        Self { entries: [None; N] }
    }
    pub fn insert(&mut self, region: Region) -> Result<(), RegionError> {
        if region.bytes == 0
            || region.base & 4095 != 0
            || region.bytes & 4095 != 0
            || region.base < 1 << 32
            || region
                .base
                .checked_add(region.bytes)
                .is_none_or(|end| end > 1 << 47)
        {
            return Err(RegionError::Invalid);
        }
        if self
            .entries
            .iter()
            .flatten()
            .any(|r| r.base < region.end() && region.base < r.end())
        {
            return Err(RegionError::Conflict);
        }
        let index = self
            .entries
            .iter()
            .position(|r| r.is_none())
            .ok_or(RegionError::Capacity)?;
        self.entries[index] = Some(region);
        Ok(())
    }
    pub fn choose(
        &self,
        requested: u64,
        bytes: u64,
        protection: Protection,
    ) -> Result<Region, RegionError> {
        if self.entries.iter().all(Option::is_some) {
            return Err(RegionError::Capacity);
        }
        let initial = if requested == 0 {
            0x1000000000
        } else {
            requested
        };
        let base = initial & !65535;
        let end = initial
            .checked_add(bytes)
            .and_then(|end| end.checked_add(4095))
            .map(|end| end & !4095)
            .ok_or(RegionError::Invalid)?;
        if bytes == 0 || base < 1 << 32 || end > 1 << 47 {
            return Err(RegionError::Invalid);
        }
        let bytes = end - base;
        let mut candidate = base;
        loop {
            let end = candidate
                .checked_add(bytes)
                .filter(|end| *end <= 1 << 47)
                .ok_or(RegionError::Invalid)?;
            let overlap = self
                .entries
                .iter()
                .flatten()
                .find(|r| r.base < end && candidate < r.end());
            match overlap {
                None => {
                    return Ok(Region {
                        base: candidate,
                        bytes,
                        kind: RegionKind::Private,
                        allocation_protection: protection,
                    });
                }
                Some(_) if requested != 0 => return Err(RegionError::Conflict),
                Some(r) => {
                    candidate = r
                        .end()
                        .checked_add(65535)
                        .map(|end| end & !65535)
                        .ok_or(RegionError::Invalid)?
                }
            }
        }
    }
    pub fn next_base(&self, after: u64) -> Option<u64> {
        self.entries
            .iter()
            .flatten()
            .map(|region| region.base)
            .filter(|base| *base > after)
            .min()
    }
    pub fn reserved_bytes(&self) -> u64 {
        self.entries
            .iter()
            .flatten()
            .map(|region| region.bytes)
            .sum()
    }
    pub fn containing(&self, base: u64, bytes: u64) -> Option<Region> {
        self.entries
            .iter()
            .flatten()
            .find(|r| r.contains(base, bytes))
            .copied()
    }
    /// Find a complete image reservation without colliding with private memory
    /// or an uncommitted stack. Loader images are released by their own owner.
    pub fn choose_image(&self, preferred: u64, bytes: u64) -> Result<Region, RegionError> {
        if self.entries.iter().all(Option::is_some) {
            return Err(RegionError::Capacity);
        }
        if bytes == 0 || bytes & 4095 != 0 {
            return Err(RegionError::Invalid);
        }
        let mut base = if preferred >= 1 << 32
            && preferred & 65535 == 0
            && preferred
                .checked_add(bytes)
                .is_some_and(|end| end <= 1 << 47)
        {
            preferred
        } else {
            0x180000000
        };
        loop {
            let end = base
                .checked_add(bytes)
                .filter(|end| *end <= 1 << 47)
                .ok_or(RegionError::Invalid)?;
            let overlap = self
                .entries
                .iter()
                .flatten()
                .filter(|r| r.base < end && base < r.end())
                .map(|r| r.end())
                .max();
            match overlap {
                None => {
                    return Ok(Region {
                        base,
                        bytes,
                        kind: RegionKind::Image,
                        allocation_protection: Protection::ExecuteRead,
                    });
                }
                Some(end) => {
                    base = end
                        .checked_add(65535)
                        .map(|end| end & !65535)
                        .ok_or(RegionError::Invalid)?
                }
            }
        }
    }
    pub fn release_image(&mut self, base: u64) -> Result<Region, RegionError> {
        let index = self
            .entries
            .iter()
            .position(|r| r.is_some_and(|r| r.base == base && !r.private()))
            .ok_or(RegionError::Missing)?;
        Ok(self.entries[index].take().unwrap())
    }
    pub fn release(&mut self, base: u64) -> Result<Region, RegionError> {
        let index = self
            .entries
            .iter()
            .position(|r| r.is_some_and(|r| r.base == base && r.private()))
            .ok_or(RegionError::Missing)?;
        Ok(self.entries[index].take().unwrap())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reservations_include_uncommitted_pages_and_pinned_images_cannot_be_freed() {
        let mut regions = Regions::<4>::new();
        let pinned = Region {
            base: 0x1000000000,
            bytes: 131072,
            kind: RegionKind::Image,
            allocation_protection: Protection::ExecuteRead,
        };
        regions.insert(pinned).unwrap();
        assert_eq!(
            regions.choose(pinned.base + 65536, 1, Protection::ReadWrite),
            Err(RegionError::Conflict)
        );
        assert_eq!(regions.release(pinned.base), Err(RegionError::Missing));
        let first = regions.choose(0, 4097, Protection::ReadWrite).unwrap();
        assert_eq!((first.base, first.bytes), (pinned.end(), 8192));
        regions.insert(first).unwrap();
        assert_eq!(
            regions.containing(first.base, 0),
            Some(first),
            "an adjacent reservation does not own its neighbor's base"
        );
        let second = regions.choose(0, 1, Protection::ReadWrite).unwrap();
        assert_eq!(second.base, first.base + 65536);
        assert_eq!(regions.containing(first.base + 4096, 4096), Some(first));
        assert_eq!(regions.containing(first.base + 4096, 4097), None);
        assert_eq!(regions.release(first.base).unwrap(), first);
        assert_eq!(
            regions.choose(0, 4097, Protection::ReadWrite).unwrap(),
            first
        );
        assert_eq!(
            regions.choose(u64::MAX, 1, Protection::ReadWrite),
            Err(RegionError::Invalid)
        );
    }
}
