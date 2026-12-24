//! A framebuffer lends its storage to one immediate command or array draw.
//! Keep projected triangles until all written planes return. If the device cannot
//! complete the draw, rasterize them once against the original attachment.
use super::*;
use alloc::vec::Vec;
use core::mem;

struct Scratch {
    api: &'static FrameApi,
    handle: u32,
    size: [usize; 2],
    kind: f::DepthFormat,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        (self.api.release_surface)(self.handle);
    }
}

#[derive(Default)]
pub(super) struct Batch {
    api: Option<&'static FrameApi>,
    surface: Option<Scratch>,
    outputs: [bool; crate::DRAW_BUFFERS],
    pending: Vec<([Vertex; 3], Vertex)>,
    words: Vec<u32>,
    pixels: Vec<u32>,
    pub(super) depth: Vec<u8>,
}

const HEADER: usize = f::MAX_STATE_WORDS + 1;
const MAX_TRIANGLE: usize = 1 + 3 * f::FLOAT_VERTEX_WORDS;
// Do not retain a full transport packet of large vertex register files
// for every window. Split at either the replay budget or the wire limit.
const REPLAY: usize = (1024 * 1024) / size_of::<([Vertex; 3], Vertex)>();
const LIMIT: usize = if REPLAY < (f::MAX_WORDS - HEADER) / MAX_TRIANGLE {
    REPLAY
} else {
    (f::MAX_WORDS - HEADER) / MAX_TRIANGLE
};

impl Batch {
    fn surface(&mut self, size: [usize; 2], kind: f::DepthFormat) -> Option<u32> {
        let api = self.api?;
        if let Some(old) = &self.surface
            && old.size == size
            && old.kind == kind
        {
            return Some(old.handle);
        }
        self.surface = None;
        let handle =
            (api.create_surface)(size[0] as u32, size[1] as u32, kind).filter(|&v| v != 0)?;
        self.surface = Some(Scratch {
            api,
            handle,
            size,
            kind,
        });
        Some(handle)
    }

    fn stream(&mut self, s: &Surface, c: &Context, slot: usize) -> Option<u64> {
        self.words.clear();
        self.words
            .try_reserve(HEADER + self.pending.len() * MAX_TRIANGLE)
            .ok()?;
        let mut batch = frame::TriangleBatch::default();
        for (tri, source) in &self.pending {
            let shaded = if c.programs.active().is_some() {
                match program(c, tri, slot)? {
                    Special::Discard => continue,
                    Special::Draw(v) => Some(v),
                }
            } else if c.textures.fixed_mask() > 1 {
                Some(fixed_textures(c, tri, *source)?)
            } else {
                None
            };
            // An attachment borrows the window transport for this batch.
            let state = s.device_state(self.api?, c, shaded.as_ref(), Some(slot))?;
            let payload = frame::state_payload(&state);
            let header = f::STATE | (payload.len() as u32) << 8;
            if self.words.is_empty() {
                self.words.push(header);
                self.words.extend_from_slice(payload);
            } else if self.words[0] != header || &self.words[1..=payload.len()] != payload {
                return None;
            }
            let triangle = s.device_vertices(tri, c.flat, *source, shaded.as_ref())?;
            if !batch.push(&mut self.words, &triangle) {
                return None;
            }
        }
        Some(batch.count)
    }

