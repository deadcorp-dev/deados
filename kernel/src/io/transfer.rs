//! Noncontiguous, transaction-local snapshots for transfers larger than the
//! shared small-I/O arena. No physical frame escapes the transfer owner.
use crate::arch::physical::{self, Physical};
use deados_kernel::{
    io::{
        foreign,
        storage::{Error, PatchBytes},
    },
    memory::{Frame, PageInitializer, PhysicalMemory},
};
const PAGE: usize = 4096;
const PAGES: usize = foreign::MAX_FILE_BYTES / PAGE;
const NO_MEMORY: u32 = 0xc000009a;

#[must_use]
pub(crate) struct Transfer {
    frames: [Option<Frame>; PAGES],
    length: usize,
    captured: usize,
}
impl Transfer {
    pub(crate) fn new(length: usize) -> Result<Self, u32> {
        if length > foreign::MAX_FILE_BYTES {
            return Err(NO_MEMORY);
        }
        Ok(Self {
            frames: [const { None }; PAGES],
            length,
            captured: 0,
        })
    }
    pub(crate) fn push(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        bytes: &[u8],
    ) -> Result<(), u32> {
        assert!(self.captured < self.length);
        assert_eq!(bytes.len(), (self.length - self.captured).min(PAGE));
        assert_eq!(self.captured % PAGE, 0);
        let frame = memory.allocate().map_err(|_| NO_MEMORY)?;
        if Physical.initialize(frame.address(), bytes).is_err() {
            memory.release(frame).expect("unpublished transfer PFN");
            return Err(NO_MEMORY);
        }
        self.frames[self.captured / PAGE] = Some(frame);
        self.captured += bytes.len();
        Ok(())
    }
    pub(crate) fn release(mut self, memory: &mut PhysicalMemory<'_>) {
        for frame in self.frames.iter_mut().filter_map(Option::take) {
            memory.release(frame).expect("owned transfer PFN");
        }
    }
}
impl PatchBytes for Transfer {
    fn len(&self) -> usize {
        self.length
    }
    fn copy_at(&self, offset: usize, output: &mut [u8]) -> Result<(), Error> {
        if offset
            .checked_add(output.len())
            .is_none_or(|end| end > self.captured)
        {
            return Err(Error::Range);
        }
        let mut done = 0;
        while done < output.len() {
            let at = offset + done;
            let within = at % PAGE;
            let count = (PAGE - within).min(output.len() - done);
            let frame = self.frames[at / PAGE].as_ref().ok_or(Error::Missing)?;
            physical::read_cache(frame, within, &mut output[done..done + count]);
            done += count;
        }
        Ok(())
    }
}
