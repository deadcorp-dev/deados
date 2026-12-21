//! WPA2-Personal supplicant for one previously selected PSK/CCMP BSS.
//! One caller owns the handshake. No radio, password store or packet logging.
//! See DESIGN-REFERENCES.txt for IEEE 802.11i and RFC references.
use super::{
    aes::{gcm::equal, unwrap_key},
    clear,
    digest::{Digest, SHA1},
};
mod ccmp;
mod frames;
pub mod profiles;
mod station;
pub use ccmp::DataLink;
pub use station::Station;
mod check;
mod wire;
pub use check::self_test;
use wire::{MAX_PLAIN, Message, REPLY, RSN};

struct Secret<const N: usize>([u8; N]);
impl<const N: usize> Drop for Secret<N> {
    fn drop(&mut self) {
        clear(&mut self.0)
    }
}

// The profile uses only keys up to 63 octets. Cache both compression
// states for PBKDF2 and erase the states when the operation completes.
struct Mac(Digest, Digest);

fn wipe(state: &mut Digest) {
    // SAFETY: this is an exclusive, aligned digest without owned pointers.
    unsafe { core::ptr::write_volatile(state, Digest::new(SHA1)) }
}
impl Drop for Mac {
    fn drop(&mut self) {
        wipe(&mut self.0);
        wipe(&mut self.1);
    }
}
impl Mac {
    fn new(key: &[u8]) -> Self {
        assert!(key.len() <= 64);
        let mut pad = Secret([0x36; 64]);
        for (byte, k) in pad.0.iter_mut().zip(key) {
            *byte ^= k;
        }
        let mut inner = Digest::new(SHA1);
        inner.update(&pad.0);
        for b in &mut pad.0 {
            *b ^= 0x36 ^ 0x5c
        }
        let mut outer = Digest::new(SHA1);
        outer.update(&pad.0);
        Self(inner, outer)
    }

    fn sign(&self, parts: &[&[u8]]) -> Secret<20> {
        let mut inner = self.0.clone();
        let mut outer = self.1.clone();
        for part in parts {
            inner.update(part);
        }
        let mut tmp = Secret(inner.finish());
        wipe(&mut inner);
        outer.update(&tmp.0[..20]);
        tmp.0 = outer.finish();
        wipe(&mut outer);
        let mut out = Secret([0; 20]);
        out.0.copy_from_slice(&tmp.0[..20]);
        out
    }
}

fn master_key(pass: &[u8], ssid: &[u8]) -> Secret<32> {
    let mac = Mac::new(pass);
    let mut pmk = Secret([0; 32]);
    for (i, dest) in pmk.0.chunks_mut(20).enumerate() {
        let mut u = mac.sign(&[ssid, &((i + 1) as u32).to_be_bytes()]);
        dest.copy_from_slice(&u.0[..dest.len()]);
        for _ in 1..4096 {
            u = mac.sign(&[&u.0]);
            for (b, x) in dest.iter_mut().zip(&u.0) {
                *b ^= x;
            }
        }
    }
    pmk
}

fn pairwise(
    pmk: &[u8; 32],
    local: &[u8; 6],
    ap: &[u8; 6],
    s: &[u8; 32],
    a: &[u8; 32],
) -> Secret<48> {
    let mac = Mac::new(pmk);
    let mut ptk = Secret([0; 48]);
    for (i, part) in ptk.0.chunks_mut(20).enumerate() {
        let value = mac.sign(&[
            b"Pairwise key expansion\0",
            local.min(ap),
            local.max(ap),
            s.min(a),
            s.max(a),
            &[i as u8],
        ]);
        part.copy_from_slice(&value.0[..part.len()]);
    }
    ptk
}

fn mic(key: &[u8], frame: &[u8]) -> Secret<20> {
    Mac::new(key).sign(&[&frame[..81], &[0; 16], &frame[97..]])
}

struct Group {
    key: Secret<16>,
    index: u8,
    rsc: u64,
}

