//! Persistent Sandy Bridge render ring. Each submission is one batch
//! followed by a flushed sequence-number store into the status page.
//! SNB PRM Vol 1 Part 3 (ring buffers, MI_MODE, INSTPM) and Vol 2 Part 1
//! (PIPE_CONTROL); the breadcrumb follows i915's gen6 render sequence.
use super::{CS_STALL, DEPTH_FLUSH, RT_FLUSH, SCOREBOARD, WRITE_IMMEDIATE};

pub const TAIL: u32 = 0x2030;
pub const HEAD: u32 = 0x2034;
pub const START: u32 = 0x2038;
pub const CONTROL: u32 = 0x203c;
pub const MODE: u32 = 0x209c;
pub const INSTPM: u32 = 0x20c0;
pub const GRAPHICS_MODE: u32 = 0x2520;
pub const STATUS_PAGE: u32 = 0x4080;
pub const FAULT: u32 = 0x4094;
const FIFO: u32 = 0x120008;
const FIFO_ERROR: u32 = 0x120000;

const MODE_IDLE: u32 = 1 << 9;
const MODE_STOP: u32 = 1 << 8;
const SUSPEND_FLUSH: u32 = 1 << 15;
const PPGTT: u32 = 1 << 9;
const SYNC_FLUSH: u32 = 1 << 5;
const DISABLE_3D: u32 = 6;
const HEAD_OFFSET: u32 = 0x001f_fffc;
/// Registers other RCS users also program, in restore order.
const SHARED: [u32; 4] = [START, HEAD, TAIL, STATUS_PAGE];

const BATCH_START: u32 = 0x31 << 23;
const PIPE_CONTROL: u32 = 0x7a00_0003;
const GLOBAL_GTT: u32 = 1 << 2;
const NOOP: u32 = 0;

/// Dword index of the sequence number in the status page. The first
/// 32 dwords belong to the hardware.
pub const SEQNO_INDEX: usize = 0x40;
const PACKET: usize = 18;

/// Register access to an awake GT. The owner orders CPU stores to ring
/// memory before a register write.
pub trait Registers {
    fn read(&self, reg: u32) -> u32;
    fn write(&mut self, reg: u32, value: u32);
    fn ticks(&self) -> u64;
}

pub type Result<T> = core::result::Result<T, &'static str>;

pub struct Ring {
    /// Global GTT addresses of the ring, status page and a scratch qword.
    base: u32,
    status: u32,
    scratch: u32,
    size: u32,
    tail: u32,
    seqno: u32,
    timeout: u64,
}

/// True once `seqno` is at or before `done`, across wraparound.
pub fn passed(done: u32, seqno: u32) -> bool {
    done.wrapping_sub(seqno) as i32 >= 0
}

impl Ring {
    /// `size` is a multiple of 4 KiB up to 2 MiB. `timeout` is in ticks.
    pub fn new(base: u32, size: u32, status: u32, scratch: u32, timeout: u64) -> Self {
        assert!(size % 4096 == 0 && (4096..=2 << 20).contains(&size));
        assert!(base % 4096 == 0 && status % 4096 == 0 && scratch % 8 == 0);
        Self {
            base,
            status,
            scratch,
            size,
            tail: 0,
            seqno: 0,
            timeout,
        }
    }

    pub fn seqno(&self) -> u32 {
        self.seqno
    }

    fn wait<H: Registers>(&self, hw: &H, mut ready: impl FnMut(&H) -> bool) -> bool {
        let start = hw.ticks();
        loop {
            if ready(hw) {
                return true;
            }
            if hw.ticks().wrapping_sub(start) >= self.timeout {
                return ready(hw);
            }
            core::hint::spin_loop();
        }
    }

    /// SNB keeps 20 GT FIFO entries for itself; wait for room before
    /// writing a render register.
    fn set(&self, hw: &mut impl Registers, reg: u32, value: u32) -> Result<()> {
        let start = hw.ticks();
        while hw.read(FIFO) & 127 <= 20 {
            if hw.ticks().wrapping_sub(start) >= self.timeout {
                return Err("RCS FIFO timeout");
            }
            core::hint::spin_loop();
        }
        hw.write(reg, value);
        if hw.read(FIFO_ERROR) & 0x7f != 0 {
            return Err("RCS FIFO error");
        }
        Ok(())
    }

    fn idle_and_disabled(hw: &impl Registers) -> bool {
        hw.read(CONTROL) & 1 == 0
            && hw.read(MODE) & (MODE_IDLE | MODE_STOP | SUSPEND_FLUSH) == MODE_IDLE
            && hw.read(GRAPHICS_MODE) & PPGTT == 0
            && hw.read(INSTPM) & (SYNC_FLUSH | DISABLE_3D) == 0
            && hw.read(FAULT) & 1 == 0
    }

    /// The ring position and status page another RCS user left behind.
    pub fn snapshot(hw: &impl Registers) -> [u32; 4] {
        SHARED.map(|reg| hw.read(reg))
    }

    /// Give a stopped ring back exactly as `snapshot` found it, so a user
    /// that resumes from its own position sees no change.
    pub fn restore(&self, hw: &mut impl Registers, saved: [u32; 4]) -> Result<()> {
        if !Self::idle_and_disabled(hw) {
            return Err("RCS not stopped");
        }
        for (reg, value) in SHARED.into_iter().zip(saved) {
            self.set(hw, reg, value)?;
        }
        if Self::snapshot(hw) != saved {
            return Err("RCS restore rejected");
        }
        Ok(())
    }

