//! One paired replay per private lab request. The desktop is stopped
//! throughout the pair. Neither path changes the retained image or damage.
use super::{Display, EMPTY};
use deados_abi::LabDisplayCopy;

// Intel SDM Vol 2, RDTSC. Drain preceding scanout stores and keep later
// work on the far side of the timestamp. Also act as a compiler barrier.
fn stamp() -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: MFENCE and LFENCE are available on the AMD64 baseline.
    unsafe {
        core::arch::asm!("mfence", "lfence", "rdtsc", "lfence",
            out("eax") lo, out("edx") hi, options(nostack, preserves_flags));
    }
    (u64::from(hi) << 32) | u64::from(lo)
}

impl Display {
    /// One offscreen scene per request while the compositor is quiescent.
    /// Include wake, staging, execution, shutdown, verification and RGB copy.
    pub(crate) fn render_offscreen<const N: usize>(
        &mut self,
        case: deados_kernel::graphics::intel_3d::Case,
        frame: &mut deados_abi::LabRenderScene<N>,
    ) -> Option<()> {
        self.lab_frame()?;
        if self.start.is_some() || frame.frequency == 0 {
            return None;
        }
        let blitter = self.blitter.as_mut()?;
        let start = stamp();
        match blitter.draw(case, &mut frame.rgb)? {
            Ok(sequence) => {
                frame.ticks = stamp().checked_sub(start)?;
                frame.sequence = sequence;
                Some(())
            }
            Err(reason) => {
                self.retire_blitter(reason);
                None
            }
        }
    }

    pub(crate) fn lab_copy(&mut self, choice: u64, frequency: u64) -> Option<LabDisplayCopy> {
        self.lab_frame()?;
        self.blitter.as_ref()?;
        let (width, height) = self.dimensions();
        if choice >= 4
            || self.start.is_some()
            || self.viewport.is_some()
            || !(640..=1366).contains(&width)
            || !(400..=768).contains(&height)
        {
            return None;
        }
        let (w, h) = if choice & 2 == 0 {
            (width, height)
        } else {
            (640, 400)
        };
        let x = (width - w) / 2;
        let y = (height - h) / 2;
        let end = (y + h) as usize;
        let mut rows = [EMPTY; 768];
        rows[y as usize..end].fill((x as u16, (x + w) as u16));
        let mut result = LabDisplayCopy {
            frequency,
            width,
            height,
            copy_width: w,
            copy_height: h,
            ..LabDisplayCopy::default()
        };
        let cpu = |display: &Self, first: usize| {
            for row in first..end {
                let i = row * width as usize + x as usize;
                display.scanout(x, row as u32, &display.back[i..i + w as usize]);
            }
        };
        for accelerated in [choice & 1 != 0, choice & 1 == 0] {
            let start = stamp();
            if accelerated {
                let blitter = self.blitter.as_mut()?;
                let before = blitter.sequence();
                let copied = match blitter.present(
                    self.head.target(),
                    self.back,
                    &rows[..height as usize],
                ) {
                    Ok(Some(r)) if r.start == y as usize && r.end <= end && !r.is_empty() => r,
                    Ok(None) => return None,
                    failure => {
                        self.retire_blitter(failure.err().unwrap_or("BCS invalid copy range"));
                        cpu(self, y as usize);
                        return None;
                    }
                };
                result.submissions = u32::try_from(blitter.sequence().checked_sub(before)?).ok()?;
                result.gpu_rows = copied.len() as u32;
                // Include the normal CPU remainder in the accelerated time.
                cpu(self, copied.end);
                result.accelerated_ticks = stamp().checked_sub(start)?;
            } else {
                cpu(self, y as usize);
                result.cpu_ticks = stamp().checked_sub(start)?;
            }
            // Sparse readback is outside the timed interval. A replay of
            // identical pixels is a consistency check, not a transfer proof.
            for row in [y, y + h / 2, y + h - 1] {
                for col in [x, x + w / 2, x + w - 1] {
                    // SAFETY: bounded by the current unscaled, owned plane.
                    let visible = unsafe { self.address(col, row).read_volatile() };
                    let expected = self.back[(row * width + col) as usize];
                    if visible & 0x00ff_ffff != expected & 0x00ff_ffff {
                        self.retire_blitter("BCS scanout mismatch");
                        cpu(self, y as usize);
                        return None;
                    }
                }
            }
        }
        Some(result)
    }
}
