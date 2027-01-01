//! RTL8139 C-mode receive ring positions, and when a poll needs the registers.
//! Realtek RTL8139(A/B) programming guide, packet reception; RTL8139C datasheet,
//! receive status register in the packet header.
use core::ops::Range;

pub const RING: usize = 32768;
/// With WRAP set, a packet that starts inside the ring runs past its end.
pub const RX_BYTES: usize = RING + 16 + 2048;
/// Idle polls answered from memory before one reads the registers again.
pub const MEMORY_POLLS: u8 = 64;

/// The device writes a header in front of every packet: a status whose bit 0
/// is set for a good packet, and a length. Neither is ever zero, so as long as
/// everything outside unread packets is zero, a zero header means that nothing
/// has arrived. The driver clears the whole buffer before it enables the
/// receiver, and each packet before it gives the space back.
#[derive(Default)]
pub struct ReceiveRing {
    offset: usize,
    idle: u8,
}
impl ReceiveRing {
    /// Where the next header appears: four-byte aligned and below `RING`.
    pub fn offset(&self) -> usize {
        self.offset
    }
    /// Whether this poll must read the registers, given the header in memory.
    /// A header alone does not prove that its packet is complete, so it only
    /// asks for the registers. Errors leave no header, hence the regular check.
    pub fn needs_registers(&mut self, header: u32) -> bool {
        if header == 0 && self.idle < MEMORY_POLLS - 1 {
            self.idle += 1;
            return false;
        }
        self.idle = 0;
        true
    }
    /// Step over a packet whose header holds `size`, which includes the FCS.
    /// Returns the bytes to clear and then the value for CAPR.
    pub fn release(&mut self, size: usize) -> (Range<usize>, u16) {
        let end = (self.offset + 4 + size + 3) & !3;
        assert!(end <= RX_BYTES);
        let used = self.offset..end;
        self.offset = end % RING;
        // The device keeps CAPR 16 bytes behind the next header.
        (used, (self.offset as u16).wrapping_sub(16))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::net::FRAME_BYTES;
    use std::{collections::VecDeque, vec};

    /// The device side: header, packet and FCS, without touching the padding.
    fn deliver(memory: &mut [u8], offset: &mut usize, size: usize) {
        memory[*offset..*offset + 2].copy_from_slice(&1u16.to_le_bytes());
        memory[*offset + 2..*offset + 4].copy_from_slice(&(size as u16).to_le_bytes());
        memory[*offset + 4..*offset + 4 + size].fill(0xff);
        *offset = ((*offset + 4 + size + 3) & !3) % RING;
    }
    fn header(memory: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(memory[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn a_header_is_zero_exactly_when_no_packet_waits() {
        let mut memory = vec![0u8; RX_BYTES];
        let mut ring = ReceiveRing::default();
        let (mut device, mut laps, mut seed) = (0, 0, 1u32);
        let mut waiting = VecDeque::new();
        let mut held = 0;
        for _ in 0..200_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let size = 18 + (seed >> 8) as usize % (FRAME_BYTES + 4 - 17);
            let space = (4 + size + 3) & !3;
            if seed >> 31 == 0 && held + space < RING - 16 {
                deliver(&mut memory, &mut device, size);
                waiting.push_back(size);
                held += space;
            } else if let Some(size) = waiting.pop_front() {
                let start = ring.offset();
                let space = (4 + size + 3) & !3;
                assert_eq!(header(&memory, start), (size as u32) << 16 | 1);
                let (used, pointer) = ring.release(size);
                assert_eq!((used.start, used.len()), (start, space));
                assert!(used.start % 4 == 0 && used.end <= RX_BYTES);
                memory[used].fill(0);
                assert_eq!(usize::from(pointer.wrapping_add(16)), ring.offset());
                laps += usize::from(ring.offset() < start);
                held -= space;
            }
            assert_eq!(header(&memory, ring.offset()) == 0, waiting.is_empty());
        }
        assert!(laps > 1000);
    }

    #[test]
    fn idle_polls_read_the_registers_regularly() {
        let mut ring = ReceiveRing::default();
        for _ in 0..3 {
            for _ in 1..MEMORY_POLLS {
                assert!(!ring.needs_registers(0));
            }
            assert!(ring.needs_registers(0));
        }
        // A header always does, and starts the count again.
        assert!(!ring.needs_registers(0));
        assert!(ring.needs_registers(60 << 16 | 1));
        assert!(!ring.needs_registers(0));
    }
}
