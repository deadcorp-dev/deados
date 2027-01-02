//! Deterministic tests of the protocol owner with a local synthetic DHCP/ARP
//! peer. No external network access is needed by the host library tests.
extern crate std;
use super::*;
const MAC: Mac = [2, 0, 0, 0, 0, 1];
const SERVER_MAC: Mac = [2, 0, 0, 0, 0, 2];
const ADDRESS: Ip = [10, 42, 0, 10];
const ROUTER: Ip = [10, 42, 0, 1];
const MASK: Ip = [255, 255, 255, 0];

fn peer(client: &Client, kind: u8, xid: u32, output: &mut [u8; FRAME_BYTES]) -> usize {
    let mut udp = [0u8; 308];
    udp[0..2].copy_from_slice(&67u16.to_be_bytes());
    udp[2..4].copy_from_slice(&68u16.to_be_bytes());
    udp[4..6].copy_from_slice(&308u16.to_be_bytes());
    let p = &mut udp[8..];
    p[..3].copy_from_slice(&[2, 1, 6]);
    p[4..8].copy_from_slice(&xid.to_be_bytes());
    p[16..20].copy_from_slice(&ADDRESS);
    p[28..34].copy_from_slice(&client.mac);
    p[236..240].copy_from_slice(&[99, 130, 83, 99]);
    p[240..267].copy_from_slice(&[
        53, 1, kind, 54, 4, 10, 42, 0, 1, 1, 4, 255, 255, 255, 0, 3, 4, 10, 42, 0, 1, 51, 4, 0, 0,
        0, 60,
    ]);
    p[267] = 255;
    ipv4(output, SERVER_MAC, BROADCAST, ROUTER, ALL, 17, &udp)
}
fn handshake() -> (Client, [u8; FRAME_BYTES], [u8; FRAME_BYTES]) {
    let mut client = Client::new(MAC, 123);
    let mut incoming = [0; FRAME_BYTES];
    let mut outgoing = [0; FRAME_BYTES];
    assert_eq!(client.poll(0, &mut outgoing), None);
    client.set_link(0, true);
    let length = client.poll(0, &mut outgoing).unwrap();
    assert_eq!(outgoing[6..12], MAC);
    assert!(Ipv4::parse(&outgoing[14..length]).is_some());
    let n = peer(&client, 2, client.xid.wrapping_add(1), &mut incoming);
    assert!(client.receive(1, &incoming[..n], &mut outgoing).is_none());
    assert!(matches!(client.state, State::Discover));
    let n = peer(&client, 2, client.xid, &mut incoming);
    for i in 0..n {
        assert!(client.receive(1, &incoming[..i], &mut outgoing).is_none());
        assert!(matches!(client.state, State::Discover));
    }
    client.receive(1, &incoming[..n], &mut outgoing);
    assert!(matches!(client.state, State::Request(_)));
    assert!(client.poll(1, &mut outgoing).is_some());
    let n = peer(&client, 5, client.xid, &mut incoming);
    client.receive(2, &incoming[..n], &mut outgoing);
    assert!(matches!(client.state, State::Probe(_, 0, _)));
    assert!(client.config().is_none());
    (client, incoming, outgoing)
}
fn bind(client: &mut Client, outgoing: &mut [u8; FRAME_BYTES]) {
    for now in [2, 1002, 2002] {
        assert_eq!(client.poll(now, outgoing), Some(42));
        assert_eq!(outgoing[28..32], ZERO);
        assert!(client.config().is_none());
    }
    assert_eq!(client.poll(4001, outgoing), None);
    assert_eq!(client.poll(4002, outgoing), Some(42));
    assert_eq!(client.config().unwrap().0.address, ADDRESS);
    assert_eq!(client.config().unwrap().0.mask, MASK);
    assert_eq!(client.config().unwrap().0.router, ROUTER);
}
#[test]
fn dhcp_probe_gateway_and_link_lifetime() {
    let (mut client, mut incoming, mut outgoing) = handshake();
    bind(&mut client, &mut outgoing);
    assert_eq!(client.poll(4003, &mut outgoing), Some(42));
    assert_eq!(outgoing[38..42], ROUTER);
    let n = arp(&mut incoming, SERVER_MAC, MAC, ROUTER, MAC, ADDRESS, 2);
    let n = client.receive(4004, &incoming[..n], &mut outgoing).unwrap();
    let packet = Ipv4::parse(&outgoing[14..n]).unwrap();
    assert_eq!(packet.dst, ROUTER);
    assert_eq!(packet.protocol, 1);
    assert_eq!(checksum(packet.payload), 0);
    let mut echo: [u8; 16] = packet.payload.try_into().unwrap();
    echo[0] = 0;
    echo[2..4].fill(0);
    let sum = checksum(&echo);
    echo[2..4].copy_from_slice(&sum.to_be_bytes());
    let n = ipv4(&mut incoming, SERVER_MAC, MAC, ROUTER, ADDRESS, 1, &echo);
    client.receive(4005, &incoming[..n], &mut outgoing);
    assert_eq!(client.gateway(), Gateway::Reachable);
    client.set_link(4006, false);
    assert!(client.config().is_none());
    assert_eq!(client.poll(4007, &mut outgoing), None);
    client.set_link(4008, true);
    assert!(client.poll(4008, &mut outgoing).is_some());
}
#[test]
fn conflict_withdraws_address_and_declines() {
    let (mut client, mut incoming, mut outgoing) = handshake();
    client.poll(2, &mut outgoing);
    let n = arp(
        &mut incoming,
        SERVER_MAC,
        BROADCAST,
        ADDRESS,
        [0; 6],
        ADDRESS,
        1,
    );
    assert!(client.receive(3, &incoming[..n], &mut outgoing).is_some());
    assert!(matches!(client.state, State::Hold));
    assert!(client.config().is_none());
    assert_eq!(client.poll(10002, &mut outgoing), None);
    assert_eq!(client.poll(10003, &mut outgoing), None);
    assert!(client.poll(10004, &mut outgoing).is_some());
}
#[test]
fn lease_rebinding_and_expiration() {
    let (mut client, mut incoming, mut outgoing) = handshake();
    bind(&mut client, &mut outgoing);
    let old_xid = client.xid;
    client.poll(52502, &mut outgoing).unwrap();
    assert_ne!(old_xid, client.xid);
    let n = peer(&client, 5, old_xid, &mut incoming);
    client.receive(52503, &incoming[..n], &mut outgoing);
    assert_eq!(client.config().unwrap().1, 2);
    let n = peer(&client, 5, client.xid, &mut incoming);
    client.receive(52504, &incoming[..n], &mut outgoing);
    assert_eq!(client.config().unwrap().1, 52504);
    client.poll(112504, &mut outgoing);
    assert!(client.config().is_none());
}
#[test]
fn receive_only_local_valid_echo_and_arp() {
    let (mut client, mut incoming, mut outgoing) = handshake();
    bind(&mut client, &mut outgoing);
    let n = arp(
        &mut incoming,
        SERVER_MAC,
        BROADCAST,
        ROUTER,
        [0; 6],
        ADDRESS,
        1,
    );
    assert_eq!(
        client.receive(4100, &incoming[..n], &mut outgoing),
        Some(42)
    );
    assert_eq!(outgoing[..6], SERVER_MAC);
    assert_eq!(be16(&outgoing, 20), Some(2));
    let mut echo = [8, 0, 0, 0, 0x12, 0x34, 0, 1, 42];
    let sum = checksum(&echo);
    echo[2..4].copy_from_slice(&sum.to_be_bytes());
    let n = ipv4(&mut incoming, SERVER_MAC, MAC, ROUTER, ADDRESS, 1, &echo);
    let reply = client.receive(4101, &incoming[..n], &mut outgoing).unwrap();
    let result = Ipv4::parse(&outgoing[14..reply]).unwrap();
    assert_eq!(result.payload[0], 0);
    assert_eq!(result.payload[4..], echo[4..]);
    assert_eq!(checksum(result.payload), 0);
    assert_eq!(client.receive(4102, &incoming[..n], &mut outgoing), None);
    // Invalid checksum, broadcast destination, and truncated IP all drop.
    incoming[n - 1] ^= 1;
    assert_eq!(client.receive(4200, &incoming[..n], &mut outgoing), None);
    let n = ipv4(&mut incoming, SERVER_MAC, BROADCAST, ROUTER, ALL, 1, &echo);
    assert_eq!(client.receive(4200, &incoming[..n], &mut outgoing), None);
}

