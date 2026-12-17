//! Infrastructure data frames after a non-QoS association. The caller
//! validates PHY and FCS before removing the three-address MAC header.
const LLC: [u8; 8] = [0xaa, 0xaa, 3, 0, 0, 0, 0x88, 0x8e];
pub(super) fn eapol<'a>(frame: &'a [u8], local: &[u8; 6], ap: &[u8; 6]) -> Option<&'a [u8]> {
    let (h, data) = frame.split_first_chunk::<32>()?;
    if h[0] != 8
        || h[1] & !0x38 != 2
        || h[22] & 15 != 0
        || h[4..10] != *local
        || h[10..16] != *ap
        || h[16..22] != *ap
        || h[24..] != LLC
    {
        return None;
    }
    Some(data)
}

pub(super) fn header(local: &[u8; 6], ap: &[u8; 6]) -> [u8; 32] {
    let mut h = [0; 32];
    h[..2].copy_from_slice(&[8, 1]);
    h[4..10].copy_from_slice(ap);
    h[10..16].copy_from_slice(local);
    h[16..22].copy_from_slice(ap);
    h[24..].copy_from_slice(&LLC);
    h
}
