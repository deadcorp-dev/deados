//! Offline check for the development agent. Keep management-frame and
//! key checks out of the memory-constrained in-guest receiver build.
#[path = "../../../kernel/src/drivers/wlan/iwl6300/auth.rs"]
mod auth;
#[path = "../../../kernel/src/drivers/wlan/iwl6300/data.rs"]
mod data;
#[path = "traffic.rs"]
mod traffic;

pub(crate) fn check() -> bool {
    use auth::{Exchange, Outcome};
    const LOCAL: [u8; 6] = [2, 0, 0, 0, 0, 1];
    const AP: [u8; 6] = [2, 0, 0, 0, 0, 2];
    let Some(request) = auth::request(LOCAL, AP) else {
        return false;
    };
    if request[0] != 0xb0
        || request[4..10] != AP
        || request[10..16] != LOCAL
        || request[16..22] != AP
        || request[24..] != [0, 0, 1, 0, 0, 0]
    {
        return false;
    }
    let mut tx = [0; 44];
    tx[0] = 0x1c;
    tx[4] = 1;
    tx[34] = 0xb0;
    tx[36] = 1;
    let mut phy = [0; 64];
    phy[0] = 0xc0;
    phy[3] = 128;
    phy[20] = 1;
    phy[22] = 6;
    let mut response = [0; 45];
    response[..9].copy_from_slice(&[0xc1, 0, 0, 128, 30, 0, 0, 0, 0xb0]);
    response[12..18].copy_from_slice(&LOCAL);
    response[18..24].copy_from_slice(&AP);
    response[24..30].copy_from_slice(&AP);
    response[34] = 2;
    response[38] = 3;
    let mut x = Exchange::new(LOCAL, AP, 6);
    if x.receive(&tx) != Outcome::Waiting || x.receive(&response[..42]) != Outcome::Waiting {
        return false;
    }
    x.receive(&phy);
    if x.receive(&response[..42]) != Outcome::Accepted {
        return false;
    }

    let mut frame = [0; 100];
    let Some(join) = auth::association(&mut frame, LOCAL, AP, b"IEEE", 0xfff) else {
        return false;
    };
    if join.len() != 72
        || join[24..34] != [17, 0, 1, 0, 0, 4, 73, 69, 69, 69]
        || join[34..50] != [1, 8, 2, 4, 11, 22, 12, 18, 24, 36, 50, 4, 48, 72, 96, 108]
    {
        return false;
    }
    let mut x = Exchange::association(LOCAL, AP, 6, 0xfff);
    tx[2] = 1;
    tx[34] = 0;
    response[4] = 33;
    response[8] = 0x10;
    response[32..41].copy_from_slice(&[17, 0, 0, 0, 7, 192, 1, 1, 130]);
    response[41] = 3;
    x.receive(&phy);
    x.receive(&response) == Outcome::Waiting
        && x.association_reply()
        && x.receive(&tx) == Outcome::Associated(7)
        && deados_protection::wpa2::self_test(&join[50..])
        && traffic::check(&join[50..]).is_some()
}