#[test]
fn diagnostics_distinguish_link_discovery_and_matching_replies() {
    let mut client = Client::new(MAC, 0);
    let mut incoming = [0; FRAME_BYTES];
    let mut outgoing = [0; FRAME_BYTES];
    assert_eq!(client.diagnostics(), (0, 0, 0));
    client.set_link(0, true);
    assert_eq!(client.diagnostics(), (1, 0, 0));
    let n = peer(&client, 2, client.xid.wrapping_add(1), &mut incoming);
    client.receive(1, &incoming[..n], &mut outgoing);
    assert_eq!(client.diagnostics(), (1, 0, 0));
    let n = peer(&client, 2, client.xid, &mut incoming);
    client.receive(1, &incoming[..n], &mut outgoing);
    assert_eq!(client.diagnostics(), (2, 1, 0));
    let n = peer(&client, 5, client.xid, &mut incoming);
    client.receive(2, &incoming[..n], &mut outgoing);
    assert_eq!(client.diagnostics(), (3, 1, 1));
    bind(&mut client, &mut outgoing);
    assert_eq!(client.diagnostics(), (4, 1, 1));
    client.set_link(5000, false);
    assert_eq!(client.diagnostics(), (0, 1, 1));
}

pub(crate) fn lend(client: &mut Client) {
    use std::{boxed::Box, vec::Vec};
    let mut rings = Vec::new();
    for _ in 0..deados_abi::TCP_ADAPTER_LIMIT {
        rings.push(Rings::EMPTY);
    }
    let Ok(buffers) = <Box<Buffers>>::try_from(rings.into_boxed_slice()) else {
        unreachable!()
    };
    client.lend(Loan::new(Box::leak(buffers), Box::leak(Box::new(true.into()))));
}

