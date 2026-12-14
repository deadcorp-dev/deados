//! IDirect3DDevice9 and its implicit swap chain. A device owns one
//! back buffer and presents it to its window through GDI. Exclusive
//! full-screen mode, depth-stencil buffers and additional swap chains are
//! unsupported.
use super::raster::{self, Vertex};
use super::resource::{self, Image, Level, Owner, Resource};
use super::*;
use crate::Rect;
use alloc::vec::Vec;
use core::ffi::c_void;

/// Default and managed resource storage per device.
pub(super) const BUDGET: usize = 256 << 20;
const IMMEDIATE: u32 = 0x8000_0000;
const LOCKABLE_BACKBUFFER: u32 = 1;
/// The kernel blit path accepts at most this many bytes per call.
const BLIT_BYTES: usize = 4 << 20;

pub(super) unsafe fn lock(device: *mut Device) -> Guard {
    unsafe { Guard::new(&raw const (*device).lock) }
}

pub(super) struct State {
    pub(super) render: [u32; 256],
    pub(super) stage: [[u32; 33]; 8],
    pub(super) sampler: [[u32; 14]; 16],
    /// Indexed by D3DTRANSFORMSTATETYPE: VIEW, PROJECTION, TEXTURE0-7 and
    /// WORLDMATRIX(0-255).
    pub(super) transforms: Vec<Matrix>,
    pub(super) viewport: Viewport,
    pub(super) scissor: Rect,
    pub(super) fvf: u32,
    material: Material,
}

#[repr(C)]
struct Chain {
    table: *const Method,
    device: *mut Device,
}

#[repr(C)]
pub(crate) struct Device {
    table: *const Method,
    refs: AtomicU32,
    lock: AtomicBool,
    d3d: *mut Direct3D,
    chain: Chain,
    pub(super) back: Level,
    pub(super) image: Image,
    pub(super) params: PresentParameters,
    focus: Handle,
    behavior: u32,
    pub(super) state: State,
    pub(super) textures: [*mut Resource; 16],
    pub(super) stream: *mut Resource,
    pub(super) stream_offset: u32,
    pub(super) stream_stride: u32,
    pub(super) target: *mut Level,
    in_scene: bool,
    software: bool,
    pub(super) memory: usize,
    pub(super) defaults: u32,
    last_present: i64,
    pub(super) scratch: Vec<Vertex>,
    present: Vec<u32>,
}

fn float(value: f32) -> u32 {
    value.to_bits()
}

/// Documented initial values of every state the pipeline reads, and of
/// the commonly queried ones it ignores.
fn defaults(state: &mut State, width: u32, height: u32) {
    let r = &mut state.render;
    *r = [0; 256];
    for (index, value) in [
        (8, 3),             // FILLMODE: SOLID
        (9, 2),             // SHADEMODE: GOURAUD
        (14, 1),            // ZWRITEENABLE
        (16, 1),            // LASTPIXEL
        (19, 2),            // SRCBLEND: ONE
        (20, 1),            // DESTBLEND: ZERO
        (22, 3),            // CULLMODE: CCW
        (23, 4),            // ZFUNC: LESSEQUAL
        (25, 8),            // ALPHAFUNC: ALWAYS
        (37, float(1.0)),   // FOGEND
        (38, float(1.0)),   // FOGDENSITY
        (53, 1),            // STENCILFAIL: KEEP
        (54, 1),            // STENCILZFAIL: KEEP
        (55, 1),            // STENCILPASS: KEEP
        (56, 8),            // STENCILFUNC: ALWAYS
        (58, u32::MAX),     // STENCILMASK
        (59, u32::MAX),     // STENCILWRITEMASK
        (60, u32::MAX),     // TEXTUREFACTOR
        (136, 1),           // CLIPPING
        (137, 1),           // LIGHTING
        (141, 1),           // COLORVERTEX
        (142, 1),           // LOCALVIEWER
        (145, 1),           // DIFFUSEMATERIALSOURCE: COLOR1
        (146, 2),           // SPECULARMATERIALSOURCE: COLOR2
        (154, float(1.0)),  // POINTSIZE
        (155, float(1.0)),  // POINTSIZE_MIN
        (158, float(1.0)),  // POINTSCALE_A
        (161, 1),           // MULTISAMPLEANTIALIAS
        (162, u32::MAX),    // MULTISAMPLEMASK
        (166, float(64.0)), // POINTSIZE_MAX
        (168, 0xf),         // COLORWRITEENABLE
        (171, 1),           // BLENDOP: ADD
        (172, 3),           // POSITIONDEGREE: CUBIC
        (173, 1),           // NORMALDEGREE: LINEAR
        (178, float(1.0)),  // MINTESSELLATIONLEVEL
        (179, float(1.0)),  // MAXTESSELLATIONLEVEL
        (182, float(1.0)),  // ADAPTIVETESS_Z
        (186, 1),           // CCW_STENCILFAIL: KEEP
        (187, 1),           // CCW_STENCILZFAIL: KEEP
        (188, 1),           // CCW_STENCILPASS: KEEP
        (189, 8),           // CCW_STENCILFUNC: ALWAYS
        (190, 0xf),         // COLORWRITEENABLE1
        (191, 0xf),         // COLORWRITEENABLE2
        (192, 0xf),         // COLORWRITEENABLE3
        (193, u32::MAX),    // BLENDFACTOR
        (207, 2),           // SRCBLENDALPHA: ONE
        (208, 1),           // DESTBLENDALPHA: ZERO
        (209, 1),           // BLENDOPALPHA: ADD
    ] {
        r[index] = value;
    }
    for (index, stage) in state.stage.iter_mut().enumerate() {
        *stage = [0; 33];
        stage[1] = if index == 0 { 4 } else { 1 }; // COLOROP
        stage[2] = 2; // COLORARG1: TEXTURE
        stage[3] = 1; // COLORARG2: CURRENT
        stage[4] = if index == 0 { 2 } else { 1 }; // ALPHAOP
        stage[5] = 2; // ALPHAARG1: TEXTURE
        stage[6] = 1; // ALPHAARG2: CURRENT
        stage[11] = index as u32; // TEXCOORDINDEX
        stage[26] = 1; // COLORARG0: CURRENT
        stage[27] = 1; // ALPHAARG0: CURRENT
        stage[28] = 1; // RESULTARG: CURRENT
    }
    for sampler in state.sampler.iter_mut() {
        *sampler = [0; 14];
        sampler[1] = 1; // ADDRESSU: WRAP
        sampler[2] = 1; // ADDRESSV: WRAP
        sampler[3] = 1; // ADDRESSW: WRAP
        sampler[5] = 1; // MAGFILTER: POINT
        sampler[6] = 1; // MINFILTER: POINT
        sampler[10] = 1; // MAXANISOTROPY
    }
    state.transforms.fill(Matrix::IDENTITY);
    state.fvf = 0;
    state.material = Material::default();
    full(state, width, height);
}

