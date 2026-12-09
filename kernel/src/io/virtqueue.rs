//! Bounded split-ring completion accounting, independent of DMA and PCI.
//! The driver does not negotiate VIRTIO_F_IN_ORDER: each used element must
//! return exactly one of the published descriptor-chain heads.
use super::storage::Error;

pub const MAX_REQUESTS: usize = 16;
pub const DESCRIPTORS: usize = 3;
const _: () = assert!(MAX_REQUESTS <= u16::BITS as usize);

pub const fn depth(queue_size: usize) -> usize {
    let available = queue_size / DESCRIPTORS;
    if available < MAX_REQUESTS {
        available
    } else {
        MAX_REQUESTS
    }
}

pub struct Batch {
    start: u16,
    count: usize,
    completed: usize,
    seen: u16,
    first_error: Option<Error>,
}

impl Batch {
    pub fn new(start: u16, count: usize) -> Result<Self, Error> {
        if count == 0 || count > MAX_REQUESTS {
            return Err(Error::Range);
        }
        Ok(Self {
            start,
            count,
            completed: 0,
            seen: 0,
            first_error: None,
        })
    }

    pub fn available_index(&self) -> u16 {
        self.start.wrapping_add(self.count as u16)
    }
    pub fn used_index(&self) -> u16 {
        self.start.wrapping_add(self.completed as u16)
    }
    pub fn remaining(&self) -> usize {
        self.count - self.completed
    }

    /// The device may advance the used index by multiple entries, including
    /// across u16 wrap, but must never advance past the submitted group.
    pub fn reported(&self, used: u16) -> Result<usize, Error> {
        let count = used.wrapping_sub(self.used_index()) as usize;
        if count > self.remaining() {
            Err(Error::Device)
        } else {
            Ok(count)
        }
    }

    /// Validate the returned descriptor head before the driver accesses its
    /// DMA record. Completions may arrive in any order, exactly once each.
    pub fn accept_head(&mut self, id: u32) -> Result<usize, Error> {
        let head = id as usize;
        let slot = head / DESCRIPTORS;
        if head % DESCRIPTORS != 0 || slot >= self.count || self.seen & (1u16 << slot) != 0 {
            return Err(Error::Device);
        }
        self.seen |= 1u16 << slot;
        self.completed += 1;
        Ok(slot)
    }

    /// Normal device errors do not end the group early: every DMA owner
    /// must be returned before the caller can reuse any of the buffers.
    /// A malformed completion instead requires a transport reset.
    pub fn record_status(&mut self, expected: u32, length: u32, status: u8) -> Result<(), Error> {
        if length != expected {
            return Err(Error::Device);
        }
        let result = match status {
            0 => None,
            1 => Some(Error::Device),
            2 => Some(Error::Unsupported),
            _ => return Err(Error::Device),
        };
        if self.first_error.is_none() {
            self.first_error = result;
        }
        Ok(())
    }

    pub fn finish(self) -> Result<(), Error> {
        if self.remaining() != 0 {
            return Err(Error::Device);
        }
        self.first_error.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_batch_handles_out_of_order_completions_and_index_wrap() {
        let mut b = Batch::new(u16::MAX - 1, 4).unwrap();
        assert_eq!(b.available_index(), 2);
        assert_eq!(b.reported(0), Ok(2));
        assert_eq!(b.accept_head(9), Ok(3));
        b.record_status(4097, 4097, 0).unwrap();
        assert_eq!(b.accept_head(0), Ok(0));
        b.record_status(1, 1, 0).unwrap();
        assert_eq!(b.used_index(), 0);
        assert_eq!(b.reported(2), Ok(2));
        assert_eq!(b.accept_head(6), Ok(2));
        b.record_status(1, 1, 0).unwrap();
        assert_eq!(b.accept_head(3), Ok(1));
        b.record_status(4097, 4097, 0).unwrap();
        assert_eq!(b.remaining(), 0);
        assert_eq!(b.finish(), Ok(()));
    }

    #[test]
    fn split_batch_rejects_invalid_heads_duplicate_and_excess_used_index() {
        assert!(Batch::new(0, 0).is_err());
        assert!(Batch::new(0, MAX_REQUESTS + 1).is_err());
        let mut b = Batch::new(11, 2).unwrap();
        assert_eq!(b.reported(10), Err(Error::Device));
        assert_eq!(b.reported(14), Err(Error::Device));
        assert_eq!(b.accept_head(1), Err(Error::Device));
        assert_eq!(b.accept_head(6), Err(Error::Device));
        assert_eq!(b.accept_head(u32::MAX), Err(Error::Device));
        assert_eq!(b.accept_head(3), Ok(1));
        assert_eq!(b.accept_head(3), Err(Error::Device));
        assert_eq!(b.remaining(), 1);
        assert_eq!(b.record_status(4097, 513, 0), Err(Error::Device));
        assert_eq!(b.record_status(1, 1, 255), Err(Error::Device));
        assert_eq!(b.finish(), Err(Error::Device));
    }

    #[test]
    fn split_batch_drains_normal_io_errors_and_small_queues_fall_back() {
        assert_eq!(depth(4), 1);
        assert_eq!(depth(8), 2);
        assert_eq!(depth(32), 10);
        assert_eq!(depth(256), MAX_REQUESTS);
        let mut b = Batch::new(0, 3).unwrap();
        assert_eq!(b.accept_head(3), Ok(1));
        assert_eq!(b.record_status(1, 1, 1), Ok(()));
        assert_eq!(b.remaining(), 2);
        assert_eq!(b.accept_head(6), Ok(2));
        assert_eq!(b.record_status(1, 1, 0), Ok(()));
        assert_eq!(b.accept_head(0), Ok(0));
        assert_eq!(b.record_status(1, 1, 2), Ok(()));
        assert_eq!(b.remaining(), 0);
        assert_eq!(b.finish(), Err(Error::Device));
    }
}
