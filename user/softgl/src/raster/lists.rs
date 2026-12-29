//! Batch opaque default-buffer display lists. With LESS and depth writes,
//! the nearest fragment across lists wins exactly when it also passes against
//! the drawable. All other state combinations use immediate rasterization.
use super::{Surface, Vertex};
use crate::{CULL, Command, Context, DEPTH, LIGHTING, NORMALIZE, state::DITHER};
use crate::{ListTexture, LitGroup, display_list::Plan};
mod buffers;
mod lighting;
use alloc::vec::Vec;

type Submit = fn(
    &[[u32; 8]],
    [usize; 2],
    Option<ListTexture<'_>>,
    &[LitGroup],
    Option<u32>,
    &mut [u32],
) -> bool;

#[derive(Default)]
pub(super) struct Batch {
    submit: Option<Submit>,
    limit: usize,
    side: usize,
    pub(super) collecting: bool,
    saved: Vec<[f32; 8]>,
    vertices: Vec<[u32; 8]>,
    textured: bool,
    presented: Option<crate::texture::ListSampler>,
    uv: Vec<[f32; 4]>,
    coords: Vec<[u32; 2]>,
    samples: Vec<u32>,
    groups: Vec<LitGroup>,
    buffers: Option<buffers::Cache>,
    keys: [u64; 8],
    // A matched prefix borrows the immutable CPU copy in the current
    // slot until a full draw, a divergent list or software replay.
    cached: usize,
    assembled: u64,
    reused: u64,
    skipped_vertices: u64,
    resident_reads: u64,
    resident_swaps: u64,
    object_replays: u64,
}

impl Batch {
    fn count(&self) -> usize {
        self.cached + self.saved.len()
    }

    fn clear(&mut self) {
        self.collecting = false;
        self.presented = None;
        self.cached = 0;
        self.keys.fill(0);
        self.saved.clear();
        self.uv.clear();
        self.groups.clear();
    }

    fn materialize(&mut self) {
        if self.cached == 0 {
            return;
        }
        let buffer = self
            .buffers
            .as_ref()
            .unwrap()
            .resident(self.textured)
            .unwrap();
        // Object vertices already carry the provoking normal. The only
        // sampled coordinates on this path are S and T with Q equal to one.
        self.saved.extend(
            buffer.vertices[..self.cached]
                .iter()
                .map(|v| v.map(f32::from_bits)),
        );
        if self.textured {
            self.uv.extend(
                buffer.uv[..self.cached]
                    .iter()
                    .map(|[u, v]| [f32::from_bits(*u), f32::from_bits(*v), 0., 1.]),
            );
        }
        self.cached = 0;
    }

    fn add_group(&mut self, group: LitGroup, plan: Plan) {
        let i = self.groups.len();
        let key = plan.key(self.textured);
        self.keys[i] = key;
        self.groups.push(group);
        if key != 0
            && (i == 0 || self.cached != 0)
            && let Some(buffer) = self
                .buffers
                .as_ref()
                .and_then(|b| b.resident(self.textured))
            && buffer.keys[i] == key
        {
            self.reused += 1;
            self.skipped_vertices += plan.vertices as u64;
            self.cached = group[0] as usize;
            return;
        }
        self.materialize();
        self.assembled += 1;
    }

    pub(super) fn push(&mut self, tri: [Vertex; 3], flat: bool, source: Vertex) {
        for v in tri {
            if self.textured {
                self.uv.push(v.uv);
            }
            let [x, y, z, q] = v.p;
            let [r, g, b] = if flat { source.rgb } else { v.rgb };
            self.saved
                .push([x, y, z, q, r, g, b, if flat { 1. } else { 0. }]);
        }
    }

    fn project(&mut self) -> bool {
        self.vertices.clear();
        self.coords.clear();
        if self.textured {
            for &[u, v, _, q] in &self.uv {
                if q != 1. {
                    return false;
                }
                self.coords.push([u.to_bits(), v.to_bits()]);
            }
        }
        if !self.groups.is_empty() {
            for &[x, y, z, w, nx, ny, nz, _] in &self.saved {
                self.vertices
                    .push([x, y, z, w, nx, ny, nz, 0.].map(f32::to_bits));
            }
            return true;
        }
        let scale = 2.0 / self.side as f32;
        for &[x, y, z, q, r, g, b, _] in &self.saved {
            let w = 1.0 / q;
            self.vertices.push(
                [
                    (x * scale - 1.) * w,
                    (y * scale - 1.) * w,
                    (z * 2. - 1.) * w,
                    w,
                    r,
                    g,
                    b,
                    1.,
                ]
                .map(f32::to_bits),
            );
        }
        true
    }

