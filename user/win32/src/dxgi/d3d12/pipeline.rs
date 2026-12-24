//! Graphics pipeline objects own decoded bytecode and input layout. A
//! command list can bind a different root object with the same layout.
use super::*;
use crate::dxgi::d3d11::draw12::{Kernel, Shaders};
use constants::{Binding, Source};

#[derive(PartialEq)]
pub(super) struct Range {
    pub(super) parameter: u32,
    pub(super) heap: usize,
    pub(super) root: bool,
    pub(super) writable: bool,
    pub(super) first: u32,
    pub(super) count: u32,
    pub(super) offset: u32,
    pub(super) visibility: u32,
    flags: u32,
}

#[derive(PartialEq)]
pub(super) struct StaticSampler {
    pub(super) register: u32,
    pub(super) desc: SamplerDesc,
    pub(super) visibility: u32,
}

#[derive(Default, PartialEq)]
pub(super) struct LayoutKey {
    flags: u32,
    version: u32,
    pub(super) constants: Vec<Binding>,
    pub(super) ranges: Vec<Range>,
    pub(super) samplers: Vec<StaticSampler>,
}

impl LayoutKey {
    fn add_range(&mut self, range: Range) -> Result<(), i32> {
        if self.ranges.iter().any(|r| {
            r.heap == range.heap
                && r.writable == range.writable
                && overlap(range.visibility, r.visibility)
                && range.first < r.first + r.count
                && r.first < range.first + range.count
        }) {
            return Err(UNSUPPORTED);
        }
        self.ranges.try_reserve(1).map_err(|_| MEMORY)?;
        self.ranges.push(range);
        Ok(())
    }

    pub(super) fn table(&self, parameter: u32) -> Result<usize, i32> {
        self.ranges
            .iter()
            .find(|r| !r.root && r.parameter == parameter)
            .map(|r| r.heap)
            .or_else(|| {
                self.constants
                    .iter()
                    .any(|b| b.parameter == parameter && matches!(b.source, Source::Table { .. }))
                    .then_some(0)
            })
            .ok_or(ARG)
    }

    fn validate(&self, shaders: &Shaders) -> Result<(), i32> {
        for stage in [1, 5] {
            constants::validate(&self.constants, shaders, stage)?;
            let (mut textures, mut samplers) = shaders.requirements(stage);
            let visible = |v| v == 0 || v == stage;
            for r in &self.ranges {
                if !r.writable && visible(r.visibility) {
                    for i in r.first..r.first + r.count {
                        if r.heap == 0 {
                            if r.root
                                && textures & (1u128 << i) != 0
                                && !shaders.accepts_root(stage, i as usize)
                            {
                                return Err(ARG);
                            }
                            textures &= !(1u128 << i);
                        } else {
                            samplers &= !(1u16 << i);
                        }
                    }
                }
            }
            for s in &self.samplers {
                if visible(s.visibility) {
                    samplers &= !(1 << s.register);
                }
            }
            if textures != 0 || samplers != 0 {
                return Err(ARG);
            }
        }
        Ok(())
    }
}

#[repr(C)]
pub(super) struct Root {
    pub(super) header: Header,
    pub(super) key: LayoutKey,
}

pub(super) enum Stages {
    Graphics(Shaders),
    Compute(Kernel),
}

#[repr(C)]
pub(super) struct Pipeline {
    pub(super) header: Header,
    pub(super) root: Pin<Root>,
    pub(super) formats: [u32; 8],
    pub(super) depth_format: u32,
    pub(super) stages: Stages,
}

impl Pipeline {
    pub(super) fn graphics(&self) -> Result<&Shaders, i32> {
        match &self.stages {
            Stages::Graphics(s) => Ok(s),
            _ => Err(ARG),
        }
    }

    pub(super) fn compute(&self) -> Result<&Kernel, i32> {
        match &self.stages {
            Stages::Compute(s) => Ok(s),
            _ => Err(ARG),
        }
    }
}

fn word(bytes: &[u8], at: usize) -> Result<u32, i32> {
    let v = bytes.get(at..at.checked_add(4).ok_or(ARG)?).ok_or(ARG)?;
    Ok(u32::from_le_bytes(v.try_into().unwrap()))
}

// RTS0 offsets are byte offsets from the six-DWORD header. Reject
// overlapping records before interpreting a parameter as another type.
struct Records<'a> {
    bytes: &'a [u8],
    used: Vec<(usize, usize)>,
}

