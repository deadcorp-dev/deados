//! Virtual reservations are distinct from committed physical-page mappings.
use super::{Protection, UserLayout};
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
    // Sorted, disjoint prefix. Hole searches must not rescan the entire
    // table for every collision in a dense address space.
    entries: [Option<Region>; N],
    len: usize,
    layout: UserLayout,
}
impl<const N: usize> Default for Regions<N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<const N: usize> Regions<N> {
    pub const fn new() -> Self {
        Self::for_layout(UserLayout::Native64)
    }
    pub const fn for_layout(layout: UserLayout) -> Self {
        Self {
            entries: [None; N],
            len: 0,
            layout,
        }
    }
    pub fn layout(&self) -> UserLayout {
        self.layout
    }
    pub fn insert(&mut self, region: Region) -> Result<(), RegionError> {
        if region.bytes == 0
            || region.base & 4095 != 0
            || region.bytes & 4095 != 0
            || !self.layout.admits(region.base, region.bytes)
        {
            return Err(RegionError::Invalid);
        }
        let index = self.lower_bound(region.base);
        if index < self.len && self.entries[index].unwrap().base < region.end() {
            return Err(RegionError::Conflict);
        }
        if self.len == N {
            return Err(RegionError::Capacity);
        }
        self.entries.copy_within(index..self.len, index + 1);
        self.entries[index] = Some(region);
        self.len += 1;
        Ok(())
    }
    // First reservation ending after the given address.
    fn lower_bound(&self, address: u64) -> usize {
        self.entries[..self.len].partition_point(|entry| entry.unwrap().end() <= address)
    }
    pub fn choose(
        &self,
        requested: u64,
        bytes: u64,
        protection: Protection,
    ) -> Result<Region, RegionError> {
        if self.len == N {
            return Err(RegionError::Capacity);
        }
        let initial = if requested == 0 {
            match self.layout {
                UserLayout::Native64 => 0x1000000000,
                // NT 10 WoW64 places unhinted reservations bottom-up.
                UserLayout::Compat32 => self.layout.start(),
            }
        } else {
            requested
        };
        let base = initial & !65535;
        let end = initial
            .checked_add(bytes)
            .and_then(|end| end.checked_add(4095))
            .map(|end| end & !4095)
            .ok_or(RegionError::Invalid)?;
        if bytes == 0 || base < self.layout.start() || end > self.layout.end() {
            return Err(RegionError::Invalid);
        }
        let bytes = end - base;
        let mut candidate = base;
        loop {
            let end = candidate
                .checked_add(bytes)
                .filter(|end| *end <= self.layout.end())
                .ok_or(RegionError::Invalid)?;
            match self.occupied(candidate, end) {
                None => {
                    return Ok(Region {
                        base: candidate,
                        bytes,
                        kind: RegionKind::Private,
                        allocation_protection: protection,
                    });
                }
                Some(_) if requested != 0 => return Err(RegionError::Conflict),
                Some(end) => {
                    candidate = end
                        .checked_add(65535)
                        .map(|end| end & !65535)
                        .ok_or(RegionError::Invalid)?
                }
            }
        }
    }
    /// Search unhinted MEM_TOP_DOWN reservations from the user ceiling.
    /// Each collision rules out all placements down to its lowest base.
    pub fn choose_top_down(
        &self,
        bytes: u64,
        protection: Protection,
    ) -> Result<Region, RegionError> {
        if self.len == N {
            return Err(RegionError::Capacity);
        }
        let bytes = bytes.checked_add(4095).ok_or(RegionError::Invalid)? & !4095;
        if bytes == 0 || bytes > self.layout.end() - self.layout.start() {
            return Err(RegionError::Invalid);
        }
        let (system, system_end) = self.layout.system_reserved();
        let mut ceiling = self.layout.end();
        let mut upper = self.entries[..self.len].partition_point(|e| e.unwrap().base < ceiling);
        loop {
            let base = ceiling.checked_sub(bytes).ok_or(RegionError::Capacity)? & !65535;
            if base < self.layout.start() {
                return Err(RegionError::Capacity);
            }
            let end = base + bytes;
            if upper > 0 && self.entries[upper - 1].unwrap().base >= end {
                upper = self.entries[..upper].partition_point(|e| e.unwrap().base < end);
            }
            let reg_low = if upper > 0 && self.entries[upper - 1].unwrap().end() > base {
                let first = if upper >= 2 && self.entries[upper - 2].unwrap().end() > base {
                    self.entries[..upper - 1].partition_point(|e| e.unwrap().end() <= base)
                } else {
                    upper - 1
                };
                upper = first;
                Some(self.entries[first].unwrap().base)
            } else {
                None
            };
            let sys_low = (system < end && base < system_end).then_some(system);
            let collision = match (reg_low, sys_low) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            match collision {
                Some(low) => ceiling = low,
                None => {
                    return Ok(Region {
                        base,
                        bytes,
                        kind: RegionKind::Private,
                        allocation_protection: protection,
                    });
                }
            }
        }
    }

