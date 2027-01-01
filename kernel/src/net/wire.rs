//! Big-endian wire formats, checked lengths and Internet checksums.
use super::{ALL, BROADCAST, Config, FRAME_BYTES, Ip, Mac, ZERO};

pub(super) fn be16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}
fn sum(bytes: &[u8]) -> u32 {
    let mut words = bytes.chunks_exact(2);
    let mut result = words
        .by_ref()
        .map(|w| u32::from(u16::from_be_bytes([w[0], w[1]])))
        .sum::<u32>();
    if let Some(&last) = words.remainder().first() {
        result += u32::from(last) << 8;
    }
    result
}
fn finish(mut sum: u32) -> u16 {
    while sum >> 16 != 0 {
        sum = (sum & 65535) + (sum >> 16);
    }
    !(sum as u16)
}
pub(super) fn checksum(bytes: &[u8]) -> u16 {
    finish(sum(bytes))
}

pub(super) fn transport_checksum(src: Ip, dst: Ip, protocol: u8, data: &[u8]) -> u16 {
    finish(sum(&src) + sum(&dst) + u32::from(protocol) + data.len() as u32 + sum(data))
}

fn ethernet(out: &mut [u8; FRAME_BYTES], mac: Mac, dst: Mac, protocol: u16) {
    out[..6].copy_from_slice(&dst);
    out[6..12].copy_from_slice(&mac);
    out[12..14].copy_from_slice(&protocol.to_be_bytes());
}
pub(super) fn arp(
    out: &mut [u8; FRAME_BYTES],
    mac: Mac,
    dst: Mac,
    source: Ip,
    target_mac: Mac,
    target: Ip,
    op: u16,
) -> usize {
    ethernet(out, mac, dst, 0x0806);
    let p = &mut out[14..42];
    p[..6].copy_from_slice(&[0, 1, 8, 0, 6, 4]);
    p[6..8].copy_from_slice(&op.to_be_bytes());
    p[8..14].copy_from_slice(&mac);
    p[14..18].copy_from_slice(&source);
    p[18..24].copy_from_slice(&target_mac);
    p[24..28].copy_from_slice(&target);
    42
}
pub(super) fn ipv4(
    out: &mut [u8; FRAME_BYTES],
    mac: Mac,
    dst_mac: Mac,
    src: Ip,
    dst: Ip,
    protocol: u8,
    payload: &[u8],
) -> usize {
    out[34..34 + payload.len()].copy_from_slice(payload);
    ipv4_header(out, mac, dst_mac, src, dst, protocol, payload.len())
}
/// Complete a frame whose payload is already in place.
pub(super) fn ipv4_header(
    out: &mut [u8; FRAME_BYTES],
    mac: Mac,
    dst_mac: Mac,
    src: Ip,
    dst: Ip,
    protocol: u8,
    length: usize,
) -> usize {
    let total = 20 + length;
    assert!(14 + total <= FRAME_BYTES);
    ethernet(out, mac, dst_mac, 0x0800);
    let p = &mut out[14..34];
    p.fill(0);
    p[0] = 0x45;
    p[2..4].copy_from_slice(&(total as u16).to_be_bytes());
    p[6] = 0x40; // Don't fragment; this profile never sends a fragmented datagram.
    p[8] = 64;
    p[9] = protocol;
    p[12..16].copy_from_slice(&src);
    p[16..20].copy_from_slice(&dst);
    let check = checksum(p);
    p[10..12].copy_from_slice(&check.to_be_bytes());
    14 + total
}
pub(super) struct Ipv4<'a> {
    pub src: Ip,
    pub dst: Ip,
    pub protocol: u8,
    pub payload: &'a [u8],
}
impl<'a> Ipv4<'a> {
    pub fn parse(p: &'a [u8]) -> Option<Self> {
        let header = p.get(..20)?;
        if header[0] != 0x45
            || header[8] == 0
            || checksum(header) != 0
            || be16(header, 6)? & 0xbfff != 0
        {
            return None;
        }
        let total = usize::from(be16(header, 2)?);
        Some(Self {
            src: header[12..16].try_into().ok()?,
            dst: header[16..20].try_into().ok()?,
            protocol: header[9],
            payload: p.get(20..total)?,
        })
    }
    pub fn dhcp_payload(&self) -> Option<&'a [u8]> {
        let p = self.payload;
        if be16(p, 0)? != 67 || be16(p, 2)? != 68 || usize::from(be16(p, 4)?) != p.len() {
            return None;
        }
        if be16(p, 6)? != 0 {
            let pseudo = sum(&self.src) + sum(&self.dst) + 17 + p.len() as u32;
            if finish(pseudo + sum(p)) != 0 {
                return None;
            }
        }
        p.get(8..)
    }
}

