//! Optional fifth disk, reserved for authored paging images only.
use crate::{
    arch::physical::{self, Physical},
    drivers::{serial::Serial, storage::Disk},
};
use core::fmt::Write;
use deados_kernel::{
    io::storage::{Block, Error},
    memory::{
        Frame, PAGE_IN_BATCH, PageInitializer, PageIo, PageRead, PagingSlot, SpaceError,
        pagefile::{PAGE_SIZE, PageFile},
    },
};

pub(crate) struct PagingDisk {
    file: PageFile<Disk>,
}
pub(crate) enum PagingDevice {
    Ready(PagingDisk),
    Rejected(Disk),
}
impl PagingDevice {
    pub(crate) fn mount(disk: Disk) -> Self {
        if !disk.writable() {
            return Self::Rejected(disk);
        }
        match PageFile::mount(disk) {
            Ok(file) => {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: paging device slots={} mounted=true",
                    file.slots()
                );
                Self::Ready(PagingDisk { file })
            }
            Err((error, disk)) => {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: paging device refused {error:?}"
                );
                Self::Rejected(disk)
            }
        }
    }
    pub(crate) fn slots(&self) -> usize {
        match self {
            Self::Ready(disk) => disk.file.slots(),
            Self::Rejected(_) => 0,
        }
    }
    pub(crate) fn ready(&mut self) -> Option<&mut PagingDisk> {
        match self {
            Self::Ready(disk) => Some(disk),
            _ => None,
        }
    }
    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        let disk = match self {
            Self::Ready(paging) => paging.file.device_mut(),
            Self::Rejected(disk) => return disk.stop(),
        };
        let flush = disk.flush();
        let stop = disk.stop();
        flush.and(stop)
    }
}
impl PagingDisk {
    /// Input capture can read a nonresident private page without publishing
    /// a PFN. Read the complete slot into a bounded kernel scratch page first.
    pub(crate) fn capture(
        &mut self,
        slot: &PagingSlot,
        offset: usize,
        output: &mut [u8],
    ) -> Result<(), SpaceError> {
        let end = offset
            .checked_add(output.len())
            .filter(|&end| end <= PAGE_SIZE)
            .ok_or(SpaceError::Initialization)?;
        let mut page = [0; PAGE_SIZE];
        self.file
            .read(slot.index(), &mut page)
            .map_err(|_| SpaceError::PagingIo)?;
        output.copy_from_slice(&page[offset..end]);
        if crate::init::trace_vm() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: paging capture slot={}",
                slot.index()
            );
        }
        Ok(())
    }
}
impl PageIo for PagingDisk {
    fn stage_page_out(&mut self, slot: &PagingSlot, frame: &Frame) -> Result<(), SpaceError> {
        let mut page = [0; PAGE_SIZE];
        physical::read_private_page(frame, &mut page);
        self.file
            .stage_write(slot.index(), &page)
            .map_err(|_| SpaceError::PagingIo)
    }
    fn flush_page_out(&mut self) -> Result<(), SpaceError> {
        self.file.flush().map_err(|_| SpaceError::PagingIo)
    }
    fn abort_page_out(&mut self) {
        self.file.abort();
    }
    fn page_in(&mut self, slot: &PagingSlot, frame: &Frame) -> Result<(), SpaceError> {
        let mut page = [0; PAGE_SIZE];
        self.file
            .read(slot.index(), &mut page)
            .map_err(|_| SpaceError::PagingIo)?;
        Physical.initialize(frame.address(), &page)?;
        if crate::init::trace_vm() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: paging page-in slot={}",
                slot.index()
            );
        }
        Ok(())
    }
    fn page_in_batch(&mut self, reads: &[PageRead<'_>]) -> Result<(), SpaceError> {
        if !(1..=PAGE_IN_BATCH).contains(&reads.len()) {
            return Err(SpaceError::Initialization);
        }
        if reads.len() == 1 {
            return self.page_in(reads[0].slot, reads[0].frame);
        }
        let first = reads[0].slot.index();
        if reads
            .iter()
            .enumerate()
            .any(|(i, read)| first.checked_add(i) != Some(read.slot.index()))
        {
            return Err(SpaceError::Initialization);
        }
        // Bounded scratch on the sole paging/edit lane. The transport
        // performs the whole read group before any candidate is initialized.
        let mut scratch = [0; PAGE_IN_BATCH * PAGE_SIZE];
        let bytes = &mut scratch[..reads.len() * PAGE_SIZE];
        self.file
            .read_run(first, bytes)
            .map_err(|_| SpaceError::PagingIo)?;
        for (read, page) in reads.iter().zip(bytes.chunks_exact(PAGE_SIZE)) {
            Physical.initialize(read.frame.address(), page)?;
        }
        if crate::init::trace_vm() {
            let _ = writeln!(
                Serial::emergency(),
                "deados: paging page-in batch first={first} pages={}",
                reads.len()
            );
        }
        Ok(())
    }
}
