// Synthetic DHCP packets. Independent Python hmac and AESCCM vectors
// for the scripted M1/M3, clock zero, 10.42.0.10/24 and a 60 s lease.
// Compare the whole outgoing discover, including IPv4 checksum and tag.
const DISCOVER: [u8; 376] = [
    8, 65, 0, 0, 2, 0, 0, 0, 0, 0, 2, 1, 2, 3, 4, 5, 255, 255, 255, 255, 255, 255, 0, 0, 1, 0, 0,
    32, 0, 0, 0, 0, 50, 92, 57, 98, 181, 209, 17, 5, 238, 165, 115, 233, 160, 18, 180, 66, 135,
    138, 37, 162, 136, 72, 86, 124, 166, 93, 213, 182, 99, 170, 28, 175, 25, 126, 28, 27, 166, 127,
    252, 43, 175, 190, 175, 181, 176, 86, 75, 213, 42, 77, 72, 91, 57, 131, 99, 84, 229, 107, 136,
    67, 21, 166, 232, 9, 15, 110, 160, 28, 138, 218, 62, 100, 80, 30, 75, 182, 74, 42, 25, 8, 126,
    179, 96, 225, 166, 147, 229, 56, 31, 171, 67, 97, 75, 137, 44, 225, 30, 172, 147, 68, 137, 241,
    187, 85, 47, 84, 33, 119, 150, 243, 62, 62, 21, 64, 43, 64, 223, 247, 191, 206, 58, 212, 103,
    135, 147, 180, 227, 137, 77, 154, 251, 26, 6, 131, 105, 214, 252, 186, 8, 91, 83, 34, 168, 221,
    247, 86, 251, 60, 206, 234, 18, 244, 134, 87, 168, 122, 25, 204, 158, 116, 136, 122, 220, 108,
    252, 223, 73, 136, 90, 82, 109, 191, 159, 32, 140, 65, 252, 231, 149, 12, 80, 127, 35, 209,
    252, 219, 61, 164, 122, 131, 173, 102, 193, 118, 223, 71, 2, 249, 167, 128, 29, 224, 114, 224,
    245, 81, 4, 128, 203, 173, 144, 100, 155, 129, 249, 99, 230, 216, 185, 100, 195, 115, 60, 56,
    236, 247, 62, 253, 246, 139, 157, 48, 63, 98, 216, 239, 169, 150, 194, 163, 190, 203, 1, 80,
    112, 161, 172, 105, 41, 52, 137, 189, 20, 135, 118, 5, 75, 130, 111, 35, 51, 20, 39, 49, 236,
    167, 204, 86, 228, 108, 28, 179, 59, 235, 191, 160, 214, 245, 241, 98, 68, 4, 198, 217, 222,
    170, 139, 187, 59, 225, 35, 26, 100, 42, 6, 171, 128, 147, 247, 10, 106, 242, 135, 131, 234,
    133, 106, 218, 173, 144, 52, 77, 0, 206, 213, 16, 227, 223, 172, 231, 43, 115, 129, 224, 94,
    78, 216, 136, 106, 19, 111, 69, 34, 205, 130, 202, 144, 31, 150, 233, 74, 235, 164, 91,
];
const OFFER: [u8; 376] = [
    8, 66, 0, 0, 255, 255, 255, 255, 255, 255, 2, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 1, 0, 0,
    96, 0, 0, 0, 0, 199, 217, 182, 45, 164, 95, 203, 94, 146, 224, 241, 141, 169, 29, 77, 213, 49,
    170, 100, 183, 108, 129, 195, 33, 165, 120, 157, 63, 156, 191, 250, 201, 170, 120, 132, 234,
    235, 90, 100, 174, 158, 62, 40, 230, 42, 125, 177, 104, 250, 140, 2, 166, 58, 223, 10, 212,
    120, 93, 129, 25, 126, 166, 116, 55, 78, 223, 196, 167, 143, 33, 13, 83, 216, 162, 89, 85, 0,
    48, 18, 128, 239, 145, 251, 251, 228, 245, 14, 59, 67, 79, 19, 193, 138, 188, 195, 63, 134, 36,
    165, 84, 187, 239, 217, 213, 128, 22, 63, 28, 77, 255, 141, 90, 4, 212, 2, 177, 161, 132, 61,
    86, 32, 83, 118, 225, 9, 27, 42, 81, 237, 132, 30, 189, 92, 13, 169, 41, 67, 37, 165, 211, 237,
    203, 32, 78, 140, 56, 83, 207, 175, 243, 65, 107, 186, 107, 77, 229, 105, 62, 13, 0, 56, 131,
    190, 227, 214, 229, 127, 43, 24, 64, 208, 85, 254, 118, 84, 180, 64, 4, 224, 231, 38, 49, 208,
    95, 30, 217, 103, 218, 46, 116, 254, 234, 129, 210, 30, 99, 189, 195, 206, 119, 213, 65, 135,
    164, 246, 11, 85, 109, 187, 195, 241, 192, 74, 72, 55, 204, 228, 244, 237, 55, 46, 82, 7, 148,
    33, 81, 198, 0, 8, 209, 213, 38, 186, 88, 96, 67, 209, 88, 91, 193, 55, 162, 234, 157, 27, 154,
    146, 225, 102, 70, 184, 157, 88, 248, 32, 75, 53, 152, 104, 76, 224, 120, 172, 9, 168, 254,
    232, 160, 220, 11, 122, 173, 243, 202, 172, 251, 146, 59, 140, 204, 42, 154, 160, 48, 123, 193,
    36, 136, 166, 138, 127, 247, 199, 113, 178, 87, 78, 150, 225, 102, 109, 161, 189, 115, 213,
    170, 225, 221, 184, 194, 8, 111, 193, 204, 251, 2, 93, 114, 131, 27, 223, 111, 64, 110, 66,
    186, 191, 179, 111, 112, 154, 250, 139, 140, 9, 45, 239, 232, 202, 142, 209, 126, 28, 255,
];
const ACK: [u8; 376] = [
    8, 66, 0, 0, 255, 255, 255, 255, 255, 255, 2, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 2, 0, 0,
    96, 0, 0, 0, 0, 66, 38, 177, 7, 117, 253, 207, 139, 180, 108, 103, 248, 206, 139, 202, 73, 119,
    156, 130, 243, 27, 94, 114, 170, 220, 255, 84, 16, 106, 68, 43, 55, 85, 79, 65, 239, 2, 59, 62,
    39, 120, 82, 241, 105, 171, 24, 96, 83, 104, 34, 67, 33, 178, 232, 11, 90, 149, 65, 115, 215,
    11, 253, 240, 6, 54, 221, 146, 95, 226, 237, 215, 202, 160, 135, 148, 32, 115, 69, 36, 96, 215,
    2, 208, 114, 214, 7, 188, 97, 9, 180, 166, 161, 212, 210, 203, 224, 95, 64, 71, 71, 253, 122,
    190, 53, 198, 101, 120, 19, 250, 182, 106, 138, 65, 2, 164, 198, 117, 103, 192, 156, 192, 249,
    212, 251, 195, 178, 220, 200, 81, 40, 161, 33, 243, 127, 2, 179, 219, 142, 143, 187, 248, 88,
    128, 35, 240, 2, 144, 242, 55, 199, 177, 137, 108, 47, 110, 193, 58, 219, 163, 152, 213, 187,
    33, 98, 26, 10, 67, 151, 151, 255, 13, 145, 55, 133, 13, 122, 133, 181, 45, 225, 236, 124, 197,
    10, 143, 158, 8, 156, 38, 174, 161, 130, 221, 229, 24, 190, 162, 252, 237, 68, 67, 203, 217,
    66, 173, 202, 51, 150, 163, 69, 146, 7, 194, 202, 194, 10, 195, 122, 204, 17, 71, 27, 57, 53,
    121, 78, 104, 73, 116, 222, 251, 144, 27, 76, 67, 197, 166, 140, 187, 16, 153, 154, 103, 5,
    156, 172, 221, 108, 90, 88, 59, 198, 18, 72, 139, 255, 134, 136, 60, 190, 32, 113, 83, 182, 50,
    82, 81, 77, 46, 95, 22, 175, 181, 61, 72, 66, 173, 141, 220, 128, 238, 220, 44, 234, 117, 242,
    125, 37, 11, 25, 151, 107, 51, 127, 10, 0, 185, 78, 220, 184, 184, 34, 84, 78, 138, 129, 110,
    240, 40, 96, 1, 107, 42, 203, 1, 160, 200, 179, 207, 71, 43, 25, 16, 47, 170, 7, 200, 170, 192,
    36, 73, 182, 185, 184, 48, 204, 222, 27, 145, 179, 32, 4, 63, 71,
];

