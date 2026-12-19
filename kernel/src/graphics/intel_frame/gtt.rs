//! Global GTT pages owned by the frame backend. Every page of the range
//! maps either a live object or the scratch page; the range never holds a
//! translation the backend did not write.

/// GGTT entry encoding for Gen6 (SNB PRM Vol 1 Part 2, 2.3): address bits
/// 31:12 in place, 39:32 in bits 11:4, cacheability in bits 2:1 and valid
/// in bit 0. The frame backend maps every page LLC-cached, which keeps
/// render engine and CPU views coherent without cache flushes.
pub fn entry(physical: u64) -> Option<u32> {
    if physical % 4096 != 0 || physical >> 40 != 0 {
        return None;
    }
    let low = physical as u32 & 0xffff_f000;
    let high = (physical >> 28) as u32 & 0xff0;
    Some(low | high | 2 << 1 | 1)
}

/// First-fit allocator over `W * 64` pages, one bit per page.
pub struct Heap<const W: usize> {
    used: [u64; W],
    pages: u32,
}

impl<const W: usize> Heap<W> {
    /// `pages` past the bitmap are never handed out.
    pub const fn new(pages: u32) -> Self {
        assert!(pages as usize <= W * 64);
        Self {
            used: [0; W],
            pages,
        }
    }

    fn taken(&self, page: u32) -> bool {
        self.used[page as usize / 64] >> (page % 64) & 1 != 0
    }

    fn mark(&mut self, first: u32, count: u32, taken: bool) {
        for page in first..first + count {
            let (word, bit) = (page as usize / 64, page % 64);
            if taken {
                self.used[word] |= 1 << bit;
            } else {
                self.used[word] &= !(1 << bit);
            }
        }
    }

    /// The first page of `count` consecutive free pages.
    pub fn allocate(&mut self, count: u32) -> Option<u32> {
        if count == 0 || count > self.pages {
            return None;
        }
        let mut page = 0;
        while page + count <= self.pages {
            // Skip whole words that are full.
            if page % 64 == 0 && self.used[page as usize / 64] == u64::MAX {
                page += 64;
                continue;
            }
            match (page..page + count).rev().find(|&p| self.taken(p)) {
                Some(taken) => page = taken + 1,
                None => {
                    self.mark(page, count, true);
                    return Some(page);
                }
            }
        }
        None
    }

    /// Return pages from one earlier allocation.
    pub fn release(&mut self, first: u32, count: u32) {
        debug_assert!(first + count <= self.pages);
        debug_assert!((first..first + count).all(|p| self.taken(p)));
        self.mark(first, count, false);
    }

    pub fn free(&self) -> u32 {
        self.pages - self.used.iter().map(|w| w.count_ones()).sum::<u32>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_encode_high_address_bits() {
        assert_eq!(entry(0x1234_5000), Some(0x1234_5005));
        assert_eq!(entry(0x2_0000_1000), Some(0x0000_1025));
        assert_eq!(entry(0xff_ffff_f000), Some(0xffff_fff5));
        assert_eq!(entry(0x100_0000_0000), None);
        assert_eq!(entry(0x1001), None);
    }

    #[test]
    fn first_fit_reuses_released_ranges() {
        let mut heap = Heap::<2>::new(100);
        assert_eq!(heap.allocate(10), Some(0));
        assert_eq!(heap.allocate(70), Some(10));
        assert_eq!(heap.allocate(30), None);
        assert_eq!(heap.allocate(20), Some(80));
        assert_eq!(heap.free(), 0);
        heap.release(0, 10);
        assert_eq!(heap.allocate(11), None);
        assert_eq!(heap.allocate(4), Some(0));
        assert_eq!(heap.allocate(6), Some(4));
        heap.release(10, 70);
        assert_eq!(heap.allocate(70), Some(10));
        assert_eq!(heap.allocate(0), None);
        assert_eq!(heap.allocate(101), None);
    }

    #[test]
    fn allocations_never_overlap() {
        let mut heap = Heap::<4>::new(256);
        let mut owned = [false; 256];
        let mut live = [(0u32, 0u32); 64];
        let mut n = 0;
        let mut seed = 0x1234_5678u32;
        for _ in 0..2000 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            if n > 0 && (seed >> 16) % 3 == 0 {
                let i = (seed >> 8) as usize % n;
                let (first, count) = live[i];
                heap.release(first, count);
                owned[first as usize..(first + count) as usize].fill(false);
                live[i] = live[n - 1];
                n -= 1;
            } else if n < live.len() {
                let count = 1 + (seed >> 20) % 24;
                if let Some(first) = heap.allocate(count) {
                    let range = first as usize..(first + count) as usize;
                    assert!(owned[range.clone()].iter().all(|&o| !o));
                    owned[range].fill(true);
                    live[n] = (first, count);
                    n += 1;
                }
            }
            assert_eq!(heap.free() as usize, owned.iter().filter(|&&o| !o).count());
        }
    }
}
