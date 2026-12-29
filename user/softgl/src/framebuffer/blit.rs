//! OpenGL 3.0 framebuffer transfers. The original endpoints determine
//! sampling even after clipping. Only the destination scissor applies.
use super::*;
use crate::state::SCISSOR;

const COLOR_BIT: u32 = 0x4000;
const DEPTH_BIT: u32 = 0x100;
const STENCIL_BIT: u32 = 0x400;
const NEAREST: u32 = 0x2600;
const LINEAR: u32 = 0x2601;

struct Endpoint {
    window: bool,
    samples: usize,
    colors: [Attachment; COLORS],
    depth: Attachment,
    stencil: Attachment,
    depth_format: u32,
    stencil_format: u32,
}

impl Endpoint {
    fn new(c: &Context, name: u32, modes: [u32; COLORS]) -> Result<Self, u32> {
        if name == 0 {
            return Ok(Self {
                window: true,
                samples: 0,
                colors: [Attachment::Empty; COLORS],
                depth: Attachment::Empty,
                stencil: Attachment::Empty,
                depth_format: if c.window_stencil { 0x88f0 } else { 0x8cac },
                stencil_format: if c.window_stencil { 0x88f0 } else { 0 },
            });
        }
        let f = c.targets.frames.iter().find(|f| f.name == name).unwrap();
        if c.status(f) != COMPLETE {
            return Err(INVALID_FRAMEBUFFER_OPERATION);
        }
        let depth_format = c.depth_format(f.depth);
        Ok(Self {
            window: false,
            samples: c.frame_samples(f),
            colors: modes.map(|m| f.color(m)),
            depth: f.depth,
            stencil: f.stencil,
            depth_format,
            stencil_format: c.depth_format(f.stencil),
        })
    }

    fn extent(
        &self,
        c: &Context,
        window: &Surface,
        color: bool,
        depth: bool,
        stencil: bool,
    ) -> [usize; 2] {
        if self.window {
            let (w, h) = window.size();
            return [w, h];
        }
        let mut size = [usize::MAX; 2];
        for (used, image) in self
            .colors
            .iter()
            .map(|&a| (color, a))
            .chain([(depth, self.depth), (stencil, self.stencil)])
        {
            if used && image != Attachment::Empty {
                let [w, h] = c.image_size(image);
                size = [size[0].min(w), size[1].min(h)];
            }
        }
        size
    }

    fn with(
        &self,
        c: &mut Context,
        window: &mut Surface,
        size: [usize; 2],
        color: bool,
        depth: bool,
        stencil: bool,
        op: impl FnOnce(&mut Surface),
    ) {
        if self.window {
            op(window);
        } else {
            // Leave unrequested attachments in place. A smaller depth
            // image cannot restrict a color-only transfer.
            let colors = if color {
                self.colors
            } else {
                [Attachment::Empty; COLORS]
            };
            let depth = if depth { self.depth } else { Attachment::Empty };
            let stencil = if stencil {
                self.stencil
            } else {
                Attachment::Empty
            };
            c.with_images(colors, depth, stencil, size, self.samples, |_, s| op(s));
        }
    }
}

#[derive(Clone, Copy)]
struct Axis {
    from: f64,
    to: f64,
    scale: f64,
    limit: i32,
    start: i32,
    end: i32,
}

impl Axis {
    fn new(src: [i32; 2], dst: [i32; 2], read: usize, draw: usize, clip: [i32; 2]) -> Option<Self> {
        let [a, b] = src;
        let [p, q] = dst;
        let start = p.min(q).max(0).max(clip[0]);
        let end = p.max(q).min(draw as i32).min(clip[1]);
        if a == b || start >= end || read == 0 {
            return None;
        }
        // Convert before subtraction so reversed INT_MIN..INT_MAX
        // rectangles cannot overflow or expand the work beyond the target.
        Some(Self {
            from: a as f64,
            to: p as f64,
            scale: (b as f64 - a as f64) / (q as f64 - p as f64),
            limit: read as i32,
            start,
            end,
        })
    }

