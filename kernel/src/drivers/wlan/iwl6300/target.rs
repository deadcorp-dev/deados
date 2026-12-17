//! One requested infrastructure network during an RXON dwell. Only the explicit
//! handshake owns one-shot client material.
//! See DESIGN-REFERENCES.txt for beacon and RSN field declarations.
use super::rates::{Rate, Rates};
use deados_protection::wpa2::Material;

#[derive(Default, Debug, Eq, PartialEq)]
pub struct Security {
    pub(super) element: Option<[u8; 22]>,
    pub group_ccmp: bool,
    pub pairwise_ccmp: bool,
    pub psk: bool,
    pub sae: bool,
    pub mfpr: bool,
    pub mfpc: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub struct AccessPoint {
    pub bssid: [u8; 6],
    pub channel: u8,
    pub interval: u16,
    pub capability: u16,
    pub rsn: Option<Security>,
    pub(super) rates: Rates,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Authentication {
    Disabled,
    Restricted,
    NoFreshBeacon,
    NoCompletion,
    TxFailed(u8),
    NoReply,
    Response(u16),
    Associated(u16),
    FirstKey(u16),
    NoFirstKey(u16),
    KeyTimeout(u16),
    KeyTxTimeout(u8),
    KeyTxFailed(u8),
    Handshake(u16),
    AssocRefused(u16),
    AssocNoCompletion,
    AssocNoReply,
    AssocTxFailed(u8),
}

pub struct Target {
    name: [u8; 32],
    len: usize,
    pub first: Option<AccessPoint>,
    pub multiple: bool,
    pub rejected: bool,
    prepare: bool,
    link: bool,
    pub(super) prepared: bool,
    pub(super) queue_ready: bool,
    pub authentication: Authentication,
    pub(crate) associate: bool,
    pub(crate) wait_key: bool,
    pub(super) material: Option<Material>,
    pub(crate) key_tx: bool,
    pub(super) retain: bool,
    pub(crate) peer: Option<super::Peer>,
}

impl Target {
    pub fn new(ssid: &[u8]) -> Option<Self> {
        if ssid.len() > 32 || ssid.iter().all(|&b| b == 0) {
            return None;
        }
        let mut name = [0; 32];
        name[..ssid.len()].copy_from_slice(ssid);
        Some(Self {
            name,
            len: ssid.len(),
            first: None,
            multiple: false,
            rejected: false,
            prepare: false,
            link: false,
            prepared: false,
            queue_ready: false,
            authentication: Authentication::Disabled,
            associate: false,
            wait_key: false,
            material: None,
            key_tx: false,
            retain: false,
            peer: None,
        })
    }

    pub fn station(ssid: &[u8]) -> Option<Self> {
        let mut target = Self::new(ssid)?;
        target.prepare = true;
        Some(target)
    }

    pub fn link(ssid: &[u8]) -> Option<Self> {
        let mut target = Self::station(ssid)?;
        target.link = true;
        Some(target)
    }

    pub fn authenticate(ssid: &[u8]) -> Option<Self> {
        let mut target = Self::link(ssid)?;
        target.authentication = Authentication::Restricted;
        Some(target)
    }

    pub fn associate(ssid: &[u8]) -> Option<Self> {
        let mut target = Self::authenticate(ssid)?;
        target.associate = true;
        Some(target)
    }

    pub fn first_key(ssid: &[u8]) -> Option<Self> {
        let mut t = Self::associate(ssid)?;
        t.wait_key = true;
        Some(t)
    }

    pub fn handshake(ssid: &[u8], material: Material) -> Option<Self> {
        let mut target = Self::first_key(ssid)?;
        target.material = Some(material);
        Some(target)
    }

    pub fn connect(ssid: &[u8], material: Material) -> Option<Self> {
        let mut target = Self::handshake(ssid, material)?;
        target.retain = true;
        Some(target)
    }

    pub(super) fn profile(&self) -> Option<(&[u8], u16)> {
        Some((&self.name[..self.len], self.first.as_ref()?.rates.supported))
    }

    pub(super) fn confirms(&self, ssid: &[u8], channel: u8, mpdu: &[u8]) -> bool {
        if self.first.is_none() || ssid != &self.name[..self.len] {
            return false;
        }
        // Called only for a complete CRC-checked beacon on the retuned PHY.
        let len = u16::from_le_bytes([mpdu[0], mpdu[1]]) as usize;
        infrastructure(&mpdu[4..4 + len], channel) == self.first
    }

    pub(crate) fn link_requested(&self) -> bool {
        self.link
    }

    pub(super) fn rate(&self) -> Option<Rate> {
        self.first.as_ref()?.rates.initial()
    }

    pub fn basic_rate(&self) -> u8 {
        self.rate().map_or(0, Rate::units)
    }

    pub(crate) fn station_requested(&self) -> bool {
        self.prepare
    }

    pub fn management_ready(&self) -> bool {
        self.queue_ready
    }

    pub fn station_acknowledged(&self) -> bool {
        self.prepared
    }

    // Only the requested infrastructure profile can select a peer. No
    // weaker security fallback and no arbitrary address from user mode.
    pub(super) fn candidate(&self) -> Option<(u8, [u8; 6])> {
        let ap = self.first.as_ref()?;
        let rsn = ap.rsn.as_ref()?;
        (self.prepare
            && (!self.link || self.rate().is_some())
            && !self.multiple
            && !self.rejected
            && rsn.psk
            && rsn.group_ccmp
            && rsn.pairwise_ccmp
            && !rsn.mfpr)
            .then_some((ap.channel, ap.bssid))
    }

    // The caller already checked the complete beacon, CRC and matching PHY.
    pub(super) fn observe(&mut self, ssid: &[u8], channel: u8, mpdu: &[u8]) {
        if ssid != &self.name[..self.len] {
            return;
        }
        let len = u16::from_le_bytes([mpdu[0], mpdu[1]]) as usize;
        let Some(ap) = infrastructure(&mpdu[4..4 + len], channel) else {
            self.rejected = true;
            return;
        };
        match &self.first {
            None => self.first = Some(ap),
            Some(prev) if prev != &ap => self.multiple = true,
            _ => {}
        }
    }
}

fn infrastructure(frame: &[u8], channel: u8) -> Option<AccessPoint> {
    let bssid: [u8; 6] = frame[16..22].try_into().ok()?;
    let interval = u16::from_le_bytes([frame[32], frame[33]]);
    let capability = u16::from_le_bytes([frame[34], frame[35]]);
    if capability & 3 != 1
        || interval == 0
        || bssid[0] & 1 != 0
        || bssid == [0; 6]
        || frame[10..16] != bssid
    {
        return None;
    }
    let mut rsn = None;
    let mut rates = Rates::default();
    let mut supported = false;
    let mut extended = false;
    let mut ds = false;
    let mut ht = false;
    let mut ies = &frame[36..];
    while !ies.is_empty() {
        let (&kind, rest) = ies.split_first()?;
        let (&size, rest) = rest.split_first()?;
        let (body, remaining) = rest.split_at_checked(size as usize)?;
        match kind {
            1 if !supported && (1..=8).contains(&size) => {
                supported = true;
                rates.add(body, channel > 14);
            }
            50 if !extended && size != 0 => {
                extended = true;
                rates.add(body, channel > 14);
            }
            3 if !ds && body == [channel] => ds = true,
            61 if !ht && size == 22 && body[0] == channel => ht = true,
            48 if rsn.is_none() && capability & 0x10 != 0 => rsn = Some(security(body)?),
            1 | 3 | 48 | 50 | 61 => return None,
            _ => {}
        }
        ies = remaining;
    }
    Some(AccessPoint {
        bssid,
        channel,
        interval,
        capability,
        rsn,
        rates: if supported { rates } else { Rates::default() },
    })
}

fn word(bytes: &mut &[u8]) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.split_off(..2)?.try_into().ok()?))
}