fn full(state: &mut State, width: u32, height: u32) {
    state.viewport = Viewport {
        x: 0,
        y: 0,
        width,
        height,
        min_z: 0.0,
        max_z: 1.0,
    };
    state.scissor = Rect {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
}

/// Validates presentation parameters and resolves the documented
/// defaults. Only windowed swap chains with one back buffer exist.
unsafe fn settle(p: &mut PresentParameters, focus: Handle) -> Result<(), i32> {
    if p.windowed == 0 {
        return Err(NOT_AVAILABLE);
    }
    if p.device_window.is_null() {
        p.device_window = focus as *mut c_void;
    }
    let window = p.device_window as Handle;
    if window == 0 || unsafe { crate::IsWindow(window) } == 0 {
        return Err(INVALID);
    }
    if p.multi_sample_type != 0
        || !matches!(p.swap_effect, 1..=3)
        || p.back_buffer_count > 1
        || p.full_screen_refresh_rate != 0
        || !matches!(p.presentation_interval, 0 | 1 | IMMEDIATE)
    {
        return Err(INVALID);
    }
    if p.enable_auto_depth_stencil != 0 {
        return Err(NOT_AVAILABLE);
    }
    if p.back_buffer_format == FMT_UNKNOWN {
        p.back_buffer_format = FMT_X8R8G8B8;
    }
    if !color_format(p.back_buffer_format) {
        return Err(INVALID);
    }
    p.back_buffer_count = 1;
    if p.back_buffer_width == 0 || p.back_buffer_height == 0 {
        let mut client = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        unsafe { crate::GetClientRect(window, &mut client) };
        if p.back_buffer_width == 0 {
            p.back_buffer_width = (client.right - client.left).max(1) as u32;
        }
        if p.back_buffer_height == 0 {
            p.back_buffer_height = (client.bottom - client.top).max(1) as u32;
        }
    }
    Ok(())
}

pub(super) unsafe fn create(
    d3d: *mut Direct3D,
    focus: Handle,
    behavior: u32,
    params: *mut PresentParameters,
    out: *mut *mut Device,
) -> i32 {
    // Exactly one of SOFTWARE, HARDWARE and MIXED vertex processing; no
    // adapter-group devices.
    let processing = behavior & 0xe0;
    if !matches!(processing, 0x20 | 0x40 | 0x80) || behavior & 0x200 != 0 {
        return INVALID;
    }
    unsafe {
        let mut p = params.read_unaligned();
        if let Err(e) = settle(&mut p, focus) {
            return e;
        }
        let image = match Image::new(
            p.back_buffer_width,
            p.back_buffer_height,
            p.back_buffer_format,
        ) {
            Ok(image) => image,
            Err(e) => return e,
        };
        let mut transforms = Vec::new();
        if transforms.try_reserve_exact(512).is_err() {
            return MEMORY;
        }
        transforms.resize(512, Matrix::IDENTITY);
        let this = alloc(Layout::new::<Device>()).cast::<Device>();
        if this.is_null() {
            return MEMORY;
        }
        this.write(Device {
            table: DEVICE_METHODS.as_ptr(),
            refs: AtomicU32::new(1),
            lock: AtomicBool::new(false),
            d3d,
            chain: Chain {
                table: CHAIN_METHODS.as_ptr(),
                device: this,
            },
            back: Level::new(Owner::Device(this)),
            image,
            params: p,
            focus,
            behavior,
            state: State {
                render: [0; 256],
                stage: [[0; 33]; 8],
                sampler: [[0; 14]; 16],
                transforms,
                viewport: Viewport::default(),
                scissor: Rect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                fvf: 0,
                material: Material::default(),
            },
            textures: [ptr::null_mut(); 16],
            stream: ptr::null_mut(),
            stream_offset: 0,
            stream_stride: 0,
            target: ptr::null_mut(),
            in_scene: false,
            software: processing == 0x20,
            memory: 0,
            defaults: 0,
            last_present: 0,
            scratch: Vec::new(),
            present: Vec::new(),
        });
        let d = &mut *this;
        d.target = &raw mut d.back;
        defaults(&mut d.state, p.back_buffer_width, p.back_buffer_height);
        add_d3d(d3d);
        params.write_unaligned(p);
        out.write(this);
    }
    OK
}

pub(super) unsafe extern "system" fn add(this: *mut Device) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
pub(super) unsafe extern "system" fn release(this: *mut Device) -> u32 {
    let n = unsafe { (*this).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if n == 0 {
        unsafe { destroy(this) };
    }
    n
}
/// Live resources hold device references, so only orphaned bound
/// resources remain; dropping the bindings frees them.
unsafe fn destroy(this: *mut Device) {
    unsafe {
        unbind_all(this);
        let d3d = (*this).d3d;
        ptr::drop_in_place(this);
        dealloc(this.cast(), Layout::new::<Device>());
        d3d_release(d3d);
    }
}
unsafe fn unbind_all(this: *mut Device) {
    unsafe {
        let textures = core::mem::replace(&mut (*this).textures, [ptr::null_mut(); 16]);
        for texture in textures {
            resource::unbind(texture);
        }
        let stream = core::mem::replace(&mut (*this).stream, ptr::null_mut());
        (*this).stream_offset = 0;
        (*this).stream_stride = 0;
        resource::unbind(stream);
        let back = &raw mut (*this).back;
        let target = core::mem::replace(&mut (*this).target, back);
        resource::unbind(Level::resource(target));
    }
}

pub(super) unsafe extern "system" fn query(
    this: *mut Device,
    id: *const Guid,
    out: *mut usize,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(0);
        if id.is_null() || !matches!(id.read_unaligned(), UNKNOWN | DEVICE) {
            return NO_INTERFACE;
        }
        add(this);
        out.write(this as usize);
    }
    OK
}
pub(super) unsafe fn share(this: *mut Device, out: *mut *mut Device) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        add(this);
        out.write(this);
    }
    OK
}
pub(super) unsafe fn chain_query(this: *mut Device, id: *const Guid, out: *mut usize) -> i32 {
    unsafe { chain_interface(&raw mut (*this).chain, id, out) }
}