// Unicast replies use the pairwise key and independent packet numbers.
const ARP_REPLY: [u8; 76] = [
    8, 66, 0, 0, 2, 1, 2, 3, 4, 5, 2, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 1, 0, 0, 32, 0, 0, 0,
    0, 43, 67, 79, 49, 134, 50, 87, 133, 217, 158, 30, 127, 201, 225, 228, 44, 202, 252, 89, 91, 6,
    219, 68, 131, 213, 208, 164, 125, 138, 68, 43, 39, 252, 195, 173, 135, 0, 122, 158, 251, 213,
    11, 81, 134,
];
const ECHO_REPLY: [u8; 84] = [
    8, 66, 0, 0, 2, 1, 2, 3, 4, 5, 2, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 2, 0, 0, 32, 0, 0, 0,
    0, 43, 95, 161, 12, 13, 113, 46, 148, 29, 114, 145, 49, 3, 113, 253, 82, 42, 113, 117, 67, 139,
    81, 115, 226, 9, 140, 4, 6, 3, 215, 19, 218, 169, 174, 151, 235, 21, 12, 180, 44, 22, 120, 103,
    125, 75, 60, 47, 241, 249, 140, 41, 177,
];

fn enqueue_reply(device: &mut Device, frame: &'static [u8]) {
    assert!(device.reply.replace(frame).is_none());
    device.auth_packet(0xc0, 64);
    let slot = device.closed as usize % POSTED;
    device.auth_packet(0xc1, 0);
    device.frames[slot][..2].copy_from_slice(&((frame.len() + 12) as u16).to_le_bytes());
}

