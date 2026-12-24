//! Immutable sampler and output-merger state shared by D3D10 and D3D11.
use super::*;
use deados_bindings::SrwLock;

// The registry is weak. Serialize lookup and reacquisition with removal
// of the very last reference or pin. No lock is needed to read a config.
pub(in crate::dxgi::d3d11) struct StateCache {
    lock: SrwLock,
    entries: alloc::vec::Vec<*mut State>,
}

impl StateCache {
    pub(in crate::dxgi::d3d11) fn new() -> Self {
        Self {
            lock: SrwLock { ptr: 0 },
            entries: alloc::vec::Vec::new(),
        }
    }

    unsafe fn acquire(d: *mut Device) -> CacheGuard {
        let cache = unsafe { &raw mut (*d).states };
        unsafe { crate::AcquireSRWLockExclusive(&raw mut (*cache).lock) };
        CacheGuard(cache)
    }
}

struct CacheGuard(*mut StateCache);

impl CacheGuard {
    fn entries(&mut self) -> &mut alloc::vec::Vec<*mut State> {
        // SAFETY: the owner holds a live device and exclusive cache access.
        unsafe { &mut (*self.0).entries }
    }
}

impl Drop for CacheGuard {
    fn drop(&mut self) {
        unsafe { crate::ReleaseSRWLockExclusive(&raw mut (*self.0).lock) }
    }
}

const SAMPLER: Guid = guid(0xda6fea51_564c_4487_9810_f0d0f9b4e3a5);
const BLEND: Guid = guid(0x75b68faa_347d_4159_8f45_a0640f01cd9a);
const DEPTH: Guid = guid(0x03823efb_8d8f_4e1c_9aa2_f64bb2cbfdf1);
const RASTERIZER: Guid = guid(0x9bb4ab81_ab1a_4d8f_b506_fc04200b6ee7);
const RASTERIZER10: Guid = guid(0xa2a07292_89af_4345_be2e_c53d9fbb6e9f);

