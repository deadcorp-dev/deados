//! Cougar Point DP AUX. VESA DP 1.1a sections 2.4 and 2.5.
//! All messages fit in the five big-endian AUX data registers.
use super::{Panel, ProjectionStatus, Registers, digital::Port};
use ProjectionStatus::{Busy, NoMonitor, ReadFailed};

const BUSY: u32 = 1 << 31;
const DONE: u32 = 1 << 30;
const TIMEOUT: u32 = 1 << 28;
const ERROR: u32 = 1 << 25;
const CLEAR: u32 = DONE | TIMEOUT | ERROR;
const MOT: u8 = 4;
const READ: u8 = 1;
const NATIVE: u8 = 8;

impl<R: Registers> Panel<R> {
    fn aux_packet(
        &mut self,
        port: Port,
        request: &[u8],
        reply: &mut [u8; 20],
    ) -> Result<usize, ProjectionStatus> {
        let control = port.dp() + 0x10;
        let old = self.regs.read(control);
        if old & (BUSY | 1 << 29) != 0 {
            return Err(Busy);
        }
        for (i, chunk) in request.chunks(4).enumerate() {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            self.regs
                .write(control + 4 + i as u32 * 4, u32::from_be_bytes(word));
        }
        // 125 MHz raw clock / 63, 10 us precharge and a 400 us reply timer.
        self.regs.write(
            control,
            BUSY | CLEAR | (request.len() as u32) << 20 | 5 << 16 | 63,
        );
        if !self.poll_b(|r| r.read(control) & BUSY == 0) {
            // The controller forbids writes while a transfer is outstanding.
            return Err(Busy);
        }
        let status = self.regs.read(control);
        let size = ((status >> 20) & 31) as usize;
        if status & CLEAR == DONE && (1..=20).contains(&size) {
            for (i, word) in reply.chunks_exact_mut(4).take(size.div_ceil(4)).enumerate() {
                word.copy_from_slice(&self.regs.read(control + 4 + i as u32 * 4).to_be_bytes());
            }
        }
        self.regs
            .write(control, CLEAR | (old & (3 << 26 | 15 << 16 | 0x7ff)));
        if status & TIMEOUT != 0 {
            return Err(NoMonitor);
        }
        if status & CLEAR != DONE || !(1..=20).contains(&size) {
            return Err(ReadFailed);
        }
        Ok(size)
    }

    fn aux(
        &mut self,
        port: Port,
        cmd: u8,
        addr: u16,
        data: &[u8],
        read: &mut [u8],
    ) -> Result<(), ProjectionStatus> {
        let n = data.len() + read.len();
        if n > 16 || (!data.is_empty() && !read.is_empty()) {
            return Err(ReadFailed);
        }
        let mut bytes = [0; 20];
        bytes[..3].copy_from_slice(&[cmd << 4, (addr >> 8) as u8, addr as u8]);
        let mut length = if n == 0 {
            3
        } else {
            bytes[3] = n as u8 - 1;
            bytes[4..4 + data.len()].copy_from_slice(data);
            4 + data.len()
        };
        let mut reply = [0; 20];
        for attempt in 0..7 {
            let size = match self.aux_packet(port, &bytes[..length], &mut reply) {
                // A sleeping receiver may miss the first wake-up transactions.
                Err(NoMonitor) if attempt < 2 => {
                    if !self.delay(500) {
                        return Err(ReadFailed);
                    }
                    continue;
                }
                result => result?,
            };
            match reply[0] >> 4 {
                0 if size == read.len() + 1 => {
                    read.copy_from_slice(&reply[1..size]);
                    return Ok(());
                }
                2 => {} // AUX DEFER
                8 if cmd & NATIVE == 0 => {
                    // After an I2C write defer, ask for completion without
                    // sending the data a second time.
                    if !data.is_empty() {
                        bytes[0] = (cmd | 2) << 4;
                        bytes[3] = 0;
                        length = 4;
                    }
                }
                _ => return Err(ReadFailed),
            }
            if !self.delay(500) {
                return Err(ReadFailed);
            }
        }
        Err(ReadFailed)
    }

    pub(super) fn dpcd_read(
        &mut self,
        port: Port,
        addr: u16,
        data: &mut [u8],
    ) -> Result<(), ProjectionStatus> {
        self.aux(port, NATIVE | READ, addr, &[], data)
    }

    pub(super) fn dpcd_write(
        &mut self,
        port: Port,
        addr: u16,
        data: &[u8],
    ) -> Result<(), ProjectionStatus> {
        self.aux(port, NATIVE, addr, data, &mut [])
    }

    pub(super) fn aux_edid(&mut self, port: Port) -> Result<[u8; 128], ProjectionStatus> {
        let mut block = [0; 128];
        let mut cmd = MOT;
        let result = (|| {
            self.aux(port, cmd, 0x50, &[], &mut [])?;
            self.aux(port, cmd, 0x50, &[0], &mut [])?;
            cmd |= READ;
            self.aux(port, cmd, 0x50, &[], &mut [])?;
            for chunk in block.chunks_exact_mut(16) {
                self.aux(port, cmd, 0x50, &[], chunk)?;
            }
            Ok(block)
        })();
        // Always terminate the I2C-over-AUX transaction, including short reads.
        let stop = self.aux(port, cmd & !MOT, 0x50, &[], &mut []);
        result.and_then(|block| stop.map(|_| block))
    }
}
