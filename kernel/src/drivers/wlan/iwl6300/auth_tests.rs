use super::*;
const LOCAL: [u8; 6] = [2, 1, 2, 3, 4, 5];
const AP: [u8; 6] = [2, 6, 7, 8, 9, 10];

fn packets() -> ([u8; 44], [u8; 64], [u8; 42]) {
    let mut tx = [0; 44];
    tx[0] = TX;
    tx[4] = 1;
    tx[34] = AUTH;
    tx[36] = 1;
    let mut phy = [0; 64];
    phy[..4].copy_from_slice(&[PHY, 0, 0, 128]);
    phy[20] = 1;
    phy[22] = 6;
    let mut mpdu = [0; 42];
    mpdu[..9].copy_from_slice(&[MPDU, 0, 0, 128, 30, 0, 0, 0, AUTH]);
    mpdu[12..18].copy_from_slice(&LOCAL);
    mpdu[18..24].copy_from_slice(&AP);
    mpdu[24..30].copy_from_slice(&AP);
    mpdu[34] = 2;
    mpdu[38] = 3;
    (tx, phy, mpdu)
}

#[test]
fn only_a_matching_reply_and_completion_finish() {
    let (tx, phy, mpdu) = packets();
    let mut x = Exchange::new(LOCAL, AP, 6);
    assert_eq!(x.receive(&tx), Outcome::Waiting);
    for n in 0..mpdu.len() {
        x.receive(&phy);
        assert_ne!(x.receive(&mpdu[..n]), Outcome::Accepted);
    }
    for (i, bad) in [
        (12, 4),
        (18, 4),
        (24, 4),
        (8, 0xc0),
        (9, 64),
        (9, 4),
        (30, 1),
        (32, 1),
        (34, 1),
        (38, 1),
        (4, 31),
    ] {
        let mut other = mpdu;
        other[i] = bad;
        x.receive(&phy);
        assert_eq!(x.receive(&other), Outcome::Waiting);
    }
    let mut wrong = phy;
    wrong[22] = 11;
    x.receive(&wrong);
    assert_eq!(x.receive(&mpdu), Outcome::Waiting);
    x.receive(&phy);
    x.receive(&[0x62, 0, 0, 128]);
    assert_eq!(x.receive(&mpdu), Outcome::Waiting);
    x.receive(&phy);
    assert_eq!(x.receive(&mpdu), Outcome::Accepted);
    assert!(request(LOCAL, LOCAL).is_none());
    assert!(request(LOCAL, [255; 6]).is_none());
}

#[test]
fn association_lengths_and_rate_sets() {
    let mut frame = [0xaa; 100];
    for (len, mask) in [(0, 1), (33, 1), (1, 0), (1, 4096)] {
        assert!(association(&mut frame, LOCAL, AP, &[65; 33][..len], mask).is_none());
    }
    let max = association(&mut frame, LOCAL, AP, &[65; 32], 0xfff).unwrap();
    assert_eq!(max.len(), 100);
    assert_eq!(
        &max[62..78],
        &[1, 8, 2, 4, 11, 22, 12, 18, 24, 36, 50, 4, 48, 72, 96, 108]
    );
    assert_eq!(max[78..], RSN);
    let one = association(&mut frame, LOCAL, AP, b"A", 1 << 11).unwrap();
    assert_eq!(one.len(), 56);
    assert_eq!(&one[28..34], &[0, 1, 65, 1, 1, 108]);
    assert_eq!(one[34..], RSN);
}

#[test]
fn association_requires_current_slot_valid_aid_and_compatible_rates() {
    let (mut tx, phy, auth) = packets();
    let mut x = Exchange::association(LOCAL, AP, 6, 1);
    assert_eq!(x.receive(&tx), Outcome::Invalid);
    tx[2] = 1;
    assert_eq!(x.receive(&tx), Outcome::Invalid);
    tx[34] = 0;
    assert_eq!(x.receive(&tx), Outcome::Waiting);
    x.receive(&phy);
    assert_eq!(x.receive(&auth), Outcome::Waiting);
    let mut reply = [0; 45];
    reply[..38].copy_from_slice(&auth[..38]);
    reply[4] = 33;
    reply[8] = 0x10;
    reply[32..41].copy_from_slice(&[17, 0, 0, 0, 0xd7, 0xc7, 1, 1, 130]);
    reply[41] = 3;
    for i in 0..reply.len() {
        x.receive(&phy);
        assert_eq!(
            x.receive(&reply[..i]),
            if i < 4 {
                Outcome::Invalid
            } else {
                Outcome::Waiting
            }
        );
    }
    for (i, bad) in [
        (8, 0x30),
        (18, 4),
        (32, 1),
        (36, 0xd8),
        (37, 7),
        (38, 50),
        (39, 2),
        (40, 0xff),
        (40, 4),
        (41, 2),
    ] {
        let mut damaged = reply;
        damaged[i] = bad;
        x.receive(&phy);
        assert_eq!(x.receive(&damaged), Outcome::Waiting);
    }
    x.receive(&phy);
    assert_eq!(x.receive(&reply), Outcome::Associated(2007));
}

#[test]
fn out_of_order_rejection_and_tx_error_stay_distinct() {
    let (mut tx, phy, mut mpdu) = packets();
    let mut x = Exchange::new(LOCAL, AP, 6);
    x.receive(&phy);
    mpdu[36] = 13;
    assert_eq!(x.receive(&mpdu), Outcome::Waiting);
    assert_eq!(x.receive(&tx[..40]), Outcome::Refused(13));
    for (i, bad) in [(2, 1), (3, 4), (4, 2), (33, 0xf0), (34, 0x80)] {
        let mut stale = tx;
        stale[i] = bad;
        assert_eq!(
            Exchange::new(LOCAL, AP, 6).receive(&stale),
            Outcome::Invalid
        );
    }
    tx[36] = 0x83;
    assert_eq!(
        Exchange::new(LOCAL, AP, 6).receive(&tx),
        Outcome::TxFailed(0x83)
    );
}
