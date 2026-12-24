//! D3D12 uses the DXBC input assembler, shader interpreter and triangle
//! rasterizer without constructing D3D11 COM objects or a mutable context.
pub(in crate::dxgi) use super::texture::TextureUpload;
use super::*;
use alloc::vec::Vec;
use deados_abi::graphics::frame as f;
use deados_bindings::d3d12 as api;
use deados_softgl::frames::{FrameSampler, Triangle, TriangleBatch};

#[derive(Default)]
pub(in crate::dxgi) struct Pass {
    pub stream: Vec<u32>,
    pub batch: TriangleBatch,
    pub lookup: Vec<[u8; 4]>,
}

impl Pass {
    // At most one element is reachable per column or row of the target.
    // Include the view's out-of-bounds defaults. A point-sampled RGBA8
    // image is equivalent only if every component round-trips exactly.
    fn screen_lookup(&mut self, load: &program::ScreenLoad<'_>, length: u32) -> Option<()> {
        if length == 0 || length > f::MAX_SIDE {
            return None;
        }
        self.lookup.try_reserve_exact(length as usize).ok()?;
        for i in 0..length {
            let rgba = load.load(i);
            let bytes = rgba.map(|v| (v * 255. + 0.5) as u8);
            if bytes.map(|b| (f32::from(b) / 255.).to_bits()) != rgba.map(f32::to_bits) {
                return None;
            }
            self.lookup.push(bytes);
        }
        let edge = f::WRAP_EDGE | (f::WRAP_EDGE << 2);
        let point = FrameSampler::new(edge, || [0.; 4], || false)?;
        point.write((&mut self.stream[1..]).try_into().ok()?);
        self.stream[1] |= f::COMBINE_REPLACE << f::COMBINE_SHIFT;
        Some(())
    }
}

pub(in crate::dxgi) struct Shaders {
    vs: Program,
    ps: Program,
    attributes: input::Attributes,
    rules: RasterizerDesc,
    depth: DepthStateDesc,
    blend: [TargetBlend; RENDER_TARGETS],
    outputs: u32,
    pub(in crate::dxgi) slots: u32,
}

#[derive(Clone, Copy)]
pub(in crate::dxgi) struct Arguments {
    pub count: u32,
    pub instances: u32,
    pub start: u32,
    pub base: Option<i32>,
    pub first_instance: u32,
}

pub(in crate::dxgi) fn sampler(value: &SamplerDesc) -> Result<(), i32> {
    if !filter::supported(value.filter)
        || value.filter & filter::COMPARISON != 0
        || !value.address.into_iter().all(address::supported)
    {
        return Err(UNSUPPORTED);
    }
    if !value.bias.is_finite()
        || !(value.min_lod <= value.max_lod)
        || !value.border.iter().all(|c| c.is_finite())
    {
        return Err(ARG);
    }
    Ok(())
}

pub(in crate::dxgi) const CONSTANT_SLOTS: usize = CBUFFERS;

// A table descriptor has no ownership of its resource. Keep only the
// validated element layout here. The queue pins the bytes at submission.
#[derive(Clone, Copy)]
pub(in crate::dxgi) struct BufferView {
    layout: vertex::BufferLayout,
    start: usize,
    end: usize,
}

impl BufferView {
    pub(in crate::dxgi) fn new(
        format: u32,
        v: api::BufferSrv,
        bytes: Option<usize>,
    ) -> Result<Self, i32> {
        use vertex::BufferLayout;
        let first = u32::try_from(v.first).map_err(|_| ARG)?;
        let layout = match (format, v.stride, v.flags) {
            // R32_TYPELESS raw views count DWORDs and start on a
            // D3D12_RAW_UAV_SRV_BYTE_ALIGNMENT (16 byte) boundary.
            (39, 0, 1) if first % 4 == 0 => BufferLayout::Raw,
            (0, stride, 0) => {
                BufferLayout::Structured(vertex::structure_stride(stride).ok_or(ARG)?)
            }
            (_, 0, 0) => BufferLayout::Typed(vertex::Format::from_dxgi(format).ok_or(UNSUPPORTED)?),
            _ => return Err(ARG),
        };
        // D3D12_REQ_BUFFER_RESOURCE_TEXEL_COUNT_2_TO_EXP is 27.
        if v.count > 1 << 27 {
            return Err(ARG);
        }
        let range = layout
            .range(bytes.unwrap_or(usize::MAX), first, v.count)
            .ok_or(ARG)?;
        Ok(Self {
            layout,
            start: range.start,
            end: range.end,
        })
    }

