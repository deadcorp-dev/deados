//! Queue output to the window owner and route keyboard characters to one
//! waiting console client. Console pointers never cross address spaces.
use super::*;
use deados_kernel::process::ConsoleInput;

const INVALID: u32 = 0xc000000d;
const DENIED: u32 = 0xc0000022;
const BAD: u32 = 0xc0000008;
const FAULT: u32 = 0xc0000005;
const FULL: u32 = 0xc000009a;

pub(super) struct Links {
    owner: [Option<usize>; SLOTS],
    window: [u32; SLOTS],
    queue: [[u16; 4096]; SLOTS],
    used: [usize; SLOTS],
    input: [ConsoleInput; SLOTS],
}
impl Links {
    pub(super) const fn new() -> Self {
        Self {
            owner: [None; SLOTS],
            window: [0; SLOTS],
            queue: [[0; 4096]; SLOTS],
            used: [0; SLOTS],
            input: [const { ConsoleInput::new() }; SLOTS],
        }
    }
}
impl World {
    pub(super) fn console_detach(&mut self, slot: usize) {
        let c = &mut self.consoles;
        let Some(owner) = c.owner[slot].take() else {
            return;
        };
        if owner == slot {
            c.input[owner] = ConsoleInput::new();
        } else {
            c.input[owner].release(slot);
        }
        if owner == slot {
            c.window[slot] = 0;
            c.used[slot] = 0;
            for v in &mut c.owner {
                if *v == Some(slot) {
                    *v = None
                }
            }
        }
    }
    pub(crate) fn console_service(
        &mut self,
        slot: usize,
        op: u64,
        a: u64,
        b: u64,
    ) -> Result<u32, u32> {
        if matches!(op, 0 | 1) && self.consoles.owner[slot].is_some() {
            return Err(DENIED);
        }
        match op {
            0 => {
                let window = u32::try_from(a).map_err(|_| INVALID)?;
                self.gui
                    .invalidate(self.pids[slot], window)
                    .map_err(|_| BAD)?;
                self.consoles.owner[slot] = Some(slot);
                self.consoles.window[slot] = window;
                Ok(0)
            }
            1 => {
                let pid = if a == u32::MAX as u64 {
                    self.process_status(slot, u64::MAX)?.2
                } else {
                    a as u32
                };
                let target = self
                    .pids
                    .iter()
                    .position(|v| pid != 0 && *v == pid)
                    .ok_or(INVALID)?;
                let owner = self.consoles.owner[target].ok_or(BAD)?;
                let user = |i: usize| {
                    self.processes
                        .inspect(self.process_refs[i].as_ref().unwrap())
                        .unwrap()
                        .token()
                        .user()
                };
                if user(slot) != user(owner) {
                    return Err(DENIED);
                }
                self.consoles.owner[slot] = Some(owner);
                Ok(self.consoles.window[owner])
            }
            2 => {
                self.console_detach(slot);
                Ok(0)
            }
            3 => {
                let owner = self.consoles.owner[slot].ok_or(BAD)?;
                Ok(self.consoles.window[owner])
            }
            4 => {
                let owner = self.consoles.owner[slot].ok_or(BAD)?;
                let len = usize::try_from(b).map_err(|_| INVALID)?;
                let at = self.consoles.used[owner];
                if len > 512 || len > 4096 - at {
                    return Err(FULL);
                }
                let data = self.text(slot, a, len).map_err(|_| FAULT)?;
                if at == 0 {
                    self.gui
                        .invalidate(self.pids[owner], self.consoles.window[owner])
                        .map_err(|_| FULL)?;
                }
                self.consoles.queue[owner][at..at + len].copy_from_slice(&data[..len]);
                self.consoles.used[owner] += len;
                Ok(len as u32)
            }
            5 => {
                if self.consoles.owner[slot] != Some(slot) {
                    return Err(BAD);
                }
                let len = self.consoles.used[slot].min(512);
                if len == 0 {
                    return Ok(0);
                }
                let mut data = [0u16; 512];
                data[..len].copy_from_slice(&self.consoles.queue[slot][..len]);
                self.write(slot, a, &data).map_err(|_| FAULT)?;
                let used = self.consoles.used[slot];
                self.consoles.queue[slot].copy_within(len..used, 0);
                self.consoles.used[slot] -= len;
                Ok(len as u32)
            }
            6 => {
                if a == 0 || b == 0 {
                    return Err(INVALID);
                }
                let owner = self.consoles.owner[slot].ok_or(BAD)?;
                let mut ids = [0u32; SLOTS];
                let mut count = 0;
                for (i, attached) in self.consoles.owner.iter().enumerate() {
                    if *attached == Some(owner) {
                        ids[count] = self.pids[i];
                        count += 1;
                    }
                }
                if count as u64 <= b {
                    let bytes = unsafe {
                        core::slice::from_raw_parts(ids.as_ptr().cast::<u8>(), count * 4)
                    };
                    self.copy_to_user(slot, a, bytes).map_err(|_| FAULT)?;
                }
                Ok(count as u32)
            }
            7 | 9 => {
                let owner = self.consoles.owner[slot].ok_or(BAD)?;
                if owner == slot {
                    return Err(BAD);
                }
                let input = &mut self.consoles.input[owner];
                if op == 7 {
                    return input.read(slot).ok_or(DENIED);
                }
                input.release(slot).then_some(0).ok_or(DENIED)
            }
            8 => {
                if self.consoles.owner[slot] != Some(slot) {
                    return Err(BAD);
                }
                let ch = u16::try_from(a).map_err(|_| INVALID)?;
                Ok(u32::from(self.consoles.input[slot].forward(ch)))
            }
            _ => Err(INVALID),
        }
    }
}
