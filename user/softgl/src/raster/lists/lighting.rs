//! Fixed-function object-space lists. Snapshot all shader inputs before
//! the caller pops its matrices or a later list changes the material.
use super::{CULL, Context, LIGHTING, LitGroup, NORMALIZE, Surface, Vertex};
use crate::math::{self, ID};
use deados_abi::graphics::{TRIANGLE_LIGHTS, TRIANGLE_MULTI_WORDS};

// The first two vectors straddle the constant ambient row of the
// original one-light record. Subsequent pairs are contiguous.
fn light_rows(index: usize) -> (usize, usize) {
    let diffuse = 9 + 2 * index;
    (if index == 0 { 7 } else { diffuse - 1 }, diffuse)
}

pub(super) fn group(
    c: &Context,
    plan: crate::display_list::Plan,
    [w, h]: [usize; 2],
    start: usize,
    limit: usize,
) -> Option<LitGroup> {
    let required = LIGHTING | NORMALIZE | CULL;
    if c.flags & required != required
        || c.state.front != 0x901
        || c.state.cull != 0x405
        || c.state.range != [0., 1.]
        || c.viewport != [0, 0, w as i32, h as i32]
        || c.textures.fixed_mask() != 0 && c.matrices[2] != ID
        || c.programs.capturing.is_some()
    {
        return None;
    }
    let end = start.checked_add(plan.vertices).filter(|&n| n <= limit)?;
    let (ambient, terms) = c.lighting.list_rows(plan.material)?;
    let mut words = [0; TRIANGLE_MULTI_WORDS];
    words[0] = end as u32;
    let mvp = math::mul(c.matrices[1], c.matrices[0]);
    let axes =
        [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|axis| math::normal(c.matrices[0], axis));
    let mut rows = [[0.; 4]; (TRIANGLE_MULTI_WORDS - 1) / 4];
    rows[..4].copy_from_slice(&mvp);
    for i in 0..3 {
        for j in 0..3 {
            rows[4 + i][j] = axes[j][i];
        }
        rows[8][i] = ambient[i];
    }
    for (i, (direction, diffuse)) in terms.into_iter().enumerate() {
        let (l, d) = light_rows(i);
        rows[l][..3].copy_from_slice(&direction);
        rows[d][..3].copy_from_slice(&diffuse);
    }
    rows[8][3] = 1.;
    for (dst, f) in words[1..].iter_mut().zip(rows.into_iter().flatten()) {
        if !f.is_finite() || f.abs() > 65536. {
            return None;
        }
        *dst = f.to_bits();
    }
    Some(words)
}

impl Surface {
    pub(super) fn replay_objects(&mut self, c: &mut Context) {
        // Primitive assembly already selected the provoking normal on flat
        // faces. Replay shading and clipping without repeating GL commands.
        let flat = c.flat;
        c.flat = false;
        let mut start = 0;
        for g in 0..self.batch.groups.len() {
            let group = self.batch.groups[g];
            let end = group[0] as usize;
            let row = |r: usize| -> [f32; 4] {
                core::array::from_fn(|j| f32::from_bits(group[1 + r * 4 + j]))
            };
            let mvp = [row(0), row(1), row(2), row(3)];
            for i in (start..end).step_by(3) {
                let tri = core::array::from_fn::<_, 3, _>(|j| {
                    let [x, y, z, w, a, b, d, _] = self.batch.saved[i + j];
                    let dot = |r: [f32; 4]| r[0] * a + r[1] * b + r[2] * d;
                    let n = math::unit([dot(row(4)), dot(row(5)), dot(row(6))]);
                    let mut rgb = row(8);
                    for i in 0..TRIANGLE_LIGHTS {
                        let (light, diffuse) = light_rows(i);
                        let l = row(light);
                        let lambert = (l[0] * n[0] + l[1] * n[1] + l[2] * n[2]).max(0.);
                        for k in 0..3 {
                            rgb[k] += lambert * row(diffuse)[k];
                        }
                    }
                    Vertex {
                        p: math::transform(mvp, [x, y, z, w]),
                        rgb: core::array::from_fn(|k| rgb[k].clamp(0., 1.)),
                        uv: if self.batch.textured {
                            self.batch.uv[i + j]
                        } else {
                            [0.; 4]
                        },
                        plane: 1.,
                        alpha: 1.,
                        ..Vertex::default()
                    }
                });
                self.polygon(&tri, c, tri[0]);
            }
            start = end;
        }
        c.flat = flat;
    }
}
