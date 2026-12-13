//! Stereo 44.1 to 48 kHz streaming conversion for shared render clients.
type Frame = [i16; 2];

#[derive(Default, Clone, Copy)]
pub(crate) struct Converter {
    // Next output instant, in units of 1/160th of a source frame.
    phase: u32,
    last: Option<Frame>,
}
impl Converter {
    pub(crate) fn padding(&self, device: u32) -> u32 {
        // Undo the rounding at the queued tail, rounding partial source
        // frames up. A stopped stream reports exactly the submitted count.
        (device * 147).saturating_sub(self.phase).div_ceil(160)
    }

    pub(crate) fn convert(&mut self, input: &[Frame], output: &mut [Frame], silent: bool) -> usize {
        let mut written = 0;
        for &sample in input {
            let current = if silent { [0; 2] } else { sample };
            let previous = self.last.unwrap_or(current);
            while self.phase < 160 {
                let t = self.phase as i32;
                output[written] = if silent {
                    [0; 2]
                } else {
                    core::array::from_fn(|ch| {
                        let a = i32::from(previous[ch]);
                        let b = i32::from(current[ch]);
                        ((a * (160 - t) + b * t) / 160) as i16
                    })
                };
                self.phase += 147;
                written += 1;
            }
            self.phase -= 160;
            self.last = Some(current);
        }
        written
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_ratio_and_packet_independence() {
        let src: Vec<Frame> = (0..22050).map(|i| [i, -i]).collect();
        let mut expected = vec![[0; 2]; 24000];
        let mut actual = expected.clone();
        let mut whole = Converter::default();
        assert_eq!(whole.convert(&src, &mut expected, false), 24000);
        for size in [1, 17, 147, 480, 4096] {
            let mut stream = Converter::default();
            let mut total = 0;
            let mut submitted = 0;
            for packet in src.chunks(size) {
                total += stream.convert(packet, &mut actual[total..], false);
                submitted += packet.len();
                assert_eq!(stream.padding(total as u32), submitted as u32);
            }
            assert_eq!(total, 24000);
            assert_eq!(actual, expected);
        }
    }
    #[test]
    fn partial_consumption_and_silent_packets() {
        let mut stream = Converter::default();
        let mut scratch = [[1; 2]; 162];
        let edge = [i16::MIN, i16::MAX];
        let n = stream.convert(&[edge], &mut scratch, false);
        assert_eq!(n, 2);
        assert_eq!(&scratch[..n], &[edge, edge]);
        assert_eq!(stream.padding(1), 1);
        assert_eq!(stream.padding(0), 0);
        let n = stream.convert(&[edge; 146], &mut scratch, true);
        assert_eq!(n, 158);
        assert!(scratch[..n].iter().all(|&x| x == [0; 2]));
        assert_eq!(stream.phase, 0);
    }
}