unsafe extern "system" fn cooperative(_: *mut Device) -> i32 {
    OK // A windowed software device is never lost.
}
unsafe extern "system" fn texture_memory(this: *mut Device) -> u32 {
    let used = unsafe { (*this).memory };
    (BUDGET.saturating_sub(used) & !0xf_ffff) as u32
}
unsafe extern "system" fn evict(_: *mut Device) -> i32 {
    OK
}
unsafe extern "system" fn direct3d(this: *mut Device, out: *mut *mut Direct3D) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        add_d3d((*this).d3d);
        out.write((*this).d3d);
    }
    OK
}
unsafe extern "system" fn device_caps(_: *mut Device, out: *mut Caps) -> i32 {
    unsafe { write(out, caps()) }
}
unsafe extern "system" fn device_mode(_: *mut Device, chain: u32, out: *mut DisplayMode) -> i32 {
    if chain != 0 {
        return INVALID;
    }
    unsafe { write(out, display_mode()) }
}
unsafe extern "system" fn creation(this: *mut Device, out: *mut CreationParameters) -> i32 {
    unsafe {
        let d = &*this;
        write(
            out,
            CreationParameters {
                adapter_ordinal: 0,
                device_type: HAL,
                focus_window: d.focus as *mut c_void,
                behavior_flags: d.behavior,
            },
        )
    }
}
// The device has no hardware cursor; SetCursorProperties fails.
unsafe extern "system" fn cursor_position(_: *mut Device, _: i32, _: i32, _: u32) {}
unsafe extern "system" fn show_cursor(_: *mut Device, _: i32) -> i32 {
    0
}
unsafe extern "system" fn swap_chain(this: *mut Device, index: u32, out: *mut *mut Chain) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if index != 0 {
            return INVALID;
        }
        add(this);
        out.write(&raw mut (*this).chain);
    }
    OK
}
unsafe extern "system" fn chain_count(_: *mut Device) -> u32 {
    1
}

/// Reset drops every device binding first, as SDL and other callers rely
/// on, then fails while application-held default-pool resources remain.
unsafe extern "system" fn reset(this: *mut Device, params: *mut PresentParameters) -> i32 {
    if params.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        unbind_all(this);
        (*this).in_scene = false;
        if (*this).defaults != 0 || (*this).image.locked {
            return INVALID;
        }
        let mut p = params.read_unaligned();
        if let Err(e) = settle(&mut p, (*this).focus) {
            return e;
        }
        let image = match Image::new(
            p.back_buffer_width,
            p.back_buffer_height,
            p.back_buffer_format,
        ) {
            Ok(image) => image,
            Err(e) => return e,
        };
        let d = &mut *this;
        d.image = image;
        d.params = p;
        defaults(&mut d.state, p.back_buffer_width, p.back_buffer_height);
        params.write_unaligned(p);
    }
    OK
}

