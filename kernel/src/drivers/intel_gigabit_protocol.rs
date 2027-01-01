//! Intel legacy descriptor layouts and bounded polled ring ownership.
//! Intel 82579 datasheet, MAC programming interface, receive/transmit descriptors.
use core::mem::{offset_of, size_of};

// A full TCP window is 45 frames, which arrive within one scheduler pass.
pub const RX_COUNT: usize = 128;
// Retain at least 64 transmit descriptors as used by the compatible
// e1000e driver. The 31-descriptor prefetch threshold must fit the ring.
pub const TX_COUNT: usize = 64;
pub const BUFFER_BYTES: usize = 2048;
pub const DD: u8 = 1;
pub const EOP: u8 = 2;

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
pub struct RxDescriptor {
    pub address: u64,
    pub length: u16,
    pub checksum: u16,
    pub status: u8,
    pub errors: u8,
    pub special: u16,
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
pub struct TxDescriptor {
    pub address: u64,
    pub length: u16,
    pub checksum_offset: u8,
    pub command: u8,
    pub status: u8,
    pub checksum_start: u8,
    pub special: u16,
}

const _: () = {
    assert!(size_of::<RxDescriptor>() == 16 && size_of::<TxDescriptor>() == 16);
    assert!(offset_of!(RxDescriptor, status) == 12 && offset_of!(RxDescriptor, errors) == 13);
    assert!(offset_of!(TxDescriptor, command) == 11 && offset_of!(TxDescriptor, status) == 12);
    assert!(RX_COUNT * 16 % 128 == 0 && TX_COUNT * 16 % 128 == 0);
};

/// One slot remains empty so the hardware never sees a full ring as empty.
#[derive(Default)]
pub struct TransmitRing {
    pub next: usize,
    pub clean: usize,
    used: usize,
}
impl TransmitRing {
    pub fn full(&self) -> bool {
        self.used == TX_COUNT - 1
    }
    pub fn pending(&self) -> bool {
        self.used != 0
    }
    pub fn submit(&mut self) {
        assert!(!self.full());
        self.next = (self.next + 1) % TX_COUNT;
        self.used += 1;
    }
    pub fn complete(&mut self) {
        assert!(self.pending());
        self.clean = (self.clean + 1) % TX_COUNT;
        self.used -= 1;
    }
}

/// Reject every fragment of an unexpectedly split frame, even if the final
/// descriptor has a valid length. The stack consumes only whole Ethernet frames.
#[derive(Default)]
pub struct ReceiveRing {
    pub next: usize,
    discarding: bool,
}
impl ReceiveRing {
    pub fn consume(&mut self, descriptor: RxDescriptor) -> Option<usize> {
        assert!(descriptor.status & DD != 0);
        self.next = (self.next + 1) % RX_COUNT;
        let end = descriptor.status & EOP != 0;
        let length = usize::from(descriptor.length);
        let valid = !self.discarding
            && end
            && descriptor.errors == 0
            && (14..=crate::net::FRAME_BYTES).contains(&length);
        self.discarding = !end;
        valid.then_some(length)
    }
}

/// PCH2 transmit engine settings. The descriptor thresholds are documented
/// in 82579 section 12.0.3.5.11. The PCH-specific compatibility bits, including
/// bits marked reserved in the public table, are corroborated by the PCH
/// initialization in LiberNT e1000e and Linux e1000e ich8lan. Only apply to
/// the matching PCH2 device; preserve unrelated register state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PchTransmitSetup {
    pub txdctl: u32,
    pub tarc0: u32,
    pub tarc1: u32,
    pub tidv: u32,
    pub tadv: u32,
    pub tctl: u32,
}
impl PchTransmitSetup {
    pub fn new(txdctl: u32, tarc0: u32, tarc1: u32, tctl: u32) -> Self {
        const THRESHOLDS: u32 = 0x3f | (0x3f << 8) | (0x3f << 16);
        const PCH_COUNT_DESC: u32 = 1 << 22;
        const GRAN: u32 = 1 << 24;
        const QUEUE_ENABLE: u32 = 1 << 10;
        const PCH_TARC0: u32 = (1 << 23) | (1 << 24) | (1 << 26) | (1 << 27);
        // FreeBSD em_initialize_transmit_unit enables multiple DMA requests
        // on these MACs. Match the arbiter's request-mode bit to TCTL.MULR.
        const PCH_TARC1: u32 = (1 << 24) | (1 << 26) | (1 << 30);
        const MULR: u32 = 1 << 28;
        const COLLISION_FIELDS: u32 = (0xff << 4) | (0x3ff << 12);
        const REQUEST_THRESHOLD: u32 = 3 << 29;
        const TX_ENABLE_PAD: u32 = (1 << 1) | (1 << 3);
        Self {
            txdctl: (txdctl & !THRESHOLDS) | PCH_COUNT_DESC | GRAN | (1 << 16) | (1 << 8) | 31,
            // Keep a nonzero arbitration count and explicitly enable queue 0.
            tarc0: (tarc0 & !0x7f) | PCH_TARC0 | QUEUE_ENABLE | 3,
            // Queue 1 has no DMA ring. It still needs matching descriptor
            // control and arbitration workarounds, but stays disabled.
            tarc1: (tarc1 & !(QUEUE_ENABLE | 0x7f | MULR)) | PCH_TARC1 | 3,
            // With nonzero WTHRESH the datasheet calls for both timers.
            // RS is set on each packet; IDE stays clear, and NIC IRQs masked.
            tidv: 8,
            tadv: 32,
            // Preserve unrelated reset state; leave retransmit-on-late-
            // collision off since the initial driver also supports half duplex.
            tctl: (tctl & !(COLLISION_FIELDS | REQUEST_THRESHOLD))
                | TX_ENABLE_PAD
                | MULR
                | (1 << 29)
                | (15 << 4)
                | (63 << 12),
        }
    }
}