/// Read like the system call does.
fn recv(c: &mut Client, owner: u32, token: u32, out: &mut [u8], peek: bool) -> Result<usize, u32> {
    let n = c.peek(owner, token, 0, out)?;
    if !peek {
        c.consume(owner, token, n)?;
    }
    Ok(n)
}

/// Who has to look at the connections again.
fn changes(c: &mut Client, now: u64) -> std::vec::Vec<Option<u32>> {
    let mut owners = std::vec::Vec::new();
    c.changes(now, |owner| owners.push(owner));
    owners
}

fn configured() -> Client {
    let mut client = Client::new(MAC, 3);
    lend(&mut client);
    client.set_link(0, true);
    client.bind(
        0,
        Config {
            address: ADDRESS,
            mask: MASK,
            router: ROUTER,
            dns: ROUTER,
            server: ROUTER,
            lease_seconds: 60,
        },
        0,
    );
    client.gateway = Gateway::Reachable;
    client
}

#[test]
fn adapter_ownership_is_local_to_a_process_token_and_lease() {
    let mut first = configured();
    let second = configured();
    first.lookup(0, 7, 42, b"dev.example").unwrap();
    first.connect(0, 7, 43, ROUTER, 80, 1).unwrap();
    assert!(first.owns_lookup(7, 42));
    assert!(first.owns_stream(7, 43));
    for (client, owner) in [(&first, 8), (&second, 7)] {
        assert!(!client.owns_lookup(owner, 42));
        assert!(!client.owns_stream(owner, 43));
    }
    assert!(!first.owns_lookup(7, 43));
    assert!(!first.owns_stream(7, 42));
    assert_eq!(changes(&mut first, 1), []);
    first.set_link(1, false);
    assert_eq!(changes(&mut first, 1), [None]);
    assert_eq!(changes(&mut first, 1), []);
    assert!(!first.owns_lookup(7, 42));
    assert!(!first.owns_stream(7, 43));
}

