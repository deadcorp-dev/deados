//! USB CDC ECM 1.2, sections 3-6. High-speed, dedicated two-interface
//! functions with an interrupt status endpoint and one active data setting.
use super::xhci_protocol::{InterruptEndpoint, config_size};
use crate::net::FRAME_BYTES;

#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub config: u8,
    pub control: u8,
    pub data: u8,
    pub alternate: u8,
    pub mac_index: u8,
    pub notify: InterruptEndpoint,
    pub input_dci: u8,
    pub output_dci: u8,
}

fn descriptor<'a>(bytes: &mut &'a [u8], kind: u8, size: usize) -> Option<&'a [u8]> {
    let (d, rest) = bytes.split_at_checked(size)?;
    *bytes = rest;
    (d[..2] == [size as u8, kind]).then_some(d)
}

impl Plan {
    pub fn parse(mut bytes: &[u8]) -> Option<Self> {
        if config_size(bytes).ok()? != bytes.len() || bytes[4] != 2 {
            return None;
        }
        let config = descriptor(&mut bytes, 2, 9)?[5];
        let comm = descriptor(&mut bytes, 4, 9)?;
        let control = comm[2];
        if comm[3..8] != [0, 1, 2, 6, 0] || descriptor(&mut bytes, 0x24, 5)?[2] != 0 {
            return None;
        }
        let union = descriptor(&mut bytes, 0x24, 5)?;
        let data = union[4];
        let eth = descriptor(&mut bytes, 0x24, 13)?;
        if union[2..4] != [6, control]
            || data == control
            || eth[2] != 15
            || eth[3] == 0
            || usize::from(u16::from_le_bytes([eth[8], eth[9]])) != FRAME_BYTES
        {
            return None;
        }
        let ep = descriptor(&mut bytes, 5, 7)?;
        let notify = InterruptEndpoint {
            address: ep[2],
            packet: u16::from_le_bytes([ep[4], ep[5]]),
            interval: ep[6],
        };
        if !matches!(ep[2], 0x81..=0x8f) || ep[3] != 3 || !(8..=64).contains(&notify.packet) {
            return None;
        }
        notify.interval_exponent(3)?;
        let idle = descriptor(&mut bytes, 4, 9)?;
        let active = descriptor(&mut bytes, 4, 9)?;
        let alternate = active[3];
        if idle[2..8] != [data, 0, 0, 10, 0, 0]
            || alternate == 0
            || active[2..8] != [data, alternate, 2, 10, 0, 0]
        {
            return None;
        }
        let mut input = None;
        let mut output = None;
        for _ in 0..2 {
            let ep = descriptor(&mut bytes, 5, 7)?;
            if ep[3..6] != [2, 0, 2] || ep[2] == notify.address {
                return None;
            }
            match ep[2] {
                addr @ 0x81..=0x8f => input = Some(((addr & 15) << 1) | 1),
                addr @ 1..=15 => output = Some(addr << 1),
                _ => return None,
            }
        }
        if !bytes.is_empty() {
            return None;
        }
        Some(Self {
            config,
            control,
            data,
            alternate,
            mac_index: eth[3],
            notify,
            input_dci: input?,
            output_dci: output?,
        })
    }
}

pub fn mac(bytes: &[u8]) -> Option<[u8; 6]> {
    if bytes.len() != 26 || bytes[..2] != [26, 3] {
        return None;
    }
    let mut mac = [0; 6];
    for (out, pair) in mac.iter_mut().zip(bytes[2..].chunks_exact(4)) {
        if pair[1] | pair[3] != 0 {
            return None;
        }
        let digit = |b| char::from(b).to_digit(16).map(|d| d as u8);
        *out = digit(pair[0])? << 4 | digit(pair[2])?;
    }
    (mac[0] & 1 == 0 && mac != [0; 6]).then_some(mac)
}

pub fn carrier(control: u8, report: &[u8]) -> Option<bool> {
    match report {
        [0xa1, 0, up @ 0..=1, 0, index, 0, 0, 0] if *index == control => Some(*up == 1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // AX88179A 0b95:1790 bcdDevice 0200, configuration descriptor index 2.
    const ECM: [u8; 80] = [
        9, 2, 80, 0, 2, 3, 0, 160, 50, 9, 4, 0, 0, 1, 2, 6, 0, 0, 5, 36, 0, 16, 1, 5, 36, 6, 0, 1,
        13, 36, 15, 5, 0, 0, 0, 0, 234, 5, 0, 0, 0, 7, 5, 129, 3, 16, 0, 11, 9, 4, 1, 0, 0, 10, 0,
        0, 0, 9, 4, 1, 1, 2, 10, 0, 0, 0, 7, 5, 130, 2, 0, 2, 0, 7, 5, 3, 2, 0, 2, 0,
    ];

    #[test]
    fn ax88179a_checks_union_alternate_and_endpoint_ownership() {
        let p = Plan::parse(&ECM).unwrap();
        assert_eq!(
            (p.config, p.mac_index, p.control, p.data, p.alternate),
            (3, 5, 0, 1, 1)
        );
        assert_eq!((p.input_dci, p.output_dci, p.notify.address), (5, 6, 129));
        for n in 0..ECM.len() {
            assert!(Plan::parse(&ECM[..n]).is_none());
        }
        for (i, v) in [
            (15, 13),
            (26, 1),
            (27, 2),
            (31, 0),
            (36, 0),
            (45, 65),
            (47, 0),
            (52, 1),
            (60, 0),
            (68, 129),
            (71, 1),
            (75, 131),
        ] {
            let mut bad = ECM;
            bad[i] = v;
            assert!(Plan::parse(&bad).is_none(), "offset {i}");
        }
    }

    #[test]
    fn validate_address_and_network_connection() {
        let mut b = [0; 26];
        b[..2].copy_from_slice(&[26, 3]);
        for (at, digit) in b[2..].iter_mut().step_by(2).zip(b"0254aBCdEF01") {
            *at = *digit;
        }
        assert_eq!(mac(&b), Some([2, 84, 171, 205, 239, 1]));
        for (i, v) in [(3, 1), (4, b'3'), (6, b'G'), (0, 25)] {
            let mut bad = b;
            bad[i] = v;
            assert_eq!(mac(&bad), None);
        }
        for (code, value, index, expected) in [
            (0, 1, 0, Some(true)),
            (0, 0, 0, Some(false)),
            (0, 2, 0, None),
            (0, 1, 1, None),
            (42, 0, 0, None),
        ] {
            assert_eq!(carrier(0, &[161, code, value, 0, index, 0, 0, 0]), expected);
        }
    }
}
