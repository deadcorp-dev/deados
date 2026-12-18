use super::*;

// IID_ID3D10Texture2D and IID_ID3D11Texture2D, in GUID memory order.
#[repr(C, align(4))]
struct Guid([u8; 16]);
const TEX10: Guid = Guid([
    4, 0x4c, 0x7e, 0x9b, 0x2c, 0x34, 6, 0x41, 0xa1, 0x9f, 0x4f, 0x27, 4, 0xf6, 0x89, 0xf0,
]);
const TEX11: Guid = Guid([
    0xf2, 0xaa, 0x15, 0x6f, 8, 0xd2, 0x89, 0x4e, 0x9a, 0xb4, 0x48, 0x95, 0x35, 0xd3, 0x4f, 0x9c,
]);

#[repr(C)]
struct Element {
    name: *const u8,
    index: u32,
    format: u32,
    slot: u32,
    offset: u32,
    class: u32,
    step: u32,
}
impl Element {
    fn float4(name: &'static core::ffi::CStr, offset: u32) -> Self {
        Self {
            name: name.as_ptr().cast(),
            index: 0,
            format: 2,
            slot: 0,
            offset,
            class: 0,
            step: 0,
        }
    }
}
const _: () = {
    assert!(size_of::<Element>() == 32 && offset_of!(Element, offset) == 20);
    assert!(size_of::<Guid>() == 16);
};

type Vertex = [f32; 8];
const STRIDE: u32 = size_of::<Vertex>() as u32;

pub(in crate::graphics) struct Pipeline {
    gpu: Device,
    swap: Com,
    back: Com,
    color: Com,
    depth: Com,
    staging: Com,
    vertices: Com,
    layout: Com,
    vs: Com,
    ps: Com,
}

impl Pipeline {
    pub(in crate::graphics) fn new(
        api: Api,
        window: Handle,
        size: [i32; 2],
        renderer: &mut String,
    ) -> TestResult<Self> {
        let [width, height] = size.map(|n| n as u32);
        let mut desc = ChainDesc {
            width,
            height,
            refresh: [0, 1],
            format: RGBA8,
            scan: 0,
            scaling: 0,
            samples: [1, 0],
            usage: 0x20,
            count: 1,
            window,
            windowed: 1,
            effect: 0,
            flags: 0,
        };
        let (gpu, swap) = Device::create(api, Some(&mut desc), renderer)?;
        let swap = swap.ok_or("Missing DXGI swap chain")?;
        let d = &gpu.device;
        let iid = if gpu.immediate.is_some() {
            &TEX11
        } else {
            &TEX10
        };
        let back = output("GetBuffer", |out| unsafe {
            method!(swap,9,(u32,*const Guid,*mut Handle)->i32)(swap.0, 0, iid, out)
        })?;
        let texture = |description: [u32; 11]| {
            output("CreateTexture2D", |out| unsafe {
                method!(d,gpu.slot(73,5),(*const u32,*const Initial,*mut Handle)->i32)(
                    d.0,
                    description.as_ptr(),
                    null(),
                    out,
                )
            })
        };
        // Both SDK texture descriptors use the same eleven UINT-sized fields.
        let staging = texture([width, height, 1, 1, RGBA8, 1, 0, STAGING, 0, READ, 0])?;
        let z = texture([width, height, 1, 1, 40, 1, 0, 0, 0x40, 0, 0])?; // D32_FLOAT
        let color = gpu.view(&back, View::Color)?;
        let depth = gpu.view(&z, View::Depth)?;
        let (v, p): (&[u8], &[u8]) = if api == Api::D3D10 {
            (include_bytes!("vertex.dxbc"), include_bytes!("pixel.dxbc"))
        } else {
            (
                include_bytes!("vertex41.dxbc"),
                include_bytes!("pixel41.dxbc"),
            )
        };
        let vs = gpu.shader(Stage::Vertex, v)?;
        let ps = gpu.shader(Stage::Pixel, p)?;
        let elements = [
            Element::float4(c"POSITION", 0),
            Element::float4(c"COLOR", 16),
        ];
        let layout = output("CreateInputLayout", |out| unsafe {
            method!(d,gpu.slot(78,11),(*const Element,u32,*const u8,usize,*mut Handle)->i32)(
                d.0,
                elements.as_ptr(),
                2,
                v.as_ptr(),
                v.len(),
                out,
            )
        })?;
        let vertices = gpu.buffer(STRIDE * 3 * scene::TRIANGLES as u32, 1, false, None)?;
        let pipeline = Self {
            gpu,
            swap,
            back,
            color,
            depth,
            staging,
            vertices,
            layout,
            vs,
            ps,
        };
        pipeline.bind(size)?;
        Ok(pipeline)
    }

