//! Raw NT system calls that open or assign processes, threads and tokens.
//! NTDLL exports each one as a plain system call stub, so a caller may copy
//! the stub or call it directly: every argument has the documented C type,
//! and the unused half of a 32-bit argument is undefined.
use super::*;
use crate::arch::user::Context;
use deados_kernel::memory::{Access, UserLayout};
use deados_kernel::objects::HandleFlags;

const INVALID: u32 = 0xc000000d;
const FAULT: u32 = 0xc0000005;
const ALIGN: u32 = 0x80000002;
const INVALID_CID: u32 = 0xc000000b;
const PARAMETER_MIX: u32 = 0xc0000030;
const OBJ_INHERIT: u32 = 2;
const OBJ_PERMANENT: u32 = 0x10;
const THREAD_IMPERSONATION_TOKEN: u32 = 5;

/// The token owner reports Win32 errors to its other callers.
fn token_status(error: u32) -> u32 {
    match error {
        5 => 0xc0000022,
        6 => 0xc0000008,
        8 => 0xc0000017,
        50 => 0xc00000bb,
        998 => FAULT,
        1008 => 0xc000007c,
        1346 => 0xc00000a5,
        1349 => 0xc00000a8,
        _ => INVALID,
    }
}

fn handle_flags(attributes: u32) -> HandleFlags {
    HandleFlags {
        inherit: attributes & OBJ_INHERIT != 0,
        ..HandleFlags::default()
    }
}

impl World {
    fn native_word(&self, slot: usize) -> u64 {
        if self.task(slot).layout == UserLayout::Compat32 {
            4
        } else {
            8
        }
    }

    fn native_words<const N: usize>(&self, slot: usize, address: u64) -> Result<[u64; N], u32> {
        let word = self.native_word(slot);
        if address & (word - 1) != 0 {
            return Err(ALIGN);
        }
        if word == 4 {
            self.read::<[u32; N]>(slot, address)
                .map(|words| words.map(u64::from))
        } else {
            self.read(slot, address)
        }
        .map_err(|_| FAULT)
    }

    fn check_handle_output(&self, slot: usize, address: u64) -> Result<(), u32> {
        let word = self.native_word(slot);
        if address & (word - 1) != 0 {
            return Err(ALIGN);
        }
        if !self
            .task(slot)
            .space
            .as_ref()
            .unwrap()
            .permits(address, word, Access::Write)
        {
            return Err(FAULT);
        }
        Ok(())
    }

    fn write_handle(&mut self, slot: usize, address: u64, handle: u32) -> Result<(), u32> {
        if self.native_word(slot) == 4 {
            self.write(slot, address, &handle)
        } else {
            self.write(slot, address, &u64::from(handle))
        }
        .map_err(|_| FAULT)
    }

    /// Processes and threads are opened by CLIENT_ID. Neither has a name in
    /// the object namespace.
    fn open_client(&mut self, slot: usize, frame: &Context, thread: bool) -> Result<(), u32> {
        let output = frame.arg(0);
        self.check_handle_output(slot, output)?;
        let access = frame.arg(1) as u32;
        let attributes: [u64; 6] = self.native_words(slot, frame.arg(2))?;
        let flags = attributes[3] as u32;
        if flags & OBJ_PERMANENT != 0 {
            return Err(INVALID);
        }
        if frame.arg(3) == 0 || attributes[2] != 0 {
            return Err(PARAMETER_MIX);
        }
        let [process, id] = self.native_words(slot, frame.arg(3))?;
        let owner = |id: u64| {
            self.live_threads
                .iter()
                .flatten()
                .find(|live| u64::from(live.tid.raw()) == id)
                .map(|live| u64::from(self.pids[live.slot]))
        };
        // Both members must agree when both are present.
        if (thread || id != 0) && owner(id).is_none_or(|pid| process != 0 && process != pid)
            || !thread && process == 0
        {
            return Err(INVALID_CID);
        }
        let handle = if thread {
            self.open_thread_by_id(slot, access, id, handle_flags(flags))?
        } else {
            self.open_process_by_id(slot, access, process, handle_flags(flags))?
        };
        self.write_handle(slot, output, handle)
    }

    fn assign_thread_token(&mut self, slot: usize, frame: &Context) -> Result<(), u32> {
        if frame.arg(1) as u32 != THREAD_IMPERSONATION_TOKEN {
            return Err(0xc0000003);
        }
        if u64::from(frame.arg(3) as u32) != self.native_word(slot) {
            return Err(0xc0000004);
        }
        let [token] = self.native_words(slot, frame.arg(2))?;
        self.set_thread_token(slot, frame.arg(0), token)
            .map_err(token_status)?;
        Ok(())
    }

    pub(crate) fn native_call(&mut self, slot: usize, frame: &Context) -> u32 {
        let argument = |world: &Self| world.arg(slot, frame, 4).map_err(|_| FAULT);
        let result = match frame.service() {
            0x26 => self.open_client(slot, frame, false),
            0x139 => self.open_client(slot, frame, true),
            0x0d => self.assign_thread_token(slot, frame),
            // NtOpenProcessToken and NtOpenProcessTokenEx
            number @ (0x133 | 0x30) => {
                let (attributes, output) = if number == 0x133 {
                    (0, frame.arg(2))
                } else {
                    (frame.arg(2), frame.arg(3))
                };
                self.check_handle_output(slot, output).and_then(|()| {
                    let handle = self
                        .open_primary(
                            slot,
                            frame.arg(0),
                            frame.arg(1) as u32,
                            handle_flags(attributes as u32),
                        )
                        .map_err(token_status)?;
                    self.write_handle(slot, output, handle)
                })
            }
            // NtOpenThreadToken and NtOpenThreadTokenEx
            number @ (0x24 | 0x2f) => {
                let operands = if number == 0x24 {
                    Ok((0, frame.arg(3)))
                } else {
                    argument(self).map(|output| (frame.arg(3), output))
                };
                operands.and_then(|(attributes, output)| {
                    self.check_handle_output(slot, output)?;
                    let handle = self
                        .open_thread_token(
                            slot,
                            frame.arg(0),
                            frame.arg(1) as u32,
                            frame.arg(2) as u8 != 0,
                            handle_flags(attributes as u32),
                        )
                        .map_err(token_status)?;
                    self.write_handle(slot, output, handle)
                })
            }
            _ => Err(0xc0000002),
        };
        result.err().unwrap_or(0)
    }
}