fn group(msg: &Message, wrapped: &[u8], kek: &[u8; 16], rsn: &[u8]) -> Option<Group> {
    let mut temp = Secret([0; MAX_PLAIN]);
    let data = temp.0.get_mut(..wrapped.len().checked_sub(8)?)?;
    if !unwrap_key(kek, wrapped, data) {
        return None;
    }
    // Require the AP's exact advertised RSNE, followed by one CCMP GTK
    // KDE and optional 802.11 key-data padding. No IGTK or vendor suites.
    let (kde, pad) = data.strip_prefix(rsn)?.split_first_chunk::<24>()?;
    if kde[..6] != [221, 22, 0, 15, 172, 1]
        || kde[6] & !3 != 0
        || kde[7] != 0
        || !(pad.is_empty() || (pad.len() < 8 && pad[0] == 221 && pad[1..].iter().all(|&b| b == 0)))
    {
        return None;
    }
    Some(Group {
        key: Secret(kde[8..].try_into().ok()?),
        index: kde[6],
        rsc: u64::from_le_bytes(*msg.rsc),
    })
}

/// Authentication of M3 alone does not authorize data. The owner must
/// confirm successful transmission of M4, then install this bundle once.
pub struct Keys {
    local: [u8; 6],
    ap: [u8; 6],
    pairwise: Secret<16>,
    group: Group,
}
impl Keys {
    pub fn pairwise(&self) -> &[u8; 16] {
        &self.pairwise.0
    }
    pub fn group(&self) -> (&[u8; 16], u8, u64) {
        (&self.group.key.0, self.group.index, self.group.rsc)
    }
}

/// Only EAPOL bytes may be sent to the already selected AP.
pub struct Reply {
    data: [u8; REPLY],
    len: usize,
}
impl Reply {
    pub fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }
    pub fn is_final(&self) -> bool {
        self.len == wire::FIXED
    }
}
impl Drop for Reply {
    fn drop(&mut self) {
        clear(&mut self.data);
    }
}

/// One-shot inputs for a bounded exchange. The caller derives the PMK
/// from the requested SSID and supplies fresh random bytes per attempt.
pub struct Material {
    pmk: Secret<32>,
    nonce: Secret<32>,
}

impl Material {
    pub fn from_passphrase(ssid: &[u8], pass: &[u8], snonce: &[u8; 32]) -> Option<Self> {
        if !(1..=32).contains(&ssid.len())
            || ssid.iter().all(|&b| b == 0)
            || !(8..=63).contains(&pass.len())
            || !pass.iter().all(|b| (32..=126).contains(b))
            || snonce == &[0; 32]
        {
            return None;
        }
        Some(Self { pmk: master_key(pass, ssid), nonce: Secret(*snonce) })
    }

    pub fn new(pmk: &[u8; 32], nonce: &[u8; 32]) -> Option<Self> {
        if *pmk == [0; 32] || *nonce == [0; 32] {
            return None;
        }
        Some(Self {
            pmk: Secret(*pmk),
            nonce: Secret(*nonce),
        })
    }
}

pub struct Client {
    local: [u8; 6],
    ap: [u8; 6],
    rsn: [u8; 22],
    snonce: Secret<32>,
    anonce: [u8; 32],
    pmk: Option<Secret<32>>,
    ptk: Secret<48>,
    counter: Option<u64>,
    version: u8,
    group: Option<Group>,
    released: bool,
    last_mic: [u8; 16],
}

impl Client {
    /// Start one association. Use a fresh cryptographically random SNonce
    /// on each call. The caller retains responsibility for its input buffers.
    /// Only a single PSK AKM and CCMP-128 suite, without required PMF.
    pub fn new(
        local: [u8; 6],
        ap: [u8; 6],
        ssid: &[u8],
        pass: &[u8],
        rsn: &[u8],
        snonce: &[u8; 32],
    ) -> Option<Self> {
        Self::from_material(local, ap, rsn, Material::from_passphrase(ssid, pass, snonce)?)
    }