    fn with_projected(
        &mut self,
        c: &Context,
        run: impl FnOnce(
            &[[u32; 8]],
            Option<ListTexture<'_>>,
            &[LitGroup],
            Option<u32>,
            &mut [u32],
        ) -> bool,
    ) -> bool {
        if self.cached != 0 {
            let buffer = self
                .buffers
                .as_ref()
                .unwrap()
                .resident(self.textured)
                .unwrap();
            if self.cached == buffer.vertices.len() {
                let texture = if self.textured {
                    let Some(t) = c.textures.list_texture(&buffer.uv) else {
                        return false;
                    };
                    Some(t)
                } else {
                    None
                };
                return run(
                    &buffer.vertices,
                    texture,
                    &self.groups,
                    Some(buffer.id),
                    &mut self.samples,
                );
            }
            // The caller stopped before the end of the registered range.
            self.materialize();
        }
        if !self.project() {
            return false;
        }
        let texture = if self.textured {
            let Some(t) = c.textures.list_texture(&self.coords) else {
                return false;
            };
            Some(t)
        } else {
            None
        };
        let buffer = if self.groups.is_empty() {
            None
        } else {
            self.buffers
                .as_mut()
                .and_then(|b| b.get(&self.vertices, &self.coords, self.keys))
        };
        run(
            &self.vertices,
            texture,
            &self.groups,
            buffer,
            &mut self.samples,
        )
    }

    fn render(&mut self, c: &Context, size: [usize; 2]) -> bool {
        let Some(submit) = self.submit else {
            return false;
        };
        let mut resident = false;
        let accepted = self.with_projected(c, |v, t, groups, buffer, out| {
            resident = buffer.is_some();
            submit(v, size, t, groups, buffer, out)
        }) && self.samples[self.samples.len() / 2..]
            .iter()
            .all(|&z| z <= 1f32.to_bits());
        self.resident_reads += u64::from(accepted && resident);
        accepted
    }
}

impl Surface {
    /// Keep the projected batch for SWAP_COPY. A later CPU consumer can
    /// replay it even if another window has taken the device targets.
    pub fn present_lists(
        &mut self,
        c: &Context,
        submit: impl FnOnce(
            &[[u32; 8]],
            [usize; 2],
            Option<ListTexture<'_>>,
            &[LitGroup],
            Option<u32>,
        ) -> bool,
    ) -> bool {
        if !self.batch.collecting
            || self.batch.count() == 0
            || self.pixels.iter().any(|&p| p != 0)
            || self.depth.iter().any(|&z| z != 1.)
        {
            return false;
        }
        let sampler = c.list_sampler();
        if self.batch.presented.is_some_and(|old| old != sampler) {
            // A second swap needs the first draw's sampling state.
            return false;
        }
        let size = [self.width, self.height];
        let mut resident = false;
        let accepted = self.batch.with_projected(c, |v, t, groups, buffer, _| {
            resident = buffer.is_some();
            submit(v, size, t, groups, buffer)
        });
        if accepted {
            self.batch.resident_swaps += u64::from(resident);
            self.batch.presented = Some(sampler);
        }
        accepted
    }

    pub(crate) fn presented_lists(&self) -> bool {
        self.batch.presented.is_some()
    }

    /// Only a completed swap of untextured object groups owns all of
    /// its replay inputs. Projected batches can still depend on GL state.
    pub fn independent_swap(&self) -> bool {
        self.batch.presented == Some(crate::texture::ListSampler::Disabled)
            && !self.batch.textured
            && !self.batch.groups.is_empty()
    }