#[test]
fn dns_route_checksum_ownership_and_link_loss() {
    let mut c = configured();
    let mut frame = [0; FRAME_BYTES];
    let mut out = [0; FRAME_BYTES];
    c.lookup(0, 7, 42, b"dev.example").unwrap();
    assert_eq!(c.poll(0, &mut out), Some(42));
    assert_eq!(out[38..42], ROUTER);
    let n = arp(&mut frame, SERVER_MAC, MAC, ROUTER, MAC, ADDRESS, 2);
    c.receive(1, &frame[..n], &mut out);
    let n = c.poll(2, &mut out).unwrap();
    let p = Ipv4::parse(&out[14..n]).unwrap();
    assert_eq!(transport_checksum(ADDRESS, ROUTER, 17, p.payload), 0);
    let mut data = [0; 128];
    let n = p.payload.len();
    data[..2].copy_from_slice(&53u16.to_be_bytes());
    data[2..4].copy_from_slice(&p.payload[..2]);
    data[4..6].copy_from_slice(&((n + 16) as u16).to_be_bytes());
    data[8..n].copy_from_slice(&p.payload[8..]);
    data[10] = 0x81;
    data[15] = 1;
    data[n..n + 16].copy_from_slice(b"\xc0\x0c\0\x01\0\x01\0\0\0\x04\0\x04\x0a\0\x02\x02");
    let sum = transport_checksum(ROUTER, ADDRESS, 17, &data[..n + 16]);
    data[6..8].copy_from_slice(&sum.to_be_bytes());
    let size = ipv4(
        &mut frame,
        SERVER_MAC,
        MAC,
        ROUTER,
        ADDRESS,
        17,
        &data[..n + 16],
    );
    // A DNS proxy can relay the answer with its gateway MAC while
    // retaining the original resolver source IP.
    frame[6..12].copy_from_slice(&[2, 0, 0, 0, 0, 3]);
    frame[size - 1] ^= 1;
    c.receive(3, &frame[..size], &mut out);
    assert_eq!(c.lookup_result(4, 7, 42), Ok(None));
    assert!(!c.lookup_ready(4, 7, 42));
    assert_eq!(changes(&mut c, 4), []);
    frame[size - 1] ^= 1;
    c.receive(5, &frame[..size], &mut out);
    assert_eq!(changes(&mut c, 5), [Some(7)]);
    assert_eq!(changes(&mut c, 5), []);
    assert!(c.lookup_ready(5, 7, 42));
    // There is nothing to wait for.
    assert!(c.lookup_ready(5, 8, 42) && c.lookup_ready(5, 7, 43));
    assert_eq!(c.lookup_result(6, 8, 42), Err(11002));
    assert_eq!(c.lookup_result(6, 7, 42), Ok(Some([10, 0, 2, 2])));
    c.lookup(7, 7, 42, b"dev.example").unwrap();
    c.set_link(8, false);
    assert_eq!(c.lookup_result(9, 7, 42), Err(11002));
    // No answer at all.
    let mut c = configured();
    c.lookup(0, 7, 42, b"dev.example").unwrap();
    assert_eq!(changes(&mut c, 4999), []);
    assert!(!c.lookup_ready(4999, 7, 42));
    assert_eq!(changes(&mut c, 5000), [Some(7)]);
    assert!(c.lookup_ready(5000, 7, 42));
    assert_eq!(c.lookup_result(5000, 7, 42), Err(11002));
}

fn stream_reply(client: &mut Client, now: u64, local: u16, flags: u8, seq: u32, ack: u32, bytes: &[u8]) {
    let mut data = [0u8; 1480];
    data[..2].copy_from_slice(&443u16.to_be_bytes());
    data[2..4].copy_from_slice(&local.to_be_bytes());
    data[4..8].copy_from_slice(&seq.to_be_bytes());
    data[8..12].copy_from_slice(&ack.to_be_bytes());
    data[12..16].copy_from_slice(&[80, flags, 4, 0]);
    data[20..20 + bytes.len()].copy_from_slice(bytes);
    let sum = transport_checksum(ROUTER, ADDRESS, 6, &data[..20 + bytes.len()]);
    data[16..18].copy_from_slice(&sum.to_be_bytes());
    let mut packet = [0; FRAME_BYTES];
    let n = ipv4(
        &mut packet,
        SERVER_MAC,
        MAC,
        ROUTER,
        ADDRESS,
        6,
        &data[..20 + bytes.len()],
    );
    // Simulate an asymmetric return path. The sender of the ARP
    // response and the router forwarding the TCP packets differ.
    packet[6..12].copy_from_slice(&[2, 0, 0, 0, 0, 3]);
    client.receive(now, &packet[..n], &mut [0; FRAME_BYTES]);
}