    pub fn from_material(
        local: [u8; 6],
        ap: [u8; 6],
        rsn: &[u8],
        material: Material,
    ) -> Option<Self> {
        if local == ap
            || local == [0; 6]
            || ap == [0; 6]
            || (local[0] | ap[0]) & 1 != 0
            || rsn.len() != RSN.len()
            || rsn[..20] != RSN[..20]
            || rsn[20] & 0x43 != 0
            || rsn[21] != 0
        {
            return None;
        }
        Some(Self {
            local,
            ap,
            rsn: rsn.try_into().ok()?,
            snonce: material.nonce,
            anonce: [0; 32],
            pmk: Some(material.pmk),
            ptk: Secret([0; 48]),
            counter: None,
            version: 0,
            group: None,
            released: false,
            last_mic: [0; 16],
        })
    }

    /// The transport validates the unicast destination and BSSID, removes
    /// LLC/SNAP, and supplies only complete EAPOL frames from this AP.
    /// Ignore unsupported or stale input without advancing the counter.
    pub fn receive(&mut self, source: [u8; 6], bytes: &[u8]) -> Option<Reply> {
        if source != self.ap {
            return None;
        }
        let msg = wire::parse(bytes)?;
        if let Some(last) = self.counter {
            if msg.counter < last || self.version != msg.version || msg.nonce != &self.anonce {
                return None;
            }
        }
        if let Some(wrapped) = msg.wrapped {
            let last = self.counter?;
            if msg.counter == last && self.group.is_none() {
                return None;
            }
            let tag = mic(&self.ptk.0[..16], bytes);
            if !equal(&tag.0[..16], msg.mic) {
                return None;
            }
            let incoming = group(
                &msg,
                wrapped,
                self.ptk.0[16..32].try_into().ok()?,
                &self.rsn,
            )?;
            if let Some(previous) = &self.group {
                // A retry can carry a newer counter, but it must never
                // replace the keys or reset a receiver packet number.
                if (msg.counter == last && !equal(msg.mic, &self.last_mic))
                    || incoming.index != previous.index
                    || incoming.rsc != previous.rsc
                    || !equal(&incoming.key.0, &previous.key.0)
                {
                    return None;
                }
            } else {
                self.group = Some(incoming);
            }
            self.last_mic = *msg.mic;
        } else {
            if self.group.is_some() || msg.nonce == &self.snonce.0 {
                return None;
            }
            if let Some(pmk) = self.pmk.take() {
                self.anonce = *msg.nonce;
                self.version = msg.version;
                self.ptk = pairwise(&pmk.0, &self.local, &self.ap, &self.snonce.0, msg.nonce);
            }
        }
        self.counter = Some(msg.counter);
        let mut reply = Reply {
            data: [0; REPLY],
            len: 0,
        };
        reply.len = msg.reply(&self.snonce.0, &mut reply.data);
        let tag = mic(&self.ptk.0[..16], reply.bytes());
        reply.data[81..97].copy_from_slice(&tag.0[..16]);
        Some(reply)
    }

    /// Call only from the successful TX completion path. Bind the receipt
    /// to the current signed fourth message, including the replay counter.
    pub fn transmitted(&mut self, reply: &Reply) -> Option<Keys> {
        let g = self.group.as_ref()?;
        if self.released
            || !reply.is_final()
            || reply.data[9..17] != self.counter?.to_be_bytes()
            || !equal(
                &mic(&self.ptk.0[..16], reply.bytes()).0[..16],
                &reply.data[81..97],
            )
        {
            return None;
        }
        self.released = true;
        Some(Keys {
            local: self.local,
            ap: self.ap,
            pairwise: Secret(self.ptk.0[32..].try_into().ok()?),
            group: Group {
                key: Secret(g.key.0),
                index: g.index,
                rsc: g.rsc,
            },
        })
    }
}
