//! D3D10 and D3D11 share the rasterizer descriptor and RECT layout.
//! The 10_x profiles use integer viewport positions and dimensions.
use super::*;
use crate::Rect;

const LIMIT: usize = 16;
const WIREFRAME: u32 = 2;
const SOLID: u32 = 3;
const FRONT: u32 = 2;
const BACK: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub(in crate::dxgi::d3d11) struct RasterizerDesc {
    fill: u32,
    cull: u32,
    pub(super) ccw: i32,
    pub(super) bias: i32,
    pub(super) clamp: f32,
    pub(super) slope: f32,
    pub(super) depth_clip: i32,
    pub(super) scissor: i32,
    pub(super) multisample: i32,
    antialiased_line: i32,
}

impl Default for RasterizerDesc {
    fn default() -> Self {
        Self {
            fill: SOLID,
            cull: BACK,
            ccw: 0,
            bias: 0,
            clamp: 0.,
            slope: 0.,
            depth_clip: 1,
            scissor: 0,
            multisample: 0,
            antialiased_line: 0,
        }
    }
}

impl RasterizerDesc {
    pub(super) fn from_d3d12(r: &deados_bindings::d3d12::Rasterizer) -> Result<Self, i32> {
        Self {
            fill: r.fill,
            cull: r.cull,
            ccw: r.ccw,
            bias: r.bias,
            clamp: r.clamp,
            slope: r.slope,
            depth_clip: r.depth_clip,
            scissor: 1,
            multisample: r.multisample,
            antialiased_line: r.antialiased_line,
        }
        .validate()
    }

    pub(super) fn validate(mut self) -> Result<Self, i32> {
        if !matches!(self.fill, WIREFRAME | SOLID) || !(1..=BACK).contains(&self.cull) {
            return Err(ARG);
        }
        if !self.clamp.is_finite() || !self.slope.is_finite() {
            return Err(UNSUPPORTED);
        }
        // The SDK uses BOOLs. Preserve line and MSAA settings for GetDesc.
        self.ccw = i32::from(self.ccw != 0);
        self.depth_clip = i32::from(self.depth_clip != 0);
        self.scissor = i32::from(self.scissor != 0);
        self.multisample = i32::from(self.multisample != 0);
        self.antialiased_line = i32::from(self.antialiased_line != 0);
        Ok(self)
    }

    pub(super) fn wireframe(self) -> bool {
        self.fill == WIREFRAME
    }

    pub(super) fn stream_clip(self) -> deados_abi::graphics::StreamClip {
        use deados_abi::graphics::StreamClip;
        if self.cull == 1 {
            StreamClip::D3d
        } else if (self.cull == FRONT) == (self.ccw == 0) {
            StreamClip::D3dCullClockwise
        } else {
            StreamClip::D3dCullCounterclockwise
        }
    }

    pub(super) fn aliased_lines(self) -> bool {
        self.multisample == 0 && self.antialiased_line == 0
    }

    pub(super) fn front(self, area: i64) -> Option<bool> {
        // A degenerate triangle is back facing and may still have visible edges.
        let front = area != 0 && (area < 0) == (self.ccw != 0);
        ((area != 0 || self.wireframe()) && self.cull != if front { FRONT } else { BACK })
            .then_some(front)
    }

    pub(super) fn bounds(self, scissors: &Bindings<Rect>, index: u32, target: TextureDesc) -> Rect {
        let full = Rect {
            left: 0,
            top: 0,
            right: target.width as i32,
            bottom: target.height as i32,
        };
        if self.scissor == 0 {
            return full;
        }
        let rect = scissors.selected(index).unwrap_or_default();
        Rect {
            left: rect.left.max(0),
            top: rect.top.max(0),
            right: rect.right.min(full.right),
            bottom: rect.bottom.min(full.bottom),
        }
    }

