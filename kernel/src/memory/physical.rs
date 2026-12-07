//! Bitmap allocator for firmware RAM, excluding every retained boot resident.
//! An allocated Frame is a non-copyable capability tied to one allocator.
use core::sync::atomic::{AtomicU64, Ordering};
use deados_bootinfo::BootInfo;

pub const PAGE_BYTES: u64 = 4096;
static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Range {
    pub start: u64,
    pub end: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Geometry,
    OwnerExhausted,
    Exhausted,
    ForeignFrame,
    AllocationState,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Statistics {
    pub free_pages: usize,
    pub allocated_pages: usize,
    pub peak_allocated_pages: usize,
    pub address_limit: u64,
}

#[derive(Debug)]
#[must_use = "retain the page owner until its mappings and users have retired"]
pub struct Frame {
    address: u64,
    owner: u64,
}
impl Frame {
    pub fn address(&self) -> u64 {
        self.address
    }
}
/// One counted capability for a shared physical page. Retaining and releasing
/// references is serialized by the same physical-memory owner as allocation.
#[derive(Debug)]
#[must_use = "release this shared-frame reference through its memory owner"]
pub struct SharedFrame {
    address: u64,
    owner: u64,
}
impl SharedFrame {
    pub fn address(&self) -> u64 {
        self.address
    }
}
#[derive(Clone, Copy, Debug)]
struct SharedRecord {
    address: u64,
    references: u32,
}

#[derive(Debug)]
pub struct PhysicalMemory<'a> {
    bits: &'a mut [u64],
    owner: u64,
    hint: usize,
    free: usize,
    allocated: usize,
    peak_allocated: usize,
    ram_pages: usize,
    shared: [Option<SharedRecord>; 16],
}
impl<'a> PhysicalMemory<'a> {
    /// The bitmap's capacity selects the managed physical range, at most 4 GiB
    /// for the initial PC profile. Caller-provided retained ranges include the
    /// kernel and boot-information block. Modules and low firmware RAM are
    /// reserved here, so no client can accidentally allocate those residents.
    pub fn from_boot(
        boot: &BootInfo<'_>,
        bits: &'a mut [u64],
        retained: &[Range],
    ) -> Result<Self, Error> {
        if bits.is_empty() || bits.len() > 16384 || retained.iter().any(|r| r.start > r.end) {
            return Err(Error::Geometry);
        }
        let mut current = NEXT_OWNER.load(Ordering::Relaxed);
        let owner = loop {
            let next = current.checked_add(1).ok_or(Error::OwnerExhausted)?;
            match NEXT_OWNER.compare_exchange_weak(
                current,
                next,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => break current,
                Err(actual) => current = actual,
            }
        };
        bits.fill(u64::MAX);
        let mut result = Self {
            bits,
            owner,
            hint: 0,
            free: 0,
            allocated: 0,
            peak_allocated: 0,
            ram_pages: 0,
            shared: [None; 16],
        };
        for region in boot.regions().filter(|r| r.usable()) {
            let first = region.base.div_ceil(PAGE_BYTES);
            let end = region.end() / PAGE_BYTES;
            result.mark(first, end, false);
        }
        // Firmware reservations win over overlapping usable entries.
        for region in boot.regions().filter(|r| !r.usable()) {
            result.reserve(Range {
                start: region.base,
                end: region.end(),
            });
        }
        // Snapshot classified RAM before reserving kernel/modules/firmware
        // loans. Counting the bitmap handles partial pages, duplicate usable
        // ranges, reserved overlap and the managed address limit consistently.
        result.ram_pages = result
            .bits
            .iter()
            .map(|word| word.count_zeros() as usize)
            .sum();
        result.reserve(Range {
            start: 0,
            end: 0x100000,
        });
        for range in retained {
            result.reserve(*range);
        }
        for module in boot.modules() {
            result.reserve(Range {
                start: module.start,
                end: module.end,
            });
        }
        if let Some(display) = boot.framebuffer() {
            result.reserve(Range {
                start: display.address,
                end: display.end(),
            });
        }
        result.free = result
            .bits
            .iter()
            .map(|word| word.count_zeros() as usize)
            .sum();
        Ok(result)
    }
    fn reserve(&mut self, range: Range) {
        if range.start == range.end {
            return;
        }
        self.mark(
            range.start / PAGE_BYTES,
            range.end.div_ceil(PAGE_BYTES),
            true,
        );
    }
    fn mark(&mut self, first: u64, end: u64, used: bool) {
        let limit = (self.bits.len() * 64) as u64;
        let mut first = first.min(limit) as usize;
        let end = end.min(limit) as usize;
        while first < end {
            let word = first / 64;
            let stop = end.min((word + 1) * 64);
            let low = first % 64;
            let count = stop - first;
            let mask = if count == 64 {
                u64::MAX
            } else {
                ((1u64 << count) - 1) << low
            };
            if used {
                self.bits[word] |= mask;
            } else {
                self.bits[word] &= !mask;
            }
            first = stop;
        }
    }
    pub fn allocate(&mut self) -> Result<Frame, Error> {
        if self.free == 0 {
            return Err(Error::Exhausted);
        }
        for offset in 0..self.bits.len() {
            let index = (self.hint + offset) % self.bits.len();
            let available = !self.bits[index];
            if available == 0 {
                continue;
            }
            let bit = available.trailing_zeros() as usize;
            self.bits[index] |= 1u64 << bit;
            self.free -= 1;
            self.allocated += 1;
            self.peak_allocated = self.peak_allocated.max(self.allocated);
            self.hint = index;
            return Ok(Frame {
                address: ((index * 64 + bit) as u64) * PAGE_BYTES,
                owner: self.owner,
            });
        }
        Err(Error::AllocationState)
    }
    /// Failed release returns the unchanged capability to its actual owner.
    pub fn release(&mut self, frame: Frame) -> Result<(), (Error, Frame)> {
        if frame.owner != self.owner {
            return Err((Error::ForeignFrame, frame));
        }
        if self
            .shared
            .iter()
            .flatten()
            .any(|r| r.address == frame.address)
        {
            return Err((Error::AllocationState, frame));
        }
        let index = (frame.address / PAGE_BYTES) as usize;
        let word = index / 64;
        let bit = index % 64;
        if word >= self.bits.len() || self.bits[word] & (1u64 << bit) == 0 || self.allocated == 0 {
            return Err((Error::AllocationState, frame));
        }
        self.bits[word] &= !(1u64 << bit);
        self.free += 1;
        self.allocated -= 1;
        self.hint = self.hint.min(word);
        Ok(())
    }
    pub fn statistics(&self) -> Statistics {
        Statistics {
            free_pages: self.free,
            allocated_pages: self.allocated,
            peak_allocated_pages: self.peak_allocated,
            address_limit: (self.bits.len() as u64) * 64 * PAGE_BYTES,
        }
    }
    /// Full usable RAM pages inside this owner's managed range. Boot residents
    /// consume RAM rather than changing its size; allocation/release is separate.
    pub fn ram_pages(&self) -> usize {
        self.ram_pages
    }
    pub fn share(&mut self, frame: Frame) -> Result<SharedFrame, (Error, Frame)> {
        if !self.owns(&frame) {
            return Err((Error::ForeignFrame, frame));
        }
        let Some(slot) = self.shared.iter_mut().find(|r| r.is_none()) else {
            return Err((Error::Exhausted, frame));
        };
        *slot = Some(SharedRecord {
            address: frame.address,
            references: 1,
        });
        Ok(SharedFrame {
            address: frame.address,
            owner: frame.owner,
        })
    }
    pub fn retain_shared(&mut self, frame: &SharedFrame) -> Result<SharedFrame, Error> {
        if frame.owner != self.owner {
            return Err(Error::ForeignFrame);
        }
        let record = self
            .shared
            .iter_mut()
            .flatten()
            .find(|r| r.address == frame.address)
            .ok_or(Error::AllocationState)?;
        record.references = record.references.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(SharedFrame {
            address: frame.address,
            owner: frame.owner,
        })
    }
    pub fn release_shared(&mut self, frame: SharedFrame) -> Result<(), (Error, SharedFrame)> {
        if frame.owner != self.owner {
            return Err((Error::ForeignFrame, frame));
        }
        let Some(index) = self
            .shared
            .iter()
            .position(|r| r.is_some_and(|r| r.address == frame.address))
        else {
            return Err((Error::AllocationState, frame));
        };
        let record = self.shared[index].as_mut().unwrap();
        if record.references > 1 {
            record.references -= 1;
            return Ok(());
        }
        self.shared[index] = None;
        self.release(Frame {
            address: frame.address,
            owner: frame.owner,
        })
        .expect("last shared reference owns allocated frame");
        Ok(())
    }
    pub(super) fn owns_shared(&self, frame: &SharedFrame) -> bool {
        frame.owner == self.owner
            && self
                .shared
                .iter()
                .flatten()
                .any(|r| r.address == frame.address && r.references > 0)
    }
    pub(super) fn owns(&self, frame: &Frame) -> bool {
        let index = (frame.address / PAGE_BYTES) as usize;
        frame.owner == self.owner
            && !self
                .shared
                .iter()
                .flatten()
                .any(|r| r.address == frame.address)
            && self
                .bits
                .get(index / 64)
                .is_some_and(|word| word & (1u64 << (index % 64)) != 0)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{vec, vec::Vec};
    fn boot_map() -> Vec<u8> {
        let mut bytes = vec![0; 8];
        bytes.extend(6u32.to_le_bytes());
        bytes.extend(64u32.to_le_bytes());
        bytes.extend(24u32.to_le_bytes());
        bytes.extend(0u32.to_le_bytes());
        for (start, length, kind) in [(0x100000u64, 0x10000u64, 1u32), (0x102800, 0x100, 2)] {
            bytes.extend(start.to_le_bytes());
            bytes.extend(length.to_le_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend([0; 4]);
        }
        bytes.extend([0, 0, 0, 0, 8, 0, 0, 0]);
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        bytes
    }
    #[test]
    fn ram_count_unifies_partial_overlapping_and_reserved_firmware_before_boot_loans() {
        let mut bytes = vec![0; 8];
        bytes.extend(6u32.to_le_bytes());
        bytes.extend(112u32.to_le_bytes());
        bytes.extend(24u32.to_le_bytes());
        bytes.extend(0u32.to_le_bytes());
        for (start, length, kind) in [
            (0x100100u64, 0x100u64, 1u32),
            (0x101000, 0x4000, 1),
            (0x102000, 0x2000, 1),
            (0x102800, 0x100, 2),
        ] {
            bytes.extend(start.to_le_bytes());
            bytes.extend(length.to_le_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend([0; 4]);
        }
        bytes.extend([0, 0, 0, 0, 8, 0, 0, 0]);
        let length = bytes.len() as u32;
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(
            &boot,
            &mut bits,
            &[Range {
                start: 0x101010,
                end: 0x101020,
            }],
        )
        .unwrap();
        // Only pages101,103,104 are firmware RAM;101 is retained by boot.
        assert_eq!(memory.ram_pages(), 3);
        assert_eq!(memory.statistics().free_pages, 2);
        let first = memory.allocate().unwrap();
        let second = memory.allocate().unwrap();
        assert!(memory.allocate().is_err());
        assert_eq!(memory.ram_pages(), 3);
        memory.release(first).unwrap();
        memory.release(second).unwrap();
        assert_eq!(memory.statistics().free_pages, 2);
        assert_eq!(memory.ram_pages(), 3);
    }
    #[test]
    fn shared_capabilities_reject_foreign_owners_and_return_the_page_on_last_release() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut a = [0; 8];
        let mut b = [0; 8];
        let mut owner = PhysicalMemory::from_boot(&boot, &mut a, &[]).unwrap();
        let mut foreign = PhysicalMemory::from_boot(&boot, &mut b, &[]).unwrap();
        let before = owner.statistics();
        let frame = owner.allocate().unwrap();
        let shared = owner.share(frame).unwrap();
        assert!(matches!(
            foreign.retain_shared(&shared),
            Err(Error::ForeignFrame)
        ));
        let (error, shared) = foreign.release_shared(shared).unwrap_err();
        assert_eq!(error, Error::ForeignFrame);
        let other = owner.retain_shared(&shared).unwrap();
        owner.release_shared(shared).unwrap();
        assert!(owner.owns_shared(&other));
        assert_eq!(owner.statistics().allocated_pages, 1);
        owner.release_shared(other).unwrap();
        assert_eq!(
            owner.statistics(),
            super::Statistics {
                peak_allocated_pages: 1,
                ..before
            }
        );
    }
    #[test]
    fn pages_never_include_partial_firmware_or_boot_reservations() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut bits = [0; 8];
        let mut memory = PhysicalMemory::from_boot(
            &boot,
            &mut bits,
            &[Range {
                start: 0x100001,
                end: 0x101001,
            }],
        )
        .unwrap();
        assert_eq!(memory.ram_pages(), 15);
        let mut addresses = vec![];
        while let Ok(frame) = memory.allocate() {
            addresses.push(frame.address());
        }
        assert_eq!(addresses.len(), 13);
        assert!(!addresses.contains(&0x100000));
        assert!(!addresses.contains(&0x101000));
        assert!(!addresses.contains(&0x102000));
        assert_eq!(memory.statistics().free_pages, 0);
    }
    #[test]
    fn foreign_release_retains_the_capability_and_recycling_is_exact() {
        let bytes = boot_map();
        let boot = BootInfo::parse(&bytes).unwrap();
        let mut a = [0; 8];
        let mut b = [0; 8];
        let mut first = PhysicalMemory::from_boot(&boot, &mut a, &[]).unwrap();
        let mut second = PhysicalMemory::from_boot(&boot, &mut b, &[]).unwrap();
        let before = first.statistics();
        let frame = first.allocate().unwrap();
        let address = frame.address();
        let (error, frame) = second.release(frame).unwrap_err();
        assert_eq!(error, Error::ForeignFrame);
        first.release(frame).unwrap();
        assert_eq!(
            first.statistics(),
            super::Statistics {
                peak_allocated_pages: 1,
                ..before
            }
        );
        assert_eq!(first.allocate().unwrap().address(), address);
    }
}