    /// End of the furthest occupied interval overlapping `base..end`: an
    /// existing reservation or the system-owned shared-data unit, which NT
    /// refuses to every user reservation.
    fn occupied(&self, base: u64, end: u64) -> Option<u64> {
        let (system, system_end) = self.layout.system_reserved();
        let index = self.entries[..self.len].partition_point(|entry| entry.unwrap().base < end);
        let last = index.checked_sub(1).and_then(|i| self.entries[i]);
        last.filter(|r| base < r.end())
            .map(|r| r.end())
            .max((system < end && base < system_end).then_some(system_end))
    }
    pub fn next_base(&self, after: u64) -> Option<u64> {
        let index = self.entries[..self.len].partition_point(|r| r.unwrap().base <= after);
        self.entries.get(index).copied().flatten().map(|r| r.base)
    }
    pub fn reserved_bytes(&self) -> u64 {
        self.entries[..self.len]
            .iter()
            .map(|region| region.unwrap().bytes)
            .sum()
    }
    pub fn containing(&self, base: u64, bytes: u64) -> Option<Region> {
        self.entries
            .get(self.lower_bound(base))
            .copied()
            .flatten()
            .filter(|r| r.contains(base, bytes))
    }
    pub fn in_image(&self, address: u64) -> bool {
        self.containing(address, 1)
            .is_some_and(|region| region.kind.image())
    }
    /// Find a complete image reservation without colliding with private memory
    /// or an uncommitted stack. Loader images are released by their own owner.
    pub fn choose_image(&self, preferred: u64, bytes: u64) -> Result<Region, RegionError> {
        if self.len == N {
            return Err(RegionError::Capacity);
        }
        if bytes == 0 || bytes & 4095 != 0 {
            return Err(RegionError::Invalid);
        }
        let mut base = if preferred >= self.layout.start()
            && preferred & 65535 == 0
            && preferred
                .checked_add(bytes)
                .is_some_and(|end| end <= self.layout.end())
        {
            preferred
        } else {
            match self.layout {
                UserLayout::Native64 => 0x180000000,
                UserLayout::Compat32 => 0x50000000,
            }
        };
        loop {
            let end = base
                .checked_add(bytes)
                .filter(|end| *end <= self.layout.end())
                .ok_or(RegionError::Invalid)?;
            match self.occupied(base, end) {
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
        self.remove(base, false)
    }
    pub fn release(&mut self, base: u64) -> Result<Region, RegionError> {
        self.remove(base, true)
    }
    fn remove(&mut self, base: u64, private: bool) -> Result<Region, RegionError> {
        let index = self.lower_bound(base);
        let region = self.entries
            .get(index)
            .copied()
            .flatten()
            .filter(|r| r.base == base && r.private() == private)
            .ok_or(RegionError::Missing)?;
        self.entries.copy_within(index + 1..self.len, index);
        self.len -= 1;
        self.entries[self.len] = None;
        Ok(region)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_reservations_preserve_gaps_and_ownership() {
        let mut table = Regions::<1024>::for_layout(UserLayout::Compat32);
        let start = 0x20000000;
        for i in (0..1024).rev() {
            let r = table.choose(start + i * 65536, 65536, Protection::Read).unwrap();
            table.insert(r).unwrap();
        }
        assert_eq!(table.choose(0, 4096, Protection::Read), Err(RegionError::Capacity));
        let base = start + 551 * 65536;
        assert_eq!(table.release_image(base), Err(RegionError::Missing));
        let old = table.release(base).unwrap();
        assert_eq!(table.containing(base, 1), None);
        assert!(table.containing(base - 1, 1).is_some());
        assert_eq!(table.containing(base - 1, 2), None);
        assert_eq!(table.next_base(base), Some(old.end()));
        assert_eq!(table.choose_image(start, 65536).unwrap().base, base);
        assert_eq!(table.choose(base, 65537, Protection::Read), Err(RegionError::Conflict));
        table.insert(old).unwrap();
        assert_eq!(table.containing(old.end() - 1, 1), Some(old));
    }
    #[test]
    fn top_down_skips_system_data_and_uncommitted_reservations() {
        for layout in [UserLayout::Compat32, UserLayout::Native64] {
            let mut regions = Regions::<3>::for_layout(layout);
            let ceiling = if layout == UserLayout::Compat32 {
                layout.system_reserved().0
            } else {
                layout.end()
            };
            let first = regions.choose_top_down(4097, Protection::NoAccess).unwrap();
            assert_eq!((first.base, first.bytes), (ceiling - 65536, 8192));
            regions.insert(first).unwrap();
            let big = regions.choose_top_down(512 << 20, Protection::ReadWrite).unwrap();
            assert_eq!(big.end(), first.base);
            regions.insert(big).unwrap();
            assert_eq!(regions.release(first.base), Ok(first));
            assert_eq!(regions.choose_top_down(4097, Protection::NoAccess), Ok(first));
            for invalid in [0, u64::MAX, layout.end()] {
                assert_eq!(regions.choose_top_down(invalid, Protection::Read), Err(RegionError::Invalid));
            }
            assert_eq!(
                regions.choose_top_down(layout.end() - layout.start(), Protection::Read),
                Err(RegionError::Capacity)
            );
        }
    }

    #[test]
    fn compat_reservations_use_low_layout_without_crossing_the_shared_page() {
        let mut regions = Regions::<8>::for_layout(UserLayout::Compat32);
        let layout = regions.layout();
        let heap = regions.choose(0, 4097, Protection::ReadWrite).unwrap();
        assert_eq!((heap.base, heap.bytes), (layout.start(), 8192));
        regions.insert(heap).unwrap();
        assert_eq!(
            regions.choose(0, 1, Protection::Read).unwrap().base,
            heap.base + 65536
        );
        // The typical PE32 preferred base is ordinary user memory; only a
        // conflict relocates the image.
        let image = regions.choose_image(0x400000, 8192).unwrap();
        assert_eq!(image.base, 0x400000);
        regions.insert(image).unwrap();
        assert_ne!(
            regions.choose_image(image.base, 8192).unwrap().base,
            image.base
        );
        // The shared-data allocation unit refuses every user reservation
        // (NT 10 reports ERROR_INVALID_ADDRESS there for both bitnesses).
        let (system, system_end) = layout.system_reserved();
        for base in [system, system + 0x1000, system_end - 0x1000] {
            assert_eq!(
                regions.insert(Region { base, bytes: 4096, ..heap }),
                Err(RegionError::Invalid)
            );
            assert_eq!(
                regions.choose(base, 1, Protection::Read),
                Err(RegionError::Conflict)
            );
        }
        assert_eq!(
            regions.choose(system - 0x10000, 0x20000, Protection::Read),
            Err(RegionError::Conflict)
        );
        let below = Region { base: system - 0x10000, bytes: 0x10000, ..heap };
        regions.insert(below).unwrap();
        assert_eq!(
            regions.choose_image(system - 0x10000, 0x10000),
            Err(RegionError::Invalid)
        );
        assert_eq!(regions.release(below.base).unwrap(), below);
        for invalid in [layout.start() - 4096, layout.end(), 1 << 32] {
            assert_eq!(
                regions.insert(Region {
                    base: invalid,
                    ..heap
                }),
                Err(RegionError::Invalid)
            );
        }
        assert_eq!(
            regions.choose(layout.end() - 4096, 8192, Protection::Read),
            Err(RegionError::Invalid)
        );
        let mut native = Regions::<4>::new();
        assert_eq!(native.insert(heap), Ok(()));
        assert_eq!(
            native.choose(system, 1, Protection::Read),
            Err(RegionError::Conflict)
        );
        assert_eq!(regions.release(heap.base).unwrap(), heap);
        assert_eq!(
            regions.choose(0, 4097, Protection::ReadWrite).unwrap(),
            heap
        );
    }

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
