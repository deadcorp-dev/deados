//! Two protocol owners exchange data over a simulated link that delays,
//! drops, reorders and repeats frames, and single cases of the send side.
extern crate std;
use super::*;
use crate::net::tests::lend;
use std::vec::Vec;

const MASK: Ip = [255, 255, 255, 0];
const PORTS: [u16; 2] = [50_001, 50_002];
// The second one wraps early in a transfer.
const STARTS: [u32; 2] = [1_000_000, u32::MAX - 100_000];

fn mac(host: usize) -> Mac {
    [2, 0, 0, 0, 1, host as u8 + 1]
}
fn address(host: usize) -> Ip {
    [10, 9, 0, host as u8 + 1]
}
fn byte(host: usize, at: usize) -> u8 {
    (at.wrapping_mul(31) ^ at >> 8 ^ at >> 16 ^ host) as u8
}

#[derive(Clone, Copy)]
struct Link {
    delay: u64,
    // Frames in a thousand.
    lost: u32,
    late: u32,
    repeated: u32,
    // Larger IP packets do not pass after the time `narrow`. The sender
    // hears of it if `reports`.
    mtu: usize,
    narrow: u64,
    reports: bool,
}
const CLEAN: Link = Link {
    delay: 10,
    lost: 0,
    late: 0,
    repeated: 0,
    mtu: 1500,
    narrow: 0,
    reports: false,
};

struct Pair {
    clients: [Client; 2],
    link: Link,
    frames: Vec<(u64, usize, Vec<u8>)>,
    now: u64,
    random: u32,
    // The right window edge that each host has offered so far.
    edges: [Option<u32>; 2],
    data_frames: usize,
    // Each host's program sleeps until its stream reports a change.
    awake: [bool; 2],
}

fn tcp(frame: &[u8]) -> Option<&[u8]> {
    (frame[12..14] == [8, 0] && frame[23] == 6).then_some(&frame[34..])
}

impl Pair {
    fn new(link: Link) -> Self {
        let clients = [0, 1].map(|host| {
            let mut client = Client::new(mac(host), 7);
            lend(&mut client);
            client.set_link(0, true);
            let config = Config {
                address: address(host),
                mask: MASK,
                router: [0; 4],
                dns: [0; 4],
                server: address(host),
                lease_seconds: 86_400,
            };
            client.bind(0, config, 0);
            let peer = 1 - host;
            client
                .connect_from(
                    0, 1, 1, address(peer), PORTS[peer], STARTS[host],
                    Some(PORTS[host]), |_| true,
                )
                .unwrap();
            client
        });
        Self {
            clients,
            link,
            frames: Vec::new(),
            now: 0,
            random: 1,
            edges: [None; 2],
            data_frames: 0,
            awake: [true; 2],
        }
    }

