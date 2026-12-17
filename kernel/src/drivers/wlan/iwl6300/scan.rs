//! One passive discovery pass after runtime calibration. See Intel DVM
//! commands.h, iwl-fh.h and the 802.11 beacon layout in DESIGN-REFERENCES.txt.
use super::{Channels, Error, calibration, check_status, rx};

pub(super) const SCAN: u8 = 0x80;
const START: u8 = 0x82;
const RESULT: u8 = 0x83;
const COMPLETE: u8 = 0x84;
const PHY: u8 = 0xc0;
const MPDU: u8 = 0xc1;
const HEADER: usize = 28 + 56 + 20 * 34;
const CHANNEL: usize = 12;
const MAX_CHANNELS: usize = 42;
const _: () = assert!(HEADER == 764 && HEADER + MAX_CHANNELS * CHANNEL <= 4088);

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct Network {
    pub ssid: [u8; 32],
    pub len: u8,
    pub bands: u8, // bit 0 = 2.4 GHz, bit 1 = 5 GHz
}

#[derive(Clone, Default, Debug, Eq, PartialEq)]
pub struct Networks {
    pub entries: [Network; 12],
    pub count: u8,
    pub truncated: bool,
    pub channels: u8,
}

impl Networks {
    fn observe(&mut self, ssid: &[u8], band_5g: bool) {
        let n = usize::from(self.count);
        let band = if band_5g { 2 } else { 1 };
        for entry in &mut self.entries[..n] {
            if &entry.ssid[..usize::from(entry.len)] == ssid {
                entry.bands |= band;
                return;
            }
        }
        let Some(entry) = self.entries.get_mut(n) else {
            self.truncated = true;
            return;
        };
        entry.ssid[..ssid.len()].copy_from_slice(ssid);
        entry.len = ssid.len() as u8;
        entry.bands = band;
        self.count += 1;
    }
}

#[path = "beacon.rs"]
mod frames;
use frames::{beacon, beacon_timing};
#[path = "auth.rs"]
mod auth;
#[path = "data.rs"]
mod data;
#[path = "handshake.rs"]
mod handshake;
#[path = "peer.rs"]
mod peer;
pub(super) use peer::Peer;
#[path = "rates.rs"]
mod rates;
#[path = "target.rs"]
mod target;
pub use frames::visible_ssid;
pub use target::{Authentication, Target};

struct Request {
    bytes: [u8; HEADER + MAX_CHANNELS * CHANNEL],
    band_5g: bool,
}