fn suites<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let count = usize::from(word(bytes)?);
    if count == 0 {
        return None;
    }
    bytes.split_off(..count * 4)
}

// Explicit version 1 cipher and AKM lists only. Do not infer defaults from
// truncated fields or confuse a vendor selector with an IEEE suite.
fn security(mut bytes: &[u8]) -> Option<Security> {
    let element = if bytes.len() == 20 {
        let mut full = [0; 22];
        full[..2].copy_from_slice(&[48, 20]);
        full[2..].copy_from_slice(bytes);
        Some(full)
    } else {
        None
    };
    if word(&mut bytes)? != 1 {
        return None;
    }
    let group = bytes.split_off(..4)?;
    let pairwise = suites(&mut bytes)?;
    let akms = suites(&mut bytes)?;
    let caps = if bytes.is_empty() {
        0
    } else {
        word(&mut bytes)?
    };
    if caps & 0xc0 == 0x40 {
        return None;
    }
    if !bytes.is_empty() {
        let count = usize::from(word(&mut bytes)?);
        bytes.split_off(..count * 16)?;
        if !matches!(bytes.len(), 0 | 4) {
            return None;
        }
    }
    let has = |list: &[u8], id: u8| list.chunks_exact(4).any(|s| s == [0, 15, 172, id]);
    Some(Security {
        element,
        group_ccmp: group == [0, 15, 172, 4],
        pairwise_ccmp: has(pairwise, 4),
        psk: has(akms, 2),
        sae: has(akms, 8),
        mfpr: caps & 64 != 0,
        mfpc: caps & 128 != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const MIXED: &[u8] = &[
        1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 2, 0, 0, 15, 172, 2, 0, 15, 172, 8, 192, 0,
    ];
    #[test]
    fn station_test_never_selects_an_ambiguous_or_incompatible_profile() {
        let mut target = Target::station(b"Test").unwrap();
        assert_eq!(target.candidate(), None);
        target.first = Some(AccessPoint {
            bssid: [2, 0, 0, 0, 0, 1],
            channel: 1,
            interval: 100,
            capability: 17,
            rsn: None,
            rates: Rates::default(),
        });
        assert_eq!(target.candidate(), None);
        for bits in 0..64 {
            let security = Security {
                element: None,
                psk: bits & 1 != 0,
                group_ccmp: bits & 2 != 0,
                pairwise_ccmp: bits & 4 != 0,
                mfpr: bits & 8 != 0,
                mfpc: true,
                sae: true,
            };
            target.first.as_mut().unwrap().rsn = Some(security);
            target.multiple = bits & 16 != 0;
            target.rejected = bits & 32 != 0;
            assert_eq!(target.candidate().is_some(), bits == 7);
        }
    }

    #[test]
    fn explicit_suites_and_optional_tail() {
        let s = security(MIXED).unwrap();
        assert!(s.psk && s.sae && s.group_ccmp && s.pairwise_ccmp && s.mfpr && s.mfpc);
        for n in 0..MIXED.len() {
            assert_eq!(security(&MIXED[..n]).is_some(), n == 22);
        }
        let mut record = [0; 46];
        record[..24].copy_from_slice(MIXED);
        record[14] = 9;
        record[24] = 1;
        assert!(!security(&record).unwrap().psk);
        assert!(security(&record[..41]).is_none());
        assert!(security(&record[..43]).is_none());
        for (i, b) in [(0, 2), (6, 0), (7, 255), (12, 0), (22, 64)] {
            let mut bad = record;
            bad[i] = b;
            assert!(security(&bad).is_none());
        }
    }

    #[test]
    fn overflow_cannot_hide_exact_match_and_repeated_beacons_are_stable() {
        use super::super::{Dwell, MPDU, Networks, PHY};
        let mut out = Networks::default();
        for n in 1..=12 {
            out.observe(&[n], false);
        }
        let mut target = Target::new(b"Test").unwrap();
        let mut packet = [0; 83];
        packet[..8].copy_from_slice(&[MPDU, 0, 0, 128, 71, 0, 0, 0]);
        packet[8] = 128;
        packet[12..18].fill(255);
        packet[18] = 2;
        packet[24] = 2;
        packet[40] = 100;
        packet[42] = 17;
        packet[44..55].copy_from_slice(&[0, 4, 84, 101, 115, 116, 3, 1, 6, 48, 24]);
        packet[55..79].copy_from_slice(MIXED);
        packet[79] = 3;
        let mut phy = [0; 64];
        phy[..4].copy_from_slice(&[PHY, 0, 0, 128]);
        phy[20] = 1;
        phy[22] = 6;
        let channel = super::super::super::Channel {
            number: 6,
            band_5g: false,
            passive_only: true,
            radar: false,
            max_dbm: 0,
            enhanced_half_dbm: 0,
        };
        let mut receive = |packet: &[u8], target: &mut Target| {
            let mut dwell = Dwell::default();
            dwell.receive(&phy, channel, &mut out, None);
            dwell.receive(packet, channel, &mut out, Some(target));
        };
        for name in [b"test".as_slice(), b"Test_EXT", b"Tes"] {
            let mut other = Target::new(name).unwrap();
            receive(&packet, &mut other);
            assert!(other.first.is_none() && !other.rejected);
        }
        for (offset, bad) in [(52, 7), (42, 1), (18, 4), (24, 3), (55, 2)] {
            let mut malformed = packet;
            malformed[offset] = bad;
            receive(&malformed, &mut target);
            assert!(target.rejected && target.first.is_none());
            target.rejected = false;
        }
        receive(&packet, &mut target);
        receive(&packet, &mut target);
        assert_eq!(target.first.as_ref().unwrap().channel, 6);
        assert!(!target.multiple);
        packet[18] = 4;
        packet[24] = 4;
        receive(&packet, &mut target);
        assert!(target.multiple && out.truncated && out.count == 12);
    }
}
