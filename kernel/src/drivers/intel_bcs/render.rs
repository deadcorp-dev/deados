//! Experimental offscreen RCS DMA. Never give the engine a desktop surface.
//! Keep the CPU snapshot separate from the published pages across requests.
use super::{DmaBuffer, DmaPool, Engine, PhysicalMemory, Port, engine::rcs::Memory, flush_lines};
use core::ptr;
use deados_kernel::graphics::intel_3d::{
    Case,
    ring::{
        BYTES, Backing, CANVAS_FENCE, CANVAS_PAGES, Canvas, Error, FENCE_OFFSET, OUTPUT_OFFSET,
        Plan,
    },
};

pub(super) struct Render {
    dma: DmaBuffer<Canvas>,
    staging: DmaBuffer<Canvas>,
    boot: bool,
    resident: Option<u32>,
    reuse: bool,
}

pub(super) fn run(
    owner: &mut Engine<Port>,
    pool: &mut DmaPool,
    memory: &mut PhysicalMemory<'_>,
) -> Result<Render, &'static str> {
    let mut render = Render {
        dma: pool.allocate(memory, 32)?,
        // The pool owns both zeroed runs for this boot. Only dma is ever
        // published. No runtime allocation or address change is permitted.
        staging: pool.allocate(memory, 64)?,
        boot: true,
        resident: None,
        reuse: false,
    };
    owner.render_checkpoint(&mut render)?;
    render.boot = false;
    Ok(render)
}

impl Render {
    pub(super) fn retire(&mut self, pid: u32) {
        if self.resident == Some(pid) {
            self.resident = None;
        }
    }

    pub(super) fn draw(
        &mut self,
        owner: &mut Engine<Port>,
        pid: u32,
        case: Case,
        rgb: &mut [u8],
    ) -> Result<Option<u32>, &'static str> {
        let shaded = matches!(case,Case::Batch(b) if b.shaded());
        let stride = if shaded { 4 } else { 3 };
        let rgba = matches!(case,Case::Batch(b) if b.keeps_alpha());
        if rgb.len() != stride * case.side().pow(2) + if rgba { 512 } else { 0 } {
            return Ok(None);
        }
        // A rejected or failed transaction leaves no reusable state.
        self.reuse = self.resident.take() == Some(pid);
        let Some(sequence) = owner.render_scene(self, case)? else {
            return Ok(None);
        };
        self.resident = Some(pid);
        // SAFETY: both zeroed layouts start color at OUTPUT_OFFSET. Only
        // read the verified prefix for this request, under exclusive ownership.
        let snapshot = unsafe { &*self.staging.as_ptr() };
        if let Case::Batch(batch) = case
            && rgba
        {
            return Ok(batch.copy_rgba(snapshot.colors(), rgb).map(|()| sequence));
        }
        if shaded {
            for (out, pixel) in rgb.chunks_exact_mut(4).zip(snapshot.colors()) {
                out.copy_from_slice(&pixel.to_le_bytes());
            }
        } else {
            for (out, pixel) in rgb.chunks_exact_mut(3).zip(snapshot.colors()) {
                let [b, g, r, _] = pixel.to_le_bytes();
                out[0] = r;
                out[1] = g;
                out[2] = b;
            }
        }
        Ok(Some(sequence))
    }
}