    fn chance(&mut self, per_thousand: u32) -> bool {
        self.random = self.random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.random >> 8) % 1000 < per_thousand
    }

    fn put(&mut self, host: usize, frame: &[u8]) {
        let mut frame = frame.to_vec();
        if let Some(p) = tcp(&frame) {
            let p = p.to_vec();
            assert_eq!(transport_checksum(address(host), address(1 - host), 6, &p), 0);
            let window: u32 = be16(&p, 14).unwrap().into();
            if p[13] & SYN != 0 {
                // Neither end listens. Turn each SYN into the answer that
                // the other one expects.
                let ack = STARTS[1 - host].wrapping_add(1);
                frame[42..46].copy_from_slice(&ack.to_be_bytes());
                frame[47] |= ACK;
                frame[50..52].fill(0);
                let sum = transport_checksum(address(host), address(1 - host), 6, &frame[34..]);
                frame[50..52].copy_from_slice(&sum.to_be_bytes());
                self.edges[host] = Some(ack.wrapping_add(window));
            } else {
                let ack = number(&p[8..]);
                let edge = ack.wrapping_add(window);
                let old = self.edges[host].replace(edge).unwrap();
                assert!(!after(old, edge), "the window moved back");
                let end = number(&p[4..]).wrapping_add(p.len() as u32 - 20);
                let limit = self.edges[1 - host].unwrap();
                let probe = p.len() == 21;
                assert!(!after(end, limit) || probe, "data beyond the window");
                self.data_frames += usize::from(p.len() > 20);
            }
        }
        if frame.len() - 14 > self.link.mtu && self.now >= self.link.narrow {
            if self.link.reports {
                let mut report = [0; 36];
                report[0] = 3;
                report[1] = 4;
                report[6..8].copy_from_slice(&(self.link.mtu as u16).to_be_bytes());
                report[8..36].copy_from_slice(&frame[14..42]);
                let sum = checksum(&report);
                report[2..4].copy_from_slice(&sum.to_be_bytes());
                let mut out = [0; FRAME_BYTES];
                let router = [10, 9, 0, 99];
                let n = ipv4(&mut out, [2; 6], mac(host), router, address(host), 1, &report);
                self.frames.push((self.now + 1, host, out[..n].to_vec()));
            }
            return;
        }
        if self.chance(self.link.lost) {
            return;
        }
        let late = if self.chance(self.link.late) { 15 } else { 0 };
        let time = self.now + self.link.delay + late;
        if self.chance(self.link.repeated) {
            self.frames.push((time + 1, 1 - host, frame.clone()));
        }
        self.frames.push((time, 1 - host, frame));
    }

    /// The TCP_WAIT conditions that hold for each host's stream.
    fn ready(&mut self) -> [u64; 2] {
        use deados_abi::{TCP_WAIT_CONNECTED, TCP_WAIT_ERROR, TCP_WAIT_READ, TCP_WAIT_WRITE};
        [0, 1].map(|host| {
            let client = &mut self.clients[host];
            let expected = match client.stream_status(1, 1) {
                Ok((bytes, eof, room)) => {
                    TCP_WAIT_CONNECTED
                        | if bytes != 0 || eof { TCP_WAIT_READ } else { 0 }
                        | if room { TCP_WAIT_WRITE } else { 0 }
                }
                Err(AGAIN) => 0,
                Err(_) => TCP_WAIT_ERROR,
            };
            let bits = [TCP_WAIT_READ, TCP_WAIT_WRITE, TCP_WAIT_CONNECTED, TCP_WAIT_ERROR];
            let holds = bits.into_iter().filter(|&bit| client.stream_ready(1, 1, bit)).sum();
            assert_eq!(holds, expected);
            holds
        })
    }

    /// One millisecond, in which both hosts receive and then send.
    fn step(&mut self) {
        let before = self.ready();
        let mut told = [false; 2];
        self.now += 1;
        let mut out = [0; FRAME_BYTES];
        let mut i = 0;
        while i < self.frames.len() {
            if self.frames[i].0 > self.now {
                i += 1;
                continue;
            }
            let (_, host, frame) = self.frames.remove(i);
            if let Some(n) = self.clients[host].receive(self.now, &frame, &mut out) {
                self.put(host, &out[..n].to_vec());
            }
        }
        for host in 0..2 {
            for _ in 0..16 {
                let Some(n) = self.clients[host].poll(self.now, &mut out) else {
                    break;
                };
                self.put(host, &out[..n].to_vec());
            }
            self.clients[host].changes(self.now, |owner| {
                assert_eq!(owner, Some(1));
                told[host] = true;
            });
            self.awake[host] |= told[host];
        }
        // A sleeping thread must hear of each condition that came true.
        for (host, ready) in self.ready().into_iter().enumerate() {
            assert!(told[host] || ready & !before[host] == 0, "{ready:x} after {before:x?}");
        }
    }

    fn connect(&mut self) {
        while self.clients.iter_mut().any(|c| c.stream_status(1, 1) == Err(AGAIN)) {
            self.step();
            assert!(self.now < 15_000, "no connection");
        }
    }

    /// Queue up to `total` bytes of a host's pattern.
    fn write(&mut self, host: usize, at: &mut usize, total: usize, most: usize) {
        let Ok(room) = self.clients[host].send_room(1, 1) else {
            return;
        };
        let bytes: Vec<u8> = (*at..total.min(*at + room.min(most)))
            .map(|i| byte(host, i))
            .collect();
        if !bytes.is_empty() {
            assert_eq!(self.clients[host].send(self.now, 1, 1, &bytes), Ok(bytes.len()));
            *at += bytes.len();
        }
    }

    /// Read and check. Returns whether the stream has ended.
    fn read(&mut self, host: usize, at: &mut usize, most: usize) -> bool {
        let mut bytes = std::vec![0; most];
        match self.clients[host].peek(1, 1, 0, &mut bytes) {
            Ok(0) => true,
            Ok(n) => {
                for (i, value) in bytes[..n].iter().enumerate() {
                    assert_eq!(*value, byte(1 - host, *at + i), "byte {}", *at + i);
                }
                // An idle adapter is serviced at once if there is an update to send.
                let update = self.clients[host].consume(1, 1, n).unwrap();
                assert!(update || n < CAPACITY, "a full queue was emptied silently");
                *at += n;
                false
            }
            Err(AGAIN) => false,
            Err(error) => panic!("receive error {error}"),
        }
    }

    /// Transfer in both directions, close both and return the time used.
    fn transfer(&mut self, totals: [usize; 2]) -> u64 {
        self.connect();
        let start = self.now;
        let (mut wrote, mut read, mut ended) = ([0; 2], [0; 2], [false; 2]);
        while ended != [true; 2] {
            for host in 0..2 {
                if !core::mem::take(&mut self.awake[host]) {
                    continue;
                }
                self.write(host, &mut wrote[host], totals[host], usize::MAX);
                if wrote[host] == totals[host] {
                    self.clients[host].shutdown(self.now, 1, 1).unwrap();
                }
                while !ended[host] {
                    let before = read[host];
                    ended[host] = self.read(host, &mut read[host], 20_000);
                    if read[host] == before {
                        break;
                    }
                }
            }
            self.step();
            assert!(self.now - start < 600_000, "stalled at {read:?} of {totals:?}");
        }
        assert_eq!(read, [totals[1], totals[0]]);
        self.now - start
    }
}