unsafe extern "system" fn present(
    this: *mut Device,
    source: *const Rect,
    dest: *const Rect,
    window: Handle,
    _dirty: *const c_void,
) -> i32 {
    unsafe { present_to(this, source, dest, window) }
}

/// Presents the back buffer to the client area, stretching when the sizes
/// differ as windowed Direct3D 9 does. Source and destination rectangles
/// are valid only for D3DSWAPEFFECT_COPY and are not supported here.
unsafe fn present_to(
    this: *mut Device,
    source: *const Rect,
    dest: *const Rect,
    window: Handle,
) -> i32 {
    unsafe {
        let _guard = lock(this);
        let d = &mut *this;
        if !source.is_null() || !dest.is_null() || d.image.locked {
            return INVALID;
        }
        let window = if window != 0 {
            window
        } else {
            d.params.device_window as Handle
        };
        if d.params.presentation_interval != IMMEDIATE {
            pace(d);
        }
        show(d, window)
    }
}

/// D3DPRESENT_INTERVAL_ONE and DEFAULT wait for the next display period.
/// DeadOS exposes no vertical blank, so presentation paces to 60 Hz.
unsafe fn pace(d: &mut Device) {
    let (mut frequency, mut now) = (0i64, 0i64);
    unsafe {
        crate::QueryPerformanceFrequency(&mut frequency);
        crate::QueryPerformanceCounter(&mut now);
    }
    if frequency <= 0 {
        return;
    }
    let period = frequency / 60;
    let due = d.last_present + period;
    if d.last_present != 0 && now < due {
        let wait = ((due - now) * 1000 / frequency) as u32;
        if wait > 0 {
            unsafe { crate::Sleep(wait) };
        }
        unsafe { crate::QueryPerformanceCounter(&mut now) };
    }
    d.last_present = now;
}

unsafe fn show(d: &mut Device, window: Handle) -> i32 {
    let mut client = Rect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { crate::GetClientRect(window, &mut client) } == 0 {
        return INVALID;
    }
    let width = (client.right - client.left).clamp(0, 8192) as usize;
    let height = (client.bottom - client.top).clamp(0, 8192) as usize;
    if width == 0 || height == 0 {
        return OK; // Minimized or empty: nothing is visible.
    }
    let (w, h) = (d.image.width as usize, d.image.height as usize);
    // X8 stores keep alpha opaque; other back buffers need a forced copy.
    let opaque = d.image.format == FMT_X8R8G8B8 && d.params.flags & LOCKABLE_BACKBUFFER == 0;
    let pixels: &[u32] = if width == w && height == h && opaque {
        &d.image.pixels
    } else {
        let count = width * height;
        if d.present.len() != count {
            d.present.clear();
            if d.present.try_reserve_exact(count).is_err() {
                return MEMORY;
            }
            d.present.resize(count, 0);
        }
        for y in 0..height {
            let row = &d.image.pixels[(y * h / height) * w..][..w];
            for (x, out) in d.present[y * width..][..width].iter_mut().enumerate() {
                *out = row[x * w / width] | 0xff00_0000;
            }
        }
        &d.present
    };
    let dc = unsafe { crate::GetDC(window) };
    if dc == 0 {
        return INVALID;
    }
    let rows = (BLIT_BYTES / (width * 4)).max(1);
    let mut result = OK;
    let mut y = 0;
    while y < height {
        let n = rows.min(height - y);
        if unsafe {
            crate::dib(
                dc,
                0,
                y as i32,
                width,
                n,
                &pixels[y * width..(y + n) * width],
            )
        } == 0
        {
            result = INVALID;
            break;
        }
        y += n;
    }
    unsafe { crate::ReleaseDC(window, dc) };
    result
}

unsafe extern "system" fn back_buffer(
    this: *mut Device,
    chain: u32,
    index: u32,
    kind: u32,
    out: *mut *mut Level,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        // D3DBACKBUFFER_TYPE_MONO only.
        if chain != 0 || index != 0 || kind != 0 {
            return INVALID;
        }
        add(this);
        out.write(&raw mut (*this).back);
    }
    OK
}
// Only full-screen devices with lockable back buffers support dialogs.
unsafe extern "system" fn dialog_mode(_: *mut Device, enable: i32) -> i32 {
    if enable != 0 { INVALID } else { OK }
}
// Gamma ramps affect only exclusive full-screen swap chains.
unsafe extern "system" fn set_gamma(_: *mut Device, _: u32, _: u32, _: *const GammaRamp) {}
unsafe extern "system" fn get_gamma(_: *mut Device, _: u32, out: *mut GammaRamp) {
    if out.is_null() {
        return;
    }
    let identity: [u16; 256] = core::array::from_fn(|i| (i * 257) as u16);
    let ramp = GammaRamp {
        red: identity,
        green: identity,
        blue: identity,
    };
    unsafe { out.write_unaligned(ramp) };
}

