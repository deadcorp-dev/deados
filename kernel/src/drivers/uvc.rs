//! Chicony 04f2:b230, USB Video Class 1.0. One uncompressed YUY2 mode.
//! Parse the complete configuration before sending any class requests.
pub const BYTES: usize = deados_abi::CAMERA_BYTES;
const INTERVAL: u32 = 666_666; // 15 frames/s in 100 ns units
const PACKETS: [u16; 6] = [128, 256, 800, 0x0b20, 0x1320, 0x1400];

pub fn supported(mut bytes: &[u8]) -> bool {
    if bytes.len() < 9
        || bytes[..2] != [9, 2]
        || bytes[4..6] != [2, 1]
        || usize::from(u16::from_le_bytes([bytes[2], bytes[3]])) != bytes.len()
    {
        return false;
    }
    let mut interface = 0;
    let mut version = false;
    let mut stream = false;
    let mut yuy2 = false;
    let mut mode = false;
    let mut endpoints = 0;
    while !bytes.is_empty() {
        let n = usize::from(bytes[0]);
        if n < 2 || n > bytes.len() {
            return false;
        }
        let (d, rest) = bytes.split_at(n);
        bytes = rest;
        match d[1] {
            4 => {
                if n != 9 || interface >= 8 {
                    return false;
                }
                let expected = match interface {
                    0 => [0, 0, 1, 14, 1, 0],
                    1 => [1, 0, 0, 14, 2, 0],
                    i => [1, i - 1, 1, 14, 2, 0],
                };
                if d[2..8] != expected {
                    return false;
                }
                interface += 1;
            }
            5 if interface >= 2 => {
                if n != 7
                    || interface != endpoints + 3
                    || d[2..4] != [0x81, 5]
                    || d[6] != 1
                    || u16::from_le_bytes([d[4], d[5]]) != PACKETS[endpoints as usize]
                {
                    return false;
                }
                endpoints += 1;
            }
            36 if interface == 1 && d.get(2) == Some(&1) => {
                version = n == 13 && d[3..5] == [0, 1] && d[11..13] == [1, 1];
            }
            36 if interface == 2 && n >= 3 => match d[2] {
                1 => stream = n >= 13 && d[6] == 0x81,
                4 => {
                    yuy2 = n == 27
                        && d[3] == 1
                        && d[21] == 16
                        && d[5..21] == *b"YUY2\0\0\x10\0\x80\0\0\xaa\x00\x38\x9b\x71"
                }
                5 if yuy2 && n >= 30 && d[3] == 4 => {
                    mode = d[5..9] == [64, 1, 240, 0]
                        && d[17..21] == (BYTES as u32).to_le_bytes()
                        && n == 26 + 4 * usize::from(d[25])
                        && d[26..].chunks_exact(4).any(|x| x == INTERVAL.to_le_bytes());
                }
                6 => yuy2 = false,
                _ => {}
            },
            _ => {}
        }
    }
    version && stream && mode && endpoints == 6
}

pub fn probe() -> [u8; 26] {
    let mut p = [0; 26];
    p[..4].copy_from_slice(&[1, 0, 1, 4]);
    p[4..8].copy_from_slice(&INTERVAL.to_le_bytes());
    p
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub alternate: u8,
    pub packet: u32,
    pub mult: u32,
}
impl Endpoint {
    pub fn negotiated(p: &[u8; 26]) -> Option<Self> {
        if p[2..8] != probe()[2..8] || p[18..22] != (BYTES as u32).to_le_bytes() {
            return None;
        }
        let size = u32::from_le_bytes(p[22..26].try_into().unwrap());
        // A high-speed microframe spans 1250 units of 100 ns.
        // Every payload needs at least the two framing bytes.
        if size
            .saturating_sub(2)
            .saturating_mul(INTERVAL.div_ceil(1250))
            < BYTES as u32
        {
            return None;
        }
        for (i, bits) in PACKETS.into_iter().enumerate() {
            let packet = u32::from(bits & 2047);
            let mult = u32::from(bits >> 11) + 1;
            if size <= packet * mult {
                return Some(Self {
                    alternate: i as u8 + 1,
                    packet,
                    mult,
                });
            }
        }
        None
    }

    /// EHCI 1.0 section 3.3. Page-aligned data, eight microframes.
    /// The caller sets the next link to the existing interrupt schedule.
    pub fn itd(self, address: u8, data: u32) -> [u32; 16] {
        let mut words = [0; 16];
        let length = self.packet * self.mult;
        for i in 0..8 {
            words[1 + i] = (1 << 31) | (length << 16) | (i as u32 * length);
        }
        for i in 0..7 {
            words[9 + i] = data + (i.min(5) as u32 * 4096);
        }
        words[9] |= 1 << 8 | u32::from(address);
        words[10] |= 1 << 11 | self.packet;
        words[11] |= self.mult;
        words
    }
}

#[derive(Default)]
pub struct Frame {
    fid: Option<u8>,
    used: usize,
    discard: bool,
}
impl Frame {
    pub fn lost(&mut self) {
        self.used = 0;
        self.discard = true;
    }

    /// A frame becomes visible only after a complete, error-free EOF.
    /// Ignore the remainder of a damaged frame until the FID flips.
    pub fn packet(&mut self, data: &[u8], dst: &mut [u8]) -> bool {
        if data.is_empty() {
            return false;
        }
        if data.len() < 2 {
            self.lost();
            return false;
        }
        let flags = data[1];
        let fid = flags & 1;
        if self.fid != Some(fid) {
            self.fid = Some(fid);
            self.used = 0;
            self.discard = false;
        }
        let header = usize::from(data[0]);
        let min = 2 + if flags & 4 != 0 { 4 } else { 0 } + if flags & 8 != 0 { 6 } else { 0 };
        if self.discard
            || flags & 0x40 != 0
            || header < min
            || header > data.len()
            || dst.len() != BYTES
            || data.len() - header > BYTES - self.used
        {
            self.lost();
            return false;
        }
        let end = self.used + data.len() - header;
        dst[self.used..end].copy_from_slice(&data[header..]);
        self.used = end;
        if flags & 2 == 0 {
            return false;
        }
        self.discard = true;
        self.used == BYTES
    }
}

#[cfg(test)]
mod tests;
