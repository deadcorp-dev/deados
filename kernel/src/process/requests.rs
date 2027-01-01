//! Power requests hold the kernel idle timers until their counts reach
//! zero or the last handle closes. Execution requests also keep the system
//! awake on this non-Modern-Standby profile.
use super::*;

const INVALID: u32 = 0xc000000d;
const HANDLE: u32 = 0xc0000008;
const FAULT: u32 = 0xc0000005;
const MEMORY: u32 = 0xc0000017;

pub(super) struct Request {
    owner: Sid,
    level: u32,
    _reason: [u16; 128],
    counts: [u32; 4],
    pub(super) state: deados_kernel::power::ExecutionState,
}
impl Secured for Request {
    fn write_level(&self) -> u32 {
        self.level
    }
    fn descriptor(&self) -> Descriptor<'_> {
        Descriptor {
            owner: self.owner,
            dacl: None,
        }
    }
    fn mapping(&self) -> GenericMapping {
        GenericMapping {
            read: 0,
            write: 1,
            execute: 0,
            all: 1,
        }
    }
    fn valid_access(&self) -> u32 {
        1
    }
}
impl World {
    pub(crate) fn power_request(
        &mut self,
        slot: usize,
        op: u64,
        arg: u64,
        value: u64,
        bytes: u64,
    ) -> Result<u32, u32> {
        if op == 7 {
            if arg != 0 || value != 0 || bytes != 0 {
                return Err(INVALID);
            }
            return Ok(self.battery.as_mut().map(|m| m.read(&self.clock))
                .unwrap_or_default().packed());
        }
        if op == 6 {
            return Ok(self.firmware_type as u32);
        }
        if op == 4 {
            return Ok(self.power.execution_requirements());
        }
        if op == 5 {
            // ACPI 6.5 FADT Preferred_PM_Profile. The firmware catalogue
            // contains only complete, checksum-verified copies.
            let profile = self.firmware.find(u32::from_le_bytes(*b"FACP"))
                .and_then(|table| table.get(45)).copied().unwrap_or(0);
            return Ok(u32::from(profile));
        }
        if op == 3 {
            let tables = self.firmware;
            let data = tables.find(arg as u32).ok_or(0xc0000225u32)?;
            if value != 0 && bytes >= data.len() as u64 {
                self.copy_to_user(slot, value, data).map_err(|_| FAULT)?;
            }
            return Ok(data.len() as u32);
        }
        let reference = self.process_refs[slot].as_ref().unwrap();
        if op == 0 {
            if !(1..128).contains(&value) {
                return Err(INVALID);
            }
            let mut reason = [0u16; 128];
            let out = unsafe {
                core::slice::from_raw_parts_mut(
                    reason.as_mut_ptr().cast::<u8>(),
                    value as usize * 2,
                )
            };
            self.capture_user(slot, arg, out).map_err(|_| FAULT)?;
            let token = self.effective_token(slot).clone();
            let request = Request {
                owner: token.user(),
                level: self.creator_level(slot),
                _reason: reason,
                counts: [0; 4],
                state: Default::default(),
            };
            let object = self.power_requests.create(request).map_err(|_| MEMORY)?;
            let book = self.processes.inspect_mut(reference).unwrap().handles_mut();
            let result = book
                .open(
                    &mut self.power_requests,
                    &object,
                    &token,
                    1,
                    HandleFlags::default(),
                )
                .map(|h| h.raw())
                .map_err(|_| MEMORY);
            self.power_requests
                .release(object)
                .ok()
                .expect("power request publication");
            return result;
        }
        let handle = Handle::from_raw(u32::try_from(arg).map_err(|_| HANDLE)?);
        let object = self
            .processes
            .inspect(reference)
            .unwrap()
            .handles()
            .reference(handle, 1)
            .map_err(|_| HANDLE)?;
        let request = self
            .power_requests
            .inspect_mut(object)
            .map_err(|_| HANDLE)?;
        if value == 2 {
            return Err(0xc00000bb);
        }
        let count = request.counts.get_mut(value as usize).ok_or(INVALID)?;
        *count = match op {
            1 => count.checked_add(1),
            2 => count.checked_sub(1),
            _ => None,
        }
        .ok_or(INVALID)?;
        let mut flags = 0x80000000;
        if request.counts[0] != 0 {
            flags |= 2
        }
        if request.counts[1] != 0 || request.counts[3] != 0 {
            flags |= 1
        }
        self.power
            .set_execution_state(&mut request.state, flags, self.clock.milliseconds())
            .expect("validated idle holds");
        Ok(0)
    }
}
