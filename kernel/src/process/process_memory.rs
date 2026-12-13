//! Access-checked process copies through the normal demand and section owners.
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

impl World {
    /// One secret per desktop boot. Return domain-separated keys only for
    /// the current token or machine, never the secret or another SID's key.
    pub(crate) fn protection_key(
        &mut self,
        slot: usize,
        domain: u64,
        salt: u64,
        output: u64,
    ) -> Result<(), u32> {
        use core::arch::x86_64::{__cpuid, _rdrand64_step};
        if domain > 4 {
            return Err(0xc000000d);
        }
        let nonce: [u8; 16] = self.read(slot, salt).map_err(|_| BAD_ADDRESS)?;
        if self.protection_key.is_none() {
            if __cpuid(1).ecx & (1 << 30) == 0 {
                return Err(0xc00000bb);
            }
            let mut secret = [0; 32];
            for chunk in secret.chunks_exact_mut(8) {
                let mut value = 0;
                if !(0..10).any(|_| unsafe { _rdrand64_step(&mut value) == 1 }) {
                    deados_protection::clear(&mut secret);
                    return Err(0xc0000001);
                }
                chunk.copy_from_slice(&value.to_le_bytes());
            }
            self.protection_key = Some(secret);
            deados_protection::clear(&mut secret);
        }
        let caller = self
            .processes
            .inspect(self.process_refs[slot].as_ref().unwrap())
            .unwrap();
        let sid = caller.token().user();
        let mut identity = [0u8; 12];
        identity[..4].copy_from_slice(&self.pids[slot].to_le_bytes());
        identity[4..].copy_from_slice(&caller.accounting.created.to_le_bytes());
        let scope = match domain {
            0 => identity.as_slice(),
            1 | 4 => &[],
            _ => sid.bytes(),
        };
        let mut key = deados_protection::hmac(
            self.protection_key.as_ref().unwrap(),
            &[b"DeadOS protection v1", &[domain as u8], &nonce, scope],
        );
        let result = self.write(slot, output, &key).map_err(|_| BAD_ADDRESS);
        deados_protection::clear(&mut key);
        result
    }
}

impl World {
    /// Re-suspending a running process never restores startup access.
    pub(crate) fn check_startup_child(&self, caller: usize, target: usize) -> Result<(), u32> {
        let creator = self
            .processes
            .inspect(self.process_refs[caller].as_ref().unwrap())
            .unwrap();
        let child = self
            .processes
            .inspect(self.process_refs[target].as_ref().unwrap())
            .unwrap();
        let tid = self.threads[target].ok_or(0xc00000bbu32)?;
        if child.parent() != Some(creator.id())
            || !self.task(target).startup_suspended
            || self.thread_count(target) != 1
            || !self.scheduler.suspended(tid).unwrap_or(false)
        {
            return Err(0xc00000bb);
        }
        Ok(())
    }

    /// Only the creator may supply startup data, and only before the
    /// primary thread first runs. No shared mappings or code pages.
    fn supply_startup_data(
        &mut self,
        caller: usize,
        target: usize,
        [source, destination, size, count]: [u64; 4],
    ) -> Result<(), u32> {
        self.check_startup_child(caller, target)?;
        let layout = self.task(caller).layout;
        if count != 0 {
            self.prepare_user_write(
                caller,
                count,
                if layout == UserLayout::Compat32 { 4 } else { 8 },
            )
            .map_err(|_| BAD_ADDRESS)?;
        }
        if size != 0 {
            let main = self.modules[target].get(0).ok_or(PARTIAL_COPY)?;
            let end = destination.checked_add(size).ok_or(PARTIAL_COPY)?;
            let space = self.task(target).space.as_ref().unwrap();
            let in_image =
                destination >= main.base && end <= main.base + u64::from(main.file.image_bytes);
            let peb = self.task(target).peb;
            let in_peb = destination >= peb && end <= peb + 4096;
            let in_startup_data = self
                .task(target)
                .startup_data
                .is_some_and(|region| region.contains(destination, size));
            // The independent reservation never admits transfers, even
            // when its protection lets the child modify its own pages.
            // The bound limits the range to at most two adjacent pages.
            if size > 4096
                || !(in_image || in_peb || in_startup_data)
                || !space.permits(destination, size, Access::Write)
                || space.permits(destination, 1, Access::Execute)
                || space.permits(end - 1, 1, Access::Execute)
            {
                return Err(PARTIAL_COPY);
            }
            let mut page = [0u8; 4096];
            let data = &mut page[..size as usize];
            self.capture_user(caller, source, data)
                .map_err(|_| PARTIAL_COPY)?;
            self.copy_to_user(target, destination, data)
                .map_err(|_| PARTIAL_COPY)?;
        }
        if count != 0 {
            match layout {
                UserLayout::Compat32 => self.write(caller, count, &(size as u32)),
                UserLayout::Native64 => self.write(caller, count, &size),
            }
            .map_err(|_| BAD_ADDRESS)?;
        }
        Ok(())
    }

    /// Thread creation remains local even with a full-access handle.
    pub(crate) fn self_process_service(
        &mut self,
        slot: usize,
        op: u64,
        handle: u64,
        args: u64,
    ) -> Result<(), u32> {
        let rights = match op {
            0 => 0x28,  // VM_OPERATION | VM_WRITE
            1 => 0x43a, // CREATE_THREAD, QUERY_INFORMATION and VM access
            _ => return Err(0xc000000d),
        };
        let r = self.process_reference(slot, handle, rights)?;
        let target = self
            .process_refs
            .iter()
            .position(|entry| entry.as_ref() == Some(r))
            .ok_or(0xc00000bbu32)?;
        if op != 0 && target != slot {
            return Err(0xc00000bb);
        }
        if handle != u64::MAX {
            self.io_reference(slot, handle, rights)?;
        }
        if op == 0 {
            let [source, destination, size, count] =
                self.read::<[u64; 4]>(slot, args).map_err(|_| BAD_ADDRESS)?;
            if target != slot {
                return self.supply_startup_data(slot, target, [source, destination, size, count]);
            }
            if size != 0 {
                self.prepare_user_write(slot, destination, size)
                    .map_err(|_| PARTIAL_COPY)?;
            }
            return self.read_process_memory(slot, u64::MAX, source, destination, size, count);
        }
        Ok(())
    }
}
