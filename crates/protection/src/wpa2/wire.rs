//! Bounded EAPOL-Key records for the RSN PSK / CCMP-128 client.
//! The caller supplies one complete EAPOL payload, without LLC or MAC headers.
pub(super) const FIXED: usize = 99;
pub(super) const RSN: [u8; 22] = [
    48, 20, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 4, 1, 0, 0, 15, 172, 2, 0, 0,
];
pub(super) const MAX_PLAIN: usize = 256;
pub(super) const REPLY: usize = FIXED + RSN.len();

pub(super) struct Message<'a> {
    pub version: u8,
    pub counter: u64,
    pub nonce: &'a [u8; 32],
    pub rsc: &'a [u8; 8],
    pub mic: &'a [u8; 16],
    pub wrapped: Option<&'a [u8]>,
}

pub(super) fn parse(bytes: &[u8]) -> Option<Message<'_>> {
    let (h, data) = bytes.split_first_chunk::<FIXED>()?;
    if !matches!(h[0], 1 | 2)
        || h[1] != 3
        || h[4] != 2
        || u16::from_be_bytes([h[2], h[3]]) as usize != bytes.len() - 4
        || h[7..9] != [0, 16]
        || h[49..65] != [0; 16]
        || h[73..81] != [0; 8]
        || u16::from_be_bytes([h[97], h[98]]) as usize != data.len()
    {
        return None;
    }
    let nonce = h[17..49].try_into().ok()?;
    if nonce == &[0u8; 32] {
        return None;
    }
    let wrapped = match u16::from_be_bytes([h[5], h[6]]) {
        // M1. A PMKID hint is optional. This client never uses a cached PMK.
        0x008a
            if h[65..81] == [0; 16]
                && h[81..97] == [0; 16]
                && (data.is_empty()
                    || (data.len() == 22 && data.starts_with(&[221, 20, 0, 15, 172, 4]))) =>
        {
            None
        }
        // M3. Require the exact pairwise v2 flag set including Install,
        // Secure, MIC, ACK and encrypted key data. CCMP uses a 48-bit RSC.
        0x13ca
            if h[71..73] == [0; 2]
                && (24..=MAX_PLAIN + 8).contains(&data.len())
                && data.len() % 8 == 0 =>
        {
            Some(data)
        }
        _ => return None,
    };
    Some(Message {
        version: h[0],
        counter: u64::from_be_bytes(h[9..17].try_into().ok()?),
        nonce,
        rsc: h[65..73].try_into().ok()?,
        mic: h[81..97].try_into().ok()?,
        wrapped,
    })
}

impl Message<'_> {
    /// Build M2 or M4 with a zero MIC for the caller to authenticate.
    pub(super) fn reply(&self, snonce: &[u8; 32], out: &mut [u8; REPLY]) -> usize {
        let second = self.wrapped.is_none();
        let data_len = if second { RSN.len() } else { 0 };
        out.fill(0);
        out[..7].copy_from_slice(&[
            self.version,
            3,
            0,
            (FIXED - 4 + data_len) as u8,
            2,
            if second { 1 } else { 3 },
            10,
        ]);
        out[9..17].copy_from_slice(&self.counter.to_be_bytes());
        if second {
            out[17..49].copy_from_slice(snonce);
            out[98] = data_len as u8;
            out[FIXED..].copy_from_slice(&RSN);
        }
        FIXED + data_len
    }
}