impl Request {
    fn new(channels: &Channels, band_5g: bool, skip: usize, limit: usize) -> Self {
        let mut bytes = [0; HEADER + MAX_CHANNELS * CHANNEL];
        // Never promote to active scanning. The embedded transmit command,
        // directed SSIDs and channel type bits all stay zero. No probe frame.
        bytes[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
        // The supported board has three valid RX chains. Force all three
        // while listening, using RXON_RX_CHAIN_{VALID,FORCE_SEL,FORCE_MIMO_SEL}.
        let chain = 1u16 | (7 << 1) | (7 << 4) | (7 << 7);
        bytes[10..12].copy_from_slice(&chain.to_le_bytes());
        if !band_5g {
            bytes[20] = 1 | 4;
        } // 2.4 GHz, auto-detect CCK/OFDM
        bytes[24] = (1 << 2) | (1 << 6); // group frames and other BSS beacons
        let mut end = HEADER;
        for channel in channels
            .iter()
            .filter(|c| c.band_5g == band_5g)
            .skip(skip)
            .take(limit)
        {
            bytes[end + 4] = channel.number;
            // TU. Keep active dwell below passive dwell even for channels
            // on which no active request is present.
            bytes[end + 8..end + 10].copy_from_slice(&10u16.to_le_bytes());
            bytes[end + 10..end + 12].copy_from_slice(&120u16.to_le_bytes());
            bytes[3] += 1;
            end += CHANNEL;
        }
        bytes[..2].copy_from_slice(&(end as u16).to_le_bytes());
        Self { bytes, band_5g }
    }

    fn count(&self) -> u8 {
        self.bytes[3]
    }
    fn payload(&self) -> &[u8] {
        &self.bytes[..HEADER + usize::from(self.count()) * CHANNEL]
    }
    fn channel(&self, n: u8) -> Option<u8> {
        (n < self.count()).then(|| self.bytes[HEADER + usize::from(n) * CHANNEL + 4])
    }
}

/// Control-plane summary only. Never copy a frame or SSID to diagnostics.
#[derive(Clone, Copy, Default)]
pub struct Trace {
    pub index: u8,
    pub band: u8,
    pub expected: u8,
    pub submitted: bool,
    pub ack: bool,
    pub started: bool,
    pub complete: bool,
    pub results: u8,
    pub last: u8,
    pub length: u16,
    pub channel: u8,
    pub status: u32,
}

impl Trace {
    fn observe(&mut self, packet: &[u8]) {
        let [id, _, _, queue, body @ ..] = packet else {
            return;
        };
        // Do not let unrelated frame traffic obscure the last control reply.
        if !matches!(*id, SCAN | START | RESULT | COMPLETE) {
            return;
        }
        self.last = *id;
        self.length = packet.len() as u16;
        self.channel = 0;
        self.status = 0;
        match *id {
            SCAN if body.len() == 4 && *queue == calibration::QUEUE as u8 => {
                self.status = u32::from_le_bytes(body.try_into().unwrap());
            }
            START if body.len() == 20 && queue & 0x80 != 0 => {
                self.channel = body[12];
                self.status = u32::from_le_bytes(body[16..].try_into().unwrap());
            }
            RESULT if body.len() == 16 && queue & 0x80 != 0 => {
                self.channel = body[0];
                self.status = body[2].into();
            }
            COMPLETE if body.len() == 12 && queue & 0x80 != 0 => {
                self.channel = body[3];
                self.status = body[1].into();
            }
            _ => (),
        }
    }
}

#[derive(Default)]
struct Progress {
    ack: bool,
    started: bool,
    results: u8,
    awaiting_mpdu: bool,
}

impl Progress {
    fn accept(
        &mut self,
        request: &Request,
        index: u8,
        packet: &[u8],
        output: &mut Networks,
    ) -> Result<bool, Error> {
        let invalid = Error::ScanReply(index);
        let [id, flags, seq, queue, body @ ..] = packet else {
            return Err(invalid);
        };
        if *flags != 0 {
            return Err(invalid);
        }
        if *id == SCAN {
            if self.ack
                || *seq != index
                || *queue != calibration::QUEUE as u8
                || body != 1u32.to_le_bytes()
            {
                return Err(invalid);
            }
            self.ack = true;
            return Ok(false);
        }
        if queue & 0x80 == 0 {
            return Err(invalid);
        }
        let band = u8::from(!request.band_5g);
        let current = request.channel(self.results);
        match *id {
            1 | 2 | 0x66 | 0x67 | 0xb0 => return Err(invalid),
            START => {
                if self.started
                    || body.len() != 20
                    || Some(body[12]) != current
                    || body[13] != band
                    || body[16..] != 1u32.to_le_bytes()
                {
                    return Err(invalid);
                }
                self.started = true;
            }
            RESULT => {
                if !self.started || body.len() != 16 || Some(body[0]) != current || body[1] != band
                {
                    return Err(invalid);
                }
                self.results += 1;
                self.awaiting_mpdu = false;
            }
            COMPLETE => {
                // Require independent evidence for every channel. Accept only
                // status 1, never abort (2) or an unknown completion status.
                if !self.ack
                    || !self.started
                    || self.results != request.count()
                    || body.len() != 12
                    || body[0] != self.results
                    || body[1] != 1
                    || Some(body[3]) != request.channel(self.results - 1)
                {
                    return Err(invalid);
                }
                output.channels += self.results;
                return Ok(true);
            }
            PHY => {
                // iwl_rx_phy_res. Pair only a non-aggregated frame from
                // the requested band and current channel with the next MPDU.
                self.awaiting_mpdu = self.started
                    && body.len() >= 60
                    && body[16] & 0x81 == band
                    && body[19] == 0
                    && Some(body[18]) == current;
            }
            MPDU => {
                if core::mem::take(&mut self.awaiting_mpdu)
                    && let Some(ssid) = beacon(body)
                {
                    output.observe(ssid, request.band_5g);
                }
            }
            _ => self.awaiting_mpdu = false,
        }
        Ok(false)
    }
}

const ANTENNAS: u8 = 0x98;
const RXON: u8 = 0x10;
const RXON_TIMING: u8 = 0x14;
const POWER_LIMIT: u8 = 0x95;
const ADD_STA: u8 = 0x18;
const LINK_QUALITY: u8 = 0x4e;

// Intel DVM iwl_addsta_cmd. New legacy station, no key, flags, HT or
// block-ack state. Only the address and the firmware table slot are set.
fn station(address: [u8; 6], slot: u8) -> [u8; 92] {
    let mut body = [0; 92];
    body[4..10].copy_from_slice(&address);
    body[12] = slot;
    body
}

fn acknowledged(id: u8, reply: &[u8]) -> bool {
    if id == ADD_STA {
        // iwl_add_sta_resp has a one-byte status. Accept only success,
        // either alone or zero-extended to the hardware word boundary.
        matches!(reply, [1] | [1, 0, 0, 0])
    } else {
        matches!(reply, [] | [0, 0, 0, 0])
    }
}

struct ReceiverConfig {
    rxon: [u8; 50],
    power: [u8; 4],
}

/// Intel DVM iwl_rxon_cmd for the validated 3x3 6300. Select an NVM
/// service channel before leaving it for a scan. Keep BSSID, association
/// ID and the associated filter bit clear. No station or TX queue is added.
fn receiver(channels: &Channels, mac: [u8; 6]) -> Result<ReceiverConfig, Error> {
    let home = channels
        .iter()
        .find(|c| !c.radar)
        .ok_or(Error::ReceiverConfig)?;
    tune(home, mac)
}

fn tune(home: super::Channel, mac: [u8; 6]) -> Result<ReceiverConfig, Error> {
    if home.radar || mac == [0; 6] || mac[0] & 1 != 0 {
        return Err(Error::ReceiverConfig);
    }
    let mut body = [0; 50];
    body[..6].copy_from_slice(&mac);
    body[16..22].copy_from_slice(&mac);
    body[24] = 3; // ESS station
    let chains = (7u16 << 1) | (3 << 10) | (3 << 12);
    body[26..28].copy_from_slice(&chains.to_le_bytes());
    body[28] = 0xff;
    body[29] = if home.band_5g { 0 } else { 0x0f };
    let flags = (1u32 << 15) | (1 << 30) | if home.band_5g { 1 << 4 } else { 1 | 4 };
    body[32..36].copy_from_slice(&flags.to_le_bytes());
    body[36] = 1 << 2; // group frames
    body[40] = home.number;
    body[42..45].fill(0xff);
    // A legacy TX limit is not a prerequisite for passive reception.
    // RXON resets power state. Use the iwn5000_set_txpower global
    // ceiling for this receive-only profile, clamped by available
    // positive board limits. Do not reuse this as TX authorization.
    let mut half_dbm = 2 * 16;
    if home.max_dbm > 0 {
        half_dbm = half_dbm.min(home.max_dbm as u8 * 2);
    }
    if home.enhanced_half_dbm > 0 {
        half_dbm = half_dbm.min(home.enhanced_half_dbm);
    }
    Ok(ReceiverConfig {
        rxon: body,
        power: [half_dbm, 0x40, 0x7f, 0],
    })
}

// RXON can start delivering frames before the first scan. Drop those
// frames without pairing them with a later scan or accepting a stale ACK.
fn asynchronous(packet: &[u8]) -> bool {
    calibration::background(packet)
        || (packet.len() >= 8
            && packet[5] == 0
            && packet[7] & 0x80 != 0
            && (matches!(packet[4], PHY | MPDU) || peer::telemetry(&packet[4..])))
}

pub(super) fn configure(
    io: &mut impl calibration::Transport,
    batch: &mut rx::Batch,
    channels: &Channels,
    mac: [u8; 6],
    index: u8,
) -> Result<u8, Error> {
    let setup = receiver(channels, mac)?;
    program(
        io,
        batch,
        index,
        &[
            (ANTENNAS, &[7, 0, 0, 0]),
            (RXON, &setup.rxon),
            (POWER_LIMIT, &setup.power),
        ],
    )
}

fn program(
    io: &mut impl calibration::Transport,
    batch: &mut rx::Batch,
    index: u8,
    commands: &[(u8, &[u8])],
) -> Result<u8, Error> {
    program_observed(io, batch, index, commands, &mut [0; 4096], |_| {})
}

fn program_observed(
    io: &mut impl calibration::Transport,
    batch: &mut rx::Batch,
    mut index: u8,
    commands: &[(u8, &[u8])],
    packet: &mut [u8; 4096],
    mut observe: impl FnMut(&[u8]),
) -> Result<u8, Error> {
    for &(id, body) in commands {
        for n in 0..=16 {
            let Some(len) = batch.receive_packet(io, packet)? else {
                break;
            };
            observe(&packet[4..4 + len]);
            if n == 16 || !asynchronous(&packet[..4 + len]) {
                return Err(Error::ReceiverPending(packet[4]));
            }
        }
        calibration::submit(io, index, id, body)?;
        let mut ack = false;
        'poll: for _ in 0..2000 {
            check_status(io)?;
            for _ in 0..16 {
                let Some(len) = batch.receive_packet(io, packet)? else {
                    break;
                };
                // Command replies also end any pending PHY/MPDU pair.
                observe(&packet[4..4 + len]);
                if asynchronous(&packet[..4 + len]) {
                    continue;
                }
                if packet[4..8] != [id, 0, index, calibration::QUEUE as u8]
                    || !acknowledged(id, &packet[8..4 + len])
                {
                    return Err(Error::ReceiverSetup);
                }
                check_status(io)?;
                ack = true;
                break 'poll;
            }
            io.delay_us(100);
        }
        if !ack {
            return Err(Error::ReceiverSetup);
        }
        index += 1;
    }
    Ok(index)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Band {
    Ghz2,
    Ghz5,
}

impl Band {
    fn accepts(self, c: super::Channel) -> bool {
        !c.radar
            && match self {
                Self::Ghz2 => !c.band_5g && (1..=13).contains(&c.number),
                Self::Ghz5 => {
                    c.band_5g && matches!(c.number, 36 | 40 | 44 | 48 | 149 | 153 | 157 | 161 | 165)
                }
            }
    }
}

// One non-aggregated PHY notification describes only the immediately
// following MPDU. A retune, telemetry or malformed packet breaks the pair.
#[derive(Default)]
struct Dwell {
    pending: bool,
}

impl Dwell {
    fn receive(
        &mut self,
        packet: &[u8],
        channel: super::Channel,
        out: &mut Networks,
        target: Option<&mut Target>,
    ) -> bool {
        let pending = core::mem::take(&mut self.pending);
        match packet {
            [PHY, 0, _, queue, body @ ..] if queue & 0x80 != 0 => {
                self.pending = body.len() >= 60
                    && body[16] & 0x81 == u8::from(!channel.band_5g)
                    && body[18..20] == [channel.number, 0];
            }
            [MPDU, 0, _, queue, body @ ..] if queue & 0x80 != 0 && pending => {
                if let Some(ssid) = beacon(body) {
                    if let Some(target) = target {
                        target.observe(ssid, channel.number, body);
                    }
                    out.observe(ssid, channel.band_5g);
                }
                return true;
            }
            _ => {}
        }
        false
    }
}

struct KeyWatch {
    rx: data::Receiver,
    first: [u8; 153],
    len: usize,
}

impl KeyWatch {
    fn receive(&mut self, event: &[u8]) {
        if let Some((frame, false)) = self.rx.key(event)
            && self.len == 0
            && frame.len() <= self.first.len()
        {
            self.first[..frame.len()].copy_from_slice(frame);
            self.len = frame.len();
        }
    }
}

// Authentication is a separate, explicit lab operation. Before posting,
// require a new matching beacon on the selected channel and drain already
// completed RX pages. An old response must not satisfy the exchange.
fn authenticate(
    io: &mut impl calibration::Transport,
    batch: &mut rx::Batch,
    channel: super::Channel,
    local: [u8; 6],
    ap: [u8; 6],
    rate: rates::Rate,
    mut setup: ReceiverConfig,
    index: u8,
) -> Result<Authentication, Error> {
    let request = auth::request(local, ap).ok_or(Error::ReceiverConfig)?;
    let mut packet = [0; 4096];
    let mut fresh = false;
    let mut timing = None;
    let mut phy = false;
    let mut drained = false;
    let start = io.micros();
    'beacon: for _ in 0..3000 {
        check_status(io)?;
        for _ in 0..16 {
            let Some(len) = batch.receive_packet(io, &mut packet)? else {
                if fresh {
                    drained = true;
                    break 'beacon;
                }
                break;
            };
            if !asynchronous(&packet[..4 + len]) {
                return Err(Error::ReceiverPending(packet[4]));
            }
            let pending = core::mem::take(&mut phy);
            match &packet[4..4 + len] {
                [PHY, 0, _, _, body @ ..] => {
                    phy = body.len() >= 60
                        && body[16] & 0x81 == 1
                        && body[18..20] == [channel.number, 0]
                }
                [MPDU, 0, _, _, body @ ..] if pending => {
                    if let Some(name) = beacon(body)
                        && let Some(target) = io.target()
                        && target.confirms(name, channel.number, body)
                    {
                        timing = beacon_timing(body);
                        fresh = !target.wait_key || timing.is_some();
                    }
                }
                _ => {}
            }
        }
        if io.micros().wrapping_sub(start) >= 250_000 {
            break;
        }
        io.delay_us(100);
    }
    if !drained {
        return Ok(Authentication::NoFreshBeacon);
    }
    // Fail closed on unsupported RSN profiles before posting even the
    // Open System request. Use the exact confirmed beacon element for M3.
    let target = io.target().ok_or(Error::ReceiverConfig)?;
    let station = if let Some(material) = target.material.take() {
        let Some(element) = target
            .first
            .as_ref()
            .and_then(|b| b.rsn.as_ref())
            .and_then(|r| r.element)
        else {
            return Ok(Authentication::Restricted);
        };
        let Some(client) =
            deados_protection::wpa2::Client::from_material(local, ap, &element, material)
        else {
            return Ok(Authentication::Restricted);
        };
        Some(client.station())
    } else {
        None
    };
    let exchange = auth::Exchange::new(local, ap, channel.number);
    calibration::submit_management(io, rate.single_chain(), &request)?;
    let result = wait_peer(io, batch, &mut packet, exchange, false, None)?;
    let target = io.target().ok_or(Error::ReceiverConfig)?;
    if !target.associate || result != Authentication::Response(0) {
        return Ok(result);
    }
    target.authentication = result;
    let mut watch = target.wait_key.then(|| KeyWatch {
        rx: data::Receiver::new(local, ap, channel.number),
        first: [0; 153],
        len: 0,
    });
    let rates = target.first.as_ref().ok_or(Error::ReceiverConfig)?.rates;
    let (name, supported) = target.profile().ok_or(Error::ReceiverConfig)?;
    let mut frame = [0; 100];
    let request =
        auth::association(&mut frame, local, ap, name, supported).ok_or(Error::ReceiverConfig)?;
    let exchange = auth::Exchange::association(local, ap, channel.number, supported);