#[test]
fn tcp_keepalive_probes_only_idle_streams_and_expires_after_ten_misses() {
    const IDLE: u64 = 7_200_000;
    let defaults = Some((IDLE as u32, 1000));
    let mut c = configured();
    let (mut lease, _) = c.config().unwrap();
    lease.lease_seconds = 86_400;
    c.bind(0, lease, 0);
    c.gateway = Gateway::Reachable;
    let mut out = [0; FRAME_BYTES];
    let mut frame = [0; FRAME_BYTES];
    let (_, local) = c.connect(0, 5, 9, ROUTER, 443, u32::MAX).unwrap();
    assert_eq!(c.set_keepalive(0, 6, 9, defaults), Err(10057));
    assert_eq!(c.poll(0, &mut out), Some(42));
    let n = arp(&mut frame, SERVER_MAC, MAC, ROUTER, MAC, ADDRESS, 2);
    c.receive(1, &frame[..n], &mut out);
    assert_eq!(c.poll(2, &mut out), Some(58));
    stream_reply(&mut c, 3, local, 18, 3, 0, b"");
    assert_eq!(c.poll(3, &mut out), Some(54));
    assert_eq!(c.poll(IDLE + 3, &mut out), None);

    let now = IDLE + 4;
    c.set_keepalive(now, 5, 9, defaults).unwrap();
    let first = now + IDLE;
    assert_eq!(c.poll(first - 1, &mut out), None);
    assert_eq!(c.poll(first, &mut out), Some(54));
    assert_eq!(out[47], 16);
    assert_eq!(&out[38..42], &u32::MAX.to_be_bytes());
    assert_eq!(&out[42..46], &4u32.to_be_bytes());
    assert_eq!(transport_checksum(ADDRESS, ROUTER, 6, &out[34..54]), 0);
    assert_eq!(c.poll(first + 999, &mut out), None);
    assert_eq!(c.poll(first + 1000, &mut out), Some(54));

    // A reply ends this series. The probe did not advance SND.NXT.
    let reply = first + 1001;
    stream_reply(&mut c, reply, local, 16, 4, 0, b"");
    assert_eq!(c.poll(reply + IDLE - 1, &mut out), None);
    assert_eq!(c.poll(reply + IDLE, &mut out), Some(54));
    let sent = reply + IDLE + 1;
    assert_eq!(c.send(sent, 5, 9, b"x"), Ok(1));
    assert_eq!(c.poll(sent, &mut out), Some(55));
    assert_eq!(&out[38..42], &0u32.to_be_bytes());
    assert_eq!(c.poll(sent + 999, &mut out), None);
    assert_eq!(c.poll(sent + 1000, &mut out), Some(55));
    stream_reply(&mut c, sent + 1001, local, 16, 4, 1, b"");
    c.set_keepalive(sent + 1002, 5, 9, None).unwrap();
    let later = sent + 1002 + IDLE;
    assert_eq!(c.poll(later, &mut out), None);
    c.set_keepalive(later, 5, 9, Some((12345, 4567))).unwrap();
    let probe = later + 12345;
    assert_eq!(c.poll(probe - 1, &mut out), None);
    assert_eq!(c.poll(probe, &mut out), Some(54));
    stream_reply(&mut c, probe + 1, local, 16, 4, 1, b"");
    let due = probe + 1 + 12345;
    for i in 0..10 {
        assert_eq!(c.poll(due + 4567 * i - 1, &mut out), None);
        assert_eq!(c.poll(due + 4567 * i, &mut out), Some(54));
        assert_eq!(&out[38..42], &0u32.to_be_bytes());
        assert_eq!(c.stream_status(5, 9), Ok((0, false, true)));
    }
    changes(&mut c, due + 45_669);
    assert_eq!(c.poll(due + 45_670, &mut out), None);
    assert_eq!(c.stream_status(5, 9), Err(10052));
    assert_eq!(changes(&mut c, due + 45_670), [Some(5)]);
    assert_eq!(recv(&mut c, 5, 9, &mut [0], false), Err(10052));
    c.close_stream(due + 45_671, 5, 9).unwrap();
    assert!(!c.port_in_use(local));
    assert_eq!(c.stream_status(5, 9), Err(10057));
}

