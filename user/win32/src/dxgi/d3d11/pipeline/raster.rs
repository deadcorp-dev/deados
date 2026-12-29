//! Pixel and sample shading with perspective interpolation and per-sample depth.
//! Positions are clipped before viewport projection.
use super::super::program::{ConstantBuffers, Registers, Vector, ZERO};
use super::*;
use vertex::ShaderBuffer;
mod batch;
pub(in crate::dxgi) mod draw12;
mod frame;
mod lines;
mod outputs;
mod samples;
mod texture;
pub(in crate::dxgi::d3d11) use batch::Batch;
pub(in crate::dxgi::d3d11) use frame::Surface;
use outputs::Multiple;
use samples::Hit;

unsafe fn constants<'a>(
    slots: &'a [Slot<Resource>; CBUFFERS],
    program: &Program,
) -> Option<ConstantBuffers<'a>> {
    let mut result: ConstantBuffers<'a> = [&[]; CBUFFERS];
    let mut declared = program.constants;
    while declared != 0 {
        let i = declared.trailing_zeros() as usize;
        declared &= declared - 1;
        let slot = &slots[i];
        if slot.0.is_null() {
            continue;
        }
        // The context pins this unmapped buffer throughout the draw. Its
        // exclusive bind flag rules out writable aliases. Allocations and
        // lengths are 16-byte aligned, and every bit pattern is a valid f32.
        let bytes = unsafe { (*slot.0).buffer_bytes()? };
        result[i] = unsafe {
            core::slice::from_raw_parts(bytes.as_ptr().cast::<Vector>(), bytes.len() / 16)
        };
    }
    Some(result)
}

fn index(data: &[u8], s: &Pipeline, index: usize) -> Option<u32> {
    let stride = if s.index_format == 57 { 2 } else { 4 };
    let start = s.index_offset as usize + index * stride;
    let bytes = data.get(start..start + stride)?;
    let value = if stride == 2 {
        u16::from_le_bytes(bytes.try_into().ok()?) as u32
    } else {
        u32::from_le_bytes(bytes.try_into().ok()?)
    };
    Some(value)
}

type Buffers<'a> = [Option<ShaderBuffer<'a>>; program::GRAPHICS_SLOTS];

// Each view pins its buffer for the draw. Check all write aliases before
// borrowing bytes, even when the view covers only part of the allocation.
unsafe fn prepare_buffers<'a>(
    s: &'a Pipeline,
    views: &'a GraphicsViews,
    p: &Program,
) -> Option<Buffers<'a>> {
    let mut buffers = [None; program::GRAPHICS_SLOTS];
    let mut declared = p.buffers;
    while declared != 0 {
        let slot = declared.trailing_zeros() as usize;
        declared &= declared - 1;
        unsafe {
            if let Some(view) = views.slots[slot].0.as_ref() {
                if s.compute_writes(view.resource) || s.writing_stream(view.resource) {
                    return None;
                }
                let source = view.typed_source()?;
                if !p.accepts_buffer(slot, source.kind()) {
                    return None;
                }
                buffers[slot] = Some(source);
            }
        }
    }
    Some(buffers)
}

// Vertex and geometry stages use the same explicit reads. Validate declared
// ranges before any writable target or stream is borrowed, even for SO-only draws.
struct StageInputs<'a> {
    buffers: Buffers<'a>,
    views: &'a GraphicsViews,
    samplers: &'a [Slot<State>; program::SAMPLERS],
}

impl<'a> StageInputs<'a> {
    unsafe fn prepare(s: &'a Pipeline, program: &Program, stage: usize) -> Option<Self> {
        let views = match stage {
            1 => &s.vs_srv,
            2 => &s.gs_srv,
            _ => return None,
        };
        let samplers = &s.samplers[stage];
        check_samplers(samplers, program.samplers, program.comparison_samplers)?;
        unsafe {
            let buffers = prepare_buffers(s, views, program)?;
            // Reject mapped or incompatible views and any overlap before taking
            // mutable slices for the output merger. Other mips or array slices
            // of the same resource remain readable during the draw.
            let mut declared = program.textures;
            while declared != 0 {
                let slot = declared.trailing_zeros() as usize;
                declared &= declared - 1;
                let source = views.slots[slot].0;
                if let Some(view) = source.as_ref() {
                    if s.output_overlaps(source) {
                        return None;
                    }
                    let desc = view.texture()?;
                    if !program.accepts_texture(slot, view.texture_kind, desc.samples)
                        || program.comparison_textures & (1 << slot) != 0
                            && !depth_read(desc.format)
                    {
                        return None;
                    }
                }
            }
            Some(Self {
                buffers,
                views,
                samplers,
            })
        }
    }

