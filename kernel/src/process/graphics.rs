//! The BSP owns the engine, allocator and desktop for the duration of a
//! dispatch. No user pointer or mutable window reference escapes capture.
use super::{Display, PhysicalMemory, Serial, Session, World, physical};
use core::fmt::Write;
use deados_abi::graphics as op;
use deados_kernel::{
    graphics::{
        device::{Error, Graphics, Result},
        memory::Pool,
        render::{Blit, RasterOp},
        scheduler::{Command, Presenter},
        surface::{Format, Layout, Rect},
    },
    memory::FrameRun,
};

pub(super) type Engine = Graphics<Pages>;
pub(super) struct Pages(FrameRun);

impl AsRef<[u8]> for Pages {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: this loan owns every page, below the direct-window limit.
        unsafe {
            core::slice::from_raw_parts(
                physical::window::<u8>(self.0.address()),
                self.0.pages() * 4096,
            )
        }
    }
}
impl AsMut<[u8]> for Pages {
    fn as_mut(&mut self) -> &mut [u8] {
        // SAFETY: there are no device or userspace aliases of the run.
        unsafe {
            core::slice::from_raw_parts_mut(
                physical::window::<u8>(self.0.address()),
                self.0.pages() * 4096,
            )
        }
    }
}
impl Pool<Pages> for PhysicalMemory<'_> {
    fn reserve(&mut self, pages: usize) -> Option<Pages> {
        let run = self.allocate_run(pages).ok()?;
        if run
            .address()
            .checked_add(run.pages() as u64 * 4096)
            .is_none_or(|end| end > deados_kernel::memory::MANAGED_BYTES)
        {
            self.release_run(run)
                .expect("unpublished graphics allocation");
            return None;
        }
        // Initialize raw storage before lending out even a shared byte slice.
        unsafe {
            core::ptr::write_bytes(physical::window::<u8>(run.address()), 0, pages * 4096);
        }
        Some(Pages(run))
    }
    fn release(&mut self, pages: Pages) {
        self.release_run(pages.0)
            .expect("exclusive graphics allocation");
    }
}

struct Desktop<'a> {
    gui: &'a mut Session<'static>,
    display: &'a mut Display,
    changed: bool,
}

impl Presenter for Desktop<'_> {
    fn present(
        &mut self,
        owner: u32,
        window: u32,
        bytes: &[u8],
        layout: Layout,
        blit: Blit,
    ) -> Result<()> {
        if !self.display.online() {
            return Err(Error::Lost);
        }
        self.gui
            .present_client(owner, window, bytes, layout, blit)?;
        self.changed = true;
        Ok(())
    }
}

fn status(error: Error) -> u32 {
    match error {
        Error::InvalidHandle | Error::InvalidParameter => 0xc000000d,
        Error::NoMemory => 0xc0000017,
        Error::Busy => 0x80000011,
        Error::Timeout => 0xc00000b5,
        Error::Lost => 0xc00002b6,
        Error::Unsupported => 0xc00000bb,
        Error::Access => 0xc0000022,
    }
}

fn rect(words: &[u32]) -> Rect {
    Rect {
        left: words[0] as i32,
        top: words[1] as i32,
        right: words[2] as i32,
        bottom: words[3] as i32,
    }
}

fn pair(lo: u32, hi: u32) -> u64 {
    u64::from(lo) | (u64::from(hi) << 32)
}

impl World {
    pub(super) fn service_graphics(&mut self) {
        let mut desktop = Desktop {
            gui: &mut self.gui,
            display: &mut self.display,
            changed: false,
        };
        self.graphics
            .service(&mut self.memory, &mut desktop, self.clock.milliseconds(), 8);
        if desktop.changed {
            self.present_desktop();
        }
    }

    pub(super) fn retire_graphics(&mut self, slot: usize) {
        let owner = self.pids[slot];
        let count = self.graphics.handle_count(owner);
        if count == 0 {
            return;
        }
        self.graphics.terminate(&mut self.memory, owner);
        let usage = self.graphics.usage();
        let _ = writeln!(
            Serial::emergency(),
            "deados: graphics exit pid={owner} retired={count} remaining={} resident={} pins={}",
            self.graphics.handle_count(owner),
            usage.resident,
            usage.pins
        );
    }

    pub(crate) fn graphics_call(&mut self, slot: usize, code: u64, address: u64, size: u64) -> u64 {
        let mut raw = [0; op::MAX_WORDS * 4];
        if size > raw.len() as u64 || size % 4 != 0 {
            return 0xc000000d_00000000;
        }
        let input = &mut raw[..size as usize];
        if size != 0 && self.capture_user(slot, address, input).is_err() {
            return 0xc0000005_00000000;
        }
        let mut words = [0; op::MAX_WORDS];
        for (dst, bytes) in words.iter_mut().zip(input.chunks_exact(4)) {
            *dst = u32::from_le_bytes(bytes.try_into().unwrap());
        }
        let words = &words[..input.len() / 4];
        let result = if code == op::RENDER_TILE {
            self.render_tile(slot, words)
        } else {
            self.request(self.pids[slot], code, words)
        };
        match result {
            Ok(value) => u64::from(value),
            Err(error) => u64::from(status(error)) << 32,
        }
    }

