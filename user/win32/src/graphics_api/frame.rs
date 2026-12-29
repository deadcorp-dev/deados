//! Kernel transport for softgl's retained device frames. The kernel owns
//! the device objects and validates every handle and stream.
use deados_abi::graphics::frame as op;
use deados_softgl::{FrameApi, Present};

// DxDiag samples completed transfers at this boundary. Recording a draw
// in softgl does not guarantee that the stream will reach the device.
pub(super) mod counters {
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub(super) static SUBMITS: AtomicU64 = AtomicU64::new(0);
    pub(super) static READS: AtomicU64 = AtomicU64::new(0);
    pub(super) static PRESENTS: AtomicU64 = AtomicU64::new(0);
    pub(super) static REJECTED: AtomicU64 = AtomicU64::new(0);

    pub(in crate::graphics_api) fn get(index: u32) -> u64 {
        [&SUBMITS, &READS, &PRESENTS, &REJECTED][index as usize].load(Relaxed)
    }

    pub(super) fn count(counter: &AtomicU64) {
        counter.fetch_add(1, Relaxed);
    }
}

pub(crate) fn available() -> bool {
    !cfg!(any(
        feature = "reference-coverage",
        feature = "gen6-coverage"
    )) && crate::d3dkmt::call(op::LIMITS, &[]) == Ok(op::MAX_SIDE)
}

fn pointer<T>(p: *const T) -> [u32; 2] {
    let p = p as u64;
    [p as u32, (p >> 32) as u32]
}

// Frames and word streams share one submission timeline. An API
// fence must include successful submissions even after handle release.
fn enqueue(code: u64, words: &[u32]) -> Result<u32, i32> {
    let value = crate::d3dkmt::call(code, words)?;
    super::coverage::posted();
    Ok(value)
}

fn handle(code: u64, words: &[u32]) -> Option<u32> {
    enqueue(code, words).ok().filter(|&h| h != 0)
}

fn plane(code: u64, surface: u32, plane: u32, at: *const u8, bytes: usize) -> bool {
    let [lo, hi] = pointer(at);
    let Ok(n) = u32::try_from(bytes) else {
        return false;
    };
    let ok = crate::d3dkmt::call(code, &[surface, plane, lo, hi, n]) == Ok(n);
    if !ok {
        counters::count(&counters::REJECTED);
    } else if code == op::READ && plane == op::COLOR {
        counters::count(&counters::READS);
    }
    ok
}

pub(crate) use deados_softgl::frames::draw_d24_clear;

/// D3D9 through D3D12 share the operation codes and the order
/// stencil-fail, depth-fail, pass, comparison.
pub(crate) fn stencil_face(
    [fail, zfail, pass, func]: [u32; 4],
    read: u8,
    write: u8,
) -> Option<u32> {
    let op = |n| match n {
        1..=5 => Some(n - 1),
        6 => Some(7),         // INVERT
        7 | 8 => Some(n - 2), // wrapping INCR and DECR
        _ => None,
    };
    if !(1..=8).contains(&func) {
        return None;
    }
    Some(op::stencil_face(
        func - 1,
        [op(fail)?, op(zfail)?, op(pass)?],
        read,
        write,
    ))
}

// Retained devices are selected at boot. Query once on the first
// use of each mode, including on the per-triangle WGL path.
fn supports(selector: u32, cached: &core::sync::atomic::AtomicU8) -> bool {
    use core::sync::atomic::Ordering::Relaxed;
    match cached.load(Relaxed) {
        0 => {
            let Ok(value) = crate::d3dkmt::call(op::LIMITS, &[selector]) else {
                return false;
            };
            let supported = value == 1;
            cached.store(if supported { 1 } else { 2 }, Relaxed);
            supported
        }
        value => value == 1,
    }
}

pub(crate) fn surface_sampling() -> bool {
    use core::sync::atomic::AtomicU8;
    static SAMPLING: AtomicU8 = AtomicU8::new(0);
    supports(op::SURFACE_SAMPLING, &SAMPLING)
}