fn connected_device() -> (Device, hw::calibration::Link) {
    let (device, held) = retained_device(Case::WpaSuccess);
    (device, held.unwrap())
}

#[test]
fn encrypted_dhcp_requires_valid_replies_and_conflict_probes() {
    use crate::drivers::wlan::ipv4::Interface;
    let (mut device, mut link) = connected_device();
    let mut ip = Interface::new([2, 1, 2, 3, 4, 5], 0);
    link.service(&mut device, Some(ip.at(0))).unwrap();
    assert_eq!(device.tx[..376], DISCOVER);
    assert_eq!(ip.report().tx_ok, 0);
    for (time, frame, phase) in [(1, &OFFER, 2), (2, &ACK, 3)] {
        enqueue_reply(&mut device, frame);
        link.service(&mut device, Some(ip.at(time))).unwrap();
        assert_eq!(ip.report().phase, phase);
        assert_eq!(ip.report().address, [0; 4]);
    }
    for time in [1002, 2002, 3002, 4002] {
        device.delay_us(1_000_000);
        device.auth_packet(0xc0, 64);
        device.auth_packet(0xc1, 92);
        link.service(&mut device, Some(ip.at(time))).unwrap();
        if time < 4002 {
            assert_eq!(ip.report().phase, 3);
        }
    }
    link.service(&mut device, Some(ip.at(4003))).unwrap();
    let report = ip.report();
    assert_eq!((report.phase, report.offers, report.acks), (4, 1, 1));
    assert_eq!(report.address, [10, 42, 0, 10]);
    assert_eq!(report.mask, [255, 255, 255, 0]);
    assert_eq!(report.router, [10, 42, 0, 1]);
    assert_eq!(report.lease_seconds, 60);
    assert_eq!((report.tx_ok, report.tx_failed), (6, 0));
    assert_eq!(device.data_posts, 7);
    assert_eq!(report.gateway, 2);
    enqueue_reply(&mut device, &ARP_REPLY);
    link.service(&mut device, Some(ip.at(4004))).unwrap();
    assert_eq!(device.data_posts, 8);
    assert_eq!(ip.report().gateway, 2);
    enqueue_reply(&mut device, &ECHO_REPLY);
    link.service(&mut device, Some(ip.at(4005))).unwrap();
    assert_eq!(ip.report().gateway, 3);
    assert_eq!(ip.report().tx_ok, 8);
    assert_eq!(link.status(), (7, 1, 4, 4, 0));
    crate::net::tests::lend(&mut ip.client);
    // Desktop sockets operate on this same client. A new off-subnet
    // stream must actually post its next-hop request on the protected link.
    let (source, _) = ip.client.connect(4006, 12, 9, [192, 0, 2, 1], 443, 17).unwrap();
    assert_eq!(source, report.address);
    assert!(ip.client.owns_stream(12, 9));
    let before = device.data_posts;
    link.service(&mut device, Some(ip.at(4006))).unwrap();
    assert_eq!(device.data_posts, before + 1);
    // Expiry removes the address and the old gateway even without a NAK.
    link.service(&mut device, Some(ip.at(60_002))).unwrap();
    assert!(!ip.client.owns_stream(12, 9));
    let expired = ip.report();
    assert_eq!(
        (expired.phase, expired.gateway, expired.address),
        (1, 0, [0; 4])
    );
    link.stop(&mut device).unwrap();
    assert!(!device.mastering);
}

