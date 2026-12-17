//! CCMP-128 software data path. Three addresses, non-QoS, no fragmentation.
//! Each installed key has a distinct receive counter. All To DS traffic
//! uses the pairwise transmit key, including Ethernet broadcasts.
use super::{Keys, Secret, equal};
use crate::{aes::gcm::Key, clear};

const SNAP: [u8; 6] = [0xaa, 0xaa, 3, 0, 0, 0];
const MAX_PN: u64 = (1 << 48) - 1;
const HEADER: usize = 24;
const PREFIX: usize = HEADER + 8;
const TAG: usize = 8;
const OVERHEAD: usize = PREFIX + 8 + TAG;
const MTU: usize = 1500;

pub struct DataLink {
    local: [u8; 6],
    ap: [u8; 6],
    pairwise: Key,
    group: Key,
    group_id: u8,
    tx: u64,
    rx: u64,
    group_rx: u64,
}

impl Keys {
    /// Consume the one-time handoff from the confirmed fourth message.
    /// No counter reset or replacement API exists on an active link.
    pub fn install(self) -> DataLink {
        DataLink {
            local: self.local,
            ap: self.ap,
            pairwise: Key::new(self.pairwise()),
            group: Key::new(&self.group.key.0),
            group_id: self.group.index,
            tx: 0,
            rx: 0,
            group_rx: self.group.rsc,
        }
    }
}

// RFC 3610 with L=2, eight MIC bytes and 22 bytes of associated data.
// Address 2 is always the transmitter. Only the fragment number would
// survive sequence masking, and this profile requires fragment zero.
struct Packet<'a> {
    key: &'a Key,
    nonce: [u8; 13],
    aad: [u8; 22],
}

impl<'a> Packet<'a> {
    fn new(key: &'a Key, h: &[u8; HEADER], pn: u64) -> Self {
        let mut nonce = [0; 13];
        nonce[1..7].copy_from_slice(&h[10..16]);
        nonce[7..].copy_from_slice(&pn.to_be_bytes()[2..]);
        let mut aad = [0; 22];
        aad[0] = h[0] & 0x8f;
        aad[1] = h[1] & 0xc7;
        aad[2..20].copy_from_slice(&h[4..22]);
        Self { key, nonce, aad }
    }

    fn counter(&self, index: u16) -> [u8; 16] {
        let mut block = [0; 16];
        block[0] = 1;
        block[1..14].copy_from_slice(&self.nonce);
        block[14..].copy_from_slice(&index.to_be_bytes());
        self.key.encrypt(block)
    }

    fn crypt(&self, payload: &mut [u8]) {
        for (i, chunk) in payload.chunks_mut(16).enumerate() {
            let mut mask = self.counter(i as u16 + 1);
            for (dst, m) in chunk.iter_mut().zip(&mask) {
                *dst ^= m;
            }
            clear(&mut mask);
        }
    }

    fn tag(&self, payload: &[u8]) -> [u8; TAG] {
        let mut b = [0; 16];
        b[0] = 0x59;
        b[1..14].copy_from_slice(&self.nonce);
        b[14..].copy_from_slice(&(payload.len() as u16).to_be_bytes());
        let mut state = Secret(self.key.encrypt(b));
        let mut aad = [0; 32];
        aad[1] = self.aad.len() as u8;
        aad[2..24].copy_from_slice(&self.aad);
        for chunk in aad.chunks(16).chain(payload.chunks(16)) {
            for (dst, byte) in state.0.iter_mut().zip(chunk) {
                *dst ^= byte;
            }
            state.0 = self.key.encrypt(state.0);
        }
        let mask = Secret(self.counter(0));
        core::array::from_fn(|i| state.0[i] ^ mask.0[i])
    }
}

fn allowed(kind: &[u8]) -> bool {
    matches!(kind, [8, 0] | [8, 6] | [0x86, 0xdd])
}

impl DataLink {
    /// Convert one Ethernet II frame to an MPDU without FCS. Hardware
    /// provides sequence control. A submitted packet number stays spent
    /// even if the caller subsequently reports a failed transmission.
    pub fn seal(&mut self, ethernet: &[u8], out: &mut [u8]) -> Option<usize> {
        let (eth, payload) = ethernet.split_first_chunk::<14>()?;
        if payload.is_empty()
            || payload.len() > MTU
            || !allowed(&eth[12..])
            || eth[6..12] != self.local
            || eth[..6] == [0; 6]
            || self.tx >= MAX_PN
        {
            return None;
        }
        let size = payload.len() + OVERHEAD;
        let frame = out.get_mut(..size)?;
        self.tx += 1;
        let pn = self.tx.to_le_bytes();
        let (header, rest) = frame.split_first_chunk_mut::<HEADER>()?;
        header.fill(0);
        header[0..2].copy_from_slice(&[8, 0x41]);
        header[4..10].copy_from_slice(&self.ap);
        header[10..16].copy_from_slice(&self.local);
        header[16..22].copy_from_slice(&eth[..6]);
        rest[..8].copy_from_slice(&[pn[0], pn[1], 0, 0x20, pn[2], pn[3], pn[4], pn[5]]);
        let (body, tag) = rest[8..].split_at_mut(8 + payload.len());
        body[..6].copy_from_slice(&SNAP);
        body[6..8].copy_from_slice(&eth[12..]);
        body[8..].copy_from_slice(payload);
        let packet = Packet::new(&self.pairwise, header, self.tx);
        tag.copy_from_slice(&packet.tag(body));
        packet.crypt(body);
        Some(size)
    }

    /// The caller has already checked the radio channel and FCS. Neither
    /// output bytes nor replay state change on a rejected MPDU.
    pub fn open(&mut self, frame: &[u8], out: &mut [u8]) -> Option<usize> {
        if !(OVERHEAD + 1..=OVERHEAD + MTU).contains(&frame.len()) {
            return None;
        }
        let (h, rest) = frame.split_first_chunk::<HEADER>()?;
        if h[0] != 8
            || h[1] & 0xc7 != 0x42
            || h[22] & 15 != 0
            || h[10..16] != self.ap
            || h[16] & 1 != 0
            || h[16..22] == [0; 6]
            || h[16..22] == self.local
        {
            return None;
        }
        let (cc, rest) = rest.split_first_chunk::<8>()?;
        let (cipher, tag) = rest.split_at(rest.len() - TAG);
        let pn = u64::from_le_bytes([cc[0], cc[1], cc[4], cc[5], cc[6], cc[7], 0, 0]);
        let (key, index, last) = if h[4] & 1 != 0 {
            (&self.group, self.group_id, &mut self.group_rx)
        } else if h[4..10] == self.local {
            (&self.pairwise, 0, &mut self.rx)
        } else {
            return None;
        };
        if cc[2] != 0 || cc[3] != (0x20 | (index << 6)) || pn <= *last {
            return None;
        }
        let output = out.get_mut(..cipher.len() + 6)?;
        let mut scratch = Secret([0; MTU + 8]);
        let data = &mut scratch.0[..cipher.len()];
        data.copy_from_slice(cipher);
        let packet = Packet::new(key, h, pn);
        packet.crypt(data);
        if !equal(&packet.tag(data), tag) || data[..6] != SNAP || !allowed(&data[6..8]) {
            return None;
        }
        output[..6].copy_from_slice(&h[4..10]);
        output[6..12].copy_from_slice(&h[16..22]);
        output[12..].copy_from_slice(&data[6..]);
        *last = pn;
        Some(output.len())
    }
}