unsafe extern "system" fn set_target(this: *mut Device, index: u32, surface: *mut Level) -> i32 {
    unsafe {
        if index != 0 || surface.is_null() || Level::usage(surface) & USAGE_RENDERTARGET == 0 {
            return INVALID;
        }
        let _guard = lock(this);
        let old = core::mem::replace(&mut (*this).target, surface);
        resource::bind(Level::resource(surface));
        resource::unbind(Level::resource(old));
        let image = &*Level::image(surface);
        // Setting a render target resets the viewport and scissor rect.
        full(&mut (*this).state, image.width, image.height);
    }
    OK
}
unsafe extern "system" fn get_target(this: *mut Device, index: u32, out: *mut *mut Level) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if index != 0 {
            return INVALID;
        }
        let _guard = lock(this);
        let target = (*this).target;
        resource::surface_add(target);
        out.write(target);
    }
    OK
}
unsafe extern "system" fn set_depth(_: *mut Device, surface: *mut Level) -> i32 {
    if surface.is_null() { OK } else { INVALID }
}
unsafe extern "system" fn get_depth(_: *mut Device, out: *mut *mut Level) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    NOT_FOUND
}
unsafe extern "system" fn begin_scene(this: *mut Device) -> i32 {
    let _guard = unsafe { lock(this) };
    let d = unsafe { &mut *this };
    if d.in_scene {
        return INVALID;
    }
    d.in_scene = true;
    OK
}
unsafe extern "system" fn end_scene(this: *mut Device) -> i32 {
    let _guard = unsafe { lock(this) };
    let d = unsafe { &mut *this };
    if !d.in_scene {
        return INVALID;
    }
    d.in_scene = false;
    OK
}
unsafe extern "system" fn clear(
    this: *mut Device,
    count: u32,
    rects: *const Rect,
    flags: u32,
    color: u32,
    _z: f32,
    _stencil: u32,
) -> i32 {
    unsafe {
        let _guard = lock(this);
        raster::clear(this, count, rects, flags, color)
    }
}

