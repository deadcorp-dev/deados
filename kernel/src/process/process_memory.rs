//! Access-checked process reads through the normal demand and section owners.
use super::*;
use deados_kernel::memory::{Access, UserLayout};

const PARTIAL_COPY: u32 = 0x8000000d;
const BAD_ADDRESS: u32 = 0xc0000005;

impl World {
    pub(crate) fn read_process_memory(
        &mut self,
        caller: usize,
        handle: u64,
        source: u64,
        destination: u64,
        size: u64,
        count: u64,
    ) -> Result<(), u32> {
        let mut copied = 0u64;
        let result = (|| {
            if size == 0 {
                return Ok(());
            }
            // Even a native caller cannot name kernel addresses. Null and
            // other holes inside user space instead report a partial copy.
            for base in [source, destination] {
                if base
                    .checked_add(size)
                    .is_none_or(|end| end > UserLayout::Native64.end())
                {
                    return Err(BAD_ADDRESS);
                }
            }
            let reference = self.process_reference(caller, handle, 0x10)?; // PROCESS_VM_READ
            let target = self
                .process_refs
                .iter()
                .position(|entry| entry.as_ref() == Some(reference))
                .ok_or(PARTIAL_COPY)?;
            let space = self.task(target).space.as_ref().unwrap();
            if !space.permits(source, size, Access::Read) {
                return Err(PARTIAL_COPY);
            }

            // Bound kernel stack usage and stop at the first unwritable
            // destination page. Backward traversal preserves overlapping
            // self reads when the destination follows the source.
            let backward = caller == target && destination > source && destination < source + size;
            let mut page = [0u8; 4096];
            while copied < size {
                let left = size - copied;
                let available = if backward {
                    ((destination + left - 1) & 4095) + 1
                } else {
                    4096 - ((destination + copied) & 4095)
                };
                let bytes = left.min(available);
                let offset = if backward { left - bytes } else { copied };
                let chunk = &mut page[..bytes as usize];
                self.capture_user(target, source + offset, chunk)
                    .map_err(|_| PARTIAL_COPY)?;
                self.copy_to_user(caller, destination + offset, chunk)
                    .map_err(|_| PARTIAL_COPY)?;
                copied += bytes;
            }
            Ok(())
        })();
        if count != 0 {
            let written = match self.task(caller).layout {
                UserLayout::Compat32 => self.write(caller, count, &(copied as u32)),
                UserLayout::Native64 => self.write(caller, count, &copied),
            };
            written.map_err(|_| BAD_ADDRESS)?;
        }
        result
    }
}
