//! Accumulate adjacent opaque draws until a target is needed. Only copied
//! vertices survive a draw. The context keeps its ordinary pipeline pins.
use super::*;
use crate::graphics_api::triangles;
use alloc::vec::Vec;
use deados_abi::graphics::{TRIANGLE_SIDE, TRIANGLE_VERTICES};

// Bound replay storage even if the application flushes after every draw.
const REPLAY_VERTICES: usize = 4 * TRIANGLE_VERTICES;

pub(in crate::dxgi::d3d11) struct Batch {
    available: bool,
    size: [usize; 2],
    target: triangles::Target,
    background: Option<[u32; 3]>,
    published: bool,
    pending_color: Option<u32>,
    saved: Vec<[Registers; 3]>,
    vertices: Vec<[u32; 8]>,
    planes: Vec<u32>,
}

impl Batch {
    pub(in crate::dxgi::d3d11) fn new() -> Self {
        Self {
            available: triangles::available(),
            size: [0; 2],
            target: triangles::Target::default(),
            background: None,
            published: false,
            pending_color: None,
            saved: Vec::new(),
            vertices: Vec::new(),
            planes: Vec::new(),
        }
    }

    pub(super) fn accepts(&mut self, r: &Raster<'_>, count: u32) -> bool {
        let w = r.desc.width as usize;
        let h = r.desc.height as usize;
        if !self.available
            // Replay does not retain pixel shader buffer contents.
            || !r.buffers.is_empty()
            || count as usize > REPLAY_VERTICES
            || !(1..=TRIANGLE_SIDE).contains(&w)
            || !(1..=TRIANGLE_SIDE).contains(&h)
            || r.rules != RasterizerDesc::default()
            || r.viewport.x < 0.
            || r.viewport.y < 0.
            || r.viewport.min != 0.
            || r.viewport.max != 1.
            || r.viewport.x + r.viewport.width > w as f32
            || r.viewport.y + r.viewport.height > h as f32
            || !matches!(&r.targets[0], Some((t, pixels)) if matches!(t.format, 28 | BGRA) && pixels.len() == w*h)
            || r.targets[1..].iter().any(Option::is_some)
            || !matches!(&r.depth, Some((D32, z)) if z.len() == w*h)
            || r.output
                .depth
                .depth()
                .is_some_and(|s| s.enable == 0 || s.write != 1 || s.function != 2 || s.stencil != 0)
            || r.output
                .blend
                .blend(0)
                .is_some_and(|b| b.enable != 0 || b.mask != 15)
        {
            return false;
        }
        self.size = [w, h];
        if self.saved.is_empty() {
            // The CPU merge normally preserves untouched samples. Only a
            // uniform base and a far depth can be reproduced by one GPU clear.
            self.background = r.targets[0].as_ref().and_then(|(desc, pixels)| {
                let clear = pixels[0];
                if !pixels.iter().all(|&p| p == clear)
                    || !r.depth.as_ref()?.1.iter().all(|&z| z == 1f32.to_bits())
                {
                    return None;
                }
                let [mut red, green, mut blue, _] = clear.to_le_bytes();
                if desc.format == BGRA {
                    core::mem::swap(&mut red, &mut blue);
                }
                Some([red, green, blue].map(|c| (c as f32 / 255.).to_bits()))
            });
        }
        r.ps.is_some()
    }

    pub(super) fn fits(&self, count: u32) -> bool {
        self.pending_color.is_none() && self.saved.len() * 3 + count as usize <= REPLAY_VERTICES
    }

    fn stage(&mut self) -> bool {
        if self.vertices.is_empty() {
            return true;
        }
        if !self.target.stage(
            &self.vertices,
            self.size,
            self.background.unwrap_or_default(),
            None,
        ) {
            self.available = triangles::available();
            return false;
        }
        self.vertices.clear();
        true
    }

