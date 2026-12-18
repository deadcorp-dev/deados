//! Fixed-function object-space lists. Snapshot all shader inputs before
//! the caller pops its matrices or a later list changes the material.
use super::{CULL, Context, LIGHT0, LIGHTING, LitGroup, NORMALIZE, Surface, TEXTURE, Vertex};
use crate::math::{self, ID};

pub(super) fn group(
    c: &Context,
    plan: crate::display_list::Plan,
    [w, h]: [usize; 2],
    start: usize,
    limit: usize,
) -> Option<LitGroup> {
    let required = LIGHTING | LIGHT0 | NORMALIZE | CULL;
    if c.flags & required != required
        || c.state.front != 0x901
        || c.state.cull != 0x405
        || c.state.range != [0., 1.]
        || c.viewport != [0, 0, w as i32, h as i32]
        || c.flags & TEXTURE != 0 && c.matrices[2] != ID
        || c.programs.capturing.is_some()
    {
        return None;
    }
    let end = start.checked_add(plan.vertices).filter(|&n| n <= limit)?;
    let (ambient, diffuse) = plan.material.map_or((c.ambient, c.diffuse), |m| (m, m));
    let mut words = [0; 41];
    words[0] = end as u32;
    let mvp = math::mul(c.matrices[1], c.matrices[0]);
    let axes =
        [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|axis| math::normal(c.matrices[0], axis));
    let mut rows = [[0.; 4]; 10];
    rows[..4].copy_from_slice(&mvp);
    for i in 0..3 {
        for j in 0..3 {
            rows[4 + i][j] = axes[j][i];
        }
        rows[7][i] = c.light[i];
        rows[8][i] = ambient[i] * c.legacy.global[i];
        rows[9][i] = diffuse[i];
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
                    let l = row(7);
                    let lambert = (l[0] * n[0] + l[1] * n[1] + l[2] * n[2]).max(0.);
                    Vertex {
                        p: math::transform(mvp, [x, y, z, w]),
                        rgb: core::array::from_fn(|k| {
                            (row(8)[k] + lambert * row(9)[k]).clamp(0., 1.)
                        }),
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