    // A compute declaration records a structured stride in DWORDs.
    // Raw byte addressing has no declared stride.
    pub(in crate::dxgi) fn words(self, stride: u8) -> Result<core::ops::Range<usize>, i32> {
        match (self.layout, stride) {
            (vertex::BufferLayout::Raw, 0) => (),
            (vertex::BufferLayout::Structured(n), s) if n == 4 * u16::from(s) => (),
            _ => return Err(ARG),
        }
        Ok(self.start / 4..self.end / 4)
    }
}

pub(in crate::dxgi) const COMPUTE_INPUTS: usize = program::INPUTS;
pub(in crate::dxgi) struct Kernel(Compute);

impl Kernel {
    pub(in crate::dxgi) unsafe fn compile(code: api::ShaderBytecode) -> Result<Self, i32> {
        if code.data.is_null() || code.length == 0 || code.length > isize::MAX as usize {
            return Err(ARG);
        }
        let bytes = unsafe { core::slice::from_raw_parts(code.data, code.length) };
        let p = Compute::parse_for_level(bytes, 0xb000).map_err(|e| match e {
            ShaderError::Invalid => UNSUPPORTED,
            ShaderError::Memory => MEMORY,
        })?;
        if p.textures.iter().any(Option::is_some) || p.samplers != 0 || p.output.is_none() {
            return Err(UNSUPPORTED);
        }
        Ok(Self(p))
    }

    pub(in crate::dxgi) fn valid_grid(&self, groups: [u32; 3]) -> bool {
        self.0.valid_grid(groups)
    }
    pub(in crate::dxgi) fn constants(&self) -> &[usize; CONSTANT_SLOTS] {
        &self.0.constants
    }
    pub(in crate::dxgi) fn inputs(&self) -> &[Option<u8>; COMPUTE_INPUTS] {
        &self.0.inputs
    }
    pub(in crate::dxgi) fn output(&self) -> u8 {
        self.0.output.unwrap()
    }
    pub(in crate::dxgi) fn run(
        &self,
        groups: [u32; 3],
        constants: &[&[u32]; CONSTANT_SLOTS],
        inputs: [&[u32]; COMPUTE_INPUTS],
        output: &mut [u32],
    ) -> bool {
        use crate::graphics_api::coverage;
        if super::super::dispatch::try_words(
            &self.0,
            &mut coverage::provider::<{ coverage::D3D }>(),
            groups,
            constants,
            inputs,
            output,
        )
        .is_some()
        {
            return true;
        }
        // Compilation excludes all image instructions.
        self.0
            .dispatch_grid(groups, constants, inputs, output, |_, _| unreachable!())
            .is_some()
    }
}

#[derive(Clone, Copy)]
pub(in crate::dxgi) enum ViewKind {
    Texture { line: bool },
    Buffer(BufferView),
}