    fn draw(&mut self, s: &mut Surface, c: &Context) -> Option<()> {
        let api = self.api?;
        let outputs = self.outputs;
        let slots = || (0..outputs.len()).filter(|&i| outputs[i]);
        let first = slots().next()?;
        let count = self.stream(s, c, first)?;
        if count == 0 {
            // All triangles unconditionally discard, independent of output.
            return Some(());
        }
        let (w, h) = (s.width, s.height);
        let attachment = s.attachment.as_ref()?;
        let test = self.words[1] & f::DEPTH_TEST != 0;
        let z_write = self.words[1] & f::DEPTH_WRITE != 0;
        let stencil = self.words[1 + f::STENCIL_CW] != 0;
        let s_write =
            stencil && (self.words[1 + f::STENCIL_CW] | self.words[1 + f::STENCIL_CCW]) >> 21 != 0;
        let write = z_write || s_write;
        let kind = match (test, attachment.depth_bits, stencil) {
            (true, 24, _) | (false, _, true) => f::DepthFormat::Unorm24Stencil8,
            (true, 16, false) => f::DepthFormat::Unorm16,
            (true, 32, false) | (false, _, false) => f::DepthFormat::Float32,
            _ => return None,
        };
        let z_stride = attachment.depth_stride;
        let z_pitch = w * kind.bytes() as usize;
        if test || stencil {
            self.depth.clear();
            self.depth.try_reserve_exact(z_pitch * h).ok()?;
            for y in (0..h).rev() {
                let row = if test {
                    &s.depth[y * z_stride..][..w]
                } else {
                    &[]
                };
                match kind {
                    f::DepthFormat::Unorm24Stencil8 => {
                        for x in 0..w {
                            let z = if test { d24(row[x]) } else { 0 };
                            let value = if stencil {
                                s.stencil[y * s.stencil_stride + x]
                            } else {
                                0
                            };
                            self.depth
                                .extend_from_slice(&(z << 8 | u32::from(value)).to_le_bytes());
                        }
                    }
                    f::DepthFormat::Float32 => self.depth.extend_from_slice(bytes(&row[..w])),
                    f::DepthFormat::Unorm16 => {
                        for &z in &row[..w] {
                            self.depth
                                .extend_from_slice(&((z * 65535. + 0.5) as u16).to_le_bytes());
                        }
                    }
                }
            }
        }
        // A frame surface has one color plane. Run each writable output
        // from the same initial depth/stencil bytes. Only the last pass
        // returns those bytes, so stencil advances once per fragment.
        self.pixels.clear();
        let passes = slots().count();
        let area = w * h;
        self.pixels.try_reserve_exact(area * passes).ok()?;
        let handle = self.surface([w, h], kind)?;
        for (index, slot) in slots().enumerate() {
            if slot != first && self.stream(s, c, slot)? != count {
                return None;
            }
            let plane = &attachment.colors[slot];
            // Attachment row zero is at the bottom. Frame planes are top down.
            let start = self.pixels.len();
            for row in plane.pixels.chunks_exact(plane.color_stride).take(h).rev() {
                self.pixels.extend(
                    row[..w]
                        .iter()
                        .map(|&[r, g, b, a]| u32::from_le_bytes([b, g, r, a])),
                );
            }
            let pixels = &mut self.pixels[start..];
            let read_depth = write && index + 1 == passes;
            // Submit synchronously while the sampled texture still belongs
            // to the current context. Never enqueue a scratch surface for swap.
            if !frame::flush_device()
                || !(api.write)(handle, f::COLOR, bytes(pixels))
                || ((test || stencil) && !(api.write)(handle, f::DEPTH, &self.depth))
                || !(api.submit)(handle, &self.words)
                || !(api.read)(handle, f::COLOR, bytes_mut(pixels))
                || (read_depth && !(api.read)(handle, f::DEPTH, &mut self.depth))
            {
                self.surface = None;
                self.api = None;
                return None;
            }
            frame::count(|stats| {
                stats.submits += 1;
                stats.triangles += count;
                stats.reads += 1 + u64::from(read_depth);
            });
        }
        // No attachment may change until every pass and read has succeeded.
        if write {
            for (y, src) in self.depth.chunks_exact(z_pitch).rev().enumerate() {
                let row = if z_write {
                    &mut s.depth[y * z_stride..][..w]
                } else {
                    &mut []
                };
                match kind {
                    f::DepthFormat::Unorm24Stencil8 => {
                        for (x, &word) in src.as_chunks::<4>().0.iter().enumerate() {
                            if z_write {
                                row[x] = (u32::from_le_bytes(word) >> 8) as f32 / 16777215.;
                            }
                            if s_write {
                                s.stencil[y * s.stencil_stride + x] = word[0];
                            }
                        }
                    }
                    f::DepthFormat::Float32 => bytes_mut(&mut row[..w]).copy_from_slice(src),
                    f::DepthFormat::Unorm16 => {
                        for (z, &value) in row.iter_mut().zip(src.as_chunks::<2>().0) {
                            *z = u16::from_le_bytes(value) as f32 / 65535.;
                        }
                    }
                }
            }
        }
        let attachment = s.attachment.as_mut().unwrap();
        for (slot, pixels) in slots().zip(self.pixels.chunks_exact(area)) {
            let plane = &mut attachment.colors[slot];
            let mask = plane.mask;
            for (row, src) in plane
                .pixels
                .chunks_exact_mut(plane.color_stride)
                .take(h)
                .zip(pixels.chunks_exact(w).rev())
            {
                for (dst, &value) in row.iter_mut().zip(src) {
                    let [b, g, r, a] = ((value & mask) | (0xff000000 & !mask)).to_le_bytes();
                    *dst = [r, g, b, a];
                }
            }
        }
        Some(())
    }
}

