//! Compile fixed-function list structure once. The stored commands are
//! still authoritative for unbatched draws and the first geometry upload.
use crate::{Command, Context};
use core::sync::atomic::{AtomicU64, Ordering};

// Drawables can outlive a context. A name or address alone cannot
// distinguish redefinitions, context switches or allocator reuse.
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Default)]
pub(crate) struct Plan {
    generation: u64,
    pub vertices: usize,
    pub material: Option<[f32; 3]>,
    normal: Option<[f32; 3]>,
    texcoord: Option<[f32; 4]>,
    flat: Option<bool>,
    needs_texcoord: bool,
    primitives: u32,
}

impl Plan {
    pub fn compile(code: &[Command]) -> Option<Self> {
        use Command::*;
        let mut plan = Self::default();
        let mut independent = true;
        let mut mode = 0;
        let mut n = 0usize;
        for &cmd in code {
            match cmd {
                Material(0x404 | 0x408, 0x1602, [r, g, b, _])
                    if mode == 0 && plan.vertices == 0 =>
                {
                    plan.material = Some([r, g, b]);
                }
                Begin(m @ 4..=9) if mode == 0 => {
                    mode = m;
                    n = 0;
                }
                End if mode != 0 => {
                    let count = match mode {
                        4 => n / 3,
                        7 => n / 4,
                        8 => (n / 2).saturating_sub(1),
                        _ => n.saturating_sub(2),
                    };
                    let corners = if matches!(mode, 7 | 8) { 6 } else { 3 };
                    plan.vertices = plan.vertices.checked_add(count.checked_mul(corners)?)?;
                    plan.primitives = plan.primitives.saturating_add(count as u32);
                    mode = 0;
                }
                Vertex(_) | Position([_, _, _, 1.]) if mode != 0 => {
                    // Only skip assembly if all attributes that reach the
                    // geometry buffer are determined by this definition.
                    independent &= plan.normal.is_some() && plan.flat.is_some();
                    plan.needs_texcoord |= plan.texcoord.is_none();
                    n += 1;
                }
                Normal(v) => plan.normal = Some(v),
                Tex(v) => plan.texcoord = Some(v),
                Shade(m @ (0x1d00 | 0x1d01)) if mode == 0 => plan.flat = Some(m == 0x1d00),
                // Preserve errors and color tracking via ordinary dispatch.
                Color(_) | Rgba(_) => independent = false,
                Shade(_) if mode == 0 => independent = false,
                _ => return None,
            }
        }
        if plan.vertices == 0 || mode != 0 {
            return None;
        }
        if independent {
            plan.generation = NEXT
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .unwrap_or(0);
        }
        Some(plan)
    }

    pub fn key(self, textured: bool) -> u64 {
        if textured && self.needs_texcoord {
            0
        } else {
            self.generation
        }
    }

    pub fn apply(self, c: &mut Context) {
        if let Some(m) = self.material {
            c.ambient = m;
            c.diffuse = m;
        }
        if let Some(v) = self.texcoord {
            c.texcoord = v;
        }
        c.normal = self.normal.unwrap();
        c.flat = self.flat.unwrap();
        // Object draws exclude transform feedback. A quad counts once
        // even though its resident range contains two triangles.
        c.queries.generated(self.primitives);
    }
}