    // Do not attribute any already completed RX to the new transaction.
    for _ in 0..32 {
        check_status(io)?;
        let Some(len) = batch.receive_packet(io, &mut packet)? else {
            calibration::submit_management(io, rate.single_chain(), request)?;
            let result = wait_peer(io, batch, &mut packet, exchange, true, watch.as_mut())?;
            let (Authentication::Associated(aid), Some(mut watch)) = (result, watch) else {
                return Ok(result);
            };

            // Same channel and AP. A full RXON carries the AID and
            // preserves station state when the associated bit is set.
            // Keep hardware decryption off and restore the NVM bound.
            let timing = timing.ok_or(Error::ReceiverConfig)?;
            setup.rxon[28..30].copy_from_slice(&rates.ack_masks());
            setup.rxon[30..32].copy_from_slice(&aid.to_le_bytes());
            setup.rxon[36] |= (1 << 3) | (1 << 4) | (1 << 5);
            program_observed(
                io,
                batch,
                index,
                &[
                    (RXON_TIMING, &timing),
                    (RXON, &setup.rxon),
                    (POWER_LIMIT, &setup.power),
                ],
                &mut packet,
                |event| watch.receive(event),
            )?;
            if let Some(station) = station {
                io.target().ok_or(Error::ReceiverConfig)?.key_tx = true;
                let result = handshake::run(io, batch, &mut packet, &mut watch, station, aid);
                io.target().ok_or(Error::ReceiverConfig)?.key_tx = false;
                return result;
            }
            if watch.len != 0 {
                return Ok(Authentication::FirstKey(aid));
            }
            return wait_first_key(io, batch, &mut packet, &mut watch.rx, aid);
        };
        if !asynchronous(&packet[..4 + len]) {
            return Err(Error::ReceiverPending(packet[4]));
        }
    }
    Err(Error::ReceiverSetup)
}

