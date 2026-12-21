//! One indexed base block read on the CRT pins. SNB PRM vol. 3 pt. 3 §2.2.3.
use super::{Registers, VgaStatus};

const PINS: u32 = 0xc5100;
const COMMAND: u32 = 0xc5104;
const STATUS: u32 = 0xc5108;
const DATA: u32 = 0xc510c;
const INTERRUPTS: u32 = 0xc5110;
const INDEX: u32 = 0xc5120;
const IN_USE: u32 = 1 << 15;
const STALL: u32 = 1 << 13;
const READY: u32 = 1 << 11;
const NAK: u32 = 1 << 10;
const ACTIVE: u32 = 1 << 9;

pub(super) fn writable(reg: u32) -> bool {
    matches!(reg, PINS | COMMAND | STATUS)
}

fn timing(block: &[u8; 128]) -> Result<(), VgaStatus> {
    if block[..8] != [0, 255, 255, 255, 255, 255, 255, 0]
        || block.iter().copied().fold(0u8, u8::wrapping_add) != 0
        || block[18] != 1
    {
        return Err(VgaStatus::ReadFailed);
    }
    // VESA E-EDID, Established Timings II bit 3 or 4:3 standard timing.
    let xga = block[36] & 8 != 0 || block[38..54].chunks_exact(2).any(|s| s == [0x61, 0x40]);
    // Analog input with separate horizontal and vertical syncs.
    if block[20] & 0x88 != 8 || !xga {
        return Err(VgaStatus::UnsupportedTiming);
    }
    Ok(())
}

fn transfer(r: &mut impl Registers, timeout: u64) -> Result<(), VgaStatus> {
    let mut block = [0; 128];
    let start = r.ticks();
    // SW_RDY, slave timeout, indexed cycle with STOP, offset 0 at 0x50.
    r.write(COMMAND, 1 << 30 | 1 << 29 | 7 << 25 | 128 << 16 | 0xa1);
    let mut received = 0;
    for _ in 0..2_000_000 {
        let status = r.read(STATUS);
        if status & STALL != 0 || r.ticks().wrapping_sub(start) >= timeout {
            break;
        }
        if status & NAK != 0 {
            return Err(if received == 0 {
                VgaStatus::NoMonitor
            } else {
                VgaStatus::ReadFailed
            });
        }
        if received == block.len() {
            if status & ACTIVE == 0 {
                return timing(&block);
            }
        } else if status & READY != 0 {
            block[received..received + 4].copy_from_slice(&r.read(DATA).to_le_bytes());
            received += 4;
        }
        core::hint::spin_loop();
    }
    Err(VgaStatus::ReadFailed)
}

pub(super) fn check(r: &mut impl Registers, timeout: u64) -> Result<(), VgaStatus> {
    // STATUS is a test-and-set semaphore. Release only our acquisition.
    let status = r.read(STATUS);
    if status & IN_USE != 0 {
        return Err(VgaStatus::Busy);
    }
    let result = if status & (ACTIVE | 1 << 14) != 0
        || r.read(INTERRUPTS) != 0
        || r.read(INDEX) & (1 << 31) != 0
    {
        Err(VgaStatus::Busy)
    } else {
        let previous = r.read(PINS);
        r.write(PINS, 2);
        let result = if r.read(PINS) == 2 {
            transfer(r, timeout)
        } else {
            Err(VgaStatus::ReadFailed)
        };
        // Toggle SW_CLR_INT to reset the local controller after a NAK or timeout.
        if result.is_err() {
            r.write(COMMAND, 1 << 31);
            r.write(COMMAND, 0);
        }
        r.write(PINS, previous);
        if r.read(PINS) != previous || r.read(STATUS) & ACTIVE != 0 {
            Err(VgaStatus::ReadFailed)
        } else {
            result
        }
    };
    r.write(STATUS, IN_USE);
    result
}
