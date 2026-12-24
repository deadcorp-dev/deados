//! OpenGL 4.6 section 8.9. A view owns a reference to a buffer
//! generation. Resolve its bytes at fetch time, including after BufferData.
use super::{
    Context, INVALID_ENUM, INVALID_OPERATION, INVALID_VALUE, TEXTURE_BUFFER, Texture, Textures,
};
use crate::arrays::{
    Buffers,
    vertex::{VertexInput, read_element},
};

pub(crate) const MAX_TEXELS: usize = 1 << 24;
pub(crate) const ALIGNMENT: usize = 16;

#[derive(Clone, Copy)]
struct Format {
    internal: u32,
    channels: i32,
    scalar: u32,
    bits: i32,
    ty: i32,
}

impl Format {
    // Table 8.16. Only 32-bit components permit an RGB view.
    fn new(internal: u32) -> Option<Self> {
        let (channels, scalar, normalized) = match internal {
            0x8229 => (1, 0x1401, true),
            0x822a => (1, 0x1403, true),
            0x822b => (2, 0x1401, true),
            0x822c => (2, 0x1403, true),
            0x8058 => (4, 0x1401, true),
            0x805b => (4, 0x1403, true),
            0x822d => (1, 0x140b, false),
            0x822e => (1, 0x1406, false),
            0x822f => (2, 0x140b, false),
            0x8230 => (2, 0x1406, false),
            0x8815 => (3, 0x1406, false),
            0x881a => (4, 0x140b, false),
            0x8814 => (4, 0x1406, false),
            // R and RG integer formats have the same ordering as BYTE
            // through UNSIGNED_INT.
            0x8231..=0x8236 => (1, 0x1400 + (internal - 0x8231), false),
            0x8237..=0x823c => (2, 0x1400 + (internal - 0x8237), false),
            0x8d83 => (3, 0x1404, false),
            0x8d71 => (3, 0x1405, false),
            0x8d8e => (4, 0x1400, false),
            0x8d7c => (4, 0x1401, false),
            0x8d88 => (4, 0x1402, false),
            0x8d76 => (4, 0x1403, false),
            0x8d82 => (4, 0x1404, false),
            0x8d70 => (4, 0x1405, false),
            _ => return None,
        };
        let bits = match scalar {
            0x1400 | 0x1401 => 8,
            0x1402 | 0x1403 | 0x140b => 16,
            _ => 32,
        };
        let ty = match scalar {
            _ if normalized => 0x8c17, // UNSIGNED_NORMALIZED
            0x1406 | 0x140b => 0x1406,
            0x1400 | 0x1402 | 0x1404 => 0x1404,
            _ => 0x1405,
        };
        Some(Self {
            internal,
            channels,
            scalar,
            bits,
            ty,
        })
    }

    fn bytes(self) -> usize {
        (self.channels * self.bits / 8) as usize
    }
}

#[derive(Clone, Copy)]
pub(super) struct View {
    pub(super) slot: usize,
    format: Format,
    offset: usize,
    size: Option<usize>,
}

impl View {
    fn size(self, buffers: &Buffers) -> usize {
        self.size.unwrap_or_else(|| buffers.view_size(self.slot))
    }

    fn width(self, buffers: &Buffers) -> usize {
        (self.size(buffers) / self.format.bytes()).min(MAX_TEXELS)
    }

    fn fetch(self, buffers: &Buffers, index: usize, component: u32) -> Option<[f32; 4]> {
        if index >= self.width(buffers) {
            return None;
        }
        let fmt = self.format;
        // The shader encodes the sampler's scalar result type. Only
        // normalized and floating formats produce numeric float lanes.
        let input = match (component, fmt.ty) {
            (0x1406, 0x8c17) => VertexInput::Float(true),
            (0x1406, 0x1406) => VertexInput::Float(false),
            (0x1404, 0x1404) | (0x1405, 0x1405) => VertexInput::Integer,
            _ => return None,
        };
        let start = self.offset.checked_add(index.checked_mul(fmt.bytes())?)?;
        let bytes = buffers.view_bytes(self.slot, start..start.checked_add(fmt.bytes())?)?;
        read_element(bytes, fmt.channels, fmt.scalar, input)
    }
}

