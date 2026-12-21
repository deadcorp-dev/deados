//! Intel HD Audio 1.0a sections 3, 4 and 7. Analog playback and PCM capture.
//! Board-specific values below come from the EliteBook 8460p codec inventory.

pub mod capture;
pub mod codec;
pub mod playback;

pub const HP_CONTROLLER: u32 = 0x161c_103c;
pub const IDT_CODEC: u32 = 0x111d_7605;
pub const HP_CODEC: u32 = 0x103c_3587;
pub const RATE: u32 = 48_000;
pub const FORMAT: u16 = 0x11; // 48 kHz base, 1:1, 16-bit, two channels
pub const TAG: u8 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Profile {
    EliteBook,
    Virtual,
}

pub fn profile(device: u16, subsystem: u32) -> Option<Profile> {
    match (device, subsystem) {
        (0x1c20, HP_CONTROLLER) => Some(Profile::EliteBook),
        (0x2668 | 0x293e, 0x1100_1af4) => Some(Profile::Virtual),
        _ => None,
    }
}

/// Input descriptors precede output descriptors. Never commandeer a
/// bidirectional stream on a controller without a dedicated output.
pub fn output_offset(gcap: u16) -> Option<u64> {
    (gcap >> 12 != 0).then_some(0x80 + u64::from((gcap >> 8) & 15) * 32)
}

pub fn nodes(count: u32) -> Option<core::ops::Range<u8>> {
    let first = (count >> 16) as u8;
    let length = count as u8;
    let end = first.checked_add(length)?;
    (first > 0 && length > 0 && end <= 128).then_some(first..end)
}

pub fn pcm_supported(pcm: u32, formats: u32) -> bool {
    pcm & ((1 << 17) | (1 << 6)) == (1 << 17) | (1 << 6) && formats & 1 != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    pub pin: u8,
    pub dac: u8,
    pub select: u8,
    pub headphone: bool,
}

/// Only admit a direct, short-form connection list. Range encodings and
/// mixers require a topology walker. Do not select a microphone or HDMI.
pub fn route(
    profile: Profile,
    pin: u8,
    config: u32,
    caps: u32,
    connections: &[u8],
) -> Option<Route> {
    if caps & 0x10 == 0
        || connections.is_empty()
        || connections.len() > 4
        || connections.iter().any(|&v| v == 0 || v >= 128)
    {
        return None;
    }
    let kind = (config >> 20) & 15;
    let port = config >> 30;
    let (dac, headphone) = match profile {
        Profile::EliteBook if (pin, port, kind) == (0x0d, 2, 1) => (0x13, false),
        Profile::EliteBook if (pin, port, kind) == (0x0b, 0, 2) && caps & 0x0c == 0x0c => {
            (0x14, true)
        }
        Profile::Virtual if port != 1 && kind <= 1 => (connections[0], false),
        _ => return None,
    };
    let select = connections.iter().position(|&id| id == dac)? as u8;
    Some(Route {
        pin,
        dac,
        select,
        headphone,
    })
}

/// Program both output channels below unity where possible. The amplifier
/// step size is encoded in quarter dB minus one. Never request positive gain.
pub fn gain(caps: u32) -> Option<u8> {
    let zero = caps & 127;
    let steps = (caps >> 8) & 127;
    let quarter_db = ((caps >> 16) & 127) + 1;
    (zero <= steps).then_some(zero.saturating_sub(48u32.div_ceil(quarter_db)) as u8)
}

/// A one-second integral cycle repeats at any supported integer frequency.
/// Keep a short alert silent after its deadline even if service is late.
pub fn sample(frame: u32, frequency: u32, duration_ms: u32) -> [i16; 2] {
    if frame >= duration_ms.saturating_mul(RATE / 1000) {
        return [0; 2];
    }
    let phase = (u64::from(frame) * u64::from(frequency) % u64::from(RATE)) as i32;
    let shifted = (phase + 12000) % 48000;
    let triangle = 12000 - (shifted - 24000).abs();
    [(triangle * 2048 / 12000) as i16; 2]
}

pub const TEST_MS: u32 = 700;

/// Two short, channel-isolated tones with 100 ms of silence between them.
pub fn test_sample(frame: u32) -> [i16; 2] {
    let right = RATE * 400 / 1000;
    if frame < right {
        [sample(frame, 440, 300)[0], 0]
    } else {
        [0, sample(frame - right, 880, TEST_MS - 400)[0]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hp_routes_require_the_observed_pin_and_converter() {
        let board = profile(0x1c20, 0x161c103c).unwrap();
        assert_eq!(profile(0x1c20, 0x3587103c), None);
        let list = [0x13, 0x14, 0x1c];
        assert_eq!(
            route(board, 0xd, 0x90170110, 0x10050, &list),
            Some(Route {
                pin: 13,
                dac: 19,
                select: 0,
                headphone: false
            })
        );
        assert_eq!(route(board, 0xb, 0x0421401f, 0x10018, &list), None);
        assert_eq!(
            route(board, 0xb, 0x0421401f, 0x1001c, &list),
            Some(Route {
                pin: 11,
                dac: 20,
                select: 1,
                headphone: true
            })
        );
        assert_eq!(route(board, 0xd, 0x90170110, 0x10050, &[0x14, 0x1c]), None);
        assert_eq!(route(board, 0xc, 0x04a11020, 0x11734, &list), None);
        assert_eq!(gain(0x80027f7f), Some(111));
        assert_eq!(gain(0x02017f), None);
    }
    #[test]
    fn rejects_bad_geometry_and_unsupported_formats() {
        assert_eq!(nodes(0x007f0002), None);
        assert_eq!(nodes(0x000a0019), Some(10..35));
        assert_eq!(output_offset(0x0401), None);
        assert_eq!(output_offset(0x4401), Some(0x100));
        assert!(pcm_supported(0xe05e0, 1));
        assert!(!pcm_supported(0xe0020, 1));
        assert!(!pcm_supported(0x40040, 1));
        assert!(!pcm_supported(0xe05e0, 4));
        for list in [&[][..], &[0], &[0x81], &[2, 3, 4, 5, 6]] {
            assert!(route(Profile::Virtual, 3, 0, 16, list).is_none());
        }
    }
    #[test]
    fn test_tone_separates_channels_and_ends_in_silence() {
        let mut peaks = [0i16; 2];
        for i in 0..playback::RING_FRAMES {
            let [l, r] = test_sample(i);
            if i >= RATE * 3 / 10 {
                assert_eq!(l, 0);
            }
            if !(RATE * 4 / 10..RATE * 7 / 10).contains(&i) {
                assert_eq!(r, 0);
            }
            peaks = [peaks[0].max(l), peaks[1].max(r)];
        }
        assert_eq!(peaks, [2048, 2048]);
    }

    #[test]
    fn bounded_interleaved_tone_and_silence() {
        assert_eq!(sample(0, 1000, 1), [0; 2]);
        assert_eq!(sample(12, 1000, 1), [2048; 2]);
        assert_eq!(sample(36, 1000, 1), [-2048; 2]);
        assert_eq!(sample(60, 1000, 1), [0; 2]);
        assert_eq!(sample(12 + RATE, 1000, 3000), [2048; 2]);
    }
}