pub(in crate::dxgi) struct Resources<'a> {
    buffers: Buffers<'a>,
    textures: [Option<TextureSource<'a>>; program::GRAPHICS_SLOTS],
    pub samplers: [Option<&'a SamplerDesc>; program::SAMPLERS],
}

impl<'a> Resources<'a> {
    fn new() -> Self {
        Self {
            buffers: [None; program::GRAPHICS_SLOTS],
            textures: [None; program::GRAPHICS_SLOTS],
            samplers: [None; program::SAMPLERS],
        }
    }

    pub(in crate::dxgi) fn buffer(
        &mut self,
        slot: usize,
        view: BufferView,
        bytes: &'a [u8],
    ) -> bool {
        let Some(data) = bytes.get(view.start..view.end) else {
            return false;
        };
        self.buffers[slot] = Some(ShaderBuffer {
            layout: view.layout,
            data,
        });
        true
    }

    pub(in crate::dxgi) fn texture(
        &mut self,
        slot: usize,
        desc: &api::ResourceDesc,
        pixels: &'a [u32],
    ) {
        let t = TextureDesc {
            width: desc.width as u32,
            height: desc.height,
            mips: desc.levels.into(),
            slices: 1,
            format: desc.format,
            samples: 1,
            quality: 0,
            usage: 0,
            bind: 8,
            cpu: 0,
            misc: 0,
        };
        let line = desc.dimension == api::RESOURCE_DIMENSION_TEXTURE1D;
        self.textures[slot] = Some(TextureSource::planar(t, pixels, line));
    }
}

pub(in crate::dxgi) struct Inputs<'a> {
    pub vertex_constants: ConstantBuffers<'a>,
    pub pixel_constants: ConstantBuffers<'a>,
    pub vertex: Resources<'a>,
    pub pixel: Resources<'a>,
    pub device: Option<([u32; 2], FrameSampler)>,
    pub null_textures: u128,
}

impl<'a> Inputs<'a> {
    pub(in crate::dxgi) fn new() -> Self {
        Self {
            vertex_constants: [&[]; CBUFFERS],
            pixel_constants: [&[]; CBUFFERS],
            vertex: Resources::new(),
            pixel: Resources::new(),
            device: None,
            null_textures: 0,
        }
    }

    pub(in crate::dxgi) fn frame_sampler(
        &self,
        slot: usize,
        levels: u32,
        format: u32,
    ) -> Option<FrameSampler> {
        texture::sampler(self.pixel.samplers[slot]?, levels, format)
    }
}

