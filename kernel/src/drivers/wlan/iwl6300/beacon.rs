//! Intel DVM MPDU validation shared with the development driver.
/// Parse the complete beacon IE chain. An SSID is arbitrary octets. Ignore
/// hidden names, duplicate SSID elements and malformed trailing elements.
pub fn visible_ssid(mut ies: &[u8]) -> Option<&[u8]> {
    let mut name = None;
    while !ies.is_empty() {
        let (&kind, rest) = ies.split_first()?;
        let (&size, rest) = rest.split_first()?;
        let (body, remaining) = rest.split_at_checked(usize::from(size))?;
        if kind == 0 {
            if name.is_some() || size > 32 || body.iter().all(|&b| b == 0) {
                return None;
            }
            name = Some(body);
        }
        ies = remaining;
    }
    name
}

pub fn beacon(mpdu: &[u8]) -> Option<&[u8]> {
    let bytes = u16::from_le_bytes(mpdu.get(..2)?.try_into().ok()?) as usize;
    let (frame, trailer) = mpdu.get(4..)?.split_at_checked(bytes)?;
    // The device reports CRC and FIFO status after the MPDU. Reject
    // incomplete, fragmented, protected or non-broadcast management frames.
    if trailer.first()? & 3 != 3
        || !(4..=7).contains(&trailer.len())
        || frame.len() < 36
        || frame[0] != 0x80
        || frame[1] & 0xc7 != 0
        || frame[4..10] != [0xff; 6]
        || frame[22] & 15 != 0
    {
        return None;
    }
    visible_ssid(&frame[36..])
}

// Use the TSF from the retuned beacon, never the older discovery sample.
// This bounded client only supports a beacon interval within its 250 ms
// receive window. The TIM must include a partial virtual bitmap.
pub fn beacon_timing(mpdu: &[u8]) -> Option<[u8; 20]> {
    let len = u16::from_le_bytes(mpdu.get(..2)?.try_into().ok()?) as usize;
    let frame = mpdu.get(4..4 + len)?;
    let tsf = u64::from_le_bytes(frame.get(24..32)?.try_into().ok()?);
    let interval = u16::from_le_bytes(frame.get(32..34)?.try_into().ok()?);
    let period = core::num::NonZeroU64::new(u64::from(interval) * 1024)?;
    if period.get() > 250_000 {
        return None;
    }
    let mut dtim = None;
    let mut ies = frame.get(36..)?;
    while !ies.is_empty() {
        let (&[kind, size], rest) = ies.split_first_chunk::<2>()?;
        let (body, remaining) = rest.split_at_checked(size as usize)?;
        if kind == 5 {
            if dtim.is_some() || !(4..=254).contains(&size) || body[0] >= body[1] {
                return None;
            }
            dtim = Some(body[1]);
        }
        ies = remaining;
    }
    // DVM iwl_rxon_time_cmd. One beacon listen interval as advertised
    // by the association request. No IBSS ATIM window or secondary BSS.
    let mut timing = [0; 20];
    timing[..8].copy_from_slice(&tsf.to_le_bytes());
    timing[8..10].copy_from_slice(&interval.to_le_bytes());
    let until_next = (period.get() - tsf % period) as u32;
    timing[12..16].copy_from_slice(&until_next.to_le_bytes());
    timing[16] = 1;
    timing[18] = dtim?;
    Some(timing)
}