fn wait_peer(
    io: &mut impl calibration::Transport,
    batch: &mut rx::Batch,
    packet: &mut [u8; 4096],
    mut exchange: auth::Exchange,
    assoc: bool,
    mut watch: Option<&mut KeyWatch>,
) -> Result<Authentication, Error> {
    use auth::Outcome;
    let start = io.micros();
    for _ in 0..5500 {
        check_status(io)?;
        for _ in 0..16 {
            let Some(len) = batch.receive_packet(io, packet)? else {
                break;
            };
            let event = &packet[4..4 + len];
            // The AP can start the handshake after its reply but before
            // firmware reports slot one. Both events are still required.
            if exchange.association_reply()
                && let Some(watch) = watch.as_mut()
            {
                watch.receive(event);
            }
            let result = match exchange.receive(event) {
                Outcome::Waiting => continue,
                Outcome::Accepted => Authentication::Response(0),
                Outcome::Associated(aid) => Authentication::Associated(aid),
                Outcome::Refused(code) if assoc => Authentication::AssocRefused(code),
                Outcome::TxFailed(code) if assoc => Authentication::AssocTxFailed(code),
                Outcome::Refused(code) => Authentication::Response(code),
                Outcome::TxFailed(code) => Authentication::TxFailed(code),
                Outcome::Invalid => return Err(Error::ReceiverSetup),
            };
            check_status(io)?;
            return Ok(result);
        }
        if io.micros().wrapping_sub(start) >= 500_000 {
            break;
        }
        io.delay_us(100);
    }
    check_status(io)?;
    Ok(match (assoc, exchange.sent) {
        (true, true) => Authentication::AssocNoReply,
        (true, false) => Authentication::AssocNoCompletion,
        (false, true) => Authentication::NoReply,
        (false, false) => Authentication::NoCompletion,
    })
}