impl<'a> Records<'a> {
    fn take(&mut self, offset: u32, count: u32, stride: usize) -> Result<&'a [u8], i32> {
        if count == 0 {
            return Ok(&[]);
        }
        let start = offset as usize;
        let size = (count as usize).checked_mul(stride).ok_or(ARG)?;
        let end = start.checked_add(size).ok_or(ARG)?;
        if start < 24 || start % 4 != 0 || self.used.iter().any(|&(a, b)| start < b && a < end) {
            return Err(ARG);
        }
        let data = self.bytes.get(start..end).ok_or(ARG)?;
        self.used.try_reserve(1).map_err(|_| MEMORY)?;
        self.used.push((start, end));
        Ok(data)
    }
}

// ALL overlaps both graphics stages. Otherwise the register namespaces
// are independent, even when both tables use the same heap.
fn overlap(a: u32, b: u32) -> bool {
    a == 0 || b == 0 || a == b
}

fn layout(bytes: &[u8]) -> Result<LayoutKey, i32> {
    let version = word(bytes, 0)?;
    let flags = word(bytes, 20)?;
    let count = word(bytes, 4)?;
    let static_count = word(bytes, 12)?;
    if !matches!(version, 1 | 2) || flags & !1 != 0 || count > 64 || static_count > 16 {
        return Err(UNSUPPORTED);
    }
    let mut key = LayoutKey {
        flags,
        version,
        ..LayoutKey::default()
    };
    let mut records = Records {
        bytes,
        used: Vec::new(),
    };
    let parameters = records.take(word(bytes, 8)?, count, 12)?;
    let mut cost = 0;
    let mut first_vector = 0;
    for (index, p) in parameters.chunks_exact(12).enumerate() {
        let parameter = index as u32;
        let visibility = word(p, 4)?;
        let at = word(p, 8)?;
        if !matches!(visibility, 0 | 1 | 5) {
            return Err(UNSUPPORTED);
        }
        match word(p, 0)? {
            kind @ (1..=4) => {
                let stride = if kind != 1 && version == 1 { 8 } else { 12 };
                let record = records.take(at, 1, stride)?;
                let register = word(record, 0)?;
                if word(record, 4)? != 0 {
                    return Err(UNSUPPORTED);
                }
                let source = if kind == 1 {
                    let words = word(record, 8)?;
                    if !(1..=64).contains(&words) {
                        return Err(ARG);
                    }
                    cost += words;
                    let first = first_vector;
                    first_vector += words.div_ceil(4) as usize;
                    Source::Inline { first, words }
                } else {
                    let flags = if version == 1 { 0 } else { word(record, 8)? };
                    if !matches!(flags, 0 | 2 | 4 | 8) {
                        return Err(ARG);
                    }
                    cost += 2;
                    if kind == 3 || kind == 4 {
                        if register >= if kind == 4 { 64 } else { 128 } {
                            return Err(UNSUPPORTED);
                        }
                        key.add_range(Range {
                            parameter,
                            root: true,
                            writable: kind == 4,
                            heap: 0,
                            first: register,
                            count: 1,
                            offset: 0,
                            visibility,
                            flags,
                        })?;
                        continue;
                    }
                    Source::Root { flags }
                };
                Binding {
                    parameter,
                    register,
                    visibility,
                    source,
                }
                .add(&mut key.constants)?;
            }
            0 => {
                cost += 1;
                let table = records.take(at, 1, 8)?;
                let n = word(table, 0)?;
                if n == 0 || n > 128 {
                    return Err(UNSUPPORTED);
                }
                let stride = if version == 1 { 20 } else { 24 };
                let ranges = records.take(word(table, 4)?, n, stride)?;
                let mut next = 0;
                let mut kind = None;
                for data in ranges.chunks_exact(stride) {
                    let range_type = word(data, 0)?;
                    let heap = match range_type {
                        0..=2 => 0,
                        3 => 1,
                        _ => return Err(UNSUPPORTED),
                    };
                    if kind.replace(heap).is_some_and(|k| k != heap) {
                        return Err(ARG);
                    }
                    let count = word(data, 4)?;
                    let first = word(data, 8)?;
                    let limit = match range_type {
                        0 => 128,
                        1 => 64,
                        2 => constants::SLOTS,
                        _ => 16,
                    };
                    if word(data, 12)? != 0 || first >= limit || count == 0 || count > limit - first
                    {
                        return Err(UNSUPPORTED);
                    }
                    let flags = if version == 1 { 0 } else { word(data, 16)? };
                    if heap == 1 && flags & !1 != 0
                        || flags & !0x1000f != 0
                        || (flags & 14).count_ones() > 1
                        || flags & 0x10001 == 0x10001
                    {
                        return Err(UNSUPPORTED);
                    }
                    let offset = match word(data, stride - 4)? {
                        u32::MAX => next,
                        n => n,
                    };
                    next = offset.checked_add(count).ok_or(ARG)?;
                    if range_type == 2 {
                        for i in 0..count {
                            Binding {
                                parameter,
                                register: first + i,
                                visibility,
                                source: Source::Table {
                                    offset: offset + i,
                                    flags,
                                },
                            }
                            .add(&mut key.constants)?;
                        }
                        continue;
                    }
                    key.add_range(Range {
                        root: false,
                        writable: range_type == 1,
                        parameter,
                        heap,
                        first,
                        count,
                        offset,
                        visibility,
                        flags,
                    })?;
                }
            }
            _ => return Err(UNSUPPORTED),
        }
    }
    if cost > 64 {
        return Err(ARG);
    }
    let samplers = records.take(word(bytes, 16)?, static_count, 52)?;
    key.samplers
        .try_reserve_exact(static_count as usize)
        .map_err(|_| MEMORY)?;
    for s in samplers.chunks_exact(52) {
        let register = word(s, 40)?;
        let visibility = word(s, 48)?;
        if register >= 16
            || word(s, 44)? != 0
            || !matches!(visibility, 0 | 1 | 5)
            || key
                .samplers
                .iter()
                .any(|v| v.register == register && overlap(visibility, v.visibility))
            || key.ranges.iter().any(|r| {
                r.heap == 1
                    && overlap(visibility, r.visibility)
                    && (r.first..r.first + r.count).contains(&register)
            })
        {
            return Err(UNSUPPORTED);
        }
        let desc = SamplerDesc {
            filter: word(s, 0)?,
            address: [word(s, 4)?, word(s, 8)?, word(s, 12)?],
            bias: f32::from_bits(word(s, 16)?),
            anisotropy: word(s, 20)?,
            comparison: word(s, 24)?,
            border: match word(s, 28)? {
                0 => [0.; 4],
                1 => [0., 0., 0., 1.],
                2 => [1.; 4],
                _ => return Err(UNSUPPORTED),
            },
            min_lod: f32::from_bits(word(s, 32)?),
            max_lod: f32::from_bits(word(s, 36)?),
        };
        crate::dxgi::d3d11::draw12::sampler(&desc)?;
        key.samplers.push(StaticSampler {
            register,
            desc,
            visibility,
        });
    }
    Ok(key)
}

