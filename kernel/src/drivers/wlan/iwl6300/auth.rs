//! Open System and association transactions for a selected infrastructure AP.
//! No shared-key authentication or key material. The reloadable
//! receiver exercises this same code on synthetic packets without radio I/O.
const TX: u8 = 0x1c;
const PHY: u8 = 0xc0;
const MPDU: u8 = 0xc1;
const AUTH: u8 = 0xb0;
pub(super) const IEEE: [u8; 12] = [2, 4, 11, 22, 12, 18, 24, 36, 48, 72, 96, 108];

// Select one pairwise and group cipher (CCMP-128), PSK and no PMF.
// Never reflect the AP's full cipher/AKM list into a client request.
const RSN: [u8; 22] = [
    48, 20, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 2, 0, 0,
];

/// 28 fixed bytes, SSID, up to 12 legacy rates in two IEs and RSN.
pub(super) fn association<'a>(
    frame: &'a mut [u8; 100],
    local: [u8; 6],
    ap: [u8; 6],
    name: &[u8],
    supported: u16,
) -> Option<&'a [u8]> {
    if name.len() > 32 || name.iter().all(|b| *b == 0) || supported == 0 || supported >= 4096 {
        return None;
    }
    let header = request(local, ap)?;
    frame[..24].copy_from_slice(&header[..24]);
    frame[0] = 0;
    // ESS, privacy, long preamble, long slot, one beacon listen interval.
    frame[24..30].copy_from_slice(&[0x11, 0, 1, 0, 0, name.len() as u8]);
    let mut pos = 30;
    for &byte in name {
        *frame.get_mut(pos)? = byte;
        pos += 1;
    }
    let count = supported.count_ones() as u8;
    let mut written = 0;
    for (i, &rate) in IEEE.iter().enumerate() {
        if supported & (1 << i) == 0 {
            continue;
        }
        if written == 0 || written == 8 {
            *frame.get_mut(pos)? = if written == 0 { 1 } else { 50 };
            *frame.get_mut(pos + 1)? = (count - written).min(8);
            pos += 2;
        }
        *frame.get_mut(pos)? = rate;
        pos += 1;
        written += 1;
    }
    for byte in RSN {
        *frame.get_mut(pos)? = byte;
        pos += 1;
    }
    frame.get(..pos)
}

/// Fixed management header followed by algorithm, transaction and status.
/// The 6300 supplies duration, sequence control and the FCS.
pub(super) fn request(local: [u8; 6], ap: [u8; 6]) -> Option<[u8; 30]> {
    if local[0] & 1 != 0 || ap[0] & 1 != 0 || local == ap || local == [0; 6] || ap == [0; 6] {
        return None;
    }
    let mut frame = [0; 30];
    frame[0] = AUTH;
    frame[4..10].copy_from_slice(&ap);
    frame[10..16].copy_from_slice(&local);
    frame[16..22].copy_from_slice(&ap);
    frame[26] = 1;
    Some(frame)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Waiting,
    Accepted,
    Associated(u16),
    Refused(u16),
    TxFailed(u8),
    Invalid,
}

pub(super) struct Exchange {
    local: [u8; 6],
    ap: [u8; 6],
    channel: u8,
    phy: bool,
    pub(super) sent: bool,
    reply: Option<Outcome>,
    // Nonzero only for Q0 slot 1, after authentication.
    supported: u16,
}

/// One Q0 frame for station zero. Match the descriptor slot and frame
/// control, allowing only the retry bit to change. The optional scheduler
/// SSN follows the fixed iwlagn_tx_resp.
pub(super) fn completion(packet: &[u8], slot: u8, fc: [u8; 2]) -> Option<Result<(), u8>> {
    let [TX, 0, index, 0, body @ ..] = packet else {
        return None;
    };
    if *index != slot
        || !matches!(body.len(), 36 | 40)
        || body[0] != 1
        || body[30] != fc[0]
        || body[31] & !8 != fc[1]
        || body[29] >> 4 != 0
    {
        return None;
    }
    Some(if body[32] == 1 && body[35] & 128 == 0 {
        Ok(())
    } else {
        Err(body[32])
    })
}

impl Exchange {
    pub(super) fn new(local: [u8; 6], ap: [u8; 6], channel: u8) -> Self {
        Self {
            local,
            ap,
            channel,
            phy: false,
            sent: false,
            reply: None,
            supported: 0,
        }
    }

