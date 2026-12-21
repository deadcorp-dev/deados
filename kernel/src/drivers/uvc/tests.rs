use super::*;
extern crate std;
use std::vec::Vec;

#[test]
fn captured_configuration_requires_the_exact_mode_and_iso_endpoint() {
    let mut config: Vec<u8> = include_str!("chicony.hex")
        .lines()
        .flat_map(|s| {
            (0..s.len())
                .step_by(2)
                .map(move |i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        })
        .collect();
    assert!(supported(&config));
    for n in 0..config.len() {
        assert!(!supported(&config[..n]));
    }
    let mode = config.windows(4).position(|d| d == b"YUY2").unwrap();
    let mut at = 0;
    while at < config.len() {
        let n = config[at];
        config[at] = 0;
        assert!(!supported(&config));
        config[at] = n;
        at += usize::from(n);
    }
    for i in [mode, config.len() - 1, config.len() - 3, config.len() - 5] {
        config[i] ^= 1;
        assert!(!supported(&config));
        config[i] ^= 1;
    }
}

#[test]
fn probe_bounds_and_isochronous_pages() {
    let mut p = probe();
    p[18..22].copy_from_slice(&(BYTES as u32).to_le_bytes());
    assert_eq!(Endpoint::negotiated(&p), None);
    p[22..].copy_from_slice(&256u32.to_le_bytes());
    assert_eq!(Endpoint::negotiated(&p), None);
    for (n, alt) in [(800u32, 3), (801, 4), (1601, 5), (3072, 6)] {
        p[22..].copy_from_slice(&n.to_le_bytes());
        let ep = Endpoint::negotiated(&p).unwrap();
        assert_eq!(ep.alternate, alt);
        let itd = ep.itd(7, 0x10000);
        assert_eq!(itd[9], 0x10107);
        assert_eq!(itd[10], 0x11800 | ep.packet);
        assert_eq!(itd[11], 0x12000 | ep.mult);
        for (i, w) in itd[1..9].iter().enumerate() {
            let bytes = ep.packet * ep.mult;
            assert_eq!(w >> 28, 8);
            assert_eq!((w >> 16) & 4095, bytes);
            assert_eq!(w & 0x7fff, i as u32 * bytes);
            assert!((w & 0x7fff) + bytes <= 24576);
        }
    }
    p[22..].copy_from_slice(&3073u32.to_le_bytes());
    assert_eq!(Endpoint::negotiated(&p), None);
    p[22..].copy_from_slice(&800u32.to_le_bytes());
    for i in [2, 3, 4, 18] {
        p[i] ^= 1;
        assert_eq!(Endpoint::negotiated(&p), None);
        p[i] ^= 1;
    }
}

#[test]
fn malformed_frames_cannot_publish_or_mix_with_the_next_frame() {
    let mut frame = Frame::default();
    let mut dst = std::vec![0;BYTES];
    let mut packet = std::vec![9;770];
    packet[..2].copy_from_slice(&[2, 0x80]);
    for bad in [
        &[1, 0x80][..],
        &[2, 0x84],
        &[2, 0x88],
        &[2, 0xc0],
        &[2, 0x82, 1],
        &[2],
    ] {
        assert!(!frame.packet(&[2, 0x81, 1], &mut dst));
        assert!(!frame.packet(&[2, 0x80, 2], &mut dst));
        assert!(!frame.packet(bad, &mut dst));
        for _ in 0..200 {
            assert!(!frame.packet(&packet, &mut dst));
        }
        assert!(!frame.packet(&[2, 0x82], &mut dst));
    }
    packet[1] = 0x81;
    for _ in 0..200 {
        assert!(!frame.packet(&packet, &mut dst));
    }
    assert!(frame.packet(&[2, 0x83], &mut dst));
    assert!(dst.iter().all(|&b| b == 9));
    assert!(!frame.packet(&[2, 0x83], &mut dst));
    packet[1] = 0x80;
    for _ in 0..201 {
        assert!(!frame.packet(&packet, &mut dst));
    }
    assert!(!frame.packet(&[2, 0x82], &mut dst));
}
