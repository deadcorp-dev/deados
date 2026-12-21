//! Indexed EDID reads on the analog and dual-mode DDC pins. SNB PRM vol. 3 pt. 3 §2.2.3.
use super::{ProjectionStatus, Registers};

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

fn valid(block: &[u8; 128]) -> bool {
    block.iter().copied().fold(0u8, u8::wrapping_add) == 0
}

pub(super) fn timing(block: &[u8; 128], digital: bool) -> Result<(), ProjectionStatus> {
    if block[..8] != [0, 255, 255, 255, 255, 255, 255, 0] || !valid(block) || block[18] != 1 {
        return Err(ProjectionStatus::ReadFailed);
    }
    // VESA E-EDID, Established Timings II bit 3 or 4:3 standard timing.
    let xga = block[36] & 8 != 0 || block[38..54].chunks_exact(2).any(|s| s == [0x61, 0x40]);
    // Analog input with separate horizontal and vertical syncs.
    let input = if digital {
        block[20] & 0x80 != 0
    } else {
        block[20] & 0x88 == 8
    };
    if !input || !xga {
        return Err(ProjectionStatus::UnsupportedTiming);
    }
    Ok(())
}

// The HDMI VSDB, not the shape of the cable, distinguishes HDMI from DVI.
fn hdmi(block: &[u8; 128]) -> Result<bool, ProjectionStatus> {
    if !valid(block) {
        return Err(ProjectionStatus::ReadFailed);
    }
    if block[0] != 2 || block[1] < 3 || block[2] == 0 {
        return Ok(false);
    }
    let end = usize::from(block[2]);
    if !(4..=127).contains(&end) {
        return Err(ProjectionStatus::ReadFailed);
    }
    let mut data = &block[4..end];
    let mut found = false;
    while let Some((&header, rest)) = data.split_first() {
        let n = usize::from(header & 31);
        let Some((payload, next)) = rest.split_at_checked(n) else {
            return Err(ProjectionStatus::ReadFailed);
        };
        if header >> 5 == 3 && n >= 5 && payload.starts_with(&[3, 12, 0]) {
            found = true;
        }
        data = next;
    }
    Ok(found)
}

fn transfer(
    r: &mut impl Registers,
    timeout: u64,
    index: u8,
) -> Result<[u8; 128], ProjectionStatus> {
    let mut block = [0; 128];
    let start = r.ticks();
    // SW_RDY, slave timeout, indexed cycle with STOP, device 0x50.
    r.write(
        COMMAND,
        1 << 30 | 1 << 29 | 7 << 25 | 128 << 16 | u32::from(index) << 8 | 0xa1,
    );
    let mut received = 0;
    for _ in 0..2_000_000 {
        let status = r.read(STATUS);
        if status & STALL != 0 || r.ticks().wrapping_sub(start) >= timeout {
            break;
        }
        if status & NAK != 0 {
            return Err(if received == 0 {
                ProjectionStatus::NoMonitor
            } else {
                ProjectionStatus::ReadFailed
            });
        }
        if received == block.len() {
            if status & ACTIVE == 0 {
                return Ok(block);
            }
        } else if status & READY != 0 {
            block[received..received + 4].copy_from_slice(&r.read(DATA).to_le_bytes());
            received += 4;
        }
        core::hint::spin_loop();
    }
    Err(ProjectionStatus::ReadFailed)
}

fn identify(r: &mut impl Registers, timeout: u64, digital: bool) -> Result<bool, ProjectionStatus> {
    let block = transfer(r, timeout, 0)?;
    timing(&block, digital)?;
    if digital && block[126] != 0 {
        let extension = transfer(r, timeout, 128).map_err(|_| ProjectionStatus::ReadFailed)?;
        hdmi(&extension)
    } else {
        Ok(false)
    }
}

pub(super) fn check(
    r: &mut impl Registers,
    timeout: u64,
    pins: u32,
) -> Result<bool, ProjectionStatus> {
    // STATUS is a test-and-set semaphore. Release only our acquisition.
    let status = r.read(STATUS);
    if status & IN_USE != 0 {
        return Err(ProjectionStatus::Busy);
    }
    let result = if status & (ACTIVE | 1 << 14) != 0
        || r.read(INTERRUPTS) != 0
        || r.read(INDEX) & (1 << 31) != 0
    {
        Err(ProjectionStatus::Busy)
    } else {
        let previous = r.read(PINS);
        r.write(PINS, pins);
        let result = if r.read(PINS) == pins {
            identify(r, timeout, pins != 2)
        } else {
            Err(ProjectionStatus::ReadFailed)
        };
        // Toggle SW_CLR_INT to reset the local controller after a NAK or timeout.
        if result.is_err() {
            r.write(COMMAND, 1 << 31);
            r.write(COMMAND, 0);
        }
        r.write(PINS, previous);
        if r.read(PINS) != previous || r.read(STATUS) & ACTIVE != 0 {
            Err(ProjectionStatus::ReadFailed)
        } else {
            result
        }
    };
    r.write(STATUS, IN_USE);
    result
}