// This is an observation only. Do not retain a nonce, export packet
// data or submit a third descriptor. A missing M1 is not an AP refusal.
fn wait_first_key(
    io: &mut impl calibration::Transport,
    batch: &mut rx::Batch,
    packet: &mut [u8; 4096],
    rx: &mut data::Receiver,
    aid: u16,
) -> Result<Authentication, Error> {
    let start = io.micros();
    for _ in 0..5500 {
        check_status(io)?;
        for _ in 0..16 {
            let Some(len) = batch.receive_packet(io, packet)? else {
                break;
            };
            if !asynchronous(&packet[..4 + len]) {
                return Err(Error::ReceiverPending(packet[4]));
            }
            if rx.first_key(&packet[4..4 + len]) {
                check_status(io)?;
                return Ok(Authentication::FirstKey(aid));
            }
        }
        if io.micros().wrapping_sub(start) >= 500_000 {
            check_status(io)?;
            return Ok(Authentication::NoFirstKey(aid));
        }
        io.delay_us(100);
    }
    Err(Error::ReceiverSetup)
}

/// Tune directly without firmware SCAN or probe requests. Additional
/// station, queue and client operations require explicit lab actions
/// after the full dwell plan. Publish results only after clean teardown.
pub(super) fn listen(
    io: &mut impl calibration::Transport,
    batch: &mut rx::Batch,
    channels: &Channels,
    mac: [u8; 6],
    mut index: u8,
    band: Band,
) -> Result<Networks, Error> {
    let plan = || channels.iter().filter(|c| band.accepts(*c));
    let expected = plan().count() as u8;
    if expected == 0 || expected > 13 {
        return Err(Error::ReceiverConfig);
    }
    let mut out = Networks::default();
    let mut packet = [0; 4096];
    io.diagnostics().scan = Trace {
        band: if band == Band::Ghz2 { 2 } else { 5 },
        expected,
        ..Default::default()
    };
    index = program(io, batch, index, &[(ANTENNAS, &[7, 0, 0, 0])])?;
    for channel in plan() {
        let trace = &mut io.diagnostics().scan;
        trace.index = index;
        trace.channel = channel.number;
        let mut setup = tune(channel, mac)?;
        setup.rxon[36] |= 1 << 6; // RXON_FILTER_BCON_AWARE, still unassociated
        index = program(
            io,
            batch,
            index,
            &[(RXON, &setup.rxon), (POWER_LIMIT, &setup.power)],
        )?;
        let mut dwell = Dwell::default();
        let start = io.micros();
        // Cover a typical 100 TU beacon interval, with margin. Bound both
        // elapsed time and work even on a busy channel or a stalled clock.
        const DWELL_US: u32 = 160_000;
        for _ in 0..2000 {
            check_status(io)?;
            for _ in 0..16 {
                let Some(len) = batch.receive_packet(io, &mut packet)? else {
                    break;
                };
                if !asynchronous(&packet[..4 + len]) {
                    return Err(Error::ReceiverPending(packet[4]));
                }
                if dwell.receive(&packet[4..4 + len], channel, &mut out, io.target()) {
                    io.diagnostics().scan.status += 1;
                }
            }
            if io.micros().wrapping_sub(start) >= DWELL_US {
                break;
            }
            io.delay_us(100);
        }
        if io.micros().wrapping_sub(start) < DWELL_US {
            return Err(Error::ScanTimeout(index - 1));
        }
        check_status(io)?;
        out.channels += 1;
        io.diagnostics().scan.results = out.channels;
    }
    // Only explicit station, link or client tests enter. Finish the
    // whole band before selecting a peer, including names past the cap.
    if let Some((number, bssid)) = io.target().and_then(|t| t.candidate()) {
        let home = plan()
            .find(|c| c.number == number)
            .ok_or(Error::ReceiverConfig)?;
        if bssid == mac {
            return Err(Error::ReceiverConfig);
        }
        let mut setup = tune(home, mac)?;
        setup.rxon[8..14].copy_from_slice(&bssid);
        let auth = io
            .target()
            .is_some_and(|t| t.authentication != Authentication::Disabled);
        if auth {
            let Some(limit) = channels.auth_limit(number).filter(|_| !home.band_5g) else {
                io.diagnostics().scan.complete = true;
                return Ok(out);
            };
            // Never reuse the receive-only power ceiling for a transmission.
            setup.power = [limit, 0x40, limit, 0];
        }
        let trace = &mut io.diagnostics().scan;
        trace.channel = number;
        trace.index = index;
        // An unassociated RXON invalidates prior power and station state.
        // Rebuild both on the selected channel. No traffic queue is active.
        index = program(
            io,
            batch,
            index,
            &[
                (RXON, &setup.rxon),
                (POWER_LIMIT, &setup.power),
                (ADD_STA, &station([0xff; 6], 15)),
                (ADD_STA, &station(bssid, 0)),
            ],
        )?;
        let target = io.target().ok_or(Error::ReceiverConfig)?;
        target.prepared = true;
        if target.link_requested() {
            let rate = target.rate().ok_or(Error::ReceiverConfig)?;
            let chain_a = target.material.is_some();
            index = program(
                io,
                batch,
                index,
                &[
                    (LINK_QUALITY, &rate.quality(15, chain_a)),
                    (LINK_QUALITY, &rate.quality(0, chain_a)),
                ],
            )?;
            calibration::management_queue(io)?;
            io.target().ok_or(Error::ReceiverConfig)?.queue_ready = true;
            if auth {
                let result = authenticate(io, batch, home, mac, bssid, rate, setup, index)?;
                io.target().ok_or(Error::ReceiverConfig)?.authentication = result;
            }
        }
    }
    io.diagnostics().scan.complete = true;
    Ok(out)
}