    fn texel(&self, slot: usize, read: program::TextureRead) -> Vector {
        // The context pins every view and cannot change its bindings during a draw.
        unsafe {
            let Some(view) = self.views.slots[slot].0.as_ref() else {
                return [0.; 4];
            };
            let texture = view
                .source()
                .expect("validated texture stays bound during draw");
            fragment::read_texture(texture, |i| self.samplers[i].sampler(), read)
        }
    }
}

// All slot pointers are pinned. The single-threaded context cannot change
// them during a draw. The output texture cannot also be a source buffer.
pub(super) unsafe fn draw(
    s: &Pipeline,
    coverage: &mut deados_softgl::CoverageSource,
    counters: &mut Counters,
    measuring: bool,
    batch: &mut Batch,
    count: u32,
    start: u32,
    base: Option<i32>,
    instances: u32,
    first: u32,
) -> Option<()> {
    if s.skip_command() || instances == 0 || count == 0 {
        return Some(());
    }
    let topology = input::Topology::from_raw(s.topology)?;
    let arity = topology.vertices;
    if count < arity as u32 {
        return Some(());
    }
    if count.checked_mul(instances)? > 1 << 20 {
        return None;
    }
    unsafe {
        if !batch.fits(count * instances) || batch.needs_stage_pixels(s) {
            batch.resolve(s)?;
        }
        let vertex_shader = s.shaders[1].0.as_ref()?;
        let Payload::Code(vs) = &vertex_shader.payload else {
            return None;
        };
        let vertex_inputs = StageInputs::prepare(s, vs, 1)?;
        let attributes = match s.layout.0.as_ref().map(|layout| &layout.payload) {
            Some(Payload::Layout(inputs, attributes)) if *inputs == vs.inputs => attributes,
            None if vs.inputs.values.iter().flatten().all(|s| s.system != 0) => {
                &[None; IO_REGISTERS]
            }
            _ => return None,
        };
        let (gs, stream) = match s.shaders[2].0.as_ref().map(|shader| &shader.payload) {
            None => (None, None),
            Some(Payload::Code(g)) if g.inputs.links(&vs.outputs, false) => (Some(g), None),
            Some(Payload::Stream(g, decl)) if decl.passthrough && g.outputs == vs.outputs => {
                (None, Some(decl))
            }
            Some(Payload::Stream(g, decl))
                if !decl.passthrough && g.inputs.links(&vs.outputs, false) =>
            {
                (Some(g), Some(decl))
            }
            _ => return None,
        };
        // IA assembly consumes input primitives. Stream output and the
        // rasterizer consume complete primitives from the last active stage.
        if gs.is_some_and(|g| g.input_vertices != arity) {
            return None;
        }
        let output_arity = gs.map_or(topology.interior(), |g| g.output_vertices);
        let last = gs.unwrap_or(vs);
        let gs = match gs {
            Some(g) => Some((
                g,
                constants(&s.constants[2], g)?,
                StageInputs::prepare(s, g, 2)?,
            )),
            None => None,
        };
        let vc = constants(&s.constants[1], vs)?;
        let mut textures = [None; program::GRAPHICS_SLOTS];
        let pixel_buffers;
        // SO runs before clipping and independently of the output
        // merger, viewport, sample mask and pixel shader.
        // A null pixel shader still rasterizes when depth or stencil
        // is enabled. Keep color and texture processing out of this pass.
        let depth_only = s.shaders[0].0.is_null();
        let depth_active = !s.depth.0.is_null()
            && s.output
                .depth
                .depth()
                .is_none_or(|ds| ds.enable != 0 || ds.stencil != 0);
        // All bound outputs have the same visible slice count. Each view
        // supplies its own first slice and stride. Borrow only that mip of
        // one slice, since other mips may be bound for reading.
        let bind_layer = |slice| {
            let mut targets = Targets::default();
            let mut shape = None;
            for (slot, bound) in targets.iter_mut().zip(&s.targets) {
                if let Some(view) = bound.0.as_ref() {
                    let (t, pixels) = view.target(slice)?;
                    shape = Some(t);
                    *slot = Some((t, pixels));
                }
            }
            let depth = if let Some(view) = s.depth.0.as_ref() {
                let (t, data) = view.target(slice)?;
                shape = Some(t);
                Some((t.format, data))
            } else {
                None
            };
            Some((shape?, targets, depth))
        };
        let mut active_slice = 0;
        let output = s.output.merger();
        let mut raster = if output.mask == 0
            || depth_only && !depth_active
            || s.targets.iter().all(|t| t.0.is_null()) && s.depth.0.is_null()
            || s.viewports.selected(0).is_none()
        {
            if stream.is_none() {
                return Some(());
            }
            None
        } else {
            let (ps, pc) = match s.shaders[0].0.as_ref().map(|shader| &shader.payload) {
                None => (None, ConstantBuffers::default()),
                Some(Payload::Code(ps)) if ps.inputs.links(&last.outputs, gs.is_some()) => {
                    check_samplers(&s.samplers[0], ps.samplers, ps.comparison_samplers)?;
                    (Some(ps), constants(&s.constants[0], ps)?)
                }
                _ => return None,
            };
            let viewport = s.viewports.selected(0)?;
            // Recheck the disjoint subresource ranges before obtaining slices.
            for (i, t) in s.targets.iter().enumerate() {
                if overlaps(t.0, s.depth.0)
                    || s.targets[..i].iter().any(|other| overlaps(t.0, other.0))
                {
                    return None;
                }
            }
            // Views stay pinned for this draw. Validate each declared range
            // before borrowing output pixels, including repeated input views.
            let buffers = if let Some(p) = ps.filter(|p| p.buffers != 0) {
                pixel_buffers = prepare_buffers(s, &s.ps_srv, p)?;
                &pixel_buffers[..]
            } else {
                &[]
            };
            let mut declared = ps.map_or(0, |p| p.textures);
            while declared != 0 {
                let slot = declared.trailing_zeros() as usize;
                declared &= declared - 1;
                let source = s.ps_srv.slots[slot].0;
                if let Some(view) = source.as_ref() {
                    if s.output_overlaps(source) {
                        return None;
                    }
                    let source = view.source()?;
                    if !ps?.accepts_texture(slot, view.texture_kind, source.desc.samples)
                        || ps?.comparison_textures & (1 << slot) != 0
                            && !depth_read(source.desc.format)
                    {
                        return None;
                    }
                    textures[slot] = Some(source);
                }
            }
            let (desc, targets, depth) = bind_layer(active_slice)?;
            // A shader may write only o7, and any subset of views may be
            // bound. Changing the array slice leaves this intersection intact.
            let mut active_targets = 0;
            if let Some(ps) = ps {
                for (i, target) in targets.iter().enumerate() {
                    if target.is_some() && ps.outputs.values[i].is_some() {
                        active_targets |= 1 << i;
                    }
                }
            }
            let rules = s.rasterizer.rasterizer();
            // FL 10.0 can disable triangle multisampling. At FL 10.1
            // the line mode no longer changes triangle coverage.
            let center = (*vertex_shader.device).level == 0xa000 && rules.multisample == 0;
            // Discard, depth and coverage can all change the surviving
            // samples. Defer depth, stencil and occlusion in these cases.
            let late_tests = ps.is_some_and(|p| {
                p.may_discard
                    || p.outputs.depth
                    || p.outputs.coverage
                    || (output.coverage && p.outputs.values[0].is_some())
            });
            let mut r = Raster {
                batch: None,
                pattern: samples::pattern(desc, center),
                pending: late_tests.then(Default::default),
                coverage,
                samples: &mut counters.samples,
                ps,
                pc,
                desc,
                targets,
                active_targets,
                viewport,
                rules,
                scissor: rules.bounds(&s.scissors, 0, desc),
                position: last.position,
                layer: 0,
                viewport_index: 0,
                primitive_id: 0,
                buffers,
                textures: &textures,
                samplers: s.samplers[0].each_ref().map(Slot::sampler),
                depth,
                output,
            };
            // A nearest-depth readback cannot count intermediate passing fragments.
            let batchable = !measuring
                && !late_tests
                && desc.samples == 1
                && ps.is_none_or(Program::perspective_inputs_only)
                && matches!(s.topology, 4 | 5)
                && stream.is_none()
                && gs.is_none();
            if batchable
                && s.topology == 4
                && s.output.mask & 1 != 0
                && instances == 1
                && first == 0
                && count % 3 == 0
                && count <= deados_abi::graphics::STREAM_VERTICES
                && batch
                    .stream_colors(s, &r, vs, attributes, start, count, base)
                    .is_some()
            {
                return Some(());
            }
            // The pixel views above hold raw ranges. Materialize the
            // detached input before ordinary sampling borrows its pixels.
            batch.resolve_previous()?;
            batch.resolve_stream(&mut r)?;
            if batchable {
                r.batch = batch.select(&r, count * instances);
            }
            (s.output.mask & ((1 << desc.samples) - 1) != 0).then_some(r)
        };
        // Several shader inputs can share one immutable buffer, even
        // through different slots or alongside an index stream.
        let mut sources = [None; IO_REGISTERS];
        for (src, attr) in sources.iter_mut().zip(attributes) {
            if let Some(attr) = attr {
                let stream = s.streams.get(attr.slot)?;
                let bytes = match stream.buffer.0.as_ref() {
                    Some(buffer) => buffer.buffer_bytes()?,
                    None => &[],
                };
                *src = Some((attr, stream, bytes));
            }
        }
        let indices = if base.is_some() {
            s.index.0.as_ref()?.buffer_bytes()?
        } else {
            &[]
        };
        let mut writer = match stream {
            Some(decl) => Some(stream::Writer::new(s, decl)?),
            None => None,
        };
        let mut emit = |mut vertices: [Registers; 3], primitive_id: u32| {
            if let Some(writer) = &mut writer {
                counters
                    .stream
                    .emitted(writer.primitive(&vertices[..output_arity]));
            }
            if let Some(raster) = &mut raster {
                // A geometry shader supplies its own ID from the leading
                // vertex. Keep it flat across clipping and wireframe edges.
                raster.primitive_id = last
                    .outputs
                    .primitive
                    .map_or(primitive_id, |c| c.read(&vertices[0]));
                if let Some(channel) = last.outputs.viewport {
                    // Stream output has already captured this primitive.
                    // An unbound viewport suppresses only rasterization.
                    let index = channel.read(&vertices[0]);
                    let Some(viewport) = s.viewports.selected(index) else {
                        return Some(());
                    };
                    raster.viewport_index = index;
                    raster.viewport = viewport;
                    raster.scissor = raster.rules.bounds(&s.scissors, index, raster.desc);
                }
                if let Some(channel) = last.outputs.layer {
                    // Out-of-range indices select slice zero. The pixel shader
                    // sees the original leading vertex value even after clipping.
                    let layer = channel.read(&vertices[0]);
                    raster.layer = layer;
                    let slice = if layer < raster.desc.slices { layer } else { 0 };
                    if slice != active_slice {
                        // This slice is disjoint from the previous mutable borrows.
                        (_, raster.targets, raster.depth) = bind_layer(slice)?;
                        active_slice = slice;
                    }
                }
                // Stream output retains each vertex's original values.
                if let Some(ps) = raster.ps {
                    ps.inputs.apply_flat(&mut vertices);
                }
                match output_arity {
                    1 => raster.point(vertices[0]),
                    2 => raster.line(vertices[0], vertices[1]),
                    _ => raster.clip(vertices)?,
                }
            }
            Some(())
        };
        let cut = if s.index_format == 57 {
            0xffff
        } else {
            u32::MAX
        };
        let end = if topology.strip {
            count
        } else {
            count - count % arity as u32
        };
        for instance in 0..instances {
            let mut primitive_id = 0u32;
            let mut assembly = topology.assemble(ZERO);
            let mut submit = |primitive: &[Registers]| {
                if let Some((g, cb, inputs)) = &gs {
                    g.run_geometry(
                        primitive,
                        primitive_id,
                        cb,
                        &inputs.buffers,
                        |slot, read| inputs.texel(slot, read),
                        |vertices| emit(vertices, primitive_id),
                    )?;
                } else {
                    // Only the GS can see the neighboring vertices.
                    let mut main = [ZERO; 3];
                    match primitive {
                        [_, a, b, _] => main = [*a, *b, ZERO],
                        [a, _, b, _, c, _] => main = [*a, *b, *c],
                        p => main[..p.len()].copy_from_slice(p),
                    }
                    emit(main, primitive_id)?;
                }
                // Degenerate and culled primitives consume IDs. Index cuts
                // reset assembly only. Each instance starts at zero.
                primitive_id = primitive_id.wrapping_add(1);
                Some(())
            };
            for ordinal in 0..end {
                // Strip cuts precede base-vertex adjustment and never
                // invoke the vertex shader or address a vertex buffer.
                let n = start.checked_add(ordinal)?;
                let (vertex, record) = match base {
                    Some(b) => {
                        let raw = index(indices, s, n as usize)?;
                        if topology.strip && raw == cut {
                            assembly.push(None, &mut submit)?;
                            continue;
                        }
                        (raw, raw.checked_add_signed(b)?)
                    }
                    None => (ordinal, n),
                };
                let mut input = vs.vertex_inputs(vertex, instance);
                for (lane, src) in input.iter_mut().zip(&sources) {
                    if let Some((attr, stream, bytes)) = src {
                        let address = attr.address(
                            stream.offset,
                            stream.stride,
                            record as usize,
                            first,
                            instance,
                        )?;
                        *lane = attr.format.fetch(bytes, address);
                    }
                }
                let shaded = vs.run_vertex(&input, &vc, &vertex_inputs.buffers, |slot, read| {
                    vertex_inputs.texel(slot, read)
                });
                assembly.push(Some(shaded), &mut submit)?;
            }
            assembly.push(None, &mut submit)?;
        }
        if let Some(r) = &mut raster
            && let Some(DrawBatch::Multiple(outputs)) = r.batch.take()
        {
            outputs.finish(r);
        }
    }
    Some(())
}