impl Textures {
    fn buffer_view(&self, index: Option<usize>) -> Option<View> {
        index
            .map_or(&self.default_buffer, |i| &self.objects[i])
            .buffer
    }

    pub(crate) fn buffer_size(&self, buffers: &Buffers, unit: usize) -> usize {
        self.current_buffer
            .get(unit)
            .and_then(|&i| self.buffer_view(i))
            .map_or(0, |v| v.width(buffers))
    }

    pub(crate) fn buffer_fetch(
        &self,
        buffers: &Buffers,
        unit: usize,
        index: i32,
        component: u32,
    ) -> Option<[f32; 4]> {
        self.buffer_view(*self.current_buffer.get(unit)?)?.fetch(
            buffers,
            index.try_into().ok()?,
            component,
        )
    }
}

impl Context {
    pub fn texture_buffer(
        &mut self,
        texture: impl Into<Texture>,
        internal: u32,
        name: u32,
        range: Option<(isize, isize)>,
    ) {
        let Some(slot) = self.texture_slot(texture.into(), Some(TEXTURE_BUFFER)) else {
            return;
        };
        let Some(format) = Format::new(internal) else {
            return self.error(INVALID_ENUM);
        };
        let view = if name == 0 {
            None
        } else {
            let Some((id, len)) = self.buffers.texture_store(name) else {
                return self.error(INVALID_OPERATION);
            };
            let (offset, size) = if let Some((start, count)) = range {
                if start < 0
                    || count <= 0
                    || !(start as usize).is_multiple_of(ALIGNMENT)
                    || (start as usize)
                        .checked_add(count as usize)
                        .is_none_or(|end| end > len)
                {
                    return self.error(INVALID_VALUE);
                }
                (start as usize, Some(count as usize))
            } else {
                (0, None)
            };
            self.buffers.retain_view(id);
            Some(View {
                slot: id,
                format,
                offset,
                size,
            })
        };
        let object = self.textures.object_mut(slot);
        if let Some(old) = core::mem::replace(&mut object.buffer, view) {
            self.buffers.release_view(old.slot);
        }
    }

    pub(crate) fn release_default_buffer_view(&mut self) {
        if let Some(view) = self.textures.default_buffer.buffer.take() {
            self.buffers.release_view(view.slot);
        }
    }

    pub(super) fn buffer_texture_level(
        &mut self,
        index: Option<usize>,
        level: i32,
        key: u32,
    ) -> Option<i32> {
        if level != 0 {
            self.error(INVALID_VALUE);
            return None;
        }
        let view = self.textures.buffer_view(index);
        Some(match key {
            0x8c2d => view.map_or(0, |v| self.buffers.name(v.slot) as i32),
            0x919d => view.map_or(0, |v| v.offset as i32),
            0x919e => view.map_or(0, |v| v.size(&self.buffers).min(i32::MAX as usize) as i32),
            0x1000 => view.map_or(0, |v| v.width(&self.buffers) as i32),
            0x1001 | 0x8071 => i32::from(view.is_some()),
            0x1003 => view.map_or(0x8229, |v| v.format.internal as i32),
            0x805c..=0x805f | 0x8c10..=0x8c13 => view.map_or(0, |v| {
                let f = v.format;
                if (key & 3) as i32 >= f.channels {
                    0
                } else if key < 0x8c10 {
                    f.bits
                } else {
                    f.ty
                }
            }),
            0x1005 | 0x88f1 | 0x884a | 0x8c16 | 0x86a1 | 0x9106 => 0,
            _ => {
                self.error(if key == 0x86a0 {
                    INVALID_OPERATION
                } else {
                    INVALID_ENUM
                });
                return None;
            }
        })
    }
}