    // SAFETY: the immediate context pins all bindings. Keep the ticket
    // and replay data for subsequent depth use or a staging copy.
    pub(in crate::dxgi::d3d11) unsafe fn present(
        &mut self,
        s: &Pipeline,
        back: *mut Resource,
        window: u32,
    ) -> bool {
        let Some(rgb) = self.background else {
            return false;
        };
        if self.saved.is_empty()
            || self.pending_color.is_some()
            || !unsafe { s.targets[0].0.as_ref() }.is_some_and(|v| v.resource == back)
            || !self
                .target
                .stage(&self.vertices, self.size, rgb, Some(window))
        {
            return false;
        }
        self.vertices.clear();
        self.published = true;
        true
    }

    // A color clear followed by a full depth clear supersedes both planes.
    // Until then the old color must survive for ordered software replay.
    pub(in crate::dxgi::d3d11) fn defer_color(
        &mut self,
        s: &Pipeline,
        view: *mut View,
        pixel: u32,
    ) -> bool {
        if !self.published || s.targets[0].0 != view {
            return false;
        }
        self.pending_color = Some(pixel);
        true
    }

    pub(in crate::dxgi::d3d11) unsafe fn clear_depth(
        &mut self,
        s: &Pipeline,
        view: *mut View,
    ) -> Option<()> {
        if s.depth.0 == view && self.pending_color.is_some() {
            self.reset();
            return unsafe { self.apply_color(s) };
        }
        unsafe { self.resolve(s) }
    }

    unsafe fn apply_color(&mut self, s: &Pipeline) -> Option<()> {
        if let Some(pixel) = self.pending_color.take() {
            unsafe { s.targets[0].0.as_ref()?.clear([pixel, 0], u32::MAX)? };
        }
        Some(())
    }

    // Explicit Flush sends pending work but does not require CPU pixels.
    pub(in crate::dxgi::d3d11) unsafe fn flush_commands(&mut self, s: &Pipeline) -> Option<()> {
        if self.stage() {
            return Some(());
        }
        unsafe { self.finish(s, true) }
    }

    // SAFETY: resolve before changing the pinned outputs, shaders, pixel
    // constants, viewport or output state, and before borrowing any pixels.
    // Earlier vertex inputs can already be gone. An affine PS has no SRVs.
    pub(in crate::dxgi::d3d11) unsafe fn resolve(&mut self, s: &Pipeline) -> Option<()> {
        if self.saved.is_empty() {
            return Some(());
        }
        unsafe { self.finish(s, false) }
    }

    unsafe fn finish(&mut self, s: &Pipeline, replay: bool) -> Option<()> {
        let result = unsafe { self.render(s, replay) };
        self.reset();
        let cleared = unsafe { self.apply_color(s) };
        result.and(cleared)
    }

    fn reset(&mut self) {
        // Even a broken binding must never route work to the next target.
        self.target.discard();
        self.saved.clear();
        self.vertices.clear();
        self.published = false;
    }

    unsafe fn render(&mut self, s: &Pipeline, replay: bool) -> Option<()> {
        unsafe {
            // Draws with a geometry shader bypass batching.
            let (desc, pixels) = s.targets[0].0.as_ref()?.target(0)?;
            let (depth_desc, depth) = s.depth.0.as_ref()?.target(0)?;
            if !replay && self.submit() {
                merge(desc.format, pixels, depth, &self.planes);
                return Some(());
            }
            // No sample query can span the queued work. Reuse the normal
            // rasterizer with software coverage and the original bindings.
            let Payload::Code(ps) = &s.shaders[0].0.as_ref()?.payload else {
                return None;
            };
            let Payload::Code(vs) = &s.shaders[1].0.as_ref()?.payload else {
                return None;
            };
            let rules = s.rasterizer.rasterizer();
            // accepts() restricts batches to one color view in slot zero.
            let mut targets = Targets::default();
            targets[0] = Some((desc, pixels));
            Raster {
                batch: None,
                pattern: &[[0, 0]],
                pending: None,
                coverage: &mut deados_softgl::CoverageSource::default(),
                samples: &mut 0,
                ps: Some(ps),
                pc: constants(&s.constants[0], ps)?,
                desc,
                targets,
                active_targets: 1,
                viewport: s.viewports.selected(0)?,
                rules,
                scissor: rules.bounds(&s.scissors, 0, desc),
                position: vs.position,
                layer: 0,
                viewport_index: 0,
                primitive_id: 0,
                buffers: &[],
                textures: &[None; program::GRAPHICS_SLOTS],
                samplers: &s.samplers[0],
                depth: Some((depth_desc.format, depth)),
                output: &s.output,
            }
            .replay(self);
        }
        Some(())
    }