    /// Materialize a live drawable after the originating context went
    /// away. begin_list_batch and lighting::group require a full viewport,
    /// default depth range, LESS, back-face culling and RGB writes. The
    /// groups already contain the transforms, materials and light vectors.
    #[inline(never)]
    pub fn finish_independent_swap(&mut self) {
        assert!(self.independent_swap());
        let mut replay = Context::new(self.width, self.height);
        replay.flags |= CULL | DEPTH | LIGHTING | NORMALIZE;
        self.finish_list_batch(&mut replay);
    }

    /// A texture definition can bypass a pending swap only if it cannot
    /// replace texels that either GPU or software replay would sample.
    pub fn can_upload_texture(&self, c: &Context) -> bool {
        self.batch
            .presented
            .is_some_and(|sampler| !c.editing_sampler(sampler))
    }

    pub(crate) fn discard_if_overwritten(&mut self, c: &Context, cmd: Command) {
        if matches!(cmd, Command::Clear(0x4100))
            && c.primitive == 0
            && !c.queries.discard_render()
            && c.recording.is_none()
            && c.targets.draw == 0
            && c.flags & (crate::state::DISCARD | crate::state::SCISSOR) == 0
            && c.state.draw[0] != 0
            && c.state.color_mask[0] & 0xffffff == 0xffffff
            && c.state.depth_mask
        {
            self.batch.clear();
        }
    }

    pub fn set_list_renderer(&mut self, side: usize, limit: usize, submit: Submit) {
        if !self.batch.collecting && (1..=4096).contains(&side) && (36..=65536).contains(&limit) {
            self.batch = Batch {
                submit: Some(submit),
                side,
                limit,
                ..Batch::default()
            };
        }
    }

    pub fn set_list_buffers(
        &mut self,
        create: fn(&[[u32; 8]], &[[u32; 2]]) -> Option<u32>,
        release: fn(u32),
    ) {
        if !self.batch.collecting {
            self.batch.buffers = Some(buffers::Cache::new(create, release));
        }
    }

    pub fn list_stats(&self) -> (u64, u64, u64) {
        (
            self.batch.assembled,
            self.batch.reused,
            self.batch.skipped_vertices,
        )
    }

    /// A cache hit skips assembly even when the device later rejects the
    /// draw. Count successful handle submissions and CPU replays separately.
    pub fn list_device_stats(&self) -> (u64, u64, u64) {
        (
            self.batch.resident_reads,
            self.batch.resident_swaps,
            self.batch.object_replays,
        )
    }

    pub(crate) fn reused_list(&self) -> bool {
        self.batch.cached != 0
    }

    pub(crate) fn begin_list_batch(
        &mut self,
        c: &Context,
        code: &[Command],
        plan: Option<Plan>,
    ) -> bool {
        use Command::*;
        // An active device owns the planes. Its stream takes the draws.
        let device = self.device_active();
        let b = &mut self.batch;
        if device
            || b.presented.is_some()
            || b.submit.is_none()
            || self.attachment.is_some()
            || c.targets.draw != 0
            || c.primitive != 0
            || c.programs.active().is_some()
            || c.queries.samples_active()
            || c.queries.discard_render()
            || c.flags
                & !(CULL
                    | DEPTH
                    | LIGHTING
                    | NORMALIZE
                    | DITHER
                    | crate::state::MULTISAMPLE
                    | crate::state::SAMPLE_COVERAGE
                    | crate::state::SAMPLE_MASK
                    | crate::state::ALPHA_TO_COVERAGE
                    | crate::state::ALPHA_TO_ONE)
                != 0
            || c.textures.fixed_mask() > 1
            || c.legacy.generate[0] != 0
            || c.textures.fixed_mask() == 1 && c.textures.list_texture(&[]).is_none()
            || c.flags & DEPTH == 0
            || !c.state.depth_mask
            || c.state.depth_func != 0x201
            || c.state.polygon != [0x1b02; 2]
            || c.state.draw[0] == 0
            || c.state.color_mask[0] & 0xffffff != 0xffffff
            || c.state.blend_enabled[0]
            || self.width == 0
            || self.width > b.side
            || self.height > b.side
            || self.depth.len() != self.width * self.height
            || plan.is_none()
                && !code.iter().all(|cmd| {
                    matches!(
                        cmd,
                        Begin(4..=9)
                            | End
                            | Vertex(_)
                            | Position(_)
                            | Shade(_)
                            | Material(..)
                            | Normal(_)
                            | Tex(_)
                            | Color(_)
                            | Rgba(_)
                    )
                })
        {
            return false;
        }
        let group = plan.and_then(|plan| {
            lighting::group(c, plan, [self.width, self.height], b.count(), b.limit)
                .map(|g| (g, plan))
        });
        if b.collecting {
            if b.textured != (c.textures.fixed_mask() != 0)
                || group.is_some() != !b.groups.is_empty()
            {
                return false;
            }
            if let Some((group, plan)) = group {
                if b.groups.len() >= 8 || b.groups.try_reserve(1).is_err() {
                    return false;
                }
                b.add_group(group, plan);
            }
            return true;
        }
        b.textured = c.textures.fixed_mask() != 0;
        if b.textured
            && (b.uv.try_reserve_exact(b.limit).is_err()
                || b.coords
                    .try_reserve_exact(b.limit.saturating_sub(b.coords.len()))
                    .is_err())
        {
            return false;
        }
        let n = 2 * self.width * self.height;
        if b.saved.try_reserve_exact(b.limit).is_err()
            || b.vertices
                .try_reserve_exact(b.limit.saturating_sub(b.vertices.len()))
                .is_err()
            || b.samples
                .try_reserve_exact(n.saturating_sub(b.samples.len()))
                .is_err()
        {
            return false;
        }
        if let Some((group, plan)) = group {
            if b.groups.try_reserve(1).is_err() {
                return false;
            }
            b.add_group(group, plan);
        }
        b.samples.resize(n, 0);
        b.collecting = true;
        true
    }