struct Stream {
    frame: [u8; 1514],
    sent: usize,
    failed: usize,
}

impl hw::calibration::Endpoint for Stream {
    fn receive(&mut self, _: &[u8]) {
        unreachable!()
    }
    fn next_frame(&mut self) -> Option<&[u8]> {
        Some(&self.frame)
    }
    fn completed(&mut self, success: bool) {
        self.sent += 1;
        if !success {
            self.failed += 1;
        }
    }
}

#[test]
fn full_mtu_tx_wraps_slots_and_rejects_stale_or_missing_completions() {
    for stale in [false, true] {
        let (mut device, mut link) = connected_device();
        let mut stream = Stream {
            frame: [0; 1514],
            sent: 0,
            failed: 0,
        };
        stream.frame[..6].fill(255);
        stream.frame[6..14].copy_from_slice(&[2, 1, 2, 3, 4, 5, 8, 0]);
        for n in 0..260 {
            device.status = if n == 7 { 0x83 } else { 1 };
            link.service(&mut device, Some(&mut stream)).unwrap();
            assert_eq!(stream.sent, n);
            assert_eq!(device.data_posts as usize, n + 1);
        }
        assert_eq!(stream.failed, 1);
        if stale {
            device.auth_packet(0x1c, 44);
            assert_eq!(
                link.service(&mut device, Some(&mut stream)),
                Err(Error::ReceiverPending(0x1c))
            );
        } else {
            device.status = 0;
            link.service(&mut device, Some(&mut stream)).unwrap();
            device.delay_us(999_999);
            link.service(&mut device, Some(&mut stream)).unwrap();
            assert_eq!(device.data_posts, 261);
            device.delay_us(1);
            assert_eq!(
                link.service(&mut device, Some(&mut stream)),
                Err(Error::Timeout)
            );
        }
        assert_eq!(stream.sent, 260);
        link.stop(&mut device).unwrap();
        assert!(!device.mastering);
    }
}