    fn submit(&mut self) -> bool {
        let size = self.size;
        let words = 2 * size[0] * size[1];
        if self
            .planes
            .try_reserve_exact(words.saturating_sub(self.planes.len()))
            .is_err()
        {
            return false;
        }
        self.planes.resize(words, 0);
        let accepted = if self.target.held() {
            self.stage() && self.target.read(size, &mut self.planes)
        } else {
            triangles::readback(&self.vertices, size, None, &[], None, &mut self.planes)
        };
        if !accepted {
            self.available = triangles::available();
            return false;
        }
        true
    }

    pub(super) fn push(
        &mut self,
        v: [Registers; 3],
        screen: [[f32; 2]; 3],
        position: usize,
        inverse: f32,
        colors: [Vector; 3],
    ) -> bool {
        if self.saved.len() * 3 + 3 > REPLAY_VERTICES
            || self.vertices.len() == TRIANGLE_VERTICES && !self.stage()
            || self.vertices.try_reserve(3).is_err()
            || self.saved.try_reserve(1).is_err()
        {
            return false;
        }
        // Reuse D3D's clipped, snapped, top-left window coordinates. The
        // transport uses a fixed square target and reads its upper-left rect.
        let scale = 2. / TRIANGLE_SIDE as f32;
        let mut tri = [[0; 8]; 3];
        for i in 0..3 {
            let [x, y] = screen[i];
            let z = v[i][position][2] * inverse;
            let [r, g, b, a] = colors[i];
            if a != 1. || ![r, g, b, z].iter().all(|c| (0.0..=1.0).contains(c)) {
                return false;
            }
            // Preserve distinct D32 values near zero when converting to
            // the signed clip interval. A rounded tie changes strict LESS.
            let clip_z = z * 2. - 1.;
            if (clip_z + 1.) * 0.5 != z {
                return false;
            }
            tri[i] = [x * scale - 1., y * scale - 1., clip_z, 1., r, g, b, 1.].map(f32::to_bits);
        }
        self.vertices.extend_from_slice(&tri);
        self.saved.push(v);
        true
    }
}

impl Raster<'_> {
    pub(super) fn replay(&mut self, batch: &mut Batch) {
        // Vertex execution, clipping and stream bookkeeping already happened.
        batch.published = false;
        batch.target.discard();
        batch.vertices.clear();
        for triangle in batch.saved.drain(..) {
            self.fill(triangle, [true; 3]);
        }
    }
}

// With opaque replacement, strict LESS and depth writes, the nearest sample
// in the batch can be compared once against the previous target. A clear
// depth of one marks untouched samples and must preserve the old color.
fn merge(format: u32, pixels: &mut [u32], depth: &mut [u32], planes: &[u32]) {
    let (color, z) = planes.split_at(pixels.len());
    for (i, &bits) in z.iter().enumerate() {
        let incoming = f32::from_bits(bits);
        if incoming < 1. && incoming < f32::from_bits(depth[i]) {
            depth[i] = bits;
            let [b, g, r, _] = color[i].to_le_bytes();
            pixels[i] = if format == BGRA {
                u32::from_le_bytes([b, g, r, 255])
            } else {
                u32::from_le_bytes([r, g, b, 255])
            };
        }
    }
}