type Targets<'a> = [Option<(TextureDesc, &'a mut [u32])>; RENDER_TARGETS];

enum DrawBatch<'a> {
    Single(&'a mut Batch),
    Multiple(Multiple<'a>),
}

struct Raster<'a> {
    batch: Option<DrawBatch<'a>>,
    pattern: &'static [Point],
    pending: Option<[samples::Pending; 4]>,
    coverage: &'a mut deados_softgl::CoverageSource,
    samples: &'a mut u64,
    ps: Option<&'a Program>,
    pc: ConstantBuffers<'a>,
    desc: TextureDesc,
    targets: Targets<'a>,
    active_targets: u32,
    viewport: Viewport,
    rules: RasterizerDesc,
    scissor: crate::Rect,
    position: usize,
    layer: u32,
    viewport_index: u32,
    primitive_id: u32,
    buffers: &'a [Option<ShaderBuffer<'a>>],
    textures: &'a [Option<TextureSource<'a>>; program::GRAPHICS_SLOTS],
    samplers: [Option<&'a SamplerDesc>; program::SAMPLERS],
    depth: Option<(u32, &'a mut [u32])>,
    output: Merger<'a>,
}

fn distance([x, y, z, w]: Vector, plane: usize) -> f32 {
    [w + x, w - x, w + y, w - y, z, w - z][plane]
}

type Point = [i64; 2];

#[derive(Clone, Copy)]
struct Screen {
    xy: Point,
    inverse: f32,
    depth: f32,
}

// SV_Position is generated for the whole aligned quad, including helper
// lanes. Its Z is unquantized and its W is the reciprocal of interpolated
// 1/W. Both planes are evaluated at the same location as screen X and Y.
fn set_positions(
    ps: &Program,
    input: &mut [Registers; 4],
    [x, y]: Point,
    centroids: [Point; 4],
    sample: Point,
    planes: impl Fn(usize, Point) -> (f32, f32),
) {
    let Some(reg) = ps.pixel_position else { return };
    for (lane, registers) in input.iter_mut().enumerate() {
        let offset = ps.interpolation_point(reg, [0; 2], centroids[lane], sample);
        let (depth, inverse) = planes(lane, offset);
        registers[reg] = [
            (x + (lane & 1) as i64) as f32 + 0.5 + offset[0] as f32 / 16.,
            (y + (lane >> 1) as i64) as f32 + 0.5 + offset[1] as f32 / 16.,
            depth,
            1. / inverse,
        ];
    }
}

fn active_registers(mut mask: u32) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let i = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(i)
    })
}