#[test]
fn a_clean_link_carries_a_window_per_round_trip() {
    let mut pair = Pair::new(CLEAN);
    let time = pair.transfer([2 << 20, 0]);
    // 33 windows of 64 KiB at 20 ms, slow start and the FIN.
    assert!(time < 1100, "{time} ms");
    assert!(pair.data_frames < (2 << 20) / 1460 + 10, "{} frames", pair.data_frames);
    // Both directions at once cost no more time.
    let time = Pair::new(CLEAN).transfer([2 << 20, 2 << 20]);
    assert!(time < 1500, "{time} ms");
}

#[test]
fn losses_are_repaired_without_waiting_for_the_timer() {
    // About 15 losses each time. One timeout for each would take 14 seconds.
    let times = (1..=11).map(|seed| {
        let mut pair = Pair::new(Link { lost: 10, ..CLEAN });
        pair.random = seed;
        pair.transfer([2 << 20, 0])
    });
    let average = times.sum::<u64>() / 11;
    assert!(average < 3600, "{average} ms");
}

#[test]
fn a_poor_link_delivers_every_byte_in_order() {
    for seed in 1..=12 {
        // The path changes in the middle, so segments of two sizes overlap.
        let mut pair = Pair::new(Link {
            delay: 3 * u64::from(seed),
            lost: 8 * seed,
            late: 50,
            repeated: 30,
            mtu: 1000,
            narrow: 100 * u64::from(seed),
            reports: seed % 4 != 0,
        });
        pair.random = seed;
        pair.transfer([300_000, 200_000]);
    }
}

#[test]
fn smaller_paths_are_found_by_report_or_by_silence() {
    let small = Link { mtu: 1400, ..CLEAN };
    let time = Pair::new(Link { reports: true, ..small }).transfer([500_000, 0]);
    assert!(time < 2000, "{time} ms with reports");
    let time = Pair::new(small).transfer([500_000, 0]);
    assert!(time < 8000, "{time} ms without");
}

