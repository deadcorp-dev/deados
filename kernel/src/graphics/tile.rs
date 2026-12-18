//! Private, synchronous tile transport for graphics providers. Capture
//! the descriptor separately from its in/out frame. Never accept device
//! addresses, command streams, diagnostic scenes or arbitrary batches.
use deados_abi as abi;

#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub tag: u64,
    pub address: u64,
    pub bytes: u64,
}

impl Request {
    pub fn texture(words: &[u32]) -> Option<Self> {
        let request = Self::decode(words)?;
        matches!(
            request.tag,
            abi::LAB_RGBA_TAG
                | abi::LAB_RGBA_LINEAR_TAG
                | abi::LAB_PROJECT_TAG
                | abi::LAB_PROJECT_LINEAR_TAG
                | abi::LAB_PROJECT_TRUNC_TAG
        )
        .then_some(request)
    }

    pub fn decode(words: &[u32]) -> Option<Self> {
        let &[lo, hi, ptr, upper, size] = words else {
            return None;
        };
        let tag = u64::from(lo) | (u64::from(hi) << 32);
        let address = u64::from(ptr) | (u64::from(upper) << 32);
        let bytes = match tag {
            t if t >> 48 == abi::LAB_TRIANGLE_TAG >> 48 => size_of::<abi::LabRenderScene>(),
            // Wide coverage uses exactly one primitive, never a mesh.
            t if t == abi::LAB_CANVAS_TAG | 1 || t == abi::LAB_RASTER_TAG => {
                size_of::<abi::LabRenderCanvas>()
            }
            abi::LAB_SHADE_TAG | abi::LAB_WORDS_TAG | abi::LAB_PAIR_TAG => {
                size_of::<abi::LabShadedCanvas>()
            }
            abi::LAB_RGBA_TAG
            | abi::LAB_RGBA_LINEAR_TAG
            | abi::LAB_PROJECT_TAG
            | abi::LAB_PROJECT_LINEAR_TAG
            | abi::LAB_PROJECT_TRUNC_TAG => size_of::<abi::LabRgbaCanvas>(),
            _ => return None,
        } as u64;
        if address == 0 || bytes != u64::from(size) {
            return None;
        }
        address.checked_add(bytes)?;
        Some(Self {
            tag,
            address,
            bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stored_windows_only_accept_rgba_draws() {
        let mut args = [0, (abi::LAB_RGBA_TAG >> 32) as u32, 4096, 0, 16920];
        assert!(Request::texture(&args).is_some());
        assert!(Request::texture(&args[..4]).is_none());
        args[1] = (abi::LAB_WORDS_TAG >> 32) as u32;
        args[4] = 16408;
        assert!(Request::decode(&args).is_some());
        assert!(Request::texture(&args).is_none());
    }
    #[test]
    fn exact_frame_for_each_operation() {
        for (tag, bytes) in [
            (abi::LAB_TRIANGLE_TAG | 0x0123_4567_89ab, 3096),
            (abi::LAB_CANVAS_TAG | 1, 12312),
            (abi::LAB_RASTER_TAG, 12312),
            (abi::LAB_SHADE_TAG, 16408),
            (abi::LAB_WORDS_TAG, 16408),
            (abi::LAB_PAIR_TAG, 16408),
            (abi::LAB_RGBA_TAG, 16920),
            (abi::LAB_RGBA_LINEAR_TAG, 16920),
            (abi::LAB_PROJECT_TAG, 16920),
            (abi::LAB_PROJECT_LINEAR_TAG, 16920),
            (abi::LAB_PROJECT_TRUNC_TAG, 16920),
        ] {
            let mut words = [tag as u32, (tag >> 32) as u32, 0x1000, 1, bytes];
            assert_eq!(
                Request::decode(&words),
                Some(Request {
                    tag,
                    address: 0x1_0000_1000,
                    bytes: bytes.into()
                })
            );
            for wrong in [0, bytes - 1, bytes + 1, u32::MAX] {
                words[4] = wrong;
                assert!(Request::decode(&words).is_none());
            }
        }
    }

    #[test]
    fn no_lab_commands_or_wrapping_ranges() {
        let mut words = [0, (abi::LAB_RASTER_TAG >> 32) as u32, 0, 0, 12312];
        assert!(Request::decode(&words).is_none());
        words[2..4].fill(u32::MAX);
        assert!(Request::decode(&words).is_none());
        words[3] = 0;
        assert!(Request::decode(&words[..4]).is_none());
        assert!(Request::decode(&[0; 6]).is_none());
        for tag in [
            0,
            1,
            2,
            abi::LAB_LOG,
            abi::LAB_SCREEN,
            abi::LAB_DISPLAY_COPY,
            abi::LAB_BATCH_TAG | 1,
            abi::LAB_CANVAS_TAG,
            abi::LAB_CANVAS_TAG | 2,
            abi::LAB_RASTER_TAG | 1,
            abi::LAB_PAIR_TAG | 1,
            u64::MAX,
        ] {
            words[0] = tag as u32;
            words[1] = (tag >> 32) as u32;
            for size in [3096, 12312, 16408, 16920] {
                words[4] = size;
                assert!(Request::decode(&words).is_none());
            }
        }
    }
}
