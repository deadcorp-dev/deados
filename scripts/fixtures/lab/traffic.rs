//! Exercise the Intel packet boundary using synthetic DVM notifications.
//! No MMIO, firmware commands, stored credentials or captured frames.
use super::{auth, data};
use deados_protection::wpa2::{Client, Station};
#[path = "../../../crates/protection/src/wpa2/vectors.rs"]
mod vectors;
use vectors::*;

fn phy() -> [u8; 64] {
    let mut phy = [0; 64];
    phy[0] = 0xc0;
    phy[3] = 128;
    phy[20] = 1;
    phy[22] = 6;
    phy
}

fn notification(frame: &[u8], out: &mut [u8; 208]) -> usize {
    out[..8].copy_from_slice(&[0xc1, 0, 0, 128, frame.len() as u8, 0, 0, 0]);
    out[8..8 + frame.len()].copy_from_slice(frame);
    out[8 + frame.len()..12 + frame.len()].copy_from_slice(&[3, 0, 0, 0]);
    frame.len() + 12
}

fn deliver(
    receiver: &mut data::Receiver,
    station: &mut Station,
    bytes: &[u8],
    expected: &[u8],
) -> Option<u32> {
    let mut incoming = [0; 187];
    incoming[..2].copy_from_slice(&[8, 2]);
    incoming[4..10].copy_from_slice(&LOCAL);
    incoming[10..16].copy_from_slice(&AP);
    incoming[16..22].copy_from_slice(&AP);
    incoming[24..32].copy_from_slice(&[170, 170, 3, 0, 0, 0, 136, 142]);
    incoming[32..32 + bytes.len()].copy_from_slice(bytes);
    let mut buf = [0; 208];
    let len = notification(&incoming[..32 + bytes.len()], &mut buf);
    let packet = &buf[..len];
    let mut wrong = phy();
    wrong[22] = 11;
    receiver.frame(&wrong);
    if receiver.frame(packet).is_some() {
        return None;
    }
    receiver.frame(&phy());
    if receiver.first_key(packet) != (bytes.len() == M1.len()) {
        return None;
    }
    receiver.frame(&phy());
    let frame = receiver.frame(packet)?;
    let mut out = [0; 153];
    let (ticket, len) = station.reply(frame, &mut out)?;
    if out[..2] != [8, 1]
        || out[4..10] != AP
        || out[10..16] != LOCAL
        || out[16..22] != AP
        || out[24..32] != incoming[24..32]
        || &out[32..len] != expected
    {
        return None;
    }
    Some(ticket)
}

fn finish(station: &mut Station, ticket: u32, status: u8) -> Option<()> {
    let slot = u8::try_from(ticket + 1).ok()?;
    let mut tx = [0; 44];
    tx[..5].copy_from_slice(&[0x1c, 0, slot, 0, 1]);
    tx[33..37].copy_from_slice(&[8, 8, 1, status]);
    if auth::completion(&tx, slot - 1, [8, 1]).is_some() {
        return None;
    }
    let reported = auth::completion(&tx, slot, [8, 1])?;
    if reported.is_ok() != (status == 1) {
        return None;
    }
    station.complete(ticket, reported.is_ok()).then_some(())
}

pub(super) fn check(rsn: &[u8]) -> Option<()> {
    let mut receiver = data::Receiver::new(LOCAL, AP, 6);
    let mut station = Client::new(LOCAL, AP, b"IEEE", b"password", rsn, &[0x55; 32])?.station();
    let t = deliver(&mut receiver, &mut station, &M1, &M2)?;
    finish(&mut station, t, 1)?;
    let failed = deliver(&mut receiver, &mut station, &M3, &M4)?;
    finish(&mut station, failed, 0x83)?;
    if station.data().is_some() {
        return None;
    }
    let retry = deliver(&mut receiver, &mut station, &M3, &M4)?;
    if station.complete(failed, true) || station.data().is_some() {
        return None;
    }
    finish(&mut station, retry, 1)?;
    let link = station.data()?;
    let mut packet = [0; 208];
    let mut out = [0; 128];
    if link.seal(&TX, &mut out)? != TX1.len() || out[..TX1.len()] != TX1 {
        return None;
    }
    let len = notification(&GROUP5, &mut packet);
    receiver.frame(&phy());
    if link
        .open(receiver.frame(&packet[..len])?, &mut out)
        .is_some()
    {
        return None;
    }
    for (frame, plain) in [(&RX1, &RX), (&GROUP6, &MULTI)] {
        let len = notification(frame, &mut packet);
        receiver.frame(&phy());
        if link.open(receiver.frame(&packet[..len])?, &mut out)? != plain.len()
            || &out[..plain.len()] != plain
        {
            return None;
        }
    }
    let repeat = deliver(&mut receiver, &mut station, &M3, &M4)?;
    finish(&mut station, repeat, 1)?;
    let link = station.data()?;
    (link.open(&RX1, &mut out).is_none()
        && link.open(&GROUP6, &mut out).is_none()
        && link.seal(&TX, &mut out)? == TX2.len()
        && out[..TX2.len()] == TX2)
        .then_some(())
}