#[test]
fn a_reader_that_pauses_stops_the_sender_and_resumes_it() {
    let mut pair = Pair::new(CLEAN);
    pair.connect();
    let (mut wrote, mut read) = (0, 0);
    // Much longer than a silent peer would be given.
    for _ in 0..60_000 {
        pair.write(0, &mut wrote, 1 << 20, usize::MAX);
        pair.step();
    }
    assert_eq!(pair.clients[1].stream_status(1, 1).unwrap().0, 65_536);
    assert_eq!(wrote, 65_535 + 65_536 + 1);
    // Lose every update of the window. A probe has to find it open.
    pair.link.lost = 1000;
    pair.read(1, &mut read, 65_536);
    for _ in 0..100 {
        pair.step();
    }
    pair.link.lost = 0;
    let start = pair.now;
    while read < 1 << 20 {
        pair.write(0, &mut wrote, 1 << 20, usize::MAX);
        pair.read(1, &mut read, 65_536);
        pair.step();
        assert!(pair.now - start < 10_000, "stalled at {read}");
    }
}

#[test]
fn the_first_probe_comes_early_even_after_timeouts() {
    let mut ring = [0; CAPACITY];
    let mut sender = Sender::new(0);
    sender.start(0, 0, 1, 1000, 1000, false);
    sender.queue(&mut ring, &[7; 2000]);
    let sent = (0..7100).filter(|&now| sender.poll(now).is_some()).count();
    assert_eq!(sent, 4);
    // Delivered at last, but the reader is busy.
    assert!(sender.acknowledge(7100, 1, 1001, 0, true));
    let probe = (7100..30_000).find(|&now| sender.poll(now).is_some());
    assert_eq!(probe, Some(7100 + 5000));
}

#[test]
fn a_closed_stream_does_not_wait_forever_for_a_reader() {
    let mut pair = Pair::new(CLEAN);
    pair.connect();
    let mut wrote = 0;
    for _ in 0..1000 {
        pair.write(0, &mut wrote, 1 << 20, usize::MAX);
        pair.step();
    }
    pair.clients[0].close_stream(pair.now, 1, 1).unwrap();
    assert!(pair.clients[0].port_in_use(PORTS[0]));
    // One probe byte still fits into the peer's ring, which is progress.
    for _ in 0..20_000 {
        pair.step();
    }
    assert!(!pair.clients[0].port_in_use(PORTS[0]));
}

#[test]
fn short_writes_wait_for_an_acknowledgment_unless_disabled() {
    for (nodelay, frames) in [(false, 2), (true, 10)] {
        let mut pair = Pair::new(CLEAN);
        pair.connect();
        pair.clients[0].set_nodelay(1, 1, nodelay).unwrap();
        pair.data_frames = 0;
        let (mut wrote, mut read) = (0, 0);
        for _ in 0..10 {
            let total = wrote + 7;
            pair.write(0, &mut wrote, total, 7);
            pair.step();
        }
        for _ in 0..60 {
            pair.step();
        }
        pair.read(1, &mut read, 1000);
        assert_eq!((read, pair.data_frames), (70, frames));
    }
}

#[test]
fn a_silent_peer_ends_the_stream_after_a_few_attempts() {
    let mut pair = Pair::new(CLEAN);
    pair.connect();
    pair.link.lost = 1000;
    pair.data_frames = 0;
    let mut wrote = 0;
    pair.write(0, &mut wrote, 100, 100);
    for _ in 0..14_990 {
        pair.step();
    }
    // At 0, 1, 3 and 7 seconds.
    assert_eq!(pair.data_frames, 4);
    assert!(pair.clients[0].stream_status(1, 1).is_ok());
    pair.awake = [false; 2];
    for _ in 0..20 {
        pair.step();
    }
    assert_eq!(pair.clients[0].stream_status(1, 1), Err(10060));
    assert_eq!(pair.awake, [true, false]);
}

