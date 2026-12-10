//! Deterministic tests of the protocol owner with a local synthetic DHCP/ARP
//! peer. No external network access is needed by the host library tests.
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
