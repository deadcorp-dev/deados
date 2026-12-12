//! Checked user diagnostics on the system's serial debug sink.
use crate::{drivers::serial::Serial, process::desktop::World};
use core::fmt::{self, Write};
use deados_abi::DEBUG_STRING_UNITS;

const ACCESS_VIOLATION: u32 = 0xc0000005;
const INVALID_PARAMETER: u32 = 0xc000000d;
const IO_DEVICE_ERROR: u32 = 0xc0000185;

pub(super) fn output(world: &World, slot: usize, address: u64, count: u64, width: u64) -> u32 {
    let result = (|| {
        if !(1..=DEBUG_STRING_UNITS as u64).contains(&count) {
            return Err(INVALID_PARAMETER);
        }
        let count = count as usize;
        let pid = world.pids[slot];
        let mut serial = Serial::emergency();
        let io = |_| IO_DEVICE_ERROR;
        match width {
            1 => {
                let mut bytes = [0; DEBUG_STRING_UNITS];
                world
                    .capture_user(slot, address, &mut bytes[..count])
                    .map_err(|_| ACCESS_VIOLATION)?;
                write!(serial, "deados: debug A pid={pid} \"").map_err(io)?;
                for &byte in &bytes[..count] {
                    for escaped in core::ascii::escape_default(byte) {
                        serial.write_char(char::from(escaped)).map_err(io)?;
                    }
                }
            }
            2 => {
                let units = world
                    .text(slot, address, count)
                    .map_err(|_| ACCESS_VIOLATION)?;
                write!(serial, "deados: debug W pid={pid} \"").map_err(io)?;
                for scalar in char::decode_utf16(units[..count].iter().copied()) {
                    write!(
                        serial,
                        "{}",
                        scalar.unwrap_or(char::REPLACEMENT_CHARACTER).escape_debug()
                    )
                    .map_err(io)?;
                }
            }
            _ => return Err(INVALID_PARAMETER),
        }
        writeln!(serial, "\"").map_err(|_: fmt::Error| IO_DEVICE_ERROR)
    })();
    result.err().unwrap_or(0)
}
