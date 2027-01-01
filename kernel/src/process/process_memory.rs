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
        self.copy_process_memory(caller, handle, false, [source, destination, size, count])
    }

    /// Page permissions of the target still apply: writing to a read-only
    /// or execute-only page first needs a protection change.
    pub(crate) fn write_process_memory(
        &mut self,
        caller: usize,
        handle: u64,
        destination: u64,
        source: u64,
        size: u64,
        count: u64,
    ) -> Result<(), u32> {
        self.copy_process_memory(caller, handle, true, [source, destination, size, count])
    }

    fn copy_process_memory(
        &mut self,
        caller: usize,
        handle: u64,
        write: bool,
        [source, destination, size, count]: [u64; 4],
    ) -> Result<(), u32> {
        // Even a native caller cannot name kernel addresses. Null and
        // other holes inside user space instead report a partial copy.
        for base in [source, destination] {
            if size != 0
                && base
                    .checked_add(size)
                    .is_none_or(|end| end > UserLayout::Native64.end())
            {
                return Err(BAD_ADDRESS);
            }
        }
        let mut copied = 0u64;
        let result = (|| {
            if size == 0 {
                return Ok(());
            }
            // PROCESS_VM_WRITE or PROCESS_VM_READ
            let reference =
                self.process_reference(caller, handle, if write { 0x20 } else { 0x10 })?;
            let target = self
                .process_refs
                .iter()
                .position(|entry| entry.as_ref() == Some(reference))
                .ok_or(PARTIAL_COPY)?;
            let [from, to] = if write {
                [caller, target]
            } else {
                [target, caller]
            };
            let space = self.task(from).space.as_ref().unwrap();
            if !space.permits(source, size, Access::Read) {
                return Err(PARTIAL_COPY);
            }

            // Bound kernel stack usage and stop at the first unwritable
            // destination page. Backward traversal preserves overlapping
            // local copies when the destination follows the source.
            let backward = from == to && destination > source && destination < source + size;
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
                self.capture_user(from, source + offset, chunk)
                    .map_err(|_| PARTIAL_COPY)?;
                self.copy_to_user(to, destination + offset, chunk)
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
    /// Rights that a Win32 call needs beyond its native service: 0 for a
    /// memory write, 1 for thread creation. The latter remains local even
    /// with a full-access handle.
    pub(crate) fn self_process_service(
        &mut self,
        slot: usize,
        op: u64,
        handle: u64,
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
        Ok(())
    }
}