    fn bind(&self, size: [i32; 2]) -> TestResult<()> {
        let gpu = &self.gpu;
        let c = gpu.ctx();
        let [x, y, side] = scene::viewport(size);
        let top = size[1] - side - y;
        unsafe {
            // D3D11 uses floats for the entire viewport. D3D10 uses integers
            // for the rectangle and floats for the depth range.
            if gpu.immediate.is_some() {
                let viewport = [x as f32, top as f32, side as f32, side as f32, 0., 1.];
                method!(c,44,(u32,*const f32)->())(c.0, 1, viewport.as_ptr());
                method!(c,11,(Handle,*const Handle,u32)->())(c.0, self.vs.0, null(), 0);
                method!(c,9,(Handle,*const Handle,u32)->())(c.0, self.ps.0, null(), 0);
            } else {
                let viewport = [
                    x as u32,
                    top as u32,
                    side as u32,
                    side as u32,
                    0,
                    1f32.to_bits(),
                ];
                method!(c,30,(u32,*const u32)->())(c.0, 1, viewport.as_ptr());
                method!(c,7,(Handle)->())(c.0, self.vs.0);
                method!(c,5,(Handle)->())(c.0, self.ps.0);
            }
            method!(c,gpu.slot(24,33),(u32,*const Handle,Handle)->())(
                c.0,
                1,
                &self.color.0,
                self.depth.0,
            );
            method!(c,gpu.slot(11,17),(Handle)->())(c.0, self.layout.0);
            method!(c,gpu.slot(12,18),(u32,u32,*const Handle,*const u32,*const u32)->())(
                c.0,
                0,
                1,
                &self.vertices.0,
                &STRIDE,
                &0,
            );
            method!(c,gpu.slot(18,24),(u32)->())(c.0, 4); // TRIANGLELIST
        }
        gpu.status()
    }

    pub(in crate::graphics) fn draw(
        &self,
        mesh: &scene::Mesh,
        size: [i32; 2],
        check_back: Option<bool>,
    ) -> TestResult<()> {
        self.draw_lists(mesh, size, check_back, mesh.len(), None)?;
        self.present()
    }

    pub(in crate::graphics) fn draw_lists(
        &self,
        mesh: &scene::Mesh,
        size: [i32; 2],
        check_back: Option<bool>,
        vertices_per_draw: usize,
        mut after_flush: Option<&mut dyn FnMut() -> TestResult<()>>,
    ) -> TestResult<()> {
        let gpu = &self.gpu;
        let c = gpu.ctx();
        let mut vertices = mesh.map(|v| {
            let [r, g, b] = v.rgb.map(|n| n as f32 / 255.);
            [v.x, v.y, v.depth, 1., r, g, b, 1.]
        });
        // The lab exposes clockwise fronts only. Match the other tests'
        // two-sided drawing by orienting each projected face clockwise.
        for tri in vertices.chunks_exact_mut(3) {
            let (a, b, c) = (tri[0], tri[1], tri[2]);
            if (b[0] - a[0]) * (c[1] - a[1]) > (b[1] - a[1]) * (c[0] - a[0]) {
                tri.swap(1, 2);
            }
        }
        let [r, g, b] = scene::BACKGROUND.map(|n| n as f32 / 255.);
        unsafe {
            method!(c,gpu.slot(34,48),(Handle,u32,*const c_void,*const Vertex,u32,u32)->())(
                c.0,
                self.vertices.0,
                0,
                null(),
                vertices.as_ptr(),
                0,
                0,
            );
            method!(c,gpu.slot(35,50),(Handle,*const f32)->())(
                c.0,
                self.color.0,
                [r, g, b, 1.].as_ptr(),
            );
            method!(c,gpu.slot(36,53),(Handle,u32,f32,u8)->())(c.0, self.depth.0, 1, 1., 0);
            let draw = method!(c,gpu.slot(9,13),(u32,u32)->());
            for start in (0..vertices.len()).step_by(vertices_per_draw) {
                let count = vertices_per_draw.min(vertices.len() - start);
                draw(c.0, count as u32, start as u32);
                if start + count < vertices.len()
                    && let Some(hook) = &mut after_flush
                {
                    self.flush();
                    hook()?;
                }
            }
        }
        gpu.status()?;
        if let Some(back) = check_back {
            gpu.read(&self.staging, &self.back, |map| {
                let [w, h] = size;
                if map.row < w as u32 * 4 {
                    return Err("Invalid RGBA row pitch".into());
                }
                let colors = scene::samples(w, h, back).map(|(x, y)| unsafe {
                    // The staging texture has the same dimensions as the chain.
                    let p = map.data.add(y as usize * map.row as usize + x as usize * 4);
                    [*p, *p.add(1), *p.add(2)]
                });
                if !scene::matches(colors) {
                    return Err("DXGI pixel mismatch".into());
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    pub(in crate::graphics) fn flush(&self) {
        let c = self.gpu.ctx();
        unsafe { method!(c,self.gpu.slot(70,111),()->())(c.0) }
    }

    pub(in crate::graphics) fn present(&self) -> TestResult<()> {
        check("Present", unsafe {
            method!(self.swap,8,(u32,u32)->i32)(self.swap.0, 0, 0)
        })
    }
}
impl Drop for Pipeline {
    fn drop(&mut self) {
        self.gpu.clear();
    }
}
