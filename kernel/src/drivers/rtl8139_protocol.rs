//! RTL8139 C-mode receive ring positions, and when a poll needs the registers.
//! Realtek RTL8139(A/B) programming guide, packet reception; RTL8139C datasheet,
//! receive status register in the packet header.
use core::ops::Range;

/// The largest ring holds a full TCP window in full-size packets. A packet
/// that reaches its end continues at the start.
pub const RING: usize = 65536;
pub const RX_BYTES: usize = RING + 16;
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
/// The ring positions of `length` bytes from `offset`, which may pass the end.
fn span(offset: usize, length: usize) -> [Range<usize>; 2] {
    let end = offset + length;
    [offset.min(RING)..end.min(RING), 0..end.saturating_sub(RING)]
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
    /// Where the packet after the next header is, `length` bytes of it.
    pub fn packet(&self, length: usize) -> [Range<usize>; 2] {
        span(self.offset + 4, length)
    }
    /// Step over a packet whose header holds `size`, which includes the FCS.
    /// Returns the words to clear and then the value for CAPR.
    pub fn release(&mut self, size: usize) -> ([Range<usize>; 2], u16) {
        let length = (4 + size + 3) & !3;
        assert!(length < RING);
        let used = span(self.offset, length);
        self.offset = (self.offset + length) % RING;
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
        for i in 0..size {
            memory[(*offset + 4 + i) % RING] = i as u8 | 1;
        }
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
                let packet = ring.packet(size).into_iter().flat_map(|part| &memory[part]);
                assert!(packet.copied().eq((0..size).map(|i| i as u8 | 1)));
                let (used, pointer) = ring.release(size);
                assert_eq!((used[0].start, used[0].len() + used[1].len()), (start, space));
                for part in used {
                    assert!(part.start % 4 == 0 && part.end % 4 == 0 && part.end <= RING);
                    memory[part].fill(0);
                }
                assert_eq!(usize::from(pointer.wrapping_add(16)), ring.offset());
                laps += usize::from(ring.offset() < start);
                held -= space;
            }
            assert_eq!(header(&memory, ring.offset()) == 0, waiting.is_empty());
        }
        assert!(laps > 500);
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