impl Memory for Render {
    fn trace(&self, detail: core::fmt::Arguments<'_>) {
        if self.boot {
            crate::drivers::bootlog::line(format_args!("deados: Gen6 RCS {detail}"));
        } else {
            use core::fmt::Write;
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: Gen6 RCS {detail}"
            );
        }
    }

    fn address(&self) -> u64 {
        self.dma.bus_address()
    }

    fn canvas_capacity(&self) -> bool {
        true
    }

    fn stage<const P: usize>(
        &mut self,
        plan: &Plan<P>,
        case: Case,
        first: bool,
    ) -> Result<(), Error> {
        if self.boot {
            self.trace(format_args!("staging {case:?}"));
        }
        // SAFETY: exclusive CPU image. On subsequent scenes the engine has
        // completed, stopped and flushed. Leave the published HWS untouched.
        let bytes = P * 4096;
        // SAFETY: the two plan layouts fit the aligned, zero-initialized
        // Canvas allocation. Only the chosen layout is borrowed at a time.
        unsafe {
            let (_, upload) = if P == CANVAS_PAGES {
                plan.stage_upload(&mut *self.staging.as_ptr(), case, first, self.reuse)?
            } else if bytes == BYTES {
                plan.stage_upload(
                    &mut *self.staging.as_ptr().cast::<Backing>(),
                    case,
                    first,
                    self.reuse,
                )?
            } else {
                return Err(Error::Placement);
            };
            upload.ranges(|offset, length| {
                ptr::copy_nonoverlapping(
                    self.staging.as_ptr().cast::<u8>().add(offset),
                    self.dma.as_ptr().cast::<u8>().add(offset),
                    length,
                );
                flush_lines(&self.dma, offset, length);
            });
        }
        Ok(())
    }

    fn completion(&self, pages: usize) -> u64 {
        const _: () = assert!(FENCE_OFFSET % 64 == 0 && FENCE_OFFSET + 64 <= BYTES);
        const _: () = assert!(CANVAS_FENCE % 64 == 0 && CANVAS_FENCE + 64 <= size_of::<Canvas>());
        let offset = if pages == CANVAS_PAGES {
            CANVAS_FENCE
        } else {
            FENCE_OFFSET
        };
        flush_lines(&self.dma, offset, 64);
        // SAFETY: naturally aligned final QWord in the pinned sync page.
        unsafe {
            self.dma
                .as_ptr()
                .cast::<u8>()
                .add(offset)
                .cast::<u64>()
                .read_volatile()
        }
    }

    fn verify<const P: usize>(&self, plan: &Plan<P>, case: Case) -> Result<(), Error> {
        let bytes = P * 4096;
        if bytes != BYTES && bytes != size_of::<Canvas>() {
            return Err(Error::Placement);
        }
        // SAFETY: the owner stopped the parser, observed idle and completed
        // a sync flush. The display owner serializes staging and readback.
        // Keep the original CPU commands for comparison on a rejected tile.
        // Never read the device-owned status page. Only flush the read-only
        // command/state pages if an overlap mismatch requires comparing them.
        flush_lines(&self.dma, OUTPUT_OFFSET, bytes - OUTPUT_OFFSET);
        unsafe {
            ptr::copy_nonoverlapping(
                self.dma.as_ptr().cast::<u8>().add(OUTPUT_OFFSET),
                self.staging.as_ptr().cast::<u8>().add(OUTPUT_OFFSET),
                bytes - OUTPUT_OFFSET,
            );
            // As in stage, the selected image fits the entire pinned run.
            if P == CANVAS_PAGES {
                self.inspect(plan, &*self.staging.as_ptr(), case)
            } else {
                self.inspect(plan, &*self.staging.as_ptr().cast::<Backing>(), case)
            }
        }
    }
}

impl Render {
    fn inspect<const P: usize, const N: usize>(
        &self,
        plan: &Plan<P>,
        snapshot: &Backing<N>,
        case: Case,
    ) -> Result<(), Error> {
        let result = plan.inspect_device(snapshot, case, |error| {
            self.trace(format_args!("{case:?} mismatch {error:x?}"));
            if let Case::Batch(batch) = case {
                let (bad, expected, actual) = snapshot.batch_differences(batch);
                self.trace(format_args!(
                    "bad colors={bad} depth near/far/clear/invalid expected={expected:?} actual={actual:?}"
                ));
            }
        });
        if result == Err(Error::Overlap) {
            flush_lines(&self.dma, 4096, OUTPUT_OFFSET - 4096);
            // SAFETY: the ring, batch and state pages are initialized,
            // cache-flushed and idle. Compare only these read-only inputs
            // while the owner still excludes staging and new submissions.
            let unchanged = unsafe {
                let len = OUTPUT_OFFSET - 4096;
                let commands = self.dma.as_ptr().cast::<u8>().add(4096);
                let original = self.staging.as_ptr().cast::<u8>().add(4096);
                core::slice::from_raw_parts(commands, len)
                    == core::slice::from_raw_parts(original, len)
            };
            if !unchanged {
                return Err(Error::Guard);
            }
        }
        let [red, green, clear] = result?;
        if self.boot {
            self.trace(format_args!(
                "verified {case:?} red={red} green={green} clear={clear}"
            ));
        }
        Ok(())
    }
}
