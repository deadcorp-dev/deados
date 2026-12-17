//! Associated receive state. The peer owns the installed CCMP keys.
//! No caller can replace an address, replay counter or key on a live link.
use super::{Error, asynchronous, auth, calibration, data, frames::visible_ssid, rx};
use deados_protection::wpa2::DataLink;

const STATS: u8 = 0x9d;
const MISSED: u8 = 0xa2;

// The firmware issues statistics on associated beacons and during scans.
// Leave the version-specific counters opaque. Only accept unsolicited
// telemetry, never a command reply, as background traffic.
pub(super) fn telemetry(event: &[u8]) -> bool {
    match event {
        [STATS, 0, _, queue, body @ ..] => {
            queue & 128 != 0 && body.len() >= 4 && body.len() % 4 == 0
        }
        [MISSED, 0, _, queue, body @ ..] => queue & 128 != 0 && body.len() == 16,
        _ => false,
    }
}

struct Pending {
    start: u32,
    earlier: usize,
}

pub(crate) struct Peer {
    slot: u8,
    pending: Option<Pending>,
    rx: data::Receiver,
    keys: DataLink,
    interval: u16,
    last: u32,
    pub(crate) aid: u16,
    pub(crate) beacons: u32,
    pub(crate) accepted: u32,
    pub(crate) dropped: u32,
}

impl Peer {
    pub(super) fn new(
        rx: &data::Receiver,
        interval: u16,
        aid: u16,
        keys: DataLink,
        now: u32,
        slot: u8,
    ) -> Self {
        Self {
            rx: data::Receiver::new(rx.local, rx.ap, rx.channel),
            keys,
            slot,
            pending: None,
            interval,
            last: now,
            aid,
            beacons: 0,
            accepted: 0,
            dropped: 0,
        }
    }

    pub(crate) fn channel(&self) -> u8 {
        self.rx.channel
    }

    pub(crate) fn expired(&self, now: u32) -> bool {
        now.wrapping_sub(self.last) >= 3_000_000
    }

    pub(in super::super) fn transmit(
        &mut self,
        io: &mut impl calibration::Transport,
        batch: &rx::Batch,
        net: &mut dyn calibration::Endpoint,
    ) -> Result<(), Error> {
        if let Some(tx) = &self.pending {
            if io.micros().wrapping_sub(tx.start) >= 1_000_000 {
                return Err(Error::Timeout);
            }
            return Ok(());
        }
        let Some(ethernet) = net.next_frame() else {
            return Ok(());
        };
        let mut frame = [0; 1548];
        let len = self
            .keys
            .seal(ethernet, &mut frame)
            .ok_or(Error::CommandQueue)?;
        let earlier = calibration::submit_data(io, batch, self.slot, &frame[..len])?;
        self.pending = Some(Pending {
            start: io.micros(),
            earlier,
        });
        Ok(())
    }

    pub(crate) fn receive(
        &mut self,
        packet: &[u8],
        now: u32,
        endpoint: &mut Option<&mut dyn calibration::Endpoint>,
    ) -> Result<(), Error> {
        if let Some(tx) = &mut self.pending {
            if tx.earlier != 0 {
                tx.earlier -= 1;
            } else if packet[4] == 0x1c {
                let event = &packet[4..];
                // An intervening command also consumes a pending PHY.
                self.rx.frame(event);
                let result =
                    auth::completion(event, self.slot, [8, 0x41]).ok_or(Error::CommandQueue)?;
                endpoint
                    .as_mut()
                    .ok_or(Error::CommandQueue)?
                    .completed(result.is_ok());
                self.slot = self.slot.wrapping_add(1);
                self.pending = None;
                return Ok(());
            }
        }
        if !asynchronous(packet) {
            return Err(Error::ReceiverPending(packet[4]));
        }
        let event = &packet[4..];
        let frame = self.rx.frame(event);
        if event[0] == MISSED {
            // telemetry() has already validated the four counter fields.
            if u32::from_le_bytes(event[4..8].try_into().unwrap()) >= 5 {
                return Err(Error::Radio);
            }
            return Ok(());
        }
        let Some(frame) = frame else { return Ok(()) };
        if frame.len() < 24 || frame[10..16] != self.rx.ap {
            return Ok(());
        }
        match frame[0] {
            0xa0 | 0xc0
                if frame.len() >= 26
                    && frame[1] & !8 == 0
                    && frame[22] & 15 == 0
                    && frame[16..22] == self.rx.ap
                    && (frame[4..10] == self.rx.local || frame[4..10] == [255; 6]) =>
            {
                return Err(Error::Radio);
            }
            0x80 if frame.len() >= 36
                && frame[1] & 0xc7 == 0
                && frame[22] & 15 == 0
                && frame[4..10] == [255; 6]
                && frame[16..22] == self.rx.ap
                && frame[32..34] == self.interval.to_le_bytes()
                && visible_ssid(&frame[36..]).is_some() =>
            {
                self.beacons = self.beacons.saturating_add(1);
                self.last = now;
            }
            0x08 if frame[1] & 0x43 == 0x42
                && (frame[4] & 1 != 0 || frame[4..10] == self.rx.local) =>
            {
                let mut ethernet = [0; 1514];
                if let Some(len) = self.keys.open(frame, &mut ethernet) {
                    if let Some(net) = endpoint {
                        net.receive(&ethernet[..len]);
                    }
                    self.accepted = self.accepted.saturating_add(1);
                    self.last = now;
                } else {
                    self.dropped = self.dropped.saturating_add(1);
                }
                deados_protection::clear(&mut ethernet);
            }
            _ => {}
        }
        Ok(())
    }
}