#[test]
fn a_refused_connection_wakes_its_owner() {
    let mut c = configured();
    let mut out = [0; FRAME_BYTES];
    let (_, local) = c.connect(0, 5, 9, ROUTER, 443, u32::MAX).unwrap();
    assert_eq!(c.poll(0, &mut out), Some(42));
    let n = arp(&mut out, SERVER_MAC, MAC, ROUTER, MAC, ADDRESS, 2);
    c.receive(1, &out[..n].to_vec(), &mut out);
    assert_eq!(c.poll(2, &mut out), Some(58));
    assert_eq!(c.stream_status(5, 9), Err(10035));
    assert_eq!(changes(&mut c, 2), []);
    stream_reply(&mut c, 3, local, 20, 0, 0, b"");
    assert_eq!(c.stream_status(5, 9), Err(10061));
    assert_eq!(changes(&mut c, 3), [Some(5)]);
}

#[test]
fn active_stream_retransmit_wraparound_peek_and_fin() {
    let mut c = configured();
    let mut out = [0; FRAME_BYTES];
    let mut frame = [0; FRAME_BYTES];
    let (_, local) = c.connect(0, 5, 9, ROUTER, 443, u32::MAX).unwrap();
    let connecting = c.endpoints().next().unwrap();
    assert_eq!((connecting.local, connecting.local_port), (ADDRESS, local));
    assert_eq!((connecting.remote, connecting.remote_port), (ROUTER, 443));
    assert_eq!((connecting.owner, connecting.state), (5, 3));
    assert_eq!(c.poll(0, &mut out), Some(42));
    let n = arp(&mut frame, SERVER_MAC, MAC, ROUTER, MAC, ADDRESS, 2);
    c.receive(1, &frame[..n], &mut out);
    assert_eq!(c.poll(2, &mut out), Some(58));
    assert_eq!(out[47], 2);
    assert_eq!(&out[54..58], &[2, 4, 5, 180]); // Ethernet MSS of 1460.
    assert_eq!(c.poll(1001, &mut out), None);
    assert_eq!(c.poll(1002, &mut out), Some(58));
    let reply = |client: &mut Client, flags, seq, ack, bytes: &[u8]| {
        stream_reply(client, 1003, local, flags, seq, ack, bytes);
    };
    reply(&mut c, 18, 3, 1, b"");
    assert_eq!(c.stream_status(5, 9), Err(10035));
    reply(&mut c, 18, 3, 0, b"");
    assert_eq!(c.endpoints().next().unwrap().state, 5);
    assert_eq!(c.stream_status(6, 9), Err(10057));
    assert_eq!(c.send(1004, 5, 9, b"abc"), Ok(3));
    assert_eq!(c.poll(1004, &mut out), Some(57));
    assert_eq!(&out[54..57], b"abc");
    assert_eq!(transport_checksum(ADDRESS, ROUTER, 6, &out[34..57]), 0);
    reply(&mut c, 16, 4, 3, b"reply");
    reply(&mut c, 16, 4, 3, b"reply");
    assert_eq!(c.stream_status(5, 9), Ok((5, false, true)));
    let mut buffer = [0; 8];
    assert_eq!(recv(&mut c, 5, 9, &mut buffer, true), Ok(5));
    assert_eq!(&buffer[..5], b"reply");
    assert_eq!(recv(&mut c, 5, 9, &mut buffer, false), Ok(5));
    assert_eq!(recv(&mut c, 5, 9, &mut buffer, false), Err(10035));
    // A full window, a peek that keeps it, and the update after reading.
    for i in 0..44 {
        reply(&mut c, 16, 9 + 1460 * i, 3, &[i as u8; 1460]);
    }
    reply(&mut c, 16, 64_249, 3, &[44; 1296]);
    assert_eq!(c.stream_status(5, 9), Ok((65_536, false, true)));
    assert_eq!(c.poll(1005, &mut out), Some(54));
    assert_eq!(&out[48..50], &0u16.to_be_bytes());
    assert_eq!(c.poll(1005, &mut out), None);
    let mut record = [0; 4096];
    assert_eq!(recv(&mut c, 5, 9, &mut record, true), Ok(4096));
    assert_eq!(c.stream_status(5, 9), Ok((65_536, false, true)));
    for i in 0..16 {
        assert_eq!(recv(&mut c, 5, 9, &mut record, false), Ok(4096));
        for (j, byte) in record.iter().enumerate() {
            assert_eq!(usize::from(*byte), (4096 * i + j) / 1460);
        }
    }
    assert_eq!(c.poll(1006, &mut out), Some(54));
    assert_eq!(&out[48..50], &65_535u16.to_be_bytes());
    reply(&mut c, 17, 65_545, 3, b"");
    assert_eq!(recv(&mut c, 5, 9, &mut buffer, false), Ok(0));
    c.close_stream(1010, 5, 9).unwrap();
    c.release(5);
    assert_eq!(c.poll(1010, &mut out), Some(54));
    assert_eq!(out[47], 17);
    reply(&mut c, 16, 65_546, 4, b"");
    assert_eq!(c.poll(1011, &mut out), None);
    assert!(c.connect(1012, 5, 10, ROUTER, 443, 77).is_ok());
    c.set_link(1013, false);
    assert_eq!(c.stream_status(5, 10), Err(10057));
}