fn transform_slot(kind: u32) -> Option<usize> {
    matches!(kind, 2 | 3 | 16..=23 | 256..=511).then_some(kind as usize)
}
unsafe extern "system" fn set_transform(
    this: *mut Device,
    kind: u32,
    matrix: *const Matrix,
) -> i32 {
    let Some(slot) = transform_slot(kind) else {
        return INVALID;
    };
    if matrix.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        (&mut (*this).state.transforms)[slot] = matrix.read_unaligned();
    }
    OK
}
unsafe extern "system" fn get_transform(this: *mut Device, kind: u32, out: *mut Matrix) -> i32 {
    let Some(slot) = transform_slot(kind) else {
        return INVALID;
    };
    unsafe {
        let _guard = lock(this);
        write(out, (&(*this).state.transforms)[slot])
    }
}
/// The documented order: the new matrix is pMatrix Ã— current.
unsafe extern "system" fn multiply_transform(
    this: *mut Device,
    kind: u32,
    matrix: *const Matrix,
) -> i32 {
    let Some(slot) = transform_slot(kind) else {
        return INVALID;
    };
    if matrix.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        let current = (&(*this).state.transforms)[slot];
        (&mut (*this).state.transforms)[slot] =
            raster::multiply(&matrix.read_unaligned(), &current);
    }
    OK
}
unsafe extern "system" fn set_viewport(this: *mut Device, viewport: *const Viewport) -> i32 {
    if viewport.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        let v = viewport.read_unaligned();
        let image = &*Level::image((*this).target);
        let fits = u64::from(v.x) + u64::from(v.width) <= u64::from(image.width)
            && u64::from(v.y) + u64::from(v.height) <= u64::from(image.height);
        if !fits || !(0.0..=1.0).contains(&v.min_z) || !(0.0..=1.0).contains(&v.max_z) {
            return INVALID;
        }
        (*this).state.viewport = v;
    }
    OK
}
unsafe extern "system" fn get_viewport(this: *mut Device, out: *mut Viewport) -> i32 {
    unsafe {
        let _guard = lock(this);
        write(out, (*this).state.viewport)
    }
}
unsafe extern "system" fn set_material(this: *mut Device, material: *const Material) -> i32 {
    if material.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        (*this).state.material = material.read_unaligned();
    }
    OK
}
unsafe extern "system" fn get_material(this: *mut Device, out: *mut Material) -> i32 {
    unsafe {
        let _guard = lock(this);
        write(out, (*this).state.material)
    }
}
unsafe extern "system" fn set_render_state(this: *mut Device, kind: u32, value: u32) -> i32 {
    if !(1..=209).contains(&kind) {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        (*this).state.render[kind as usize] = value;
    }
    OK
}
unsafe extern "system" fn get_render_state(this: *mut Device, kind: u32, out: *mut u32) -> i32 {
    if !(1..=209).contains(&kind) {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        write(out, (*this).state.render[kind as usize])
    }
}
unsafe extern "system" fn get_texture(
    this: *mut Device,
    stage: u32,
    out: *mut *mut Resource,
) -> i32 {
    if out.is_null() || stage >= 16 {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        let texture = (*this).textures[stage as usize];
        if !texture.is_null() {
            resource::add(texture);
        }
        out.write(texture);
    }
    OK
}
unsafe extern "system" fn set_texture(
    this: *mut Device,
    stage: u32,
    texture: *mut Resource,
) -> i32 {
    if stage >= 16 {
        return INVALID;
    }
    unsafe {
        if !texture.is_null()
            && ((*texture).kind != RTYPE_TEXTURE
                || !matches!((*texture).pool, POOL_DEFAULT | POOL_MANAGED))
        {
            return INVALID;
        }
        let _guard = lock(this);
        let old = core::mem::replace(&mut (*this).textures[stage as usize], texture);
        resource::bind(texture);
        resource::unbind(old);
    }
    OK
}
unsafe extern "system" fn get_stage_state(
    this: *mut Device,
    stage: u32,
    kind: u32,
    out: *mut u32,
) -> i32 {
    if stage >= 8 || !(1..=32).contains(&kind) {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        write(out, (*this).state.stage[stage as usize][kind as usize])
    }
}
unsafe extern "system" fn set_stage_state(
    this: *mut Device,
    stage: u32,
    kind: u32,
    value: u32,
) -> i32 {
    if stage >= 8 || !(1..=32).contains(&kind) {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        (*this).state.stage[stage as usize][kind as usize] = value;
    }
    OK
}
unsafe extern "system" fn get_sampler_state(
    this: *mut Device,
    sampler: u32,
    kind: u32,
    out: *mut u32,
) -> i32 {
    if sampler >= 16 || !(1..=13).contains(&kind) {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        write(out, (*this).state.sampler[sampler as usize][kind as usize])
    }
}
unsafe extern "system" fn set_sampler_state(
    this: *mut Device,
    sampler: u32,
    kind: u32,
    value: u32,
) -> i32 {
    if sampler >= 16 || !(1..=13).contains(&kind) {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        (*this).state.sampler[sampler as usize][kind as usize] = value;
    }
    OK
}
unsafe extern "system" fn validate_device(this: *mut Device, passes: *mut u32) -> i32 {
    unsafe {
        let _guard = lock(this);
        if let Err(e) = raster::pixel_state(&*this) {
            return e;
        }
        write(passes, 1)
    }
}
unsafe extern "system" fn set_scissor(this: *mut Device, rect: *const Rect) -> i32 {
    if rect.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        (*this).state.scissor = rect.read_unaligned();
    }
    OK
}
unsafe extern "system" fn get_scissor(this: *mut Device, out: *mut Rect) -> i32 {
    unsafe {
        let _guard = lock(this);
        write(out, (*this).state.scissor)
    }
}
/// Only mixed-mode devices switch; other devices accept their own mode.
unsafe extern "system" fn set_software(this: *mut Device, software: i32) -> i32 {
    unsafe {
        let _guard = lock(this);
        let d = &mut *this;
        if d.behavior & 0x80 != 0 {
            d.software = software != 0;
            OK
        } else if d.software == (software != 0) {
            OK
        } else {
            INVALID
        }
    }
}
unsafe extern "system" fn get_software(this: *mut Device) -> i32 {
    i32::from(unsafe { (*this).software })
}
unsafe extern "system" fn set_patch_mode(_: *mut Device, segments: f32) -> i32 {
    if segments == 0.0 { OK } else { INVALID }
}
unsafe extern "system" fn get_patch_mode(_: *mut Device) -> f32 {
    0.0
}
unsafe extern "system" fn draw_primitive(
    this: *mut Device,
    kind: u32,
    start: u32,
    count: u32,
) -> i32 {
    unsafe {
        let _guard = lock(this);
        let stream = (*this).stream;
        let stride = (*this).stream_stride as usize;
        if stream.is_null() || stride == 0 {
            return INVALID;
        }
        let bytes = &(*stream).bytes;
        let offset = (*this).stream_offset as usize + start as usize * stride;
        if offset > bytes.len() {
            return INVALID;
        }
        let available = (bytes.len() - offset) / stride;
        let source = raster::Source {
            data: bytes.as_ptr().add(offset),
            stride,
            vertices: available,
            indices: ptr::null(),
            wide: false,
        };
        raster::draw(this, kind, count, &source)
    }
}
unsafe extern "system" fn draw_primitive_up(
    this: *mut Device,
    kind: u32,
    count: u32,
    data: *const u8,
    stride: u32,
) -> i32 {
    unsafe {
        let _guard = lock(this);
        if data.is_null() || stride == 0 {
            return INVALID;
        }
        // The caller supplies exactly the vertices that the count needs.
        let Some(needed) = raster::vertex_count(kind, count) else {
            return INVALID;
        };
        let source = raster::Source {
            data,
            stride: stride as usize,
            vertices: needed,
            indices: ptr::null(),
            wide: false,
        };
        let result = raster::draw(this, kind, count, &source);
        // Documented: user-pointer draws leave stream 0 unbound.
        let stream = core::mem::replace(&mut (*this).stream, ptr::null_mut());
        (*this).stream_offset = 0;
        (*this).stream_stride = 0;
        resource::unbind(stream);
        result
    }
}
unsafe extern "system" fn draw_indexed_up(
    this: *mut Device,
    kind: u32,
    min_index: u32,
    vertices: u32,
    count: u32,
    indices: *const u8,
    format: u32,
    data: *const u8,
    stride: u32,
) -> i32 {
    unsafe {
        let _guard = lock(this);
        // D3DFMT_INDEX16 or D3DFMT_INDEX32.
        if data.is_null() || indices.is_null() || stride == 0 || !matches!(format, 101 | 102) {
            return INVALID;
        }
        let source = raster::Source {
            data,
            stride: stride as usize,
            vertices: min_index as usize + vertices as usize,
            indices,
            wide: format == 102,
        };
        let result = raster::draw(this, kind, count, &source);
        let stream = core::mem::replace(&mut (*this).stream, ptr::null_mut());
        (*this).stream_offset = 0;
        (*this).stream_stride = 0;
        resource::unbind(stream);
        result
    }
}
unsafe extern "system" fn set_declaration(_: *mut Device, declaration: usize) -> i32 {
    if declaration == 0 { OK } else { INVALID }
}
unsafe extern "system" fn set_fvf(this: *mut Device, fvf: u32) -> i32 {
    unsafe {
        let _guard = lock(this);
        (*this).state.fvf = fvf;
    }
    OK
}
unsafe extern "system" fn get_fvf(this: *mut Device, out: *mut u32) -> i32 {
    unsafe {
        let _guard = lock(this);
        write(out, (*this).state.fvf)
    }
}
// No programmable stages exist; only the fixed-function null object.
unsafe extern "system" fn set_null(_: *mut Device, object: usize) -> i32 {
    if object == 0 { OK } else { INVALID }
}
unsafe extern "system" fn get_null(_: *mut Device, out: *mut usize) -> i32 {
    unsafe { write(out, 0) }
}
unsafe extern "system" fn set_stream(
    this: *mut Device,
    stream: u32,
    buffer: *mut Resource,
    offset: u32,
    stride: u32,
) -> i32 {
    unsafe {
        if stream != 0
            || offset % 4 != 0
            || (!buffer.is_null() && (*buffer).kind != RTYPE_VERTEXBUFFER)
        {
            return INVALID;
        }
        let _guard = lock(this);
        let old = core::mem::replace(&mut (*this).stream, buffer);
        (*this).stream_offset = offset;
        (*this).stream_stride = stride;
        resource::bind(buffer);
        resource::unbind(old);
    }
    OK
}
unsafe extern "system" fn get_stream(
    this: *mut Device,
    stream: u32,
    buffer: *mut *mut Resource,
    offset: *mut u32,
    stride: *mut u32,
) -> i32 {
    if stream != 0 || buffer.is_null() || offset.is_null() || stride.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        let current = (*this).stream;
        if !current.is_null() {
            resource::add(current);
        }
        buffer.write(current);
        offset.write((*this).stream_offset);
        stride.write((*this).stream_stride);
    }
    OK
}
unsafe extern "system" fn set_frequency(_: *mut Device, stream: u32, setting: u32) -> i32 {
    if stream == 0 && setting == 1 {
        OK
    } else {
        INVALID
    }
}
unsafe extern "system" fn get_frequency(_: *mut Device, stream: u32, out: *mut u32) -> i32 {
    if stream != 0 {
        return INVALID;
    }
    unsafe { write(out, 1) }
}
unsafe extern "system" fn create_query(_: *mut Device, _: u32, out: *mut usize) -> i32 {
    if !out.is_null() {
        unsafe { out.write(0) };
    }
    NOT_AVAILABLE
}