pub(crate) fn color_copy() -> bool {
    use core::sync::atomic::AtomicU8;
    static COPY: AtomicU8 = AtomicU8::new(0);
    supports(op::COLOR_COPY, &COPY)
}

/// None allows a host copy. Once submitted a failed device copy is final.
pub(crate) fn copy_color(
    src: u32,
    [x, y, w, h]: [u32; 4],
    [dst, dx, dy]: [u32; 3],
) -> Option<bool> {
    color_copy().then(|| enqueue(op::COPY_COLOR, &[src, x, y, w, h, dst, dx, dy]) == Ok(0))
}

fn color_border() -> bool {
    use core::sync::atomic::AtomicU8;
    static BORDER: AtomicU8 = AtomicU8::new(0);
    supports(op::COLOR_BORDER, &BORDER)
}

pub(crate) fn color_product() -> bool {
    use core::sync::atomic::AtomicU8;
    static PRODUCT: AtomicU8 = AtomicU8::new(0);
    supports(op::COLOR_PRODUCT, &PRODUCT)
}

fn float_lighting() -> bool {
    use core::sync::atomic::AtomicU8;
    static FLOAT: AtomicU8 = AtomicU8::new(0);
    supports(op::FLOAT_LIGHTING, &FLOAT)
}

pub(crate) fn directional_lights() -> bool {
    use core::sync::atomic::AtomicU8;
    static LIGHTS: AtomicU8 = AtomicU8::new(0);
    supports(op::DIRECTIONAL_LIGHTS, &LIGHTS)
}

pub(crate) fn filter_unorm8() -> bool {
    use core::sync::atomic::AtomicU8;
    static PRECISION: AtomicU8 = AtomicU8::new(0);
    supports(op::FILTER_PRECISION, &PRECISION)
}

pub(crate) fn texture_pair() -> bool {
    use core::sync::atomic::AtomicU8;
    static PAIR: AtomicU8 = AtomicU8::new(0);
    supports(op::TEXTURE_PAIR, &PAIR)
}

pub(crate) fn tinted_pair() -> bool {
    use core::sync::atomic::AtomicU8;
    static TINTED: AtomicU8 = AtomicU8::new(0);
    supports(op::TINTED_PAIR, &TINTED)
}

fn sampler_pair() -> bool {
    use core::sync::atomic::AtomicU8;
    static SEPARATE: AtomicU8 = AtomicU8::new(0);
    supports(op::SAMPLER_PAIR, &SEPARATE)
}

fn mip_pair() -> bool {
    use core::sync::atomic::AtomicU8;
    static MIPS: AtomicU8 = AtomicU8::new(0);
    supports(op::MIP_PAIR, &MIPS)
}

fn filtered_pair() -> bool {
    use core::sync::atomic::AtomicU8;
    static FILTERED: AtomicU8 = AtomicU8::new(0);
    supports(op::FILTERED_PAIR, &FILTERED)
}

fn address_modes() -> u32 {
    use core::sync::atomic::{AtomicU8, Ordering::Relaxed};
    static MODES: AtomicU8 = AtomicU8::new(u8::MAX);
    let modes = MODES.load(Relaxed);
    if modes != u8::MAX {
        return u32::from(modes);
    }
    let Ok(value) = crate::d3dkmt::call(op::LIMITS, &[op::ADDRESS_MODES]) else {
        return 0;
    };
    let modes = value & (op::MIRROR_ONCE | op::LEGACY_CLAMP | op::PAIR_ADDRESS);
    MODES.store(modes as u8, Relaxed);
    modes
}

// D3DTEXTUREADDRESS and the D3D10 through D3D12 address modes have
// the same numeric values for the supported 2D coordinates.
pub(crate) fn d3d_sampler(
    api: &FrameApi,
    address: [u32; 2],
    filter: u32,
    color: impl FnOnce() -> [f32; 4],
) -> Option<deados_softgl::frames::FrameSampler> {
    let wrap = |v| match v {
        1 => Some(op::WRAP_REPEAT),
        2 | 5 => Some(op::WRAP_MIRROR),
        3 => Some(op::WRAP_EDGE),
        4 => Some(op::WRAP_BORDER),
        _ => None,
    };
    let word = wrap(address[0])? | wrap(address[1])? << 2 | filter;
    deados_softgl::frames::FrameSampler::new(word, color, api.color_border)?
        .limit_coords(address.map(|m| m == 5), api.address_modes)
}

