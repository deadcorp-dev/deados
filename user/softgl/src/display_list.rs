//! Compile fixed-function list structure once. The stored commands are
//! still authoritative for unbatched draws and the first geometry upload.
use crate::{Command, Context, INVALID_ENUM, INVALID_VALUE, OUT_OF_MEMORY, Surface};
use core::sync::atomic::{AtomicU64, Ordering};

// Drawables can outlive a context. A name or address alone cannot
// distinguish redefinitions, context switches or allocator reuse.
static NEXT: AtomicU64 = AtomicU64::new(1);

pub(super) const MAX_NESTING: u8 = 64;

#[derive(Clone, Copy, Default)]
pub(crate) struct Plan {
    generation: u64,
    pub vertices: usize,
    pub material: Option<(u32, [f32; 4])>,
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
                Material(face @ (0x404 | 0x408), 0x1602, color)
                    if mode == 0 && plan.vertices == 0 =>
                {
                    // A second update may leave different values on each
                    // face. Replay those lists through ordinary commands.
                    if plan.material.replace((face, color)).is_some() {
                        return None;
                    }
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
        if let Some((face, m)) = self.material {
            c.set_material(face, 0x1602, m);
        }
        if let Some(v) = self.texcoord {
            c.texcoord[0] = v;
        }
        c.normal = self.normal.unwrap();
        c.flat = self.flat.unwrap();
        // Object draws exclude transform feedback. A quad counts once
        // even though its resident range contains two triangles.
        c.queries.generated(self.primitives);
    }
}

impl Context {
    /// Execute a sequence with the base in effect at the start of this
    /// CallLists. A child may change the base for the *next* call.
    ///
    /// # Safety
    /// For a positive count and valid type, the caller provides that many
    /// readable offsets for the duration of this call. No alignment required.
    pub unsafe fn call_lists(&mut self, s: &mut Surface, n: i32, kind: u32, p: *const u8) -> bool {
        if n == 0 {
            return s.list_pending();
        }
        let width = match kind {
            _ if n < 0 => 0,
            0x1400..=0x1401 => 1,
            0x1402..=0x1403 | 0x1407 => 2,
            0x1408 => 3,
            0x1404..=0x1406 | 0x1409 => 4,
            _ => 0,
        };
        if width == 0 || p.is_null() || n as usize > isize::MAX as usize / width {
            let code = if n > 0 && width == 0 {
                INVALID_ENUM
            } else {
                INVALID_VALUE
            };
            self.submit(s, Command::ListError(code));
            return s.list_pending();
        }

        // SAFETY: the checks above bound the byte count by isize::MAX.
        // The GL pointer refers to client storage, even with a buffer bound.
        let bytes = unsafe { core::slice::from_raw_parts(p, n as usize * width) };
        let offsets = bytes.chunks_exact(width).map(|v| match kind {
            0x1400 => v[0] as i8 as u32,
            0x1401 => u32::from(v[0]),
            0x1402 => i16::from_ne_bytes([v[0], v[1]]) as u32,
            0x1403 => u16::from_ne_bytes([v[0], v[1]]) as u32,
            0x1404 | 0x1405 => u32::from_ne_bytes([v[0], v[1], v[2], v[3]]),
            // Section 5.4 truncates floats. Preserve negative offsets
            // and the full unsigned range before adding the base.
            0x1406 => f32::from_ne_bytes([v[0], v[1], v[2], v[3]]) as i64 as u32,
            // GL_2_BYTES through GL_4_BYTES store the most significant byte first.
            0x1407 => u16::from_be_bytes([v[0], v[1]]) as u32,
            0x1408 => u32::from_be_bytes([0, v[0], v[1], v[2]]),
            _ => u32::from_be_bytes([v[0], v[1], v[2], v[3]]),
        });
        if let Some(list) = &mut self.recording {
            let execute = list.execute;
            if !list.failed {
                if list.offsets.try_reserve(offsets.len()).is_err()
                    || list.code.try_reserve(1).is_err()
                {
                    list.failed = true;
                    self.error(OUT_OF_MEMORY);
                } else {
                    let start = list.offsets.len();
                    list.offsets.extend(offsets.clone());
                    list.code.push(Command::CallLists {
                        start,
                        end: list.offsets.len(),
                    });
                }
            }
            if !execute {
                return s.list_pending();
            }
        }
        let base = self.list_base;
        for offset in offsets {
            self.call_relative(s, base, offset, 0);
        }
        s.list_pending()
    }

    pub(super) fn call_relative(&mut self, s: &mut Surface, base: u32, offset: u32, depth: u8) {
        let id = base.wrapping_add(offset);
        // A zero result is an undefined name, unlike a direct CallList(0).
        if id != 0 {
            self.call_list(s, id, depth, true);
        }
    }
}