static DEVICE_METHODS: [Method; 119] = [
    Method(query as _),
    Method(add as _),
    Method(release as _),
    Method(cooperative as _),
    Method(texture_memory as _),
    Method(evict as _),
    Method(direct3d as _),
    Method(device_caps as _),
    Method(device_mode as _),
    Method(creation as _),
    Method(no4 as _), // SetCursorProperties
    Method(cursor_position as _),
    Method(show_cursor as _),
    Method(no3 as _), // CreateAdditionalSwapChain
    Method(swap_chain as _),
    Method(chain_count as _),
    Method(reset as _),
    Method(present as _),
    Method(back_buffer as _),
    Method(no3 as _), // GetRasterStatus: no D3DCAPS_READ_SCANLINE
    Method(dialog_mode as _),
    Method(set_gamma as _),
    Method(get_gamma as _),
    Method(resource::create_texture as _),
    Method(no10 as _), // CreateVolumeTexture
    Method(no8 as _),  // CreateCubeTexture
    Method(resource::create_vertex_buffer as _),
    Method(no7 as _), // CreateIndexBuffer
    Method(resource::create_render_target as _),
    Method(no9 as _), // CreateDepthStencilSurface
    Method(resource::update_surface as _),
    Method(resource::update_texture as _),
    Method(resource::render_target_data as _),
    Method(no3 as _), // GetFrontBufferData
    Method(resource::stretch_rect as _),
    Method(resource::color_fill as _),
    Method(resource::create_offscreen as _),
    Method(set_target as _),
    Method(get_target as _),
    Method(set_depth as _),
    Method(get_depth as _),
    Method(begin_scene as _),
    Method(end_scene as _),
    Method(clear as _),
    Method(set_transform as _),
    Method(get_transform as _),
    Method(multiply_transform as _),
    Method(set_viewport as _),
    Method(get_viewport as _),
    Method(set_material as _),
    Method(get_material as _),
    Method(no3 as _), // SetLight
    Method(no3 as _), // GetLight
    Method(no3 as _), // LightEnable
    Method(no3 as _), // GetLightEnable
    Method(no3 as _), // SetClipPlane: MaxUserClipPlanes is zero
    Method(no3 as _), // GetClipPlane
    Method(set_render_state as _),
    Method(get_render_state as _),
    Method(no3 as _), // CreateStateBlock
    Method(no1 as _), // BeginStateBlock
    Method(no2 as _), // EndStateBlock
    Method(no2 as _), // SetClipStatus
    Method(no2 as _), // GetClipStatus
    Method(get_texture as _),
    Method(set_texture as _),
    Method(get_stage_state as _),
    Method(set_stage_state as _),
    Method(get_sampler_state as _),
    Method(set_sampler_state as _),
    Method(validate_device as _),
    Method(no3 as _), // SetPaletteEntries
    Method(no3 as _), // GetPaletteEntries
    Method(no2 as _), // SetCurrentTexturePalette
    Method(no2 as _), // GetCurrentTexturePalette
    Method(set_scissor as _),
    Method(get_scissor as _),
    Method(set_software as _),
    Method(get_software as _),
    Method(set_patch_mode as _),
    Method(get_patch_mode as _),
    Method(draw_primitive as _),
    Method(no7 as _), // DrawIndexedPrimitive: no index buffers
    Method(draw_primitive_up as _),
    Method(draw_indexed_up as _),
    Method(no7 as _), // ProcessVertices
    Method(no3 as _), // CreateVertexDeclaration
    Method(set_declaration as _),
    Method(no2 as _), // GetVertexDeclaration
    Method(set_fvf as _),
    Method(get_fvf as _),
    Method(no3 as _), // CreateVertexShader
    Method(set_null as _),
    Method(get_null as _),
    Method(no4 as _), // SetVertexShaderConstantF
    Method(no4 as _), // GetVertexShaderConstantF
    Method(no4 as _), // SetVertexShaderConstantI
    Method(no4 as _), // GetVertexShaderConstantI
    Method(no4 as _), // SetVertexShaderConstantB
    Method(no4 as _), // GetVertexShaderConstantB
    Method(set_stream as _),
    Method(get_stream as _),
    Method(set_frequency as _),
    Method(get_frequency as _),
    Method(set_null as _), // SetIndices
    Method(get_null as _), // GetIndices
    Method(no3 as _),      // CreatePixelShader
    Method(set_null as _), // SetPixelShader
    Method(get_null as _), // GetPixelShader
    Method(no4 as _),      // SetPixelShaderConstantF
    Method(no4 as _),      // GetPixelShaderConstantF
    Method(no4 as _),      // SetPixelShaderConstantI
    Method(no4 as _),      // GetPixelShaderConstantI
    Method(no4 as _),      // SetPixelShaderConstantB
    Method(no4 as _),      // GetPixelShaderConstantB
    Method(no4 as _),      // DrawRectPatch
    Method(no4 as _),      // DrawTriPatch
    Method(no2 as _),      // DeletePatch
    Method(create_query as _),
];