fn interpolate(
    a: &Registers,
    b: &Registers,
    active: u32,
    flat: u32,
    weight: impl Fn(usize) -> f32,
) -> Registers {
    let mut result = ZERO;
    for i in active_registers(active) {
        // Even a zero weight can alter integer bits that encode a NaN.
        result[i] = if flat & (1 << i) != 0 {
            a[i]
        } else {
            let t = weight(i);
            core::array::from_fn(|j| a[i][j] + t * (b[i][j] - a[i][j]))
        };
    }
    result
}

fn edge(a: Point, b: Point, p: Point) -> i64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
fn inclusive(a: Point, b: Point) -> bool {
    a[1] > b[1] || a[1] == b[1] && a[0] < b[0]
}

impl Raster<'_> {
    fn clip_vertex(&self, a: &Registers, b: &Registers, t: f32) -> Registers {
        // The intersection is in clip space. Screen-linear attributes
        // need the fraction along the projected edge instead.
        let linear = self.ps.map_or(0, |ps| ps.screen_linear);
        let wa = a[self.position][3];
        let wb = b[self.position][3];
        let flat = self.ps.map_or(0, |ps| ps.inputs.flat);
        let active = self.ps.map_or(0, |ps| ps.varyings) | (1 << self.position);
        interpolate(a, b, active, flat, |i| {
            // The position register still holds homogeneous coordinates.
            if i != self.position && linear & (1 << i) != 0 {
                t * wb / (wa + t * (wb - wa))
            } else {
                t
            }
        })
    }

    fn project(&self, v: &Registers) -> Option<Screen> {
        let [x, y, z, w] = v[self.position];
        if !(w > 0. && w.is_finite()) {
            return None;
        }
        let vp = self.viewport;
        // Bound intersections at small W. Snap before culling and use
        // the same eight fractional bits for all primitive types.
        let px = vp.x + (1. + (x / w).clamp(-1., 1.)) * vp.width * 0.5;
        let py = vp.y + (1. - (y / w).clamp(-1., 1.)) * vp.height * 0.5;
        let inverse = 1. / w;
        Some(Screen {
            xy: [px, py].map(|v| (v * 256. + 0.5f32.copysign(v)) as i64),
            inverse,
            depth: vp.min + (vp.max - vp.min) * (z * inverse),
        })
    }

    fn clip(&mut self, corners: [Registers; 3]) -> Option<()> {
        if corners
            .iter()
            .any(|v| v[self.position].iter().any(|x| !x.is_finite()))
        {
            return Some(());
        }
        let planes = if self.rules.depth_clip != 0 { 6 } else { 4 };
        if (0..planes).all(|plane| {
            distance(corners[0][self.position], plane) >= 0.
                && distance(corners[1][self.position], plane) >= 0.
                && distance(corners[2][self.position], plane) >= 0.
        }) {
            self.fill(corners, [true; 3]);
            return Some(());
        }
        let mut polygon = [ZERO; 12];
        // Track whether the incoming edge belongs to the original triangle.
        // Wireframes omit clip boundaries and fan diagonals.
        let mut incoming = [true; 12];
        polygon[..3].copy_from_slice(&corners);
        let mut n = 3;
        for plane in 0..planes {
            let mut next = [ZERO; 12];
            let mut edges = [false; 12];
            let mut used = 0;
            let mut a = polygon[n - 1];
            let mut da = distance(a[self.position], plane);
            for (i, &b) in polygon[..n].iter().enumerate() {
                let db = distance(b[self.position], plane);
                if (da < 0.) != (db < 0.) {
                    let t = da / (da - db);
                    *next.get_mut(used)? = self.clip_vertex(&a, &b, t);
                    edges[used] = da >= 0. && incoming[i];
                    used += 1;
                }
                if db >= 0. {
                    *next.get_mut(used)? = b;
                    edges[used] = incoming[i];
                    used += 1;
                }
                a = b;
                da = db;
            }
            if used < 3 {
                return Some(());
            }
            polygon = next;
            incoming = edges;
            n = used;
        }
        for i in 1..n - 1 {
            self.fill(
                [polygon[0], polygon[i], polygon[i + 1]],
                [
                    i == 1 && incoming[i],
                    incoming[i + 1],
                    i + 2 == n && incoming[0],
                ],
            );
        }
        Some(())
    }

    fn fill(&mut self, mut v: [Registers; 3], edges: [bool; 3]) {
        let rect = self.scissor;
        if rect.left >= rect.right || rect.top >= rect.bottom {
            return;
        }
        let [Some(a), Some(b), Some(c)] = v.each_ref().map(|vertex| self.project(vertex)) else {
            return;
        };
        let vertices = [a, b, c];
        let mut p = vertices.map(|v| v.xy);
        let area = edge(p[0], p[1], p[2]);
        let Some(front) = self.rules.front(area) else {
            return;
        };
        if self.rules.wireframe() {
            self.wire(&v, vertices, edges, front, area.abs());
            return;
        }
        let mut inverse = vertices.map(|v| v.inverse);
        let mut z = vertices.map(|v| v.depth);
        // Replay culls from the original winding, before the edge swap.
        if let Some(mut batch) = self.batch.take() {
            let accepted = match &mut batch {
                DrawBatch::Single(b) => b.push(self, v, vertices),
                DrawBatch::Multiple(b) => b.push(v, vertices),
            };
            if accepted {
                self.batch = Some(batch);
                return;
            }
            // A late incompatible triangle must follow the buffered prefix.
            match batch {
                DrawBatch::Single(b) => self.replay(b),
                DrawBatch::Multiple(b) => b.replay(self),
            }
        }
        // Keep the original facing for stencil, but use clockwise edge
        // equations and matching attributes for both windings.
        if area < 0 {
            p.swap(1, 2);
            z.swap(1, 2);
            inverse.swap(1, 2);
            v.swap(1, 2);
        }
        let area = area.abs();
        let screen = p.map(|xy| xy.map(|v| v as f32 / 256.));
        // The affine tile path quantizes colors to UNORM8. Higher precision
        // targets, blending and sRGB encoding need the original fragment.
        let precise = self.output.blend(0).is_some_and(|b| b.enable != 0)
            || self.targets[0]
                .as_ref()
                .is_some_and(|(t, _)| !matches!(t.format, 28 | BGRA));
        let interpolated = self.ps.filter(|ps| ps.perspective_inputs_only());
        let direct = interpolated.and_then(|ps| ps.texture_input(&v, &self.pc));
        // The coverage backend returns one value per pixel. A partially
        // covered pixel can have its center outside the triangle.
        let single = self.desc.samples == 1 && self.pending.is_none();
        let shaded = if single
            && inverse[0] == inverse[1]
            && inverse[0] == inverse[2]
            && !precise
            && let Some(colors) = interpolated.and_then(|ps| ps.affine(&v, &self.pc))
        {
            self.coverage.shade(screen, colors)
        } else if single && let Some((slot, sampler, uv)) = direct
                && let Some(texture) = self.textures[slot]
                && let Some(state) = self.samplers[sampler]
                // Nearest UNORM8 reads are already quantized. Blending
                // a filtered sample needs the original intermediate.
                && (!precise || matches!(state.filter,0|1))
        {
            fragment::texture_tile(self.coverage, screen, uv, inverse, texture, state, [0, 0])
        } else {
            None
        };
        // Preserve full precision between instructions. A point sample
        // transports the original bytes, while a linear readback rounds.
        let samples = if single
            && shaded.is_none()
            && direct.is_none()
            && let Some(ps) = interpolated
        {
            let inputs = ps
                .sample_inputs(&v)
                .filter_map(|(pc, (slot, sampler, uv, offset))| {
                    let texture = self.textures[slot]?;
                    let state = self.samplers[sampler]?;
                    matches!(state.filter, 0 | 1).then_some((pc, (texture, state, uv, offset)))
                });
            self.coverage
                .sample_inputs(inputs, |coverage, (texture, state, uv, offset)| {
                    fragment::texture_tile(coverage, screen, uv, inverse, texture, state, offset)
                })
        } else {
            None
        };
        let colors = self
            .coverage
            .pixel_colors(samples.as_ref(), || self.ps?.pixel_expression(&self.pc));
        let mask = if single && shaded.is_none() && samples.is_none() {
            self.coverage.tile(screen)
        } else {
            None
        };
        let range = |axis: usize, start: i32, end: i32| {
            let [a, b, c] = p.map(|point| point[axis]);
            ((a.min(b).min(c) / 256).max(i64::from(start)) & !1)
                ..((a.max(b).max(c) + 255) / 256).min(i64::from(end))
        };
        let pairs = [(p[1], p[2]), (p[2], p[0]), (p[0], p[1])];
        let min = pairs.map(|(a, b)| i64::from(!inclusive(a, b)));
        let ex = pairs.map(|(a, b)| -(b[1] - a[1]) * 256);
        let ey = pairs.map(|(a, b)| (b[0] - a[0]) * 256);
        let ex2 = ex.map(|d| d * 2);
        let width = i64::from(self.desc.width);
        let x_range = range(0, rect.left, rect.right);
        let y_range = range(1, rect.top, rect.bottom);
        if x_range.is_empty() || y_range.is_empty() {
            return;
        }
        let bias = self.depth.as_ref().map_or(0., |(format, _)| {
            self.rules.depth_bias(*format, z, area, ex, ey)
        });
        let plane = |values: [f32; 3], e: [i64; 3]| {
            values[0]
                + ((values[1] - values[0]) * e[1] as f32 + (values[2] - values[0]) * e[2] as f32)
                    / area as f32
        };
        let depth_at = |e| plane(z, e) + bias;
        let shifted =
            |e: [i64; 3], [sx, sy]: Point| [0, 1, 2].map(|i| e[i] + (ex[i] * sx + ey[i] * sy) / 16);
        let has_shaded_or_colors = shaded.is_some() || colors.is_some();
        let x_start = x_range.start;
        for y in y_range.step_by(2) {
            let mut row_e = pairs.map(|(a, b)| edge(a, b, [x_start * 256 + 128, y * 256 + 128]));
            for x in x_range.clone().step_by(2) {
                let e0 = row_e;
                let e1 = [e0[0] + ex[0], e0[1] + ex[1], e0[2] + ex[2]];
                let e2 = [e0[0] + ey[0], e0[1] + ey[1], e0[2] + ey[2]];
                let e3 = [e2[0] + ex[0], e2[1] + ex[1], e2[2] + ex[2]];
                row_e = [e0[0] + ex2[0], e0[1] + ex2[1], e0[2] + ex2[2]];
                let edges = [e0, e1, e2, e3];
                // Coverage and depth/stencil writes belong only to real
                // fragments. Helper pixels can extend past a target edge.
                let mut covered = [None; 4];
                let mut coverage = [0; 4];
                let mut shaded_colors = [[0.; 4]; 4];
                for lane in 0..4 {
                    let px = x + (lane & 1) as i64;
                    let py = y + (lane >> 1) as i64;
                    if px < i64::from(rect.left)
                        || py < i64::from(rect.top)
                        || px >= i64::from(rect.right)
                        || py >= i64::from(rect.bottom)
                    {
                        continue;
                    }
                    let e = edges[lane];
                    if !single {
                        (covered[lane], coverage[lane]) =
                            self.cover([px, py], front, 1., |offset| {
                                let at = shifted(e, offset);
                                (at[0] >= min[0] && at[1] >= min[1] && at[2] >= min[2])
                                    .then(|| depth_at(at))
                            });
                        continue;
                    }
                    let inside = if has_shaded_or_colors {
                        let (x, y) = (px as usize, py as usize);
                        shaded
                            .as_ref()
                            .and_then(|tile| tile.color(x, y))
                            .or_else(|| colors.as_ref()?.color(x, y))
                            .is_some_and(|color| {
                                shaded_colors[lane] = color;
                                true
                            })
                    } else if let Some(tiles) = &samples {
                        tiles.contains(px as usize, py as usize)
                    } else if let Some(tile) = &mask {
                        tile.contains(px as usize, py as usize)
                    } else {
                        e[0] >= min[0] && e[1] >= min[1] && e[2] >= min[2]
                    };
                    if inside {
                        let at = (py * width + px) as usize;
                        // z/w is already in screen space, independent of w correction.
                        let passes = self.depth.as_mut().is_none_or(|(format, depth)| {
                            let value = depth_at(e).clamp(0., 1.);
                            fragment::depth_test(&self.output, *format, depth, at, value, front)
                        });
                        if passes {
                            *self.samples = self.samples.wrapping_add(1);
                            covered[lane] = Some(Hit {
                                base: at,
                                mask: 1,
                                alpha: 1.,
                            });
                        }
                    }
                }
                let Some(ps) = self.ps else { continue };
                if covered.iter().all(Option::is_none) {
                    continue;
                }
                if shaded.is_some() || colors.is_some() {
                    if let Some((target, pixels)) = &mut self.targets[0] {
                        for (at, color) in covered.into_iter().zip(shaded_colors) {
                            if let Some(Hit { base: at, .. }) = at {
                                fragment::write_color(
                                    &self.output,
                                    0,
                                    pixels,
                                    at,
                                    color,
                                    target.format,
                                );
                            }
                        }
                    }
                    continue;
                }
                // Include helper lanes in the same primitive's interpolation.
                // Unqualified inputs stay at the center on every invocation.
                let centroids = self.centroids(ps, coverage);
                let inputs = |sample: Point| {
                    let mut quad = core::array::from_fn(|lane| {
                        let e = edges[lane];
                        let center = [0, 1, 2].map(|i| e[i] as f32 * inverse[i]);
                        let mut input = ZERO;
                        for i in active_registers(ps.varyings) {
                            let reg = &mut input[i];
                            if ps.inputs.flat & (1 << i) != 0 {
                                *reg = v[0][i];
                            } else {
                                let linear = ps.screen_linear & (1 << i) != 0;
                                let [sx, sy] =
                                    ps.interpolation_point(i, [0; 2], centroids[lane], sample);
                                let [a, b, c] = if !linear && sx == 0 && sy == 0 {
                                    center
                                } else {
                                    let at = shifted(e, [sx, sy]).map(|w| w as f32);
                                    if linear {
                                        at
                                    } else {
                                        [0, 1, 2].map(|k| at[k] * inverse[k])
                                    }
                                };
                                let denom = a + b + c;
                                *reg = core::array::from_fn(|j| {
                                    (v[0][i][j] * a + v[1][i][j] * b + v[2][i][j] * c) / denom
                                });
                            }
                        }
                        input
                    });
                    set_positions(ps, &mut quad, [x, y], centroids, sample, |lane, offset| {
                        let at = shifted(edges[lane], offset);
                        (depth_at(at), plane(inverse, at))
                    });
                    quad
                };
                self.shade(ps, front, covered, inputs, |pc, lane| {
                    samples
                        .as_ref()?
                        .color(pc, x as usize + (lane & 1), y as usize + (lane >> 1))
                });
            }
        }
    }

    fn shade_quad(
        &mut self,
        ps: &Program,
        front: bool,
        input: &mut [Registers; 4],
        covered: [Option<Hit>; 4],
        sampled: impl Fn(usize, usize) -> Option<Vector>,
    ) {
        if let Some(channel) = ps.inputs.layer {
            channel.broadcast(input, self.layer);
        }
        if let Some(channel) = ps.inputs.viewport {
            channel.broadcast(input, self.viewport_index);
        }
        if let Some(channel) = ps.inputs.primitive {
            channel.broadcast(input, self.primitive_id);
        }
        if let Some(channel) = ps.inputs.front {
            channel.broadcast(input, if front { u32::MAX } else { 0 });
        }
        let results = ps.run_pixel(
            input,
            &self.pc,
            self.buffers,
            |slot, read| {
                let Some(texture) = self.textures[slot] else {
                    return [0.; 4];
                };
                fragment::read_texture(texture, |i| self.samplers[i], read)
            },
            sampled,
        );
        for (lane, (hit, colors)) in covered.into_iter().zip(results.registers).enumerate() {
            let Some(mut hit) = hit else { continue };
            if results.discarded[lane] {
                continue;
            }
            if self.pending.is_some() {
                let alpha = ps.outputs.values[0].map(|_| colors[0][3]);
                let mask = ps.outputs.coverage.then_some(results.coverage[lane]);
                let depth = ps.outputs.depth.then_some(results.depth[lane]);
                self.finish_coverage(lane, &mut hit, alpha, mask, depth);
            }
            for i in active_registers(self.active_targets) {
                if let Some((target, pixels)) = &mut self.targets[i] {
                    let mut color = colors[i];
                    color[3] *= hit.alpha;
                    let mut mask = hit.mask;
                    while mask != 0 {
                        let at = hit.base + mask.trailing_zeros() as usize;
                        mask &= mask - 1;
                        fragment::write_color(&self.output, i, pixels, at, color, target.format);
                    }
                }
            }
        }
    }
}
