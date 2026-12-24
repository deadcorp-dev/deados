//! D3D7 supplies a packed FVF or one pointer/stride pair per attribute.
//! The fixed-function rasterizer and ProcessVertices use the same fetch.
use super::*;
use deados_bindings::ddraw::{PointerStride, StridedData};

pub(crate) struct VertexLayout(Format);

pub(crate) struct VertexSource<'a> {
    format: &'a Format,
    input: Source,
}

impl VertexLayout {
    pub(crate) fn new(fvf: u32) -> Option<Self> {
        declaration::legacy_format(fvf).map(Self)
    }

    pub(crate) fn stride(&self) -> usize {
        self.0.sizes[0]
    }

    pub(crate) fn packed(&self, data: *const u8, vertices: u32) -> VertexSource<'_> {
        VertexSource::new(&self.0, Input::single(data, self.stride() as u32), vertices)
    }

    // Consume a fresh packed layout. Each enabled attribute gets its own
    // stream and offset zero. D3D7 passes texture dimensions in the FVF.
    pub(crate) fn strided(&mut self, data: StridedData, vertices: u32) -> Option<VertexSource<'_>> {
        let f = &mut self.0;
        if f.pretransformed {
            return None;
        }
        f.sizes.fill(0);
        let mut streams = [Input::default(); STREAMS];
        let mut bind = |slot: usize, attr: &mut Attribute, ptr: PointerStride, size: usize| {
            let stride = ptr.stride as usize;
            let extent = stride
                .checked_mul(vertices.saturating_sub(1) as usize)?
                .checked_add(size)?;
            if ptr.data.is_null() || extent > isize::MAX as usize || (stride != 0 && stride < size)
            {
                return None;
            }
            *attr = Attribute {
                stream: slot,
                offset: 0,
            };
            streams[slot] = Input {
                data: ptr.data,
                stride,
                divisor: 0,
            };
            f.sizes[slot] = size;
            Some(())
        };
        bind(0, &mut f.position, data.position, 12)?;
        if let Some(a) = &mut f.normal {
            bind(1, a, data.normal, 12)?;
        }
        if let Some(a) = &mut f.diffuse {
            bind(2, a, data.diffuse, 4)?;
        }
        if let Some(a) = &mut f.specular {
            bind(3, a, data.specular, 4)?;
        }
        for (i, attr) in f.texture.iter_mut().enumerate() {
            if let Some((a, n)) = attr {
                bind(4 + i, a, data.texture[i], *n * 4)?;
            }
        }
        Some(VertexSource::new(f, streams, vertices))
    }
}

impl<'a> VertexSource<'a> {
    fn new(format: &'a Format, streams: [Input; STREAMS], vertices: u32) -> Self {
        Self {
            format,
            input: Source {
                instance: 0,
                streams,
                vertices: vertices as usize,
                minimum: 0,
                indices: ptr::null(),
                wide: false,
            },
        }
    }

    // SAFETY: the owner holds the device lock. Streams cover the supplied
    // vertex window. The caller supplies the WORD indices for this draw.
    pub(in crate::d3d9) unsafe fn draw(
        mut self,
        device: *mut Device,
        kind: u32,
        count: u32,
        indices: *const u16,
        light: bool,
    ) -> i32 {
        self.input.indices = indices.cast();
        unsafe {
            draw_with_format(
                device,
                kind,
                count,
                self.input,
                1,
                Some((self.format, light)),
            )
        }
    }

    // SAFETY: both stores are live under the DirectDraw guard. The caller
    // has checked the complete source and destination vertex windows.
    pub(in crate::d3d9) unsafe fn process(
        self,
        state: &device::State,
        output: &VertexLayout,
        dest: *mut u8,
        light: bool,
        copy: bool,
    ) -> i32 {
        let src = self.format;
        let dst = &output.0;
        if src.pretransformed || !dst.pretransformed || dst.normal.is_some() {
            return INVALID;
        }
        if copy
            && src
                .texture
                .iter()
                .zip(dst.texture)
                .any(|(a, b)| matches!((a,b), (Some((_,m)),Some((_,n))) if *m != n))
        {
            return INVALID;
        }
        let t = &state.transforms;
        let matrix = multiply(&multiply(&t[256], &t[2]), &t[3]);
        let vp = state.viewport;
        for i in 0..self.input.vertices {
            // Transform and light according to D3DVOP, independently of
            // the device's D3DRENDERSTATE_LIGHTING setting for draws.
            let mode = if light { Lighting::Cpu } else { Lighting::Off };
            let v = unsafe { fetch(&self.input, src, [0, 1], i, &matrix, state, mode) };
            let q = 1. / v.p[3];
            let pos = [
                vp.x as f32 + (1. + v.p[0] * q) * (vp.width as f32 * 0.5),
                vp.y as f32 + (1. - v.p[1] * q) * (vp.height as f32 * 0.5),
                vp.min_z + v.p[2] * q * (vp.max_z - vp.min_z),
                q,
            ];
            // Packed output offsets come from the shared FVF parser. No
            // unrequested texture data or padding is overwritten.
            unsafe {
                let p = dest.add(i * output.stride());
                p.cast::<[f32; 4]>().write_unaligned(pos);
                if (light || copy)
                    && let Some(a) = dst.diffuse
                {
                    p.add(a.offset)
                        .cast::<u32>()
                        .write_unaligned(pack(v.c.map(channel)));
                }
                if !copy {
                    continue;
                }
                if let Some(a) = dst.specular {
                    let spec = src.specular.map_or(0, |attr| {
                        self.input.attribute(i, attr).cast::<u32>().read_unaligned()
                    });
                    p.add(a.offset).cast::<u32>().write_unaligned(spec);
                }
                for (from, to) in src.texture.iter().zip(dst.texture) {
                    if let (Some((input, n)), Some((out, _))) = (from, to) {
                        ptr::copy(self.input.attribute(i, *input), p.add(out.offset), *n * 4);
                    }
                }
            }
        }
        OK
    }
}