pub(crate) static API: FrameApi = FrameApi {
    surface_sampling,
    color_border,
    color_product,
    texture_pair,
    tinted_pair,
    sampler_pair,
    mip_pair,
    filtered_pair,
    float_lighting,
    address_modes,
    snapshot: |src, [x, y, w, h]| {
        if !color_copy() {
            return Ok(None);
        }
        match enqueue(op::COPY_COLOR, &[src, x, y, w, h]) {
            Ok(id) if id != 0 => Ok(Some(id)),
            // Optional sampler support or texture quota, before submission.
            Err(status) if matches!(status as u32, 0xc000_00bb | 0xc000_0017) => Ok(None),
            _ => Err(()),
        }
    },
    create_surface: |w, h, kind| match kind {
        op::DepthFormat::Float32 => handle(op::CREATE_SURFACE, &[w, h]),
        op::DepthFormat::Unorm16 => handle(op::CREATE_SURFACE, &[w, h, op::DEPTH16]),
        op::DepthFormat::Unorm24Stencil8 => {
            handle(op::CREATE_SURFACE, &[w, h, op::DEPTH24_STENCIL8])
        }
    },
    release_surface: |s| {
        let _ = crate::d3dkmt::call(op::RELEASE_SURFACE, &[s]);
    },
    create_texture: |w, h, levels, format| {
        let selector = match format {
            op::TextureFormat::Rgba8 => return handle(op::CREATE_TEXTURE, &[w, h, levels]),
            op::TextureFormat::Srgba8 => op::SRGB,
            op::TextureFormat::Rg16Unorm => op::RG16_UNORM,
            op::TextureFormat::Rg32Float => op::RG32_FLOAT,
            op::TextureFormat::Rgba16Unorm => op::RGBA16_UNORM,
            op::TextureFormat::Rgba16Float => op::RGBA16_FLOAT,
            op::TextureFormat::Rgb10a2Unorm => op::RGB10A2_UNORM,
            op::TextureFormat::Rg11b10Float => op::RG11B10_FLOAT,
        };
        handle(op::CREATE_TEXTURE, &[w, h, levels, selector])
    },
    upload_texture: |t, level, words| {
        let Ok(count) = u32::try_from(words.len()) else {
            return false;
        };
        let [lo, hi] = pointer(words.as_ptr());
        enqueue(op::UPLOAD_TEXTURE, &[t, level, lo, hi, count]).is_ok()
    },
    release_texture: |t| {
        let _ = crate::d3dkmt::call(op::RELEASE_TEXTURE, &[t]);
    },
    submit: |s, words| {
        let [lo, hi] = pointer(words.as_ptr());
        let ok = enqueue(op::SUBMIT, &[s, lo, hi, words.len() as u32]).is_ok();
        counters::count(if ok {
            &counters::SUBMITS
        } else {
            &counters::REJECTED
        });
        ok
    },
    read: |s, p, bytes| plane(op::READ, s, p, bytes.as_ptr(), bytes.len()),
    write: |s, p, bytes| plane(op::WRITE, s, p, bytes.as_ptr(), bytes.len()),
    present: |s, window| {
        // Only wait for an outstanding desktop publication. Never retry
        // occlusion, invalid handles, a device fault or a successful blit.
        for attempt in 0..=8 {
            match crate::d3dkmt::call(op::PRESENT, &[s, window]) {
                Ok(0) => {
                    counters::count(&counters::PRESENTS);
                    return Present::Shown;
                }
                Err(status) if status as u32 == 0xc000_022d && attempt < 8 => unsafe {
                    crate::Sleep(1);
                },
                Err(status) if status as u32 == 0xc000_00bb => return Present::Unsupported,
                _ => return Present::Busy,
            }
        }
        Present::Busy
    },
};
