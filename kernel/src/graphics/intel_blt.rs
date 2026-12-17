//! Sandy Bridge PRM Vol 1 Part 5, SRC_COPY_BLT (pp. 32-33) and BR14.
//! Encoding only. A packet is not a submission or a completion fence.
//! This layer cannot program the ring, change mappings or enable DMA.
pub mod scratch;

use super::{
    render::{Blit, DirectCopy},
    surface::Layout,
};

/// Linear surface in graphics address space. The eventual submission owner
/// must supply pinned, non-aliased GGTT ranges, never user addresses.
#[derive(Clone, Copy)]
pub struct Linear {
    pub offset: u32,
    pub mapped_bytes: u32,
    pub layout: Layout,
}

impl Linear {
    fn end(self) -> Option<u64> {
        let end = u64::from(self.offset) + u64::from(self.mapped_bytes);
        if self.offset % 4 != 0
            || self.layout.bytes() > self.mapped_bytes as usize
            || self.layout.pitch() > i16::MAX as usize
            || end > 1 << 32
        {
            return None;
        }
        Some(end)
    }
}

/// Encode only forward copies with distinct backing ranges. Any operation
/// without an exact representation stays on the software path.
pub fn copy(src: Linear, dst: Linear, command: Blit) -> Option<[u32; 6]> {
    let source_end = src.end()?;
    let target_end = dst.end()?;
    if source_end > u64::from(dst.offset) && target_end > u64::from(src.offset) {
        return None;
    }
    let rect = command.validate(src.layout, dst.layout).ok()??;
    let plan = DirectCopy::plan(command, src.layout, dst.layout, rect)?;
    // BR14 reserves the high three bits of each half. Width is in bytes.
    if plan.bytes > 0x1fff || plan.rows > 0x1fff {
        return None;
    }
    Some([
        (2 << 29) | (0x43 << 22) | (3 << 20) | 4,
        (3 << 24) | (0xcc << 16) | dst.layout.pitch() as u32,
        (plan.rows as u32) << 16 | plan.bytes as u32,
        dst.offset.checked_add(u32::try_from(plan.to).ok()?)?,
        src.layout.pitch() as u32,
        src.offset.checked_add(u32::try_from(plan.from).ok()?)?,
    ])
}

pub const BATCH_END: u32 = 0x0a << 23;

/// Build one QWord-sized batch for two distinct linear
/// allocations. Staging memory must not be visible to a running engine.
/// Publish only the returned prefix. Until the last rectangle validates,
/// even a reused buffer starts with MI_BATCH_BUFFER_END.
pub fn copy_batch<'a>(
    src: Linear,
    dst: Linear,
    commands: &[Blit],
    staging: &'a mut [u32],
) -> Option<&'a [u32]> {
    *staging.first_mut()? = BATCH_END;
    let packets = commands.len().checked_mul(6)?;
    let words = staging.get_mut(..packets.checked_add(2)?)?;
    let (first, rest) = commands.split_first()?;
    let first = copy(src, dst, *first)?;
    for (out, command) in words[6..packets].chunks_exact_mut(6).zip(rest) {
        out.copy_from_slice(&copy(src, dst, *command)?);
    }
    words[packets..].copy_from_slice(&[BATCH_END, 0]);
    words[..6].copy_from_slice(&first);
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{
        render::RasterOp,
        surface::{Format, Rect, Surface},
    };

    fn image(offset: u32, pitch: usize) -> Linear {
        Linear {
            offset,
            mapped_bytes: (pitch * 4) as u32,
            layout: Layout::new(6, 4, pitch, Format::Bgrx).unwrap(),
        }
    }

    fn op() -> Blit {
        Blit {
            source: Rect {
                left: 1,
                top: 0,
                right: 6,
                bottom: 4,
            },
            target: Rect {
                left: -1,
                top: -1,
                right: 4,
                bottom: 3,
            },
            op: RasterOp::Copy,
        }
    }

    #[test]
    fn batch_ends_on_a_qword_and_never_exposes_partial_work() {
        let (src, dst) = (image(0x1000, 32), image(0x2000, 28));
        let mut words = [!0; 16];
        let mut other = op();
        other.target.left += 2;
        other.target.right += 2;
        let commands = [op(), other];
        let batch = copy_batch(src, dst, &commands, &mut words).unwrap();
        assert_eq!(&batch[..6], &copy(src, dst, op()).unwrap());
        assert_eq!(&batch[6..12], &copy(src, dst, other).unwrap());
        assert_eq!(&batch[12..], &[0x0500_0000, 0]);
        assert_eq!(words[14..], [!0; 2]);
        other.op = RasterOp::Xor;
        assert!(copy_batch(src, dst, &[op(), other], &mut words).is_none());
        assert_eq!(words[0], BATCH_END);
        assert!(copy_batch(src, dst, &[], &mut words).is_none());
        for n in 0..14 {
            assert!(copy_batch(src, dst, &commands, &mut words[..n]).is_none());
        }
    }

    #[test]
    fn clipped_packet_and_cpu_agree_on_bytes_and_padding() {
        let (src, dst) = (image(0x1000, 32), image(0x2000, 28));
        let packet = copy(src, dst, op()).unwrap();
        assert_eq!(
            packet,
            [0x50f00004, 0x03cc001c, 0x00030010, 0x2000, 32, 0x1028]
        );
        let input = core::array::from_fn::<_, 128, _>(|i| i as u8);
        let mut screen = [0xaa; 112];
        let mut expected = screen;
        for row in 0..3 {
            expected[row * 28..row * 28 + 16].copy_from_slice(&input[40 + row * 32..56 + row * 32]);
        }
        assert_eq!(
            Surface::bind(&mut screen, dst.layout)
                .unwrap()
                .blit(&input, src.layout, op()),
            Ok(12)
        );
        assert_eq!(screen, expected);
    }

    #[test]
    fn no_truncation_or_fallback_misrepresentation() {
        let (src, dst) = (image(0x1000, 32), image(0x2000, 28));
        for bad in [
            Linear { offset: 1, ..src },
            Linear {
                mapped_bytes: 127,
                ..src
            },
            Linear {
                offset: 0xffff_ffc0,
                ..src
            },
            image(0x1ffc, 32),
            image(0x3000, 32768),
        ] {
            assert!(copy(bad, dst, op()).is_none());
        }
        assert!(
            copy(
                src,
                dst,
                Blit {
                    op: RasterOp::Xor,
                    ..op()
                }
            )
            .is_none()
        );
        let mut scaled = op();
        scaled.target.right += 1;
        assert!(copy(src, dst, scaled).is_none());
        let wide = Linear {
            layout: Layout::new(2048, 1, 8192, Format::Bgrx).unwrap(),
            mapped_bytes: 8192,
            offset: 0,
        };
        let full = Rect {
            left: 0,
            top: 0,
            right: 2048,
            bottom: 1,
        };
        assert!(
            copy(
                wide,
                Linear {
                    offset: 8192,
                    ..wide
                },
                Blit {
                    source: full,
                    target: full,
                    op: RasterOp::Copy
                }
            )
            .is_none()
        );
    }
}