fn signature(blob: &[u8]) -> Result<LayoutKey, i32> {
    if !blob.starts_with(b"DXBC") || word(blob, 20)? != 1 || word(blob, 24)? as usize != blob.len()
    {
        return Err(ARG);
    }
    let count = word(blob, 28)? as usize;
    if count > 32 {
        return Err(ARG);
    }
    let mut result = None;
    let mut ranges = [(0, 0); 32];
    for i in 0..count {
        let start = word(blob, 32 + 4 * i)? as usize;
        let part = blob.get(start..).ok_or(ARG)?;
        let len = word(part, 4)? as usize;
        let data = part[8..].get(..len).ok_or(ARG)?;
        let end = start + 8 + len;
        if start % 4 != 0
            || start < 32 + 4 * count
            || ranges[..i].iter().any(|&(a, b)| a < end && start < b)
        {
            return Err(ARG);
        }
        ranges[i] = (start, end);
        if part.starts_with(b"RTS0") {
            if result.is_some() {
                return Err(ARG);
            }
            result = Some(layout(data)?);
        }
    }
    result.ok_or(ARG)
}

pub(super) unsafe extern "system" fn root(
    d: *mut Device,
    node: u32,
    data: *const u8,
    size: usize,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    if node > 1 || data.is_null() || size > isize::MAX as usize {
        return ARG;
    }
    let key = match signature(unsafe { core::slice::from_raw_parts(data, size) }) {
        Ok(v) => v,
        Err(hr) => return hr,
    };
    let _guard = lock();
    unsafe {
        let hr = validate(d, ROOT, iid, out);
        if hr != 0 {
            return hr;
        }
        publish(
            Root {
                header: Header::new(d, ROOT, &ROOT_TABLE),
                key,
            },
            out,
        )
    }
}