pub(super) fn discover(
    io: &mut impl calibration::Transport,
    batch: &mut rx::Batch,
    channels: &Channels,
    mac: [u8; 6],
    index: u8,
) -> Result<Networks, Error> {
    let mut index = configure(io, batch, channels, mac, index)?;
    let mut output = Networks::default();
    // Isolate the shortest passive command before publishing a full
    // channel list. Never revisit the first channel or retry a fault.
    for (band_5g, skip, limit) in [
        (false, 0, 1),
        (false, 1, MAX_CHANNELS),
        (true, 0, MAX_CHANNELS),
    ] {
        let request = Request::new(channels, band_5g, skip, limit);
        if request.count() == 0 {
            continue;
        }
        io.diagnostics().scan = Trace {
            index,
            band: if band_5g { 5 } else { 2 },
            expected: request.count(),
            ..Default::default()
        };
        let mut packet = [0u8; 4096];
        // Tolerate bounded asynchronous telemetry, never a reply queued
        // before publication. Require an empty observation before posting.
        for n in 0..=16 {
            let Some(len) = batch.receive_packet(io, &mut packet)? else {
                break;
            };
            if n == 16 || !asynchronous(&packet[..4 + len]) {
                io.diagnostics().scan.observe(&packet[4..4 + len]);
                return Err(Error::ScanReply(index));
            }
        }
        calibration::before_scan(io)?;
        calibration::submit(io, index, SCAN, request.payload())?;
        let start = io.micros();
        let diag = io.diagnostics();
        diag.scan.submitted = true;
        diag.transport.posted_us = start;
        diag.transport.command_bytes = (request.payload().len() + 4) as u32;
        diag.transport.completed_channels = u32::from(output.channels);
        let mut state = Progress::default();
        // One 120 TU dwell per channel, tuning margin and a fixed startup
        // allowance. Bound work even if notifications arrive continuously.
        let mut completed = false;
        for _ in 0..(10000 + u32::from(request.count()) * 1600) {
            // While firmware owns the command, only poll always-accessible
            // status and the coherent RX ring. In particular do not select
            // Q4 through PRPH or sample the flow handler during tuning.
            check_status(io)?;
            for _ in 0..16 {
                let Some(len) = batch.receive_packet(io, &mut packet)? else {
                    break;
                };
                let control = &packet[4..4 + len];
                let trace = &mut io.diagnostics().scan;
                trace.observe(control);
                let done = state.accept(&request, index, control, &mut output)?;
                trace.ack = state.ack;
                trace.started = state.started;
                trace.results = state.results;
                trace.complete = done;
                if done {
                    completed = true;
                    break;
                }
            }
            if completed {
                break;
            }
            io.delay_us(100);
        }
        // Take one diagnostic sample after completion or the bounded
        // reply deadline. An interrupt takes priority over that read.
        calibration::sample_scan(io, start)?;
        if !completed {
            return Err(Error::ScanTimeout(index));
        }
        check_status(io)?;
        index += 1;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Channels {
        let mut flags = [0; 64];
        flags[4] = 9;
        flags[5] = 1;
        flags[0x21 + 8] = 0x31;
        Channels::new(flags)
    }

    #[test]
    fn timing_requires_one_complete_tim_and_uses_the_next_beacon_boundary() {
        let mut mpdu = [0; 52];
        mpdu[0] = 42;
        mpdu[28..36].copy_from_slice(&204800u64.to_le_bytes());
        mpdu[36] = 100;
        mpdu[40..46].copy_from_slice(&[5, 4, 0, 3, 0, 0]);
        let timing = beacon_timing(&mpdu).unwrap();
        assert_eq!(timing[12..16], 102400u32.to_le_bytes());
        assert_eq!(timing[18], 3);
        for end in 0..46 {
            assert_eq!(beacon_timing(&mpdu[..end]), None);
        }
        for (byte, value) in [(0, 41), (36, 0), (36, 245), (41, 3), (42, 3), (43, 0)] {
            let mut bad = mpdu;
            bad[byte] = value;
            assert_eq!(beacon_timing(&bad), None);
        }
        mpdu[0] = 48;
        mpdu.copy_within(40..46, 46);
        assert_eq!(beacon_timing(&mpdu), None);
    }

    #[test]
    fn receiver_needs_unicast_address_and_non_radar_home_channel() {
        let mac = [2, 1, 2, 3, 4, 5];
        for invalid in [[0; 6], [1, 1, 2, 3, 4, 5]] {
            assert!(matches!(
                receiver(&plan(), invalid),
                Err(Error::ReceiverConfig)
            ));
        }
        let mut channels = Channels::new([0; 64]);
        assert!(matches!(
            receiver(&channels, mac),
            Err(Error::ReceiverConfig)
        ));
        channels.legacy[4] = 0x1011;
        assert!(matches!(
            receiver(&channels, mac),
            Err(Error::ReceiverConfig)
        ));
        channels.legacy[0x21 + 1] = 0x0f01;
        let setup = receiver(&channels, mac).unwrap();
        assert_eq!(setup.power, [30, 64, 127, 0]);
        let body = setup.rxon;
        assert_eq!(body[29], 0);
        assert_eq!(body[32..36], [0x10, 0x80, 0, 0x40]);
        assert_eq!(body[40..42], [36, 0]);
        assert_eq!(body[42..], [255, 255, 255, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn passive_home_needs_no_positive_legacy_limit_and_never_wraps() {
        let mac = [2, 1, 2, 3, 4, 5];
        let mut channels = Channels::new([0; 64]);
        for (limit, expected) in [
            (0, 32),
            (1, 2),
            (12, 24),
            (16, 32),
            (20, 32),
            (127, 32),
            (128, 32),
            (255, 32),
        ] {
            channels.legacy[5] = (limit << 8) | 1;
            let setup = receiver(&channels, mac).unwrap();
            assert_eq!(setup.rxon[40], 2);
            assert_eq!(setup.power, [expected, 64, 127, 0]);
        }
        channels.enhanced[5] = 27;
        assert_eq!(receiver(&channels, mac).unwrap().power[0], 27);
        channels.legacy[5] = 0x0901;
        assert_eq!(receiver(&channels, mac).unwrap().power[0], 18);
    }

    #[test]
    fn trace_keeps_control_status_only() {
        let mut t = Trace::default();
        t.observe(&[SCAN, 0, 3, 4, 2, 0, 0, 0]);
        t.observe(&[MPDU, 0, 3, 128, 1, 2, 3, 4]);
        assert_eq!((t.last, t.length, t.status), (SCAN, 8, 2));
        t.observe(&[START, 0, 3, 128, 1, 2, 3, 4]);
        assert_eq!((t.last, t.length, t.status), (START, 8, 0));
        assert!(!t.ack && !t.started);
    }

    #[test]
    fn first_pass_is_one_valid_channel_and_remainder_is_disjoint() {
        let mut flags = [0; 64];
        flags[5..17].fill(1);
        let channels = Channels::new(flags);
        let first = Request::new(&channels, false, 0, 1);
        let rest = Request::new(&channels, false, 1, MAX_CHANNELS);
        assert_eq!(
            (first.payload().len(), first.count(), first.channel(0)),
            (776, 1, Some(2))
        );
        assert_eq!(rest.count(), 11);
        for i in 0..11 {
            assert_eq!(rest.channel(i), Some(3 + i));
        }
        assert_eq!(Request::new(&channels, true, 0, MAX_CHANNELS).count(), 0);
    }

    #[test]
    fn passive_bands_have_no_probe_frame_or_directed_names() {
        for (high, numbers) in [(false, &[1, 2][..]), (true, &[52][..])] {
            let req = Request::new(&plan(), high, 0, MAX_CHANNELS);
            let p = req.payload();
            assert_eq!(u16::from_le_bytes([p[0], p[1]]) as usize, p.len());
            assert_eq!(p.len(), 764 + numbers.len() * 12);
            assert_eq!(p[3] as usize, numbers.len());
            assert_eq!(p[8..10], [255, 255]);
            assert_eq!(p[20], if high { 0 } else { 5 });
            assert!(p[28..764].iter().all(|&b| b == 0));
            for (record, &number) in p[764..].chunks_exact(12).zip(numbers) {
                assert_eq!(record, [0, 0, 0, 0, number, 0, 0, 0, 10, 0, 120, 0]);
            }
        }
        let max = Request::new(&Channels::new([1; 64]), true, 0, MAX_CHANNELS);
        assert_eq!(max.count(), 42);
        assert_eq!(max.payload().len(), 1268);
    }

    #[test]
    fn malformed_or_hidden_names_do_not_escape_the_ie_parser() {
        assert_eq!(
            visible_ssid(&[1, 1, 1, 0, 3, 255, 0, 10, 3, 1, 11]),
            Some(&[255, 0, 10][..])
        );
        for bad in [
            &[][..],
            &[0, 0],
            &[0, 2, 0, 0],
            &[0, 1],
            &[0, 1, 1, 3],
            &[0, 1, 2, 0, 1, 1],
            &[0, 1, 1, 1, 2, 0],
            &[1, 0],
        ] {
            assert_eq!(visible_ssid(bad), None);
        }
        let mut long = [1; 35];
        long[..2].copy_from_slice(&[0, 33]);
        assert_eq!(visible_ssid(&long), None);
        long[1] = 32;
        assert_eq!(visible_ssid(&long[..34]).unwrap().len(), 32);
        let mut out = Networks::default();
        for n in 1..=13 {
            out.observe(&[n], false);
        }
        out.observe(&[1], true);
        assert_eq!(
            (out.count, out.truncated, out.entries[0].bands),
            (12, true, 3)
        );
    }

    #[test]
    fn only_a_matching_phy_and_valid_broadcast_beacon_publish_a_name() {
        let req = Request::new(&plan(), false, 0, MAX_CHANNELS);
        let mut state = Progress {
            started: true,
            ..Progress::default()
        };
        let mut out = Networks::default();
        let mut phy = [0; 64];
        phy[..4].copy_from_slice(&[PHY, 0, 0, 128]);
        phy[20] = 1;
        phy[22] = 1;
        let mut packet = [0; 54];
        packet[..8].copy_from_slice(&[MPDU, 0, 0, 128, 42, 0, 0, 0]);
        packet[8] = 0x80;
        packet[12..18].fill(0xff);
        packet[44..50].copy_from_slice(&[0, 4, 84, 101, 115, 116]);
        packet[50] = 3;
        let channel = plan().iter().next().unwrap();
        let mut heard = Networks::default();
        let mut dwell = Dwell::default();
        assert!(!dwell.receive(&phy, channel, &mut heard, None));
        dwell.receive(&[0x62, 0, 0, 128], channel, &mut heard, None);
        assert!(!dwell.receive(&packet, channel, &mut heard, None));
        for (offset, bad) in [(3, 0), (20, 0), (20, 0x81), (22, 2), (23, 1)] {
            let mut stale = phy;
            stale[offset] = bad;
            dwell.receive(&stale, channel, &mut heard, None);
            assert!(!dwell.receive(&packet, channel, &mut heard, None));
        }
        assert_eq!(heard.count, 0);
        dwell.receive(&phy, channel, &mut heard, None);
        assert!(dwell.receive(&packet, channel, &mut heard, None));
        assert!(!dwell.receive(&packet, channel, &mut heard, None));
        assert_eq!(&heard.entries[0].ssid[..4], b"Test");
        let mut consume = |p: &[u8]| state.accept(&req, 2, p, &mut out).unwrap();
        consume(&packet);
        phy[22] = 2;
        consume(&phy);
        consume(&packet);
        phy[22] = 1;
        for (offset, bad) in [
            (4, 55),
            (8, 8),
            (9, 64),
            (12, 0),
            (45, 32),
            (50, 1),
            (50, 2),
        ] {
            let mut changed = packet;
            changed[offset] = bad;
            consume(&phy);
            consume(&changed);
            consume(&packet); // stale metadata cannot be reused
        }
        assert_eq!(out.count, 0);
        state.accept(&req, 2, &phy, &mut out).unwrap();
        state.accept(&req, 2, &packet, &mut out).unwrap();
        assert_eq!(out.count, 1);
        assert_eq!(&out.entries[0].ssid[..4], b"Test");
    }

    #[test]
    fn completion_requires_a_matching_reply_and_every_channel_in_order() {
        let req = Request::new(&plan(), true, 0, MAX_CHANNELS);
        let ack = [SCAN, 0, 2, 4, 1, 0, 0, 0];
        let mut start = [0; 24];
        start[0] = START;
        start[3] = 128;
        start[16] = 52;
        start[20] = 1;
        let mut result = [0; 20];
        result[..5].copy_from_slice(&[RESULT, 0, 0, 128, 52]);
        let mut end = [0; 16];
        end[..8].copy_from_slice(&[COMPLETE, 0, 0, 128, 1, 1, 0, 52]);
        for (step, offset) in [
            (0, 2),
            (0, 3),
            (0, 4),
            (1, 16),
            (1, 17),
            (2, 4),
            (2, 5),
            (3, 4),
            (3, 5),
            (3, 7),
            (4, 0),
        ] {
            let mut state = Progress::default();
            let mut out = Networks::default();
            let mut completed = false;
            for (i, p) in [&ack[..], &start, &result, &end].into_iter().enumerate() {
                let mut copy = [0; 24];
                copy[..p.len()].copy_from_slice(p);
                if i == step {
                    copy[offset] = copy[offset].wrapping_add(1);
                }
                match state.accept(&req, 2, &copy[..p.len()], &mut out) {
                    Ok(done) => completed = done,
                    Err(Error::ScanReply(2)) => break,
                    other => panic!("unexpected {other:?}"),
                }
            }
            assert_eq!(completed, step == 4);
            assert_eq!(out.channels, u8::from(completed));
        }
    }
}