    // Both bias terms are constant for the entire triangle. The edge
    // increments give the change in barycentric weights over one pixel.
    pub(super) fn depth_bias(
        self,
        format: u32,
        z: [f32; 3],
        area: i64,
        ex: [i64; 3],
        ey: [i64; 3],
    ) -> f32 {
        if self.bias == 0 && self.slope == 0. {
            return 0.;
        }
        let unit = if format == D32 {
            // One ULP at the maximum post-viewport depth. Include the
            // subnormal range without requiring a floating point pow().
            let exp = z[0].max(z[1]).max(z[2]).abs().to_bits() >> 23;
            if exp > 23 {
                f32::from_bits((exp - 23) << 23)
            } else {
                f32::from_bits(1 << exp.saturating_sub(1))
            }
        } else if format == D16 {
            1. / unorm::MAX16 as f32
        } else {
            1. / unorm::MAX24 as f32
        };
        let change = |e: [i64; 3]| {
            ((z[1] - z[0]) * e[1] as f32 + (z[2] - z[0]) * e[2] as f32).abs() / area as f32
        };
        let slope = if area == 0 || self.slope == 0. {
            0.
        } else {
            self.slope * change(ex).max(change(ey))
        };
        let bias = self.bias as f32 * unit + slope;
        if self.clamp > 0. {
            bias.min(self.clamp)
        } else if self.clamp < 0. {
            bias.max(self.clamp)
        } else {
            bias
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(in crate::dxgi::d3d11) struct Viewport10 {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    min: f32,
    max: f32,
}

const _: () = {
    assert!(size_of::<RasterizerDesc>() == 40 && align_of::<RasterizerDesc>() == 4);
    assert!(core::mem::offset_of!(RasterizerDesc, bias) == 12);
    assert!(core::mem::offset_of!(RasterizerDesc, scissor) == 28);
    assert!(size_of::<Viewport10>() == 24 && core::mem::offset_of!(Viewport10, min) == 16);
    assert!(size_of::<Rect>() == 16 && core::mem::offset_of!(Rect, right) == 8);
};

impl From<Viewport10> for Viewport {
    fn from(v: Viewport10) -> Self {
        Self {
            x: v.x as f32,
            y: v.y as f32,
            width: v.width as f32,
            height: v.height as f32,
            min: v.min,
            max: v.max,
        }
    }
}
impl From<Viewport> for Viewport10 {
    fn from(v: Viewport) -> Self {
        Self {
            x: v.x as i32,
            y: v.y as i32,
            width: v.width as u32,
            height: v.height as u32,
            min: v.min,
            max: v.max,
        }
    }
}

#[derive(Default)]
pub(super) struct Bindings<T> {
    count: u32,
    values: [T; LIMIT],
}

impl<T: Copy + Default> Bindings<T> {
    pub(super) fn selected(&self, index: u32) -> Option<T> {
        // Only indices outside the API limit fall back to slot zero.
        // A slot within the limit but beyond the bound prefix is disabled.
        let slot = if index < LIMIT as u32 { index } else { 0 };
        (slot < self.count).then(|| self.values[slot as usize])
    }

    unsafe fn read<U: Copy + Into<T>>(count: u32, input: *const U) -> Option<Self> {
        if count as usize > LIMIT || count != 0 && input.is_null() {
            return None;
        }
        let mut next = Self::default();
        next.count = count;
        for i in 0..count as usize {
            next.values[i] = unsafe { input.add(i).read() }.into();
        }
        Some(next)
    }

    unsafe fn get<U: From<T>>(&self, count: *mut u32, out: *mut U) {
        if count.is_null() {
            return;
        }
        unsafe {
            if out.is_null() {
                count.write(self.count);
                return;
            }
            // Unused entries are zero from construction. A short output
            // receives only its prefix and reports the number copied.
            let capacity = count.read().min(LIMIT as u32);
            for i in 0..capacity as usize {
                out.add(i).write(self.values[i].into());
            }
            count.write(self.count.min(capacity));
        }
    }
}

unsafe fn viewports<T: Copy + Into<Viewport>>(ctx: *mut Immediate, count: u32, input: *const T) {
    let Some(mut next) = (unsafe { Bindings::<Viewport>::read(count, input) }) else {
        return;
    };
    for v in &mut next.values[..count as usize] {
        if !(-32768.0..=32767.).contains(&v.x)
            || !(-32768.0..=32767.).contains(&v.y)
            || !(0.0..=32767.).contains(&v.width)
            || !(0.0..=32767.).contains(&v.height)
            || !(0.0..=1.).contains(&v.min)
            || !(0.0..=1.).contains(&v.max)
        {
            return;
        }
        // 26100 WARP truncates fractional values towards zero at FL 10_1.
        *v = Viewport10::from(*v).into();
    }
    unsafe {
        resolve_draws(ctx);
        (*ctx).state.viewports = next;
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn set_viewport(
    ctx: *mut Immediate,
    count: u32,
    input: *const Viewport,
) {
    unsafe { viewports(ctx, count, input) }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn get_viewport(
    ctx: *mut Immediate,
    count: *mut u32,
    out: *mut Viewport,
) {
    unsafe { (*ctx).state.viewports.get(count, out) }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn set_viewport10(
    d: *mut Device,
    count: u32,
    input: *const Viewport10,
) {
    unsafe { viewports(&raw mut (*d).context, count, input) }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn get_viewport10(
    d: *mut Device,
    count: *mut u32,
    out: *mut Viewport10,
) {
    unsafe { (*d).context.state.viewports.get(count, out) }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn set_scissors(
    ctx: *mut Immediate,
    count: u32,
    input: *const Rect,
) {
    let Some(next) = (unsafe { Bindings::<Rect>::read(count, input) }) else {
        return;
    };
    if next.values[..count as usize]
        .iter()
        .any(|r| r.left > r.right || r.top > r.bottom)
    {
        return;
    }
    unsafe {
        resolve_draws(ctx);
        (*ctx).state.scissors = next;
    }
}
pub(in crate::dxgi::d3d11) unsafe extern "system" fn get_scissors(
    ctx: *mut Immediate,
    count: *mut u32,
    out: *mut Rect,
) {
    unsafe { (*ctx).state.scissors.get(count, out) }
}