impl Surface {
    // Borrow the window's transport and reusable scratch space. Its
    // retained color and depth remain independent of framebuffer writes.
    pub(crate) fn with_window_backend(
        &mut self,
        window: &mut Surface,
        c: &mut Context,
        op: impl FnOnce(&mut Context, &mut Surface),
    ) {
        mem::swap(&mut self.coverage, &mut window.coverage);
        let attachment = self.attachment.as_ref().unwrap();
        // Storage is already routed by DrawBuffers. A disabled or fully
        // masked slot has no pass and still keeps its original index.
        let outputs: [bool; crate::DRAW_BUFFERS] = core::array::from_fn(|i| {
            c.state.draw[i] != 0 && attachment.colors[i].mask & c.state.color_mask[i] != 0
        });
        let enabled = outputs.contains(&true)
            && !attachment
                .colors
                .iter()
                .enumerate()
                .any(|(i, color)| outputs[i] && color.srgb)
            && self.samples == 0
            && (c.flags & DEPTH == 0
                || self.depth.is_empty()
                || matches!(attachment.depth_bits, 16 | 24 | 32))
            && !c.queries.samples_active()
            && !window.device.lost
            && window.device.api.is_some()
            && (1..=f::MAX_SIDE as usize).contains(&self.width)
            && (1..=f::MAX_SIDE as usize).contains(&self.height);
        if enabled {
            mem::swap(&mut self.device.batch, &mut window.device.batch);
            self.device.batch.api = window.device.api;
            self.device.batch.outputs = outputs;
        }
        op(c, self);
        if enabled {
            self.resolve_attachment(c);
            self.device.batch.api = None;
            mem::swap(&mut self.device.batch, &mut window.device.batch);
        }
        mem::swap(&mut self.coverage, &mut window.coverage);
    }

    pub(super) fn queue_attachment(
        &mut self,
        tri: &[Vertex; 3],
        c: &Context,
        source: Vertex,
    ) -> bool {
        if self.device.batch.pending.len() == LIMIT {
            self.resolve_attachment(c);
        }
        if self.device.batch.api.is_none() {
            return false;
        }
        if self.device.batch.pending.try_reserve(1).is_err() {
            self.resolve_attachment(c);
            return false;
        }
        self.device.batch.pending.push((*tri, source));
        true
    }

    pub(in crate::raster) fn resolve_attachment(&mut self, c: &Context) {
        if self.device.batch.pending.is_empty() {
            return;
        }
        let mut batch = mem::take(&mut self.device.batch);
        if batch.draw(self, c).is_none() {
            for &(tri, source) in &batch.pending {
                self.triangle_sample(tri, c, source, [0.; 2]);
            }
        }
        batch.pending.clear();
        self.device.batch = batch;
    }
}