    fn sample(self, i: i32) -> Option<f64> {
        let pos = self.from + (i as f64 + 0.5 - self.to) * self.scale;
        (pos >= 0.0 && pos < self.limit as f64).then_some(pos)
    }
}

// Retain fractional byte values until each destination chooses its
// encoding. This also keeps the old half-byte rounding on linear targets.
fn sample(s: &Surface, x: i32, y: i32, decode: bool) -> [f64; 4] {
    let bytes = s.rgba(x, y);
    core::array::from_fn(|i| {
        if decode && i < 3 {
            f64::from(crate::srgb::decode(bytes[i])) * 255.
        } else {
            f64::from(bytes[i])
        }
    })
}

fn linear(s: &Surface, x: f64, y: f64, decode: bool) -> [f64; 4] {
    let (w, h) = s.size();
    let axis = |v: f64, limit: usize| {
        let p = (v - 0.5).clamp(0.0, (limit - 1) as f64);
        let a = p as i32;
        (a, (a + 1).min(limit as i32 - 1), p - a as f64)
    };
    let (l, r, u) = axis(x, w);
    let (b, t, v) = axis(y, h);
    let samples = [(l, b), (r, b), (l, t), (r, t)].map(|(x, y)| sample(s, x, y, decode));
    core::array::from_fn(|i| {
        let [a, b, c, d] = samples.map(|p| p[i]);
        let low = a + (b - a) * u;
        let high = c + (d - c) * u;
        low + (high - low) * v
    })
}