unsafe fn create(d: *mut Device, p: &GraphicsPipelineDesc) -> Result<Pipeline, i32> {
    let root = p.root.cast::<Root>();
    if !unsafe { belongs(root, &ROOT_TABLE, d) } || p.node_mask > 1 {
        return Err(ARG);
    }
    let key = unsafe { &(*root).key };
    if p.input.count != 0 && key.flags & 1 == 0 {
        return Err(ARG);
    }
    let r = &p.rasterizer;
    if p.gs.length != 0
        || p.hs.length != 0
        || p.ds.length != 0
        || p.cached.length != 0
        || p.stream_output.count != 0
        || p.stream_output.stride_count != 0
        || p.blend.coverage != 0
        || (p.depth_format != 0 && !resource::depth_format(p.depth_format))
        || p.sample_mask & 1 == 0
        || p.samples != 1
        || p.quality != 0
        || p.flags != 0
        || p.topology != 3
        || p.strip_cut != 0
        || r.conservative != 0
        || r.forced_samples != 0
        || r.fill != 3
    {
        return Err(UNSUPPORTED);
    }
    let count = p.target_count as usize;
    if count > p.formats.len() {
        return Err(ARG);
    }
    if count == 0
        || p.formats[..count]
            .iter()
            .any(|&f| Color8::view(f).is_none())
    {
        return Err(UNSUPPORTED);
    }
    let mut formats = [0; 8];
    formats[..count].copy_from_slice(&p.formats[..count]);
    let shaders = unsafe { Shaders::compile(p)? };
    key.validate(&shaders)?;
    Ok(Pipeline {
        header: Header::new(d, PIPELINE, &PIPELINE_TABLE),
        formats,
        depth_format: p.depth_format,
        root: unsafe { Pin::new(root) },
        stages: Stages::Graphics(shaders),
    })
}

pub(super) unsafe extern "system" fn pipeline(
    d: *mut Device,
    desc: *const GraphicsPipelineDesc,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    if desc.is_null() {
        return ARG;
    }
    let _guard = lock();
    unsafe {
        let pipeline = match create(d, &desc.read_unaligned()) {
            Ok(p) => p,
            Err(hr) => return hr,
        };
        let hr = validate(d, PIPELINE, iid, out);
        if hr != 0 {
            return hr;
        }
        publish(pipeline, out)
    }
}
unsafe fn create_compute(d: *mut Device, p: &ComputePipelineDesc) -> Result<Pipeline, i32> {
    let root = p.root.cast::<Root>();
    if !unsafe { belongs(root, &ROOT_TABLE, d) } || p.node_mask > 1 {
        return Err(ARG);
    }
    if p.cached.length != 0 || p.flags != 0 {
        return Err(UNSUPPORTED);
    }
    let kernel = unsafe { Kernel::compile(p.cs)? };
    let key = unsafe { &(*root).key };
    for (slot, &vectors) in kernel.constants().iter().enumerate() {
        if vectors != 0 {
            let b = key
                .constants
                .iter()
                .find(|b| b.visibility == 0 && b.register as usize == slot)
                .ok_or(ARG)?;
            if let Source::Inline { words, .. } = b.source
                && vectors > words.div_ceil(4) as usize
            {
                return Err(ARG);
            }
        }
    }
    // Compute uses the ALL namespace. UAVs and SRVs share a descriptor
    // heap but each has its own register space.
    let bound = |writable, slot| {
        key.ranges.iter().any(|r| {
            r.heap == 0
                && r.writable == writable
                && r.visibility == 0
                && (r.first..r.first + r.count).contains(&slot)
        })
    };
    if !bound(true, 0)
        || kernel
            .inputs()
            .iter()
            .enumerate()
            .any(|(i, v)| v.is_some() && !bound(false, i as u32))
    {
        return Err(ARG);
    }
    Ok(Pipeline {
        header: Header::new(d, PIPELINE, &PIPELINE_TABLE),
        root: unsafe { Pin::new(root) },
        formats: [0; 8],
        depth_format: 0,
        stages: Stages::Compute(kernel),
    })
}

pub(super) unsafe extern "system" fn compute(
    d: *mut Device,
    desc: *const ComputePipelineDesc,
    iid: *const Guid,
    out: Out,
) -> i32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    if desc.is_null() {
        return ARG;
    }
    let _guard = lock();
    unsafe {
        let pipeline = match create_compute(d, &desc.read_unaligned()) {
            Ok(p) => p,
            Err(hr) => return hr,
        };
        let hr = validate(d, PIPELINE, iid, out);
        if hr != 0 {
            return hr;
        }
        publish(pipeline, out)
    }
}

pub(super) unsafe extern "system" fn cached(_: *mut Pipeline, out: *mut *mut c_void) -> i32 {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) }
    }
    UNSUPPORTED
}