    /// Take a disabled, idle ring: program both pages and enable it empty.
    /// `memory` is the ring's CPU view.
    pub fn start(&mut self, hw: &mut impl Registers, memory: &mut [u32]) -> Result<()> {
        if !Self::idle_and_disabled(hw) {
            return Err("RCS not idle");
        }
        memory.fill(NOOP);
        self.tail = 0;
        self.set(hw, HEAD, 0)?;
        self.set(hw, TAIL, 0)?;
        self.set(hw, START, self.base)?;
        self.set(hw, STATUS_PAGE, self.status)?;
        self.set(hw, CONTROL, (self.size - 4096) | 1)?;
        let programmed = hw.read(START) == self.base
            && hw.read(STATUS_PAGE) == self.status
            && hw.read(CONTROL) == (self.size - 4096) | 1
            && hw.read(HEAD) & HEAD_OFFSET == 0
            && hw.read(TAIL) == 0;
        if !programmed {
            return Err("RCS start rejected");
        }
        Ok(())
    }

    /// Stop parsing, disable the ring and flush the parser. Waits for any
    /// submitted work first.
    pub fn stop(&mut self, hw: &mut impl Registers) -> Result<()> {
        self.set(hw, MODE, MODE_STOP << 16 | MODE_STOP)?;
        let stopped = self.wait(&*hw, |r| {
            let mode = r.read(MODE);
            mode != u32::MAX && mode & (MODE_STOP | MODE_IDLE) == MODE_STOP | MODE_IDLE
        });
        if !stopped {
            return Err("RCS stop timeout");
        }
        self.set(hw, CONTROL, 0)?;
        self.set(hw, INSTPM, SYNC_FLUSH << 16 | SYNC_FLUSH)?;
        if !self.wait(&*hw, |r| r.read(INSTPM) & SYNC_FLUSH == 0) {
            return Err("RCS sync flush timeout");
        }
        self.set(hw, MODE, MODE_STOP << 16)?;
        Ok(())
    }

    /// Bytes the command streamer has not yet consumed.
    fn pending(&self, hw: &impl Registers) -> u32 {
        let head = hw.read(HEAD) & HEAD_OFFSET;
        (self.tail + self.size - head) % self.size
    }

    /// Queue `batch` (a global GTT address) and return its sequence number.
    pub fn submit(
        &mut self,
        hw: &mut impl Registers,
        memory: &mut [u32],
        batch: u32,
    ) -> Result<u32> {
        debug_assert_eq!(memory.len() * 4, self.size as usize);
        let bytes = (PACKET * 4) as u32;
        // A packet never straddles the end of the ring: pad with NOOPs.
        let wrap = if self.tail + bytes > self.size {
            self.size - self.tail
        } else {
            0
        };
        let need = wrap + bytes + 8;
        let roomy = self.wait(&*hw, |r| {
            let head = r.read(HEAD) & HEAD_OFFSET;
            let used = (self.tail + self.size - head) % self.size;
            self.size - used >= need
        });
        if !roomy {
            return Err("RCS ring full");
        }
        if wrap != 0 {
            let at = self.tail as usize / 4;
            memory[at..].fill(NOOP);
            self.tail = 0;
        }
        self.seqno = self.seqno.wrapping_add(1);
        let seqno_address = self.status + SEQNO_INDEX as u32 * 4;
        let packet: [u32; PACKET] = [
            BATCH_START,
            batch,
            // SNB: a nonzero post-sync write must precede a flush.
            PIPE_CONTROL,
            CS_STALL | SCOREBOARD,
            0,
            0,
            0,
            PIPE_CONTROL,
            WRITE_IMMEDIATE,
            self.scratch | GLOBAL_GTT,
            0,
            0,
            PIPE_CONTROL,
            CS_STALL | RT_FLUSH | DEPTH_FLUSH | WRITE_IMMEDIATE,
            seqno_address | GLOBAL_GTT,
            self.seqno,
            0,
            NOOP,
        ];
        let at = self.tail as usize / 4;
        memory[at..at + PACKET].copy_from_slice(&packet);
        self.tail = (self.tail + bytes) % self.size;
        self.set(hw, TAIL, self.tail)?;
        Ok(self.seqno)
    }

    /// Wait until the status page reports `seqno`. `done` reads it.
    pub fn wait_for(&self, hw: &impl Registers, seqno: u32, done: impl Fn() -> u32) -> Result<()> {
        self.wait(hw, |r| passed(done(), seqno) || r.read(FAULT) & 1 != 0);
        if passed(done(), seqno) {
            return Ok(());
        }
        if hw.read(FAULT) & 1 != 0 {
            Err("RCS page fault")
        } else if self.pending(hw) == 0 {
            Err("RCS sequence lost")
        } else {
            Err("RCS timeout")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_numbers_compare_across_wraparound() {
        assert!(passed(5, 5));
        assert!(passed(6, 5));
        assert!(!passed(4, 5));
        assert!(passed(2, u32::MAX));
        assert!(!passed(u32::MAX, 2));
    }
}