/// Determine a standard-frame PCH allocation before MAC reset. The PBS
/// field reports total SRAM in KiB; the PBA fields give RX and TX shares.
/// Prefer the FreeBSD 26 KiB RX allocation, retaining at least 5 KiB for TX.
pub fn pch_packet_buffer_rx(pbs: u32, pba: u32) -> Option<u32> {
    if pbs == u32::MAX || pba == u32::MAX {
        return None;
    }
    let reported = pbs & 0x3f;
    let partition = (pba & 0x1f) + ((pba >> 16) & 0x1f);
    let total = if (9..=63).contains(&reported) {
        reported
    } else {
        partition
    };
    (9..=63).contains(&total).then(|| (total - 5).min(26))
}

/// Never reset a PHY whose firmware blocks reset, or whose board requires
/// a software NVM recipe that this host driver has not loaded.
pub fn pch_can_reset_phy(fwsm: u32, fextnvm: u32, extcnf: u32) -> bool {
    fwsm != u32::MAX
        && fextnvm != u32::MAX
        && extcnf != u32::MAX
        && fwsm & (1 << 6) != 0
        && fextnvm & (1 << 27) == 0
        && extcnf & (1 << 7) == 0
}

pub fn valid_mac(mac: [u8; 6]) -> bool {
    mac != [0; 6] && mac[0] & 1 == 0
}
pub fn is_82579_phy(id: u32) -> bool {
    id & !0xf == 0x0154_0090
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tx_preserves_empty_slot_and_reuses_only_completed_slots() {
        let mut ring = TransmitRing::default();
        for _ in 0..TX_COUNT - 1 {
            ring.submit();
        }
        assert!(ring.full());
        assert_eq!(ring.clean, 0);
        ring.complete();
        ring.submit();
        assert_eq!(ring.next, 0);
        assert!(ring.full());
        while ring.pending() {
            ring.complete();
        }
        assert_eq!(ring.clean, ring.next);
        assert!(!ring.full());
    }

    #[test]
    fn rx_drops_fragments_errors_and_impossible_lengths() {
        let mut ring = ReceiveRing::default();
        let packet = RxDescriptor {
            length: 64,
            status: DD | EOP,
            ..Default::default()
        };
        assert_eq!(
            ring.consume(RxDescriptor {
                status: DD,
                ..packet
            }),
            None
        );
        assert_eq!(ring.consume(packet), None);
        assert_eq!(
            ring.consume(RxDescriptor {
                errors: 1,
                ..packet
            }),
            None
        );
        assert_eq!(
            ring.consume(RxDescriptor {
                length: 2048,
                ..packet
            }),
            None
        );
        assert_eq!(ring.consume(packet), Some(64));
        for _ in 5..RX_COUNT {
            assert_eq!(ring.consume(packet), Some(64));
        }
        assert_eq!(ring.next, 0);
    }

    #[test]
    fn pch_transmit_prefetch_and_writeback_work_with_one_queued_descriptor() {
        let setup = PchTransmitSetup::new(0, 0, 1 << 10, 0);
        assert_eq!(setup.txdctl, 0x0141_011f);
        assert_eq!(setup.tarc0, 0x0d80_0403);
        assert_eq!(setup.tarc1, 0x4500_0003);
        assert_eq!(setup.tctl, 0x3003_f0fa);
        assert!(setup.tidv != 0 && setup.tadv != 0);
        assert!((setup.txdctl & 0x3f) < TX_COUNT as u32);
        let before = PchTransmitSetup::new(0x3f3f3f, 1 << 15, (1 << 15) | (1 << 28), 1 << 27);
        assert_eq!(before.txdctl, 0x0141_011f);
        assert_eq!(before.tarc0 & (1 << 15), 1 << 15);
        assert_eq!(before.tarc1 & (1 << 15), 1 << 15);
        assert_eq!(before.tarc1 & (1 << 28), 0);
        assert_eq!(before.tctl & (1 << 27), 1 << 27);
    }

    #[test]
    fn pch_buffer_plan_reserves_transmit_capacity() {
        assert_eq!(pch_packet_buffer_rx(34, 0), Some(26));
        assert_eq!(pch_packet_buffer_rx(32, 0), Some(26));
        assert_eq!(pch_packet_buffer_rx(24, 0), Some(19));
        assert_eq!(pch_packet_buffer_rx(0, (6 << 16) | 26), Some(26));
        assert_eq!(pch_packet_buffer_rx(0, 0), None);
        assert_eq!(pch_packet_buffer_rx(8, 0), None);
    }

    #[test]
    fn pch_phy_reset_respects_firmware_and_unimplemented_oem_config() {
        assert!(pch_can_reset_phy(1 << 6, 0, 0));
        assert!(!pch_can_reset_phy(0, 0, 0));
        assert!(!pch_can_reset_phy(1 << 6, 1 << 27, 0));
        assert!(!pch_can_reset_phy(1 << 6, 0, 1 << 7));
        assert!(!pch_can_reset_phy(u32::MAX, 0, 0));
    }

    #[test]
    fn mac_and_phy_identity_are_not_fabricated() {
        assert!(!valid_mac([0; 6]));
        assert!(!valid_mac([255; 6]));
        assert!(valid_mac([2, 1, 2, 3, 4, 5]));
        assert!(is_82579_phy(0x01540095));
        assert!(!is_82579_phy(0xffff_ffff));
        assert!(!is_82579_phy(0x01540080));
    }
}