pub(super) fn dhcp(
    out: &mut [u8; FRAME_BYTES],
    mac: Mac,
    xid: u32,
    kind: u8,
    address: Ip,
    wanted: Option<Config>,
) -> usize {
    // BOOTP minimum 300 bytes, with bounded RFC 2132 options and zero pad.
    let mut udp = [0u8; 8 + 300];
    udp[..2].copy_from_slice(&68u16.to_be_bytes());
    udp[2..4].copy_from_slice(&67u16.to_be_bytes());
    let length = udp.len() as u16;
    udp[4..6].copy_from_slice(&length.to_be_bytes());
    let p = &mut udp[8..];
    p[..3].copy_from_slice(&[1, 1, 6]);
    p[4..8].copy_from_slice(&xid.to_be_bytes());
    if address == ZERO {
        p[10] = 0x80;
    }
    p[12..16].copy_from_slice(&address);
    p[28..34].copy_from_slice(&mac);
    p[236..240].copy_from_slice(&[99, 130, 83, 99]);
    let mut at = 240;
    fn option(p: &mut [u8], at: &mut usize, tag: u8, value: &[u8]) {
        p[*at] = tag;
        p[*at + 1] = value.len() as u8;
        p[*at + 2..*at + 2 + value.len()].copy_from_slice(value);
        *at += 2 + value.len();
    }
    option(p, &mut at, 53, &[kind]);
    let mut client = [1; 7];
    client[1..].copy_from_slice(&mac);
    option(p, &mut at, 61, &client);
    if let Some(c) = wanted {
        option(p, &mut at, 50, &c.address);
        option(p, &mut at, 54, &c.server);
    }
    if kind != 4 {
        option(p, &mut at, 55, &[1, 3, 6, 51]);
    }
    p[at] = 255;
    // A zero UDP checksum is permitted on IPv4 and accepted by DHCP peers.
    ipv4(out, mac, BROADCAST, address, ALL, 17, &udp)
}

pub(super) fn parse_dhcp(p: &[u8], mac: Mac, xid: u32) -> Option<(u8, Config)> {
    if p.len() < 240
        || p[..3] != [2, 1, 6]
        || p[4..8] != xid.to_be_bytes()
        || p[28..34] != mac
        || p[236..240] != [99, 130, 83, 99]
    {
        return None;
    }
    let mut c = Config {
        address: p[16..20].try_into().ok()?,
        ..Config::default()
    };
    let mut kind = 0;
    let mut seen = 0u8;
    let mut rest = &p[240..];
    while let Some((&tag, tail)) = rest.split_first() {
        rest = tail;
        if tag == 0 {
            continue;
        }
        if tag == 255 {
            return (kind != 0).then_some((kind, c));
        }
        let (&length, tail) = rest.split_first()?;
        let n = usize::from(length);
        let v = tail.get(..n)?;
        rest = &tail[n..];
        let bit = match tag {
            53 if n == 1 => {
                kind = v[0];
                1
            }
            54 if n == 4 => {
                c.server = v.try_into().ok()?;
                2
            }
            1 if n == 4 => {
                c.mask = v.try_into().ok()?;
                4
            }
            3 if n >= 4 && n % 4 == 0 => {
                c.router = v[..4].try_into().ok()?;
                8
            }
            6 if n >= 4 && n % 4 == 0 => {
                c.dns = v[..4].try_into().ok()?;
                16
            }
            51 if n == 4 => {
                c.lease_seconds = u32::from_be_bytes(v.try_into().ok()?);
                32
            }
            53 | 54 | 1 | 3 | 6 | 51 => return None,
            _ => 0,
        };
        if seen & bit != 0 {
            return None;
        }
        seen |= bit;
    }
    None // No option terminator.
}