#[test]
fn a_program_sleeps_while_nothing_changes_for_it() {
    let mut pair = Pair::new(CLEAN);
    pair.connect();
    let quiet = |pair: &mut Pair, expected| {
        // Enough for a whole window, but too early for a probe.
        for _ in 0..200 {
            pair.step();
        }
        assert_eq!(core::mem::take(&mut pair.awake), expected);
    };
    quiet(&mut pair, [true; 2]);
    quiet(&mut pair, [false; 2]);
    // An acknowledgment alone does not help a sender that has room.
    let (mut wrote, mut read) = (0, 0);
    pair.write(0, &mut wrote, 5000, 5000);
    quiet(&mut pair, [false, true]);
    // A full queue does, once the reader makes room.
    pair.write(0, &mut wrote, 200_000, 60_536);
    quiet(&mut pair, [false, true]);
    pair.write(0, &mut wrote, 200_000, usize::MAX);
    quiet(&mut pair, [false; 2]);
    pair.read(1, &mut read, 65_536);
    quiet(&mut pair, [true, true]);
    // The other host hears of the end.
    pair.clients[1].close_stream(pair.now, 1, 1).unwrap();
    quiet(&mut pair, [true, false]);
}

#[test]
fn an_idle_processor_looks_for_answers_soon_and_then_less_often() {
    let mut pair = Pair::new(CLEAN);
    assert_eq!(Client::new(mac(0), 7).patience(0), None);
    pair.connect();
    while !pair.frames.is_empty() {
        pair.step();
    }
    let last = pair.now;
    let client = &pair.clients[0];
    for (after, patience) in [(0, 1), (8, 1), (15, 1), (16, 2), (40, 5), (80, 10), (800, 100)] {
        let found = client.patience(last + after).unwrap();
        // The latest frame can have been the other host's.
        assert!(found == patience || after >= 16 && found <= patience + 2, "{after}: {found}");
    }
    let mut wrote = 0;
    pair.now += 5000;
    pair.write(0, &mut wrote, 1, 1);
    pair.step();
    assert_eq!(pair.clients[0].patience(pair.now), Some(1));
}

/// Give host 0 a reset and return the size of its answer.
fn reset(pair: &mut Pair, ahead: u32) -> Option<usize> {
    let mut p = [0; 20];
    p[..2].copy_from_slice(&PORTS[1].to_be_bytes());
    p[2..4].copy_from_slice(&PORTS[0].to_be_bytes());
    p[4..8].copy_from_slice(&STARTS[1].wrapping_add(1 + ahead).to_be_bytes());
    p[12] = 5 << 4;
    p[13] = RST;
    let sum = transport_checksum(address(1), address(0), 6, &p);
    p[16..18].copy_from_slice(&sum.to_be_bytes());
    let mut out = [0; FRAME_BYTES];
    let n = ipv4(&mut out, mac(1), mac(0), address(1), address(0), 6, &p);
    pair.clients[0].receive(pair.now, &out[..n], &mut [0; FRAME_BYTES]);
    pair.clients[0].poll(pair.now, &mut out)
}

#[test]
fn unread_data_outlives_the_connection() {
    let mut pair = Pair::new(CLEAN);
    pair.connect();
    let (mut wrote, mut read) = (0, 0);
    pair.write(1, &mut wrote, 60_000, 60_000);
    for host in 0..2 {
        pair.clients[host].shutdown(pair.now, 1, 1).unwrap();
    }
    for _ in 0..500 {
        pair.step();
    }
    assert_eq!(pair.clients[0].stream_status(1, 1), Ok((60_000, true, false)));
    // The peer may have forgotten the connection, and resets what it gets.
    pair.read(0, &mut read, 50_000);
    assert_eq!(pair.clients[0].poll(pair.now, &mut [0; FRAME_BYTES]), None);
    assert_eq!(reset(&mut pair, 60_001), None);
    pair.read(0, &mut read, 50_000);
    assert!(pair.read(0, &mut read, 50_000));
    assert_eq!(read, 60_000);
}

#[test]
fn a_reset_counts_only_at_the_exact_position() {
    let mut pair = Pair::new(CLEAN);
    pair.connect();
    for _ in 0..50 {
        pair.step();
    }
    assert_eq!(reset(&mut pair, 70_000), None);
    assert_eq!(reset(&mut pair, 1000), Some(54));
    assert!(pair.clients[0].stream_status(1, 1).is_ok());
    pair.awake = [false; 2];
    assert_eq!(reset(&mut pair, 0), None);
    assert_eq!(pair.clients[0].stream_status(1, 1), Err(10054));
    pair.step();
    assert!(pair.awake[0]);
}