pub(in crate::dxgi::d3d11) use deados_bindings::d3d12::SamplerDesc;
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub(in crate::dxgi::d3d11) struct DepthStateDesc {
    pub enable: i32,
    pub write: u32,
    pub function: u32,
    pub stencil: i32,
    pub read_mask: u8,
    pub write_mask: u8,
    pub front: [u32; 4],
    pub back: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub(super) struct TargetBlend {
    pub enable: i32,
    pub src: u32,
    pub dst: u32,
    pub op: u32,
    pub src_alpha: u32,
    pub dst_alpha: u32,
    pub alpha_op: u32,
    pub mask: u8,
}
impl TargetBlend {
    // D3D10 through D3D12 assign the same codes to single-source
    // equations. Color factors have no meaning in the alpha equation.
    pub(super) fn validate(&self) -> Result<(), i32> {
        if self.mask > 15 {
            return Err(ARG);
        }
        if self.enable != 0
            && (!matches!(self.op, 1..=5)
                || !matches!(self.alpha_op, 1..=5)
                || ![self.src, self.dst]
                    .iter()
                    .all(|k| matches!(k, 1..=11 | 14 | 15))
                || ![self.src_alpha, self.dst_alpha]
                    .iter()
                    .all(|k| matches!(k, 1 | 2 | 5..=8 | 14 | 15)))
        {
            return Err(UNSUPPORTED);
        }
        Ok(())
    }
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub(in crate::dxgi::d3d11) struct BlendDesc {
    coverage: i32,
    independent: i32,
    targets: [TargetBlend; RENDER_TARGETS],
}
const _: () = {
    assert!(size_of::<SamplerDesc>() == 52 && core::mem::offset_of!(SamplerDesc, border) == 28);
    assert!(
        size_of::<DepthStateDesc>() == 52 && core::mem::offset_of!(DepthStateDesc, front) == 20
    );
    assert!(size_of::<BlendDesc>() == 264 && core::mem::offset_of!(BlendDesc, targets) == 8);
    assert!(size_of::<TargetBlend>() == 32 && core::mem::offset_of!(TargetBlend, mask) == 28);
};

#[derive(PartialEq)]
enum Config {
    Sampler(SamplerDesc),
    Blend(BlendDesc),
    Depth(DepthStateDesc),
    Rasterizer(RasterizerDesc),
}
#[repr(C)]
pub(in crate::dxgi::d3d11) struct State {
    table: *const Method,
    refs: AtomicU64,
    device: *mut Device,
    config: Config,
}
impl State {
    fn kind(&self) -> Guid {
        match self.config {
            Config::Sampler(_) => SAMPLER,
            Config::Blend(_) => BLEND,
            Config::Depth(_) => DEPTH,
            Config::Rasterizer(_) => RASTERIZER,
        }
    }
}

impl Interface for State {
    unsafe fn refs(this: *mut Self) -> *const AtomicU64 {
        unsafe { &raw const (*this).refs }
    }
    unsafe fn supports(this: *mut Self, id: Guid) -> bool {
        let obj = unsafe { &*this };
        if unsafe { (*obj.device).api != Api::Eleven } {
            const SAMPLER10: Guid = guid(0x9b7e4c0c_342c_4106_a19f_4f2704f689f0);
            const DEPTH10: Guid = guid(0x2b4b1cc8_a4ad_41f8_8322_ca86fc3ec675);
            const BLEND10: Guid = guid(0xedad8d19_8a35_4d6d_8566_2ea276cde161);
            const BLEND10_1: Guid = guid(0xedad8d99_8a35_4d6d_8566_2ea276cde161);
            return id == TEN_CHILD
                || match obj.config {
                    Config::Sampler(_) => id == SAMPLER10,
                    Config::Blend(_) => matches!(id, BLEND10 | BLEND10_1),
                    Config::Depth(_) => id == DEPTH10,
                    Config::Rasterizer(_) => id == RASTERIZER10,
                };
        }
        id == CHILD || id == obj.kind()
    }
    unsafe fn device(this: *mut Self) -> *mut Device {
        unsafe { (*this).device }
    }
    unsafe fn decrement(p: *mut Self, amount: u64) -> u64 {
        unsafe {
            let mut guard = StateCache::acquire((*p).device);
            let old = (*p).refs.fetch_sub(amount, Ordering::AcqRel);
            if old == amount {
                let states = guard.entries();
                let i = states.iter().position(|&entry| entry == p).unwrap();
                states.swap_remove(i);
            }
            old
        }
    }
    unsafe fn destroy(p: *mut Self) {
        unsafe { dealloc(p.cast(), Layout::new::<Self>()) }
    }
}

impl Slot<State> {
    pub(super) fn rasterizer(&self) -> RasterizerDesc {
        match unsafe { self.0.as_ref() }.map(|s| &s.config) {
            Some(Config::Rasterizer(s)) => *s,
            _ => RasterizerDesc::default(),
        }
    }
    pub(super) fn sampler(&self) -> Option<&SamplerDesc> {
        match unsafe { &self.0.as_ref()?.config } {
            Config::Sampler(s) => Some(s),
            _ => None,
        }
    }
    pub(super) fn depth(&self) -> Option<&DepthStateDesc> {
        match unsafe { &self.0.as_ref()?.config } {
            Config::Depth(s) => Some(s),
            _ => None,
        }
    }
    fn blend_desc(&self) -> Option<&BlendDesc> {
        match unsafe { &self.0.as_ref()?.config } {
            Config::Blend(s) => Some(s),
            _ => None,
        }
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn state_device(
    p: *mut State,
    out: *mut *mut Device,
) {
    unsafe { owner((*p).device, out) }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn state_desc(p: *mut State, out: *mut c_void) {
    unsafe {
        if (*(*p).device).api != Api::Eleven
            && let Config::Blend(desc) = (*p).config
        {
            if !out.is_null() {
                out.cast::<Blend10>().write(desc.into());
            }
            return;
        }
        state_desc1(p, out);
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn state_desc1(p: *mut State, out: *mut c_void) {
    if out.is_null() {
        return;
    }
    unsafe {
        match (*p).config {
            Config::Sampler(s) => out.cast::<SamplerDesc>().write(s),
            Config::Blend(s) => out.cast::<BlendDesc>().write(s),
            Config::Depth(s) => out.cast::<DepthStateDesc>().write(s),
            Config::Rasterizer(s) => out.cast::<RasterizerDesc>().write(s),
        }
    }
}

unsafe fn create_state(d: *mut Device, config: Config, out: *mut *mut State) -> i32 {
    if out.is_null() {
        return ARG;
    }
    // Keep the lock through insertion so identical simultaneous requests
    // return one object, even if its only remaining owner is a binding.
    let mut guard = unsafe { StateCache::acquire(d) };
    let states = guard.entries();
    unsafe {
        let mut count = 0;
        for &p in states.iter() {
            let other = &(*p).config;
            if other == &config {
                add(p);
                out.write(p);
                return 0;
            }
            if core::mem::discriminant(other) == core::mem::discriminant(&config) {
                count += 1;
            }
        }
        if count >= 4096 {
            return 0x887c0001u32 as i32;
        }
        if states.try_reserve(1).is_err() {
            return MEMORY;
        }
    }
    let state = allocate(State {
        table: STATE_TABLE.as_ptr(),
        refs: AtomicU64::new(1),
        device: d,
        config,
    });
    if state.is_null() {
        return MEMORY;
    }
    unsafe {
        states.push(state);
        add(d);
        out.write(state);
    }
    0
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn create_rasterizer(
    d: *mut Device,
    desc: *const RasterizerDesc,
    out: *mut *mut State,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        let Some(&desc) = desc.as_ref() else {
            return ARG;
        };
        let desc = match desc.validate() {
            Ok(value) => value,
            Err(hr) => return hr,
        };
        if out.is_null() {
            return 1;
        }
        create_state(d, Config::Rasterizer(desc), out)
    }
}

// A null sampler uses D3D defaults. Bound states must agree with the
// shader's sampler declaration before any output is modified.
pub(super) fn check_samplers(
    slots: &[Slot<State>; program::SAMPLERS],
    mut declared: u16,
    comparison: u16,
) -> Option<()> {
    while declared != 0 {
        let index = declared.trailing_zeros() as usize;
        declared &= declared - 1;
        if let Some(s) = slots[index].sampler()
            && (s.filter & filter::COMPARISON != 0) != (comparison & (1 << index) != 0)
        {
            return None;
        }
    }
    Some(())
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn create_sampler(
    d: *mut Device,
    desc: *const SamplerDesc,
    out: *mut *mut State,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        let Some(s) = desc.as_ref() else {
            return ARG;
        };
        if !filter::supported(s.filter) || !s.address.into_iter().all(address::supported) {
            return UNSUPPORTED;
        }
        if !(s.min_lod <= s.max_lod) || !s.bias.is_finite() || !(1..=8).contains(&s.comparison) {
            return ARG;
        }
        create_state(d, Config::Sampler(*s), out)
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn create_depth_state(
    d: *mut Device,
    desc: *const DepthStateDesc,
    out: *mut *mut State,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        let Some(s) = desc.as_ref() else {
            return ARG;
        };
        if s.stencil != 0 && !s.front.iter().chain(&s.back).all(|n| (1..=8).contains(n)) {
            return ARG;
        }
        if s.enable != 0 && (s.write > 1 || !(1..=8).contains(&s.function)) {
            return ARG;
        }
        create_state(d, Config::Depth(*s), out)
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn create_blend(
    d: *mut Device,
    desc: *const BlendDesc,
    out: *mut *mut State,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        let Some(s) = desc.as_ref() else {
            return ARG;
        };
        let n = if s.independent != 0 {
            RENDER_TARGETS
        } else {
            1
        };
        for t in &s.targets[..n] {
            if let Err(hr) = t.validate() {
                return hr;
            }
        }
        create_state(d, Config::Blend(*s), out)
    }
}

// D3D10 has one set of factors and separate enables and masks.
// D3D10.1 and D3D11 instead carry a complete descriptor per target.
#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::dxgi::d3d11) struct Blend10 {
    coverage: i32,
    enable: [i32; RENDER_TARGETS],
    src: u32,
    dst: u32,
    op: u32,
    src_alpha: u32,
    dst_alpha: u32,
    alpha_op: u32,
    masks: [u8; RENDER_TARGETS],
}
const _: () = assert!(size_of::<Blend10>() == 68 && core::mem::offset_of!(Blend10, masks) == 60);

impl From<BlendDesc> for Blend10 {
    fn from(desc: BlendDesc) -> Self {
        let t = desc.targets[0];
        let records = if desc.independent != 0 {
            desc.targets
        } else {
            [t; RENDER_TARGETS]
        };
        Self {
            coverage: desc.coverage,
            enable: records.map(|t| t.enable),
            src: t.src,
            dst: t.dst,
            op: t.op,
            src_alpha: t.src_alpha,
            dst_alpha: t.dst_alpha,
            alpha_op: t.alpha_op,
            masks: records.map(|t| t.mask),
        }
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn create_blend10(
    d: *mut Device,
    desc: *const Blend10,
    out: *mut *mut State,
) -> i32 {
    unsafe {
        if desc.is_null() {
            return create_blend(d, ptr::null(), out);
        }
        let b = desc.read();
        let targets = core::array::from_fn(|i| TargetBlend {
            enable: b.enable[i],
            src: b.src,
            dst: b.dst,
            op: b.op,
            src_alpha: b.src_alpha,
            dst_alpha: b.dst_alpha,
            alpha_op: b.alpha_op,
            mask: b.masks[i],
        });
        let independent = i32::from(targets.iter().any(|t| *t != targets[0]));
        create_blend(
            d,
            &BlendDesc {
                coverage: b.coverage,
                independent,
                targets,
            },
            out,
        )
    }
}

// Borrow only the immutable output state while rasterizing. D3D10/11
// own their state objects in the context. D3D12 owns the descriptors in
// the pipeline and snapshots the blend factor in the command list.
pub(super) struct Merger<'a> {
    pub targets: &'a [TargetBlend],
    pub coverage: bool,
    pub factor: [f32; 4],
    pub mask: u32,
    pub depth: Option<&'a DepthStateDesc>,
    pub stencil_ref: u32,
}

impl Merger<'_> {
    pub(super) fn blend(&self, index: usize) -> Option<&TargetBlend> {
        self.targets
            .get(if self.targets.len() == 1 { 0 } else { index })
    }
}

impl Output {
    pub(super) fn merger(&self) -> Merger<'_> {
        let blend = self.blend.blend_desc();
        Merger {
            targets: blend.map_or(&[], |b| {
                if b.independent == 0 {
                    &b.targets[..1]
                } else {
                    &b.targets
                }
            }),
            coverage: blend.is_some_and(|b| b.coverage != 0),
            factor: self.factor,
            mask: self.mask,
            depth: self.depth.depth(),
            stencil_ref: self.stencil_ref,
        }
    }
}

pub(super) struct Output {
    pub blend: Slot<State>,
    pub factor: [f32; 4],
    pub mask: u32,
    pub depth: Slot<State>,
    pub stencil_ref: u32,
}
impl Default for Output {
    fn default() -> Self {
        Self {
            blend: Slot::default(),
            factor: [1.; 4],
            mask: u32::MAX,
            depth: Slot::default(),
            stencil_ref: 0,
        }
    }
}
unsafe fn valid(ctx: *mut Immediate, p: *mut State, id: Guid) -> bool {
    unsafe { p.is_null() || compatible(ctx, p, STATE_TABLE.as_ptr()) && (*p).kind() == id }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn set_rasterizer(
    ctx: *mut Immediate,
    p: *mut State,
) {
    unsafe {
        if !valid(ctx, p, RASTERIZER) {
            return fault(ctx);
        }
        if (*ctx).state.rasterizer.0 != p {
            resolve_draws(ctx);
            (*ctx).state.rasterizer.set(p);
        }
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn get_rasterizer(
    ctx: *mut Immediate,
    out: *mut *mut State,
) {
    unsafe { (*ctx).state.rasterizer.get(out) }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn set_blend(
    ctx: *mut Immediate,
    p: *mut State,
    factor: *const [f32; 4],
    mask: u32,
) {
    unsafe {
        if !valid(ctx, p, BLEND) {
            return fault(ctx);
        }
        resolve_draws(ctx);
        let output = &mut (*ctx).state.output;
        output.blend.set(p);
        output.factor = factor.as_ref().copied().unwrap_or([1.; 4]);
        output.mask = mask;
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn get_blend(
    ctx: *mut Immediate,
    out: *mut *mut State,
    factor: *mut [f32; 4],
    mask: *mut u32,
) {
    unsafe {
        let output = &(*ctx).state.output;
        output.blend.get(out);
        if !factor.is_null() {
            factor.write(output.factor);
        }
        if !mask.is_null() {
            mask.write(output.mask);
        }
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn set_depth_state(
    ctx: *mut Immediate,
    p: *mut State,
    reference: u32,
) {
    unsafe {
        if !valid(ctx, p, DEPTH) {
            return fault(ctx);
        }
        resolve_draws(ctx);
        let output = &mut (*ctx).state.output;
        output.depth.set(p);
        output.stencil_ref = reference;
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn get_depth_state(
    ctx: *mut Immediate,
    out: *mut *mut State,
    reference: *mut u32,
) {
    unsafe {
        let output = &(*ctx).state.output;
        output.depth.get(out);
        if !reference.is_null() {
            reference.write(output.stencil_ref);
        }
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn set_samplers<const STAGE: usize>(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    states: *const *mut State,
) {
    if count == 0 {
        return;
    }
    unsafe {
        let (first, n) = (start as usize, count as usize);
        if first + n > program::SAMPLERS || states.is_null() {
            return fault(ctx);
        }
        // Pin the whole range before replacing any existing binding.
        let mut next: [Slot<State>; program::SAMPLERS] = Default::default();
        for (i, slot) in next[..n].iter_mut().enumerate() {
            let value = *states.add(i);
            if !valid(ctx, value, SAMPLER) {
                return fault(ctx);
            }
            slot.set(value);
        }
        if STAGE == 0
            && (*ctx)
                .batch
                .sampled_slots()
                .any(|(_, slot)| (first..first + n).contains(&slot))
        {
            resolve_draws(ctx);
        }
        let s = &mut (*ctx).state;
        s.samplers[STAGE][first..first + n].swap_with_slice(&mut next[..n]);
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn get_samplers<const STAGE: usize>(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    out: *mut *mut State,
) {
    if count == 0 {
        return;
    }
    unsafe {
        let (first, n) = (start as usize, count as usize);
        if first + n > program::SAMPLERS || out.is_null() {
            return fault(ctx);
        }
        let s = &(*ctx).state;
        for (i, slot) in s.samplers[STAGE][first..first + n].iter().enumerate() {
            slot.get(out.add(i));
        }
    }
}
