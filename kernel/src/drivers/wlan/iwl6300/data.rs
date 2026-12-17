//! Intel DVM legacy data delivery. The diagnostic ABI reports outcomes
//! only. Received frames remain inside the bounded radio transaction.
#[allow(dead_code)]
#[path = "../../../../../crates/protection/src/wpa2/frames.rs"]
mod frames;
#[allow(dead_code)]
#[path = "../../../../../crates/protection/src/wpa2/wire.rs"]
mod wire;

pub(super) struct Receiver {
    pub(super) local: [u8; 6],
    pub(super) ap: [u8; 6],
    pub(super) channel: u8,
    phy: bool,
}

impl Receiver {
    pub(super) fn new(local: [u8; 6], ap: [u8; 6], channel: u8) -> Self {
        Self {
            local,
            ap,
            channel,
            phy: false,
        }
    }

    /// The caller has consumed the outer FH length word. An intervening
    /// command or an unrelated notification invalidates a pending PHY.
    pub(super) fn frame<'a>(&mut self, packet: &'a [u8]) -> Option<&'a [u8]> {
        let paired = core::mem::take(&mut self.phy);
        match packet {
            [0xc0, 0, _, queue, body @ ..] if queue & 128 != 0 => {
                self.phy =
                    body.len() >= 60 && body[16] & 0x81 == 1 && body[18..20] == [self.channel, 0];
                None
            }
            [0xc1, 0, _, queue, body @ ..] if paired && queue & 128 != 0 => {
                let (prefix, rest) = body.split_first_chunk::<4>()?;
                let (frame, status) =
                    rest.split_at_checked(u16::from_le_bytes([prefix[0], prefix[1]]) as usize)?;
                if !(4..=7).contains(&status.len()) || status[0] & 3 != 3 {
                    return None;
                }
                Some(frame)
            }
            _ => None,
        }
    }

    pub(super) fn key<'a>(&mut self, packet: &'a [u8]) -> Option<(&'a [u8], bool)> {
        let frame = self.frame(packet)?;
        let msg = wire::parse(frames::eapol(frame, &self.local, &self.ap)?)?;
        Some((frame, msg.wrapped.is_some()))
    }

    pub(super) fn first_key(&mut self, packet: &[u8]) -> bool {
        matches!(self.key(packet), Some((_, false)))
    }
}