pub(in crate::dxgi) struct Geometry<'a> {
    pub inputs: &'a Inputs<'a>,
    pub arguments: Arguments,
    pub factor: [f32; 4],
    pub stencil_ref: u8,
    pub topology: u32,
    pub vertices: [Option<(&'a [u8], u32)>; 32],
    pub indices: Option<(&'a [u8], u32)>,
    pub viewport: api::Viewport,
    pub scissor: crate::Rect,
    pub width: u32,
    pub height: u32,
    pub format: u32,
}

unsafe fn compile(code: api::ShaderBytecode, stage: u8) -> Result<Program, i32> {
    if code.data.is_null() || code.length == 0 || code.length > isize::MAX as usize {
        return Err(ARG);
    }
    let bytes = unsafe { core::slice::from_raw_parts(code.data, code.length) };
    let p = Program::try_parse_for_level(bytes, stage, 0xb000).map_err(|e| match e {
        ShaderError::Invalid => UNSUPPORTED,
        ShaderError::Memory => MEMORY,
    })?;
    if p.comparison_textures != 0 || p.comparison_samplers != 0 {
        return Err(UNSUPPORTED);
    }
    let mut textures = p.textures;
    while textures != 0 {
        let slot = textures.trailing_zeros() as usize;
        if !p.accepts_texture(slot, program::TextureKind::Flat, 1)
            && !p.accepts_texture(slot, program::TextureKind::Line, 1)
        {
            return Err(UNSUPPORTED);
        }
        textures &= textures - 1;
    }
    Ok(p)
}

impl Shaders {
    pub(in crate::dxgi) unsafe fn compile(p: &api::GraphicsPipelineDesc) -> Result<Self, i32> {
        let vs = unsafe { compile(p.vs, 1)? };
        let ps = unsafe { compile(p.ps, 0)? };
        if !ps.inputs.links(&vs.outputs, false) {
            return Err(ARG);
        }
        if ps.outputs.depth || ps.outputs.coverage {
            return Err(UNSUPPORTED);
        }
        let rules = RasterizerDesc::from_d3d12(&p.rasterizer)?;
        let z = p.depth_stencil;
        if z.depth != 0
            && (!matches!(p.depth_format, D16 | D32 | D24S8)
                || z.write > 1
                || !(1..=8).contains(&z.compare))
        {
            return Err(ARG);
        }
        if z.stencil != 0
            && (p.depth_format != D24S8
                || !z.front.iter().chain(&z.back).all(|n| (1..=8).contains(n)))
        {
            return Err(ARG);
        }
        let depth = DepthStateDesc {
            enable: z.depth,
            write: z.write,
            function: z.compare,
            stencil: z.stencil,
            read_mask: z.read_mask,
            write_mask: z.write_mask,
            front: z.front,
            back: z.back,
        };
        let mut outputs = 0;
        let mut blend = [TargetBlend::REPLACE; RENDER_TARGETS];
        for (i, state) in blend.iter_mut().enumerate().take(p.target_count as usize) {
            let b = p.blend.targets[if p.blend.independent == 0 { 0 } else { i }];
            if b.logic != 0 {
                return Err(UNSUPPORTED);
            }
            let [src, dst, op] = b.color;
            let [src_alpha, dst_alpha, alpha_op] = b.alpha;
            *state = TargetBlend {
                enable: b.blend,
                src,
                dst,
                op,
                src_alpha,
                dst_alpha,
                alpha_op,
                mask: b.write_mask,
            };
            state.validate()?;
            if ps.outputs.values[i].is_some() {
                outputs |= 1 << i;
            }
        }
        if outputs == 0 {
            return Err(UNSUPPORTED);
        }
        let attributes =
            unsafe { attributes(&vs.inputs, p.input.elements, p.input.count, Api::Eleven)? };
        let slots = attributes
            .entries
            .iter()
            .flatten()
            .fold(0, |mask, a| mask | (1 << a.slot));
        Ok(Self {
            vs,
            ps,
            attributes,
            rules,
            depth,
            blend,
            outputs,
            slots,
        })
    }

    pub(in crate::dxgi) fn writes_depth(&self) -> bool {
        self.depth.enable != 0 && self.depth.write != 0
    }

    pub(in crate::dxgi) fn writes_stencil(&self) -> bool {
        self.depth.stencil != 0 && self.depth.write_mask != 0
    }

    pub(in crate::dxgi) fn constant_vectors(&self, stage: u32) -> &[u16; CBUFFERS] {
        let p = if stage == 1 { &self.vs } else { &self.ps };
        &p.constant_vectors
    }

    pub(in crate::dxgi) fn requirements(&self, stage: u32) -> (u128, u16) {
        let p = if stage == 1 { &self.vs } else { &self.ps };
        (p.textures | p.buffers, p.samplers)
    }

    pub(in crate::dxgi) fn accepts_root(&self, stage: u32, slot: usize) -> bool {
        let p = if stage == 1 { &self.vs } else { &self.ps };
        p.buffer_kind(slot)
            .and_then(vertex::BufferLayout::untyped)
            .is_some()
    }

    // A root SRV has no descriptor format or extent. Each stage
    // supplies its own declaration. Bound the view to the allocation.
    pub(in crate::dxgi) fn root_view(
        &self,
        stage: u32,
        slot: usize,
        start: usize,
        available: usize,
    ) -> Result<BufferView, i32> {
        let p = if stage == 1 { &self.vs } else { &self.ps };
        let layout = vertex::BufferLayout::untyped(p.buffer_kind(slot).ok_or(ARG)?).ok_or(ARG)?;
        let alignment = if matches!(layout, vertex::BufferLayout::Raw) {
            16
        } else {
            4
        };
        if start % alignment != 0 || available < layout.width() {
            return Err(ARG);
        }
        Ok(BufferView {
            layout,
            start,
            end: start.checked_add(available).ok_or(ARG)?,
        })
    }

    pub(in crate::dxgi) fn accepts_view(&self, stage: u32, slot: usize, view: ViewKind) -> bool {
        let p = if stage == 1 { &self.vs } else { &self.ps };
        match view {
            ViewKind::Buffer(view) => p.accepts_buffer(slot, view.layout.kind()),
            ViewKind::Texture { line } => {
                p.textures & (1 << slot) != 0
                    && p.accepts_texture(slot, program::TextureKind::planar(line, false), 1)
            }
        }
    }

    // A typed null SRV reads zero. Drop that operand of an addition
    // before uploading views and use the surviving lookup's own sampler
    // and coordinates. An unavailable or failed upload is not a null SRV.
    fn sampled_draw(
        &self,
        vertices: &[program::Registers; 3],
        constants: &ConstantBuffers<'_>,
        null_textures: u128,
    ) -> Option<program::TextureDraw> {
        let mut draw = self.ps.texture_draw(vertices, constants)?;
        if let Some(other) = &draw.second
            && other.op == program::SampleOp::Add
        {
            if null_textures & (1 << draw.slot) != 0 {
                draw.slot = other.slot;
                draw.sampler = other.sampler;
                draw.coords = other.coords;
                draw.second = None;
            } else if null_textures & (1 << other.slot) != 0 {
                draw.second = None;
            }
        }
        Some(draw)
    }

    // Validate the program's resource and sampler slots before binding views.
    pub(in crate::dxgi) fn device_texture(
        &self,
        constants: &ConstantBuffers<'_>,
        null_textures: u128,
    ) -> Option<texture::Bindings> {
        if self.outputs != 1
            || self.ps.textures == 0
            || !self.ps.perspective_inputs_only()
            || self.ps.pixel_position.is_some()
        {
            return None;
        }
        let draw = self.sampled_draw(&[ZERO; 3], constants, null_textures)?;
        if (draw.second.is_some() && !crate::graphics_api::frame::texture_pair())
            || (f::tinted_pair(draw.combine()) && !crate::graphics_api::frame::tinted_pair())
        {
            return None;
        }
        Some(draw.bindings())
    }

    fn triangles(
        &self,
        g: &Geometry<'_>,
        mut emit: impl FnMut([Registers; 3], u32) -> Option<()>,
    ) -> Option<()> {
        let topology = input::Topology::from_raw(g.topology)?;
        let args = g.arguments;
        for instance in 0..args.instances {
            let mut assembly = topology.assemble(ZERO);
            let mut id = 0u32;
            let mut primitive = |p: &[Registers]| {
                let mut v = [p[0], p[1], p[2]];
                self.ps.inputs.apply_flat(&mut v);
                emit(v, id)?;
                id += 1;
                Some(())
            };
            for i in 0..args.count {
                let n = args.start.checked_add(i)?;
                let (vertex, record) = if let Some(base) = args.base {
                    let (indices, width) = g.indices?;
                    let at = (n as usize).checked_mul(width as usize)?;
                    let bytes = indices.get(at..)?.get(..width as usize)?;
                    let index = if width == 2 {
                        u16::from_le_bytes(bytes.try_into().ok()?) as u32
                    } else {
                        u32::from_le_bytes(bytes.try_into().ok()?)
                    };
                    (index, index.checked_add_signed(base)?)
                } else {
                    (i, n)
                };
                let mut input = self.vs.vertex_inputs(vertex, instance);
                for (value, attr) in input.iter_mut().zip(&self.attributes.entries) {
                    if let Some(attr) = attr {
                        let (data, stride) = g.vertices[attr.slot]?;
                        let offset = attr.address(
                            0,
                            stride,
                            record as usize,
                            args.first_instance,
                            instance,
                        )?;
                        *value = attr.format.fetch(data, offset);
                    }
                }
                let output = self.vs.run_vertex(
                    &input,
                    &g.inputs.vertex_constants,
                    &g.inputs.vertex.buffers,
                    |slot, read| {
                        let Some(texture) = g.inputs.vertex.textures[slot] else {
                            return [0.; 4];
                        };
                        fragment::read_texture(texture, |i| g.inputs.vertex.samplers[i], read)
                    },
                );
                assembly.push(Some(output), &mut primitive)?;
            }
            assembly.push(None, &mut primitive)?;
        }
        Some(())
    }

    pub(in crate::dxgi) fn software(
        &self,
        g: &Geometry<'_>,
        pixels: [Option<(u32, &mut [u32])>; RENDER_TARGETS],
        depth: Option<(u32, &mut [u32])>,
    ) -> bool {
        let desc = TextureDesc {
            width: g.width,
            height: g.height,
            mips: 1,
            slices: 1,
            format: g.format,
            samples: 1,
            quality: 0,
            usage: 0,
            bind: 0x20,
            cpu: 0,
            misc: 0,
        };
        let targets =
            pixels.map(|view| view.map(|(format, data)| (TextureDesc { format, ..desc }, data)));
        let v = g.viewport;
        let mut r = Raster {
            batch: None,
            pattern: &[[0, 0]],
            pending: self.ps.may_discard.then(Default::default),
            coverage: &mut deados_softgl::CoverageSource::default(),
            samples: &mut 0,
            ps: Some(&self.ps),
            pc: g.inputs.pixel_constants,
            desc,
            targets,
            active_targets: self.outputs,
            viewport: Viewport {
                x: v.x,
                y: v.y,
                width: v.width,
                height: v.height,
                min: v.min,
                max: v.max,
            },
            rules: self.rules,
            scissor: g.scissor,
            position: self.vs.position,
            layer: 0,
            viewport_index: 0,
            primitive_id: 0,
            buffers: &g.inputs.pixel.buffers,
            textures: &g.inputs.pixel.textures,
            samplers: g.inputs.pixel.samplers,
            depth,
            output: Merger {
                targets: &self.blend,
                coverage: false,
                factor: g.factor,
                mask: 1,
                depth: Some(&self.depth),
                stencil_ref: u32::from(g.stencil_ref),
            },
        };
        self.triangles(g, |vertices, id| {
            r.primitive_id = id;
            r.clip(vertices)
        })
        .is_some()
    }

    pub(in crate::dxgi) fn color_mask(&self, slot: usize, format: u32) -> Option<u8> {
        if self.outputs & (1 << slot) == 0 {
            return None;
        }
        Some(self.blend[slot].mask & Color8::view(format)?.mask())
    }

    fn pass(&self, g: &Geometry<'_>, slot: usize, format: u32) -> Option<Pass> {
        let mut stream = Vec::new();
        stream.try_reserve(frame::HEADER).ok()?;
        stream.resize(frame::HEADER, 0);
        let r = g.scissor;
        let mut blend = self.blend[slot];
        blend.mask = self.color_mask(slot, format)?;
        blend.frame_state(
            &mut stream,
            g.factor,
            (self.depth.enable != 0).then_some((self.depth.function, self.writes_depth())),
            r,
        )?;
        if self.depth.stencil != 0 {
            self.depth
                .frame_stencil(&mut stream, self.rules.ccw != 0, g.stencil_ref)?;
        }
        if let Some(([first, second], sampler)) = g.inputs.device {
            stream[8] = first;
            stream[1 + f::SECOND_TEXTURE] = second;
            sampler.write((&mut stream[1..]).try_into().ok()?);
        }
        Some(Pass {
            stream,
            ..Pass::default()
        })
    }

    // Assemble the geometry once. All output streams must be representable
    // before submitting any of them, including the final primitive.
    pub(in crate::dxgi) fn packets(
        &self,
        g: &Geometry<'_>,
        formats: [Option<u32>; RENDER_TARGETS],
    ) -> Option<[Option<Pass>; RENDER_TARGETS]> {
        let lookup = self.ps.screen_load(&g.inputs.pixel.buffers);
        if (lookup.is_none()
            && (!self.ps.perspective_inputs_only() || self.ps.pixel_position.is_some()))
            || (self.depth.enable != 0 && (self.rules.bias != 0 || self.rules.slope != 0.))
        {
            return None;
        }
        let mut passes = [const { None }; RENDER_TARGETS];
        for (i, view) in formats.into_iter().enumerate() {
            if let Some(format) = view {
                passes[i] = Some(self.pass(g, i, format)?);
            }
        }
        if let Some(load) = &lookup {
            passes[0]
                .as_mut()?
                .screen_lookup(load, [g.width, g.height][load.axis])?;
        }
        // The buffer lookup above can still supply a sampler. Keep the
        // full state available until every pass has its final bindings.
        for pass in passes.iter_mut().flatten() {
            frame::finish_state(&mut pass.stream);
        }
        // With no fragment inputs or textures, a buffer shader consumes
        // only draw-invariant data. Evaluate a quad once, preserving LD,
        // conversions and arithmetic, then send the color to the device.
        // Other varying addresses require per-fragment execution.
        let uniform = if self.ps.buffers != 0 && lookup.is_none() {
            if self.ps.inputs.values.iter().any(Option::is_some)
                || self.ps.inputs.coverage
                || self.ps.may_discard
                || self.ps.textures != 0
            {
                return None;
            }
            let quad = self.ps.run_pixel(
                &[ZERO; 4],
                &g.inputs.pixel_constants,
                &g.inputs.pixel.buffers,
                |_, _| unreachable!(),
                |_, _| None,
            );
            Some(quad.registers[0])
        } else {
            None
        };
        let vp = g.viewport;
        self.triangles(g, |v, _| {
            let mut points = [[0i64; 2]; 3];
            let mut clips = [[0.; 4]; 3];
            for i in 0..3 {
                let [x, y, z, w] = v[i][self.vs.position];
                if !(w.is_finite() && w > 0. && x.abs() <= w && y.abs() <= w && z >= 0. && z <= w) {
                    return None;
                }
                let px = vp.x + (1. + x / w) * vp.width * 0.5;
                let py = vp.y + (1. - y / w) * vp.height * 0.5;
                points[i] = [px, py].map(|p| (p * 256. + 0.5f32.copysign(p)) as i64);
                // The device viewport covers the entire top-down surface.
                // D3D maps clip Z/W through [MinDepth, MaxDepth]. Frame
                // clip space is symmetric. Keep unrepresentable D32 values
                // on the CPU, including values close to zero.
                let mut clip_z = 0.;
                if self.depth.enable != 0 {
                    let depth = vp.min + (vp.max - vp.min) * (z * w.recip());
                    clip_z = (depth * 2. - 1.) * w;
                    if (clip_z / w + 1.) * 0.5 != depth {
                        return None;
                    }
                }
                let clip = [
                    (px * 2. / g.width as f32 - 1.) * w,
                    (py * 2. / g.height as f32 - 1.) * w,
                    clip_z,
                    w,
                ];
                if !clip.iter().all(|n| n.is_finite()) {
                    return None;
                }
                clips[i] = clip;
            }
            if self
                .rules
                .front(edge(points[0], points[1], points[2]))
                .is_none()
            {
                return Some(());
            }
            for (i, pass) in passes.iter_mut().enumerate() {
                let Some(pass) = pass else { continue };
                let (colors, second) = if let Some(load) = &lookup {
                    // Equal W makes perspective interpolation screen-linear.
                    // The device viewport spans the whole top-down surface,
                    // so pixel centers map to centers of the lookup texels.
                    if clips[0][3] != clips[1][3] || clips[1][3] != clips[2][3] {
                        return None;
                    }
                    let st = clips.map(|p| [(p[load.axis] / p[3] + 1.) * 0.5, 0.5, 0., 1.]);
                    ([[1.; 4]; 3], st)
                } else if let Some(colors) = &uniform {
                    ([colors[i]; 3], [[0., 0., 0., 1.]; 3])
                } else if g.inputs.device.is_some() {
                    let draw =
                        self.sampled_draw(&v, &g.inputs.pixel_constants, g.inputs.null_textures)?;
                    pass.stream[1] |= draw.combine() << f::COMBINE_SHIFT;
                    (draw.tint.unwrap_or([[1.; 4]; 3]), draw.coordinates()?)
                } else {
                    let output = (self.outputs != 1).then_some(i);
                    let (colors, factor) =
                        self.ps
                            .frame_colors(output, &v, &g.inputs.pixel_constants)?;
                    if factor.is_some() {
                        if !crate::graphics_api::frame::color_product() {
                            return None;
                        }
                        pass.stream[1] |= f::COMBINE_PRODUCT << f::COMBINE_SHIFT;
                    }
                    (colors, factor.unwrap_or([[0., 0., 0., 1.]; 3]))
                };
                let mut triangle = Triangle::new(colors)?;
                for j in 0..3 {
                    triangle.vertex(j, clips[j], second[j]);
                }
                if !pass.batch.push(&mut pass.stream, &triangle) {
                    return None;
                }
            }
            Some(())
        })?;
        Some(passes)
    }
}