    pub(super) fn association(local: [u8; 6], ap: [u8; 6], channel: u8, supported: u16) -> Self {
        Self {
            supported,
            ..Self::new(local, ap, channel)
        }
    }

    fn response(&self, body: &[u8]) -> Option<Outcome> {
        let assoc = self.supported != 0;
        let bytes = u16::from_le_bytes(body.get(..2)?.try_into().ok()?) as usize;
        let (frame, trailer) = body.get(4..)?.split_at_checked(bytes)?;
        let (frame, mut ies) = frame.split_first_chunk::<30>()?;
        if !(4..=7).contains(&trailer.len())
            || trailer.first()? & 3 != 3
            || frame[0] != if assoc { 0x10 } else { AUTH }
            || frame[1] & !8 != 0
            || frame[22] & 15 != 0
            || frame[4..10] != self.local
            || frame[10..16] != self.ap
            || frame[16..22] != self.ap
            || (!assoc && frame[24..28] != [0, 0, 2, 0])
        {
            return None;
        }
        let status = if assoc {
            u16::from_le_bytes([frame[26], frame[27]])
        } else {
            u16::from_le_bytes([frame[28], frame[29]])
        };
        let mut rates = false;
        let mut extended = false;
        let mut common = false;
        while !ies.is_empty() {
            let (&kind, rest) = ies.split_first()?;
            let (&size, rest) = rest.split_first()?;
            let (values, tail) = rest.split_at_checked(size as usize)?;
            ies = tail;
            if assoc && status == 0 && matches!(kind, 1 | 50) {
                match kind {
                    1 if !rates && (1..=8).contains(&size) => rates = true,
                    50 if !extended && size != 0 => extended = true,
                    _ => return None,
                }
                for &rate in values {
                    if IEEE
                        .iter()
                        .position(|&n| n == rate & 127)
                        .is_some_and(|i| self.supported & (1 << i) != 0)
                    {
                        common = true;
                    } else if rate & 128 != 0 || rate == 0 {
                        return None;
                    }
                }
            }
        }
        if status != 0 {
            return Some(Outcome::Refused(status));
        }
        if !assoc {
            return Some(Outcome::Accepted);
        }
        let aid = u16::from_le_bytes([frame[28], frame[29]]);
        (rates && common && frame[24] & 0x13 == 0x11 && (0xc001..=0xc000 + 2007).contains(&aid))
            .then_some(Outcome::Associated(aid & 0x3fff))
    }

    pub(super) fn association_reply(&self) -> bool {
        matches!(self.reply, Some(Outcome::Associated(_)))
    }

    /// The caller has consumed the outer FH length word. Transmit completion
    /// and the AP reply may arrive in either order. Only one Q0 slot is pending
    /// in this transaction. Never accept a generic command acknowledgment.
    pub(super) fn receive(&mut self, packet: &[u8]) -> Outcome {
        let pending = core::mem::take(&mut self.phy);
        match packet {
            [TX, ..] if !self.sent => {
                let slot = u8::from(self.supported != 0);
                let kind = if slot == 0 { AUTH } else { 0 };
                match completion(packet, slot, [kind, 0]) {
                    Some(Ok(())) => self.sent = true,
                    Some(Err(status)) => return Outcome::TxFailed(status),
                    None => return Outcome::Invalid,
                }
            }
            [PHY, 0, _, queue, body @ ..] if queue & 128 != 0 => {
                self.phy =
                    body.len() >= 60 && body[16] & 0x81 == 1 && body[18..20] == [self.channel, 0];
            }
            [MPDU, 0, _, queue, body @ ..] if queue & 128 != 0 => {
                if pending && let Some(code) = self.response(body) {
                    if self.reply.is_some_and(|prior| prior != code) {
                        return Outcome::Invalid;
                    }
                    self.reply = Some(code);
                }
            }
            [0x62, 0, _, queue, ..] if queue & 128 != 0 => {}
            [0x5b, 0, _, queue, medium, _, _, _, _, _, _, _]
                if queue & 128 != 0 && medium & 7 == 1 => {}
            _ => return Outcome::Invalid,
        }
        match (self.sent, self.reply) {
            (true, Some(result)) => result,
            _ => Outcome::Waiting,
        }
    }
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;