unsafe fn chain_device(this: *mut Chain) -> *mut Device {
    unsafe { (*this).device }
}
unsafe extern "system" fn chain_interface(
    this: *mut Chain,
    id: *const Guid,
    out: *mut usize,
) -> i32 {
    if out.is_null() {
        return POINTER;
    }
    unsafe {
        out.write(0);
        if id.is_null() || !matches!(id.read_unaligned(), UNKNOWN | SWAP_CHAIN) {
            return NO_INTERFACE;
        }
        add(chain_device(this));
        out.write(this as usize);
    }
    OK
}
unsafe extern "system" fn chain_add(this: *mut Chain) -> u32 {
    unsafe { add(chain_device(this)) }
}
unsafe extern "system" fn chain_release(this: *mut Chain) -> u32 {
    unsafe { release(chain_device(this)) }
}
unsafe extern "system" fn chain_present(
    this: *mut Chain,
    source: *const Rect,
    dest: *const Rect,
    window: Handle,
    _dirty: *const c_void,
    _flags: u32,
) -> i32 {
    unsafe { present_to(chain_device(this), source, dest, window) }
}
unsafe extern "system" fn chain_back_buffer(
    this: *mut Chain,
    index: u32,
    kind: u32,
    out: *mut *mut Level,
) -> i32 {
    unsafe { back_buffer(chain_device(this), 0, index, kind, out) }
}
unsafe extern "system" fn chain_mode(_: *mut Chain, out: *mut DisplayMode) -> i32 {
    unsafe { write(out, display_mode()) }
}
unsafe extern "system" fn chain_get_device(this: *mut Chain, out: *mut *mut Device) -> i32 {
    unsafe { share(chain_device(this), out) }
}
unsafe extern "system" fn chain_parameters(this: *mut Chain, out: *mut PresentParameters) -> i32 {
    unsafe {
        let device = chain_device(this);
        let _guard = lock(device);
        write(out, (*device).params)
    }
}

static CHAIN_METHODS: [Method; 10] = [
    Method(chain_interface as _),
    Method(chain_add as _),
    Method(chain_release as _),
    Method(chain_present as _),
    Method(no2 as _), // GetFrontBufferData
    Method(chain_back_buffer as _),
    Method(no2 as _), // GetRasterStatus
    Method(chain_mode as _),
    Method(chain_get_device as _),
    Method(chain_parameters as _),
];