    fn render_tile(&mut self, slot: usize, words: &[u32]) -> Result<u32> {
        use deados_kernel::graphics::tile::Request;
        let tile = Request::decode(words).ok_or(Error::InvalidParameter)?;
        // The BSP owns the display for the whole call. A previous client
        // may have retired the engine since this client queried it.
        if !self.display.tile_renderer() {
            return Err(Error::Unsupported);
        }
        let written = self.render_scene(slot, tile.tag, tile.address, tile.bytes)
            .ok_or(Error::InvalidParameter)?;
        Ok(written as u32)
    }

    fn request(&mut self, owner: u32, code: u64, words: &[u32]) -> Result<u32> {
        let g = &mut self.graphics;
        match (code, words) {
            (op::TILE_VERSION, []) => {
                return Ok(if self.display.tile_renderer() { op::TILE_V1 } else { 0 });
            }
            (op::COUNT, [1]) => return Ok(self.display.adapters().capacity() as u32),
            (op::COUNT, []) => return Ok(self.display.adapters().enumerate().count() as u32),
            (op::INFO, [i, field]) => {
                let a = self
                    .display
                    .adapters()
                    .enumerate()
                    .nth(*i as usize)
                    .ok_or(Error::InvalidParameter)?;
                return match field {
                    0 => Ok(a.luid() as u32),
                    1 => Ok((a.luid() >> 32) as u32),
                    2 => Ok(u32::from(!a.software_render())),
                    _ => Err(Error::InvalidParameter),
                };
            }
            (op::OPEN, [lo, hi]) => {
                let a = self
                    .display
                    .adapters()
                    .enumerate()
                    .find(|a| a.luid() == pair(*lo, *hi))
                    .ok_or(Error::InvalidParameter)?;
                return g.open(owner, a);
            }
            (op::ADAPTER_TYPE, [a]) => {
                let adapter = g.adapter(owner, *a)?;
                // D3DKMT_ADAPTERTYPE: software render-only or display-only.
                return Ok(if adapter.software_render() { 5 } else { 2 });
            }
            (op::CLOSE, [a]) => g.close(owner, *a)?,
            (op::DEVICE, [a]) => return g.create_device(owner, *a),
            (op::DESTROY_DEVICE, [d]) => g.destroy_device(&mut self.memory, owner, *d)?,
            (op::CONTEXT, [d]) => return g.create_context(owner, *d),
            (op::CONTEXT_INDEX, [c]) => return g.context_index(owner, *c).map(|i| i as u32),
            (op::QUEUED, [c]) => return g.queue_length(owner, *c).map(|n| n as u32),
            (op::DESTROY_CONTEXT, [c]) => g.destroy_context(owner, *c)?,
            (op::ALLOCATE, [d, w, h, pitch, format, alignment]) => {
                let format = match format {
                    0 => Format::Bgrx,
                    1 => Format::Bgra,
                    _ => return Err(Error::InvalidParameter),
                };
                let layout = Layout::new(*w, *h, *pitch as usize, format)
                    .map_err(|_| Error::InvalidParameter)?;
                return g.allocate(&mut self.memory, owner, *d, layout, *alignment as usize);
            }
            (op::DESTROY_ALLOCATION, [d, a]) => {
                g.destroy_allocation(&mut self.memory, owner, *d, *a)?
            }
            (op::FENCE, [d, lo, hi]) => return g.create_fence(owner, *d, pair(*lo, *hi)),
            (op::DESTROY_FENCE, [f]) => g.destroy_fence(owner, *f)?,
            (_, [ctx, args @ ..]) => {
                let command = match (code, args) {
                    (op::WAIT, [f, lo, hi]) => Command::Wait {
                        fence: *f,
                        value: pair(*lo, *hi),
                    },
                    (op::SIGNAL, [f, lo, hi]) => Command::Signal {
                        fence: *f,
                        value: pair(*lo, *hi),
                    },
                    (op::FILL, [dst, color, area @ ..]) if area.len() == 4 => Command::Fill {
                        dst: *dst,
                        color: *color,
                        area: rect(area),
                    },
                    (op::BLIT, [src, dst, op, opacity, areas @ ..]) if areas.len() == 8 => {
                        let op = match (*op, *opacity) {
                            (0, 0) => RasterOp::Copy,
                            (1, 0) => RasterOp::And,
                            (2, 0) => RasterOp::Or,
                            (3, 0) => RasterOp::Xor,
                            (4, 0..=255) => RasterOp::SourceOver {
                                opacity: *opacity as u8,
                            },
                            _ => return Err(Error::InvalidParameter),
                        };
                        Command::Blit {
                            src: *src,
                            dst: *dst,
                            blit: Blit {
                                source: rect(areas),
                                target: rect(&areas[4..]),
                                op,
                            },
                        }
                    }
                    (op::PRESENT, [src, window, areas @ ..]) if areas.len() == 8 => {
                        self.gui
                            .client_rect(owner, *window)
                            .map_err(|_| Error::InvalidHandle)?;
                        Command::Present {
                            src: *src,
                            window: *window,
                            blit: Blit {
                                source: rect(areas),
                                target: rect(&areas[4..]),
                                op: RasterOp::Copy,
                            },
                        }
                    }
                    _ => return Err(Error::InvalidParameter),
                };
                let seq = g.submit(owner, *ctx, command)?;
                self.service_graphics();
                // A parked packet was accepted, not completed. Propagate
                // synchronous faults, including a failed window resolution.
                self.graphics.completed(owner, *ctx, seq)?;
            }
            _ => return Err(Error::InvalidParameter),
        }
        Ok(0)
    }
}