impl Context {
    pub fn blit_framebuffer(
        &mut self,
        window: &mut Surface,
        src: [i32; 4],
        dst: [i32; 4],
        mask: u32,
        filter: u32,
    ) {
        self.fb_op(|c| {
            if !matches!(filter, NEAREST | LINEAR) {
                return Err(INVALID_ENUM);
            }
            if mask & !(COLOR_BIT | DEPTH_BIT | STENCIL_BIT) != 0 {
                return Err(INVALID_VALUE);
            }
            if filter == LINEAR && mask & (DEPTH_BIT | STENCIL_BIT) != 0 {
                return Err(INVALID_OPERATION);
            }
            let read = Endpoint::new(c, c.targets.read, outputs(c.state.read))?;
            let draw = Endpoint::new(c, c.targets.draw, c.state.draw)?;
            let multisampled = read.samples != 0 || draw.samples != 0;
            if multisampled
                && (read.samples != 0 && draw.samples != 0 && read.samples != draw.samples
                    || src[0].abs_diff(src[2]) != dst[0].abs_diff(dst[2])
                    || src[1].abs_diff(src[3]) != dst[1].abs_diff(dst[3]))
            {
                return Err(INVALID_OPERATION);
            }
            let color = mask & COLOR_BIT != 0 && c.state.read != 0 && c.state.draw != [0; COLORS];
            let depth = mask & DEPTH_BIT != 0 && read.depth_format != 0 && draw.depth_format != 0;
            let stencil =
                mask & STENCIL_BIT != 0 && read.stencil_format != 0 && draw.stencil_format != 0;
            if stencil && read.stencil_format != draw.stencil_format {
                return Err(INVALID_OPERATION);
            }
            if !color && !depth && !stencil {
                return Ok(());
            }
            if depth && read.depth_format != draw.depth_format {
                return Err(INVALID_OPERATION);
            }
            if c.queries.discard_render() {
                return Ok(());
            }
            if read.window && !window.device_read([color, depth || stencil])
                || draw.window && !window.device_demote()
            {
                return Err(INVALID_OPERATION);
            }
            let decode = color
                && c.flags & crate::state::FRAMEBUFFER_SRGB != 0
                && c.srgb_attachment(read.colors[0]);
            let rs = read.extent(c, window, color, depth, stencil);
            let ds = draw.extent(c, window, color, depth, stencil);
            let clip = if c.flags & SCISSOR != 0 {
                let [x, y, w, h] = c.state.scissor;
                [x, y, x.saturating_add(w), y.saturating_add(h)]
            } else {
                [0, 0, i32::MAX, i32::MAX]
            };
            let axis = |i: usize| {
                Axis::new(
                    [src[i], src[i + 2]],
                    [dst[i], dst[i + 2]],
                    rs[i],
                    ds[i],
                    [clip[i], clip[i + 2]],
                )
            };
            let (Some(x), Some(y)) = (axis(0), axis(1)) else {
                return Ok(());
            };
            // Direct zero-allocation fast path when reading from an FBO into
            // the window (or vice versa) with non-sRGB nearest color filtering.
            if !multisampled
                && color
                && !depth
                && !stencil
                && filter == NEAREST
                && !decode
                && read.window != draw.window
            {
                let mut done = false;
                if !read.window && draw.window {
                    c.with_images(
                        read.colors,
                        Attachment::Empty,
                        Attachment::Empty,
                        rs,
                        0,
                        |_, src_surf| {
                            done = window.blit_nearest_color_from(
                                src_surf, x.start, x.end, x.from, x.to, x.scale, x.limit, y.start,
                                y.end, y.from, y.to, y.scale, y.limit,
                            );
                        },
                    );
                } else if read.window && !draw.window {
                    c.with_images(
                        draw.colors,
                        Attachment::Empty,
                        Attachment::Empty,
                        ds,
                        0,
                        |_, dst_surf| {
                            done = dst_surf.blit_nearest_color_from(
                                window, x.start, x.end, x.from, x.to, x.scale, x.limit, y.start,
                                y.end, y.from, y.to, y.scale, y.limit,
                            );
                        },
                    );
                }
                if done {
                    return Ok(());
                }
            }
            // Stage a single clipped row so even two bindings of the same
            // storage never alias. Overlapping self-blits are unspecified.
            let mut row = Vec::new();
            let copies = draw.samples.max(1);
            row.try_reserve_exact((x.end - x.start) as usize * copies)
                .map_err(|_| OUT_OF_MEMORY)?;
            for dy in y.start..y.end {
                let Some(sy) = y.sample(dy) else {
                    continue;
                };
                row.clear();
                read.with(c, window, rs, color, depth, stencil, |s| {
                    for dx in x.start..x.end {
                        let Some(sx) = x.sample(dx) else {
                            continue;
                        };
                        for i in 0..copies {
                            // Copy equal sample counts directly or replicate a
                            // single source. Resolve depth and stencil together
                            // from sample zero and average color in linear space
                            // when FRAMEBUFFER_SRGB requests decoding.
                            s.select_sample(if read.samples == 0 { 0 } else { i });
                            let z = depth.then(|| s.depth_at(sx as i32, sy as i32));
                            let st = stencil.then(|| s.stencil_at(sx as i32, sy as i32));
                            let rgba = color.then(|| {
                                if read.samples != 0 && draw.samples == 0 {
                                    let mut sum = [0.; 4];
                                    for j in 0..read.samples {
                                        s.select_sample(j);
                                        let value = sample(s, sx as i32, sy as i32, decode);
                                        for k in 0..4 {
                                            sum[k] += value[k];
                                        }
                                    }
                                    sum.map(|v| v / read.samples as f64)
                                } else if filter == LINEAR && !multisampled {
                                    linear(s, sx, sy, decode)
                                } else {
                                    sample(s, sx as i32, sy as i32, decode)
                                }
                            });
                            row.push((dx as usize, i, rgba, z, st));
                        }
                    }
                });
                draw.with(c, window, ds, color, depth, stencil, |s| {
                    for &(dx, i, rgba, z, st) in &row {
                        s.select_sample(i);
                        s.store_blit(dx, dy as usize, rgba, z, st);
                    }
                });
            }
            Ok(())
        })
    }
}