#[test]
fn adapter_stream_keeps_the_bound_port_or_fails() {
    let mut c = configured();
    let local = 49161;
    let dial = |c: &mut Client, token| {
        c.connect_from(0, 5, token, ROUTER, 22, 31, Some(local), |_| false)
    };
    assert_eq!(dial(&mut c, 1), Ok((ADDRESS, local)));
    assert_eq!(dial(&mut c, 2), Err(10048));
    assert_eq!(c.stream_status(5, 2), Err(10057));
    assert_eq!(c.connect_from(0, 6, 9, ROUTER, 22, 31, None, |p| p != local + 1),
               Ok((ADDRESS, local + 2)));
    c.close_stream(1, 5, 1).unwrap();
    assert!(!c.port_in_use(local));
    assert_eq!(dial(&mut c, 2), Ok((ADDRESS, local)));
}

#[test]
fn parallel_streams_have_distinct_ports_and_independent_lifetimes() {
    let mut c = configured();
    let mut out = [0; FRAME_BYTES];
    let mut frame = [0; FRAME_BYTES];
    let first = c.connect(0, 5, 9, ROUTER, 80, 31).unwrap().1;
    let second = c.connect(0, 6, 9, ROUTER, 80, 32).unwrap().1;
    assert_ne!(first, second);
    assert_eq!(c.connect(0, 5, 9, ROUTER, 443, 33), Err(10055));
    // Each route learns only after emitting its own ARP request.
    assert_eq!(c.poll(0, &mut out), Some(42));
    assert_eq!(c.poll(0, &mut out), Some(42));
    let n = arp(&mut frame, SERVER_MAC, MAC, ROUTER, MAC, ADDRESS, 2);
    c.receive(1, &frame[..n], &mut out);
    let mut ports = [0; 2];
    for port in &mut ports {
        assert_eq!(c.poll(2, &mut out), Some(58));
        *port = u16::from_be_bytes([out[34], out[35]]);
    }
    assert!(ports.contains(&first) && ports.contains(&second));
    c.release(5);
    assert_eq!(c.stream_status(5, 9), Err(10057));
    assert_eq!(c.stream_status(6, 9), Err(10035));
    c.close_stream(3, 6, 9).unwrap();
    assert_eq!(c.stream_status(6, 9), Err(10057));
    assert!(c.connect(4, 6, 9, ROUTER, 443, 77).is_ok());
    c.set_link(5, false);
    assert_eq!(c.stream_status(6, 9), Err(10057));
}

#[test]
fn stream_capacity_and_reuse() {
    let mut c = configured();
    // Allow six resource connections alongside the document and a spare.
    for token in 1..=8 {
        assert!(c.connect(0, 5, token, ROUTER, 443, 31).is_ok());
    }
    assert_eq!(c.connect(0, 5, 9, ROUTER, 443, 31), Err(10055));
    c.close_stream(1, 5, 4).unwrap();
    assert!(c.connect(2, 5, 9, ROUTER, 443, 31).is_ok());
    assert_eq!(c.stream_status(5, 4), Err(10057));
    assert_eq!(c.stream_status(5, 8), Err(10035));
    c.release(5);
    for token in 1..=8 {
        assert!(c.connect(3, 6, token, ROUTER, 443, 31).is_ok());
    }
}