    pub(super) fn has_list_renderer(&self) -> bool {
        self.batch.submit.is_some()
    }

    pub(crate) fn object_pending(&self) -> bool {
        self.batch.collecting && !self.batch.groups.is_empty()
    }

    pub(crate) fn list_pending(&self) -> bool {
        self.batch.collecting
    }

    pub(crate) fn split_full_batch(&mut self, c: &mut Context) {
        // A clipped quad emits at most nine triangles. Leave room for
        // the next command even when every clipping plane adds a vertex.
        if self.batch.groups.is_empty() && self.batch.saved.len() + 27 > self.batch.limit {
            self.finish_list_batch(c);
            self.batch.collecting = true;
        }
    }

    /// Resolve deferred lists with the context that projected their vertices.
    pub fn finish_list_batch(&mut self, c: &mut Context) {
        if !self.batch.collecting {
            return;
        }
        self.batch.collecting = false;
        if self.batch.count() == 0 {
            self.batch.clear();
            return;
        }
        if let Some(sampler) = self.batch.presented.take() {
            c.replay_with_sampler(sampler, |c| self.resolve_lists(c));
        } else {
            self.resolve_lists(c);
        }
        self.batch.clear();
    }

    fn resolve_lists(&mut self, c: &mut Context) {
        if self.batch.render(c, [self.width, self.height]) {
            let (rgb, z) = self.batch.samples.split_at(self.pixels.len());
            for (at, &bits) in z.iter().enumerate() {
                let depth = f32::from_bits(bits);
                if depth < self.depth[at] {
                    self.depth[at] = depth;
                    self.pixels[at] = rgb[at] & 0xffffff;
                }
            }
        } else if !self.batch.groups.is_empty() {
            self.batch.object_replays += 1;
            self.batch.materialize();
            self.replay_objects(c);
        } else {
            // Replay projected vertices only. State transitions, primitive
            // queries and lighting have already run exactly once.
            let flat = c.flat;
            for i in (0..self.batch.saved.len()).step_by(3) {
                c.flat = self.batch.saved[i][7] != 0.;
                let tri = core::array::from_fn(|j| {
                    let [x, y, z, q, r, g, b, _] = self.batch.saved[i + j];
                    Vertex {
                        p: [x, y, z, q],
                        rgb: [r, g, b],
                        uv: if self.batch.textured {
                            self.batch.uv[i + j]
                        } else {
                            [0.; 4]
                        },
                        alpha: 1.,
                        ..Vertex::default()
                    }
                });
                self.triangle(tri, c, tri[0]);
            }
            c.flat = flat;
        }
    }
}
