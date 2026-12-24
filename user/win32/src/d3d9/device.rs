//! IDirect3DDevice8/9 and its implicit swap chain. A device owns one
//! back buffer and presents it to its window through GDI. Exclusive
//! full-screen mode and additional swap chains are
//! unsupported.
#[cfg(target_arch = "x86")]
pub(crate) mod v7;
#[cfg(target_arch = "x86")]
mod v8;
use super::raster::{self, Vertex};
use super::resource::{self, Level, Resource};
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

/// Source binding. Several streams may retain the same buffer.
#[derive(Clone, Copy, Default)]
struct Stream {
    buffer: *mut Resource,
    offset: u32,
    stride: u32,
}

impl Stream {
    unsafe fn clear(device: *mut Device, slot: usize) {
        let old = unsafe { core::mem::take(&mut (*device).streams[slot]) };
        unsafe {
            resource::unbind(old.buffer);
        }
    }
}

pub(super) struct State {
    frequencies: [u32; STREAMS],
    pub(super) render: [u32; 256],
    pub(super) stage: [[u32; 33]; 8],
    pub(super) sampler: [[u32; 14]; 16],
    /// Indexed by D3DTRANSFORMSTATETYPE: VIEW, PROJECTION, TEXTURE0-7 and
    /// WORLDMATRIX(0-255).
    pub(super) transforms: Vec<Matrix>,
    pub(super) viewport: Viewport,
    pub(super) scissor: Rect,
    pub(super) material: Material,
    pub(super) lights: lighting::Lights,
    pub(super) constants: shader::PixelConstants,
    pub(super) vertex_constants: shader::VertexConstants,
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
    pub(super) api: Api,
    report_version: u32,
    pub(super) latency: u32,
    pub(super) back: *mut Level,
    pub(super) params: PresentParameters,
    focus: Handle,
    behavior: u32,
    pub(super) state: State,
    pub(super) textures: [*mut Resource; 16],
    streams: [Stream; STREAMS],
    indices: *mut Resource,
    #[cfg(target_arch = "x86")]
    base_index: u32,
    pub(super) shader: *mut shader::Shader<false>,
    pub(super) vertex_shader: *mut shader::Shader<true>,
    pub(super) declaration: *mut declaration::Declaration,
    pub(super) target: *mut Level,
    pub(super) depth: *mut Level,
    in_scene: bool,
    pub(super) software: bool,
    pub(super) memory: usize,
    pub(super) managed_memory: usize,
    /// Default-pool resources with external references and live queries.
    pub(super) defaults: u32,
    pub(super) samples: u32,
    pub(super) queries_lost: bool,
    last_present: i64,
    pub(super) scratch: Vec<Vertex>,
    pub(super) coverage: deados_softgl::CoverageSource,
    present: Vec<u32>,
    /// Device frames for the back buffer and its bound depth.
    pub(super) frames: super::raster::frames::Mirror,
}

fn float(value: f32) -> u32 {
    value.to_bits()
}

/// Documented initial values of every state the pipeline reads, and of
/// the commonly queried ones it ignores.
fn defaults(state: &mut State, width: u32, height: u32) {
    state.frequencies.fill(1);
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
    state.material = Material::default();
    state.lights = lighting::Lights::default();
    state.vertex_constants = shader::VertexConstants::default();
    state.constants = shader::PixelConstants::default();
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
    if p.enable_auto_depth_stencil != 0 && !depth_format(p.auto_depth_stencil_format) {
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
        let api = (*d3d).api;
        let ex = api == Api::Ex;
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
            table: match api {
                #[cfg(target_arch = "x86")]
                Api::Eight => v8::METHODS.as_ptr(),
                Api::Ex => DEVICE_EX_METHODS.base.as_ptr(),
                Api::Nine => DEVICE_METHODS.as_ptr(),
            },
            refs: AtomicU32::new(1),
            lock: AtomicBool::new(false),
            d3d,
            chain: Chain {
                table: if ex {
                    CHAIN_EX_METHODS.base.as_ptr()
                } else {
                    CHAIN_METHODS.as_ptr()
                },
                device: this,
            },
            api,
            report_version: if api.is_eight() { 8 } else { 9 },
            latency: 3,
            back: ptr::null_mut(),
            params: p,
            focus,
            behavior,
            state: State {
                frequencies: [1; STREAMS],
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
                material: Material::default(),
                lights: Default::default(),
                constants: shader::PixelConstants::default(),
                vertex_constants: shader::VertexConstants::default(),
            },
            textures: [ptr::null_mut(); 16],
            streams: [Stream::default(); STREAMS],
            indices: ptr::null_mut(),
            #[cfg(target_arch = "x86")]
            base_index: 0,
            declaration: ptr::null_mut(),
            shader: ptr::null_mut(),
            vertex_shader: ptr::null_mut(),
            target: ptr::null_mut(),
            depth: ptr::null_mut(),
            in_scene: false,
            software: processing == 0x20,
            memory: 0,
            managed_memory: 0,
            defaults: 0,
            samples: 0,
            queries_lost: false,
            last_present: 0,
            scratch: Vec::new(),
            coverage: crate::graphics_api::coverage::provider::<
                { crate::graphics_api::coverage::D3D9 },
            >(),
            present: Vec::new(),
            frames: Default::default(),
        });
        add_d3d(d3d);
        let (back, depth) = match resource::implicit(this, &p, false) {
            Ok(pair) => pair,
            Err(e) => {
                destroy(this);
                return e;
            }
        };
        attach(this, back, depth);
        let d = &mut *this;
        defaults(&mut d.state, p.back_buffer_width, p.back_buffer_height);
        d.state.render[7] = u32::from(!depth.is_null());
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
        if (*this).frames.used() {
            super::raster::frames::report((*this).report_version, &(*this).frames);
        }
        detach(this);
        unbind_all(this);
        let d3d = (*this).d3d;
        ptr::drop_in_place(this);
        dealloc(this.cast(), Layout::new::<Device>());
        d3d_release(d3d);
    }
}
unsafe fn unbind_all(this: *mut Device) {
    unsafe {
        shader::Shader::replace(this, &mut (*this).vertex_shader, ptr::null_mut());
        shader::Shader::replace(this, &mut (*this).shader, ptr::null_mut());
        declaration::Declaration::replace(this, &mut (*this).declaration, ptr::null_mut());
        let textures = core::mem::replace(&mut (*this).textures, [ptr::null_mut(); 16]);
        for texture in textures {
            resource::unbind(texture);
        }
        for i in 0..STREAMS {
            Stream::clear(this, i);
        }
        resource::unbind(core::mem::replace(&mut (*this).indices, ptr::null_mut()));
        #[cfg(target_arch = "x86")]
        {
            (*this).base_index = 0;
        }
    }
}

/// The swap chain and render target each own a binding. Changing render
/// targets leaves the swap chain's back buffer available to Present.
unsafe fn attach(this: *mut Device, back: *mut Level, depth: *mut Level) {
    unsafe {
        resource::bind(Level::resource(back));
        (*this).back = back;
        (*this).target = back;
        (*this).depth = depth;
    }
}

unsafe fn detach(this: *mut Device) {
    unsafe {
        for slot in [
            &raw mut (*this).target,
            &raw mut (*this).depth,
            &raw mut (*this).back,
        ] {
            let level = slot.replace(ptr::null_mut());
            if !level.is_null() {
                resource::unbind(Level::resource(level));
            }
        }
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
        if id.is_null() {
            return NO_INTERFACE;
        }
        let iid = id.read_unaligned();
        if !(*this).api.accepts(iid, false) {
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

unsafe extern "system" fn reset_ex(
    this: *mut Device,
    params: *mut PresentParameters,
    fullscreen: *const DisplayModeEx,
) -> i32 {
    if !fullscreen.is_null() {
        return INVALID;
    }
    unsafe { reset(this, params) }
}

/// The factory determines reset semantics even through IDirect3DDevice9.
/// Both replacements must be ready before retiring the old bindings.
unsafe extern "system" fn reset(this: *mut Device, params: *mut PresentParameters) -> i32 {
    if params.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        let ex = (*this).api == Api::Ex;
        if (!ex && (*this).defaults != 0) || (*Level::image((*this).back)).locked {
            (*this).queries_lost = !ex;
            return if (*this).api.is_eight() {
                DEVICE_LOST
            } else {
                INVALID
            };
        }
        let mut p = params.read_unaligned();
        if let Err(e) = settle(&mut p, (*this).focus) {
            return e;
        }
        let (back, depth) = match resource::implicit(this, &p, ex) {
            Ok(pair) => pair,
            Err(e) => return e,
        };
        if !resource::preserve_plane((*this).back) || !resource::preserve_plane((*this).depth) {
            resource::unbind(Level::resource(back));
            if !depth.is_null() {
                resource::unbind(Level::resource(depth));
            }
            return DEVICE_LOST;
        }
        (*Level::image((*this).back)).surface = None;
        detach(this);
        if !ex {
            unbind_all(this);
        }
        attach(this, back, depth);
        let d = &mut *this;
        d.in_scene = false;
        d.queries_lost = false;
        d.params = p;
        if ex {
            full(&mut d.state, p.back_buffer_width, p.back_buffer_height);
        } else {
            d.samples = 0;
            defaults(&mut d.state, p.back_buffer_width, p.back_buffer_height);
            d.state.render[7] = u32::from(!depth.is_null());
        }
        params.write_unaligned(p);
    }
    OK
}

unsafe extern "system" fn present_ex(
    this: *mut Device,
    source: *const Rect,
    dest: *const Rect,
    window: Handle,
    dirty: *const c_void,
    flags: u32,
) -> i32 {
    if !dirty.is_null() || flags != 0 {
        return INVALID;
    }
    unsafe { present_to(this, source, dest, window) }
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
        if d.api.is_eight() && d.queries_lost {
            return DEVICE_LOST;
        }
        if !source.is_null() || !dest.is_null() || (*Level::image(d.back)).locked {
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
        if super::raster::frames::present(d, window as u32) {
            return OK;
        }
        let result = show(d, window);
        if result == OK && d.frames.used() {
            deados_softgl::frames::count(|s| s.presents += 1);
        }
        result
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
    let image = unsafe { &mut *Level::image(d.back) };
    if !image.sync() {
        return DEVICE_LOST;
    }
    let (w, h) = (image.width as usize, image.height as usize);
    // X8 stores keep alpha opaque; other back buffers need a forced copy.
    let opaque = image.format == FMT_X8R8G8B8 && d.params.flags & LOCKABLE_BACKBUFFER == 0;
    let pixels: &[u32] = if width == w && height == h && opaque {
        &image.pixels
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
            let row = &image.pixels[(y * h / height) * w..][..w];
            for (x, out) in d.present[y * width..][..width].iter_mut().enumerate() {
                *out = row[x * w / width] | 0xff00_0000;
            }
        }
        &d.present
    };
    unsafe { blit(window, width, height, pixels) }
}

/// Present a nonempty width-by-height XRGB image. The caller has
/// validated the window and provides all rows in top-down order.
pub(crate) unsafe fn blit(window: Handle, width: usize, height: usize, pixels: &[u32]) -> i32 {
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
        let _guard = lock(this);
        resource::surface_add((*this).back);
        out.write((*this).back);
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
        if index != 0
            || surface.is_null()
            || Level::device(surface) != this
            || Level::usage(surface) & USAGE_RENDERTARGET == 0
        {
            return INVALID;
        }
        let _guard = lock(this);
        if !preserve_depth(this, surface) {
            return DEVICE_LOST;
        }
        bind_target(this, surface);
    }
    OK
}

/// Device depth shares the outgoing color allocation. Preserve the
/// depth image before its color can be unbound or released.
unsafe fn preserve_depth(this: *mut Device, next: *mut Level) -> bool {
    unsafe {
        next == (*this).target || (*this).depth.is_null() || (*Level::image((*this).depth)).sync()
    }
}

/// The caller holds the lock and has validated the target.
unsafe fn bind_target(this: *mut Device, surface: *mut Level) {
    unsafe {
        let old = core::mem::replace(&mut (*this).target, surface);
        resource::bind(Level::resource(surface));
        resource::unbind(Level::resource(old));
        let image = &*Level::image(surface);
        // Setting a render target resets the viewport and scissor rect.
        full(&mut (*this).state, image.width, image.height);
    }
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
unsafe extern "system" fn set_depth(this: *mut Device, surface: *mut Level) -> i32 {
    unsafe {
        let _guard = lock(this);
        bind_depth(this, surface)
    }
}

/// Validate and synchronize the old plane before changing any bindings.
unsafe fn bind_depth(this: *mut Device, surface: *mut Level) -> i32 {
    unsafe {
        if !surface.is_null() {
            if Level::device(surface) != this || Level::usage(surface) != USAGE_DEPTHSTENCIL {
                return INVALID;
            }
        }
        // The unbound surface keeps its contents on the CPU.
        if !(*this).depth.is_null()
            && (*this).depth != surface
            && !(*Level::image((*this).depth)).sync()
        {
            return DEVICE_LOST;
        }
        if !surface.is_null() {
            // Bind first so a self-assignment cannot retire the resource.
            resource::bind(Level::resource(surface));
        }
        let old = core::mem::replace(&mut (*this).depth, surface);
        if !old.is_null() {
            resource::unbind(Level::resource(old));
        }
    }
    OK
}
unsafe extern "system" fn get_depth(this: *mut Device, out: *mut *mut Level) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        let depth = (*this).depth;
        out.write(depth);
        if depth.is_null() {
            return NOT_FOUND;
        }
        resource::surface_add(depth);
    }
    OK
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
    z: f32,
    stencil: u32,
) -> i32 {
    unsafe {
        let _guard = lock(this);
        raster::clear(this, count, rects, flags, color, z, stencil)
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
            && ((*texture).device != this
                || (*texture).kind != RTYPE_TEXTURE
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
unsafe extern "system" fn set_indices(this: *mut Device, indices: *mut Resource) -> i32 {
    unsafe { bind_indices(this, indices, 0) }
}

unsafe extern "system" fn bind_indices(
    this: *mut Device,
    indices: *mut Resource,
    _base: u32,
) -> i32 {
    unsafe {
        let _guard = lock(this);
        if !indices.is_null() && ((*indices).device != this || (*indices).kind != RTYPE_INDEXBUFFER)
        {
            return INVALID;
        }
        resource::bind(indices);
        resource::unbind(core::mem::replace(&mut (*this).indices, indices));
        #[cfg(target_arch = "x86")]
        {
            (*this).base_index = _base;
        }
    }
    OK
}

unsafe extern "system" fn get_indices(this: *mut Device, out: *mut *mut Resource) -> i32 {
    unsafe { read_indices(this, out, ptr::null_mut()) }
}

unsafe extern "system" fn read_indices(
    this: *mut Device,
    out: *mut *mut Resource,
    base: *mut u32,
) -> i32 {
    if out.is_null() || (unsafe { (*this).api.is_eight() } && base.is_null()) {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        #[cfg(target_arch = "x86")]
        if !base.is_null() {
            base.write_unaligned((*this).base_index);
        }
        let current = (*this).indices;
        if !current.is_null() {
            resource::add(current);
        }
        out.write(current);
    }
    OK
}

fn stream_offset(offset: u32, start: u32, stride: usize) -> Option<usize> {
    (start as usize)
        .checked_mul(stride)?
        .checked_add(offset as usize)
}

/// Check each stream referenced by the declaration under the device lock.
/// The final vertex needs its attributes, not the stride's trailing gap.
/// Zero stride broadcasts one record, regardless of the starting index.
unsafe fn bound_streams(
    device: *mut Device,
    first: u32,
    count: usize,
    instances: usize,
) -> Option<[raster::Input; STREAMS]> {
    unsafe {
        let d = &*device;
        let format = &d.declaration.as_ref()?.value.format;
        let mut inputs = [raster::Input::default(); STREAMS];
        for (i, &size) in format.sizes.iter().enumerate() {
            if size == 0 {
                continue;
            }
            let stream = d.streams[i];
            let buffer = stream.buffer.as_ref()?;
            let stride = stream.stride as usize;
            if buffer.locks != 0 || (stride != 0 && stride < size) {
                return None;
            }
            let setting = d.state.frequencies[i];
            let indexed = d.state.frequencies[0] != 1;
            if i != 0 && setting & 0x4000_0000 != 0 {
                return None;
            }
            let span = frequency::window(
                setting,
                indexed,
                first,
                count,
                instances,
                stream.offset,
                stride,
                size,
                buffer.bytes.len(),
            )?;
            inputs[i] = raster::Input {
                data: buffer.bytes.as_ptr().add(span.start),
                stride,
                divisor: span.divisor,
            };
        }
        Some(inputs)
    }
}

unsafe extern "system" fn draw_indexed(
    this: *mut Device,
    kind: u32,
    base: i32,
    minimum: u32,
    vertices: u32,
    start: u32,
    count: u32,
) -> i32 {
    let Some(needed) = raster::vertex_count(kind, count) else {
        return INVALID;
    };
    if kind == 1 {
        return INVALID;
    }
    // SAFETY: both resources belong to this locked device. Verify the
    // complete index range and vertex window before passing their addresses
    // to the synchronous rasterizer, which checks each individual index.
    unsafe {
        let _guard = lock(this);
        // D3D8 binds the unsigned base alongside the index buffer. D3D9
        // supplies a signed base per draw.
        let base = i64::from(base);
        #[cfg(target_arch = "x86")]
        let base = if (*this).api.is_eight() {
            i64::from((*this).base_index)
        } else {
            base
        };
        let Ok(first) = u32::try_from(base + i64::from(minimum)) else {
            return INVALID;
        };
        let Some(indices) = (*this).indices.as_ref() else {
            return INVALID;
        };
        let Some(instances) = frequency::instances(
            (*this).state.frequencies[0],
            !(*this).vertex_shader.is_null(),
            count,
        ) else {
            return INVALID;
        };
        let Some(streams) = bound_streams(this, first, vertices as usize, instances) else {
            return INVALID;
        };
        if indices.locks != 0 {
            return INVALID;
        }
        let wide = indices.buffer_format == FMT_INDEX32;
        let size = if wide { 4 } else { 2 };
        let available = indices.bytes.len() / size;
        if start as usize > available || needed > available - start as usize {
            return INVALID;
        }
        let source = raster::Source {
            instance: 0,
            streams,
            vertices: vertices as usize,
            minimum: minimum as usize,
            indices: indices.bytes.as_ptr().add(start as usize * size),
            wide,
        };
        raster::draw(this, kind, count, source, instances)
    }
}

unsafe extern "system" fn draw_primitive(
    this: *mut Device,
    kind: u32,
    start: u32,
    count: u32,
) -> i32 {
    unsafe {
        let _guard = lock(this);
        let Some(vertices) = raster::vertex_count(kind, count) else {
            return INVALID;
        };
        if (*this).state.frequencies[0] != 1 {
            return INVALID;
        }
        let Some(streams) = bound_streams(this, start, vertices, 1) else {
            return INVALID;
        };
        let source = raster::Source {
            instance: 0,
            streams,
            vertices,
            minimum: 0,
            indices: ptr::null(),
            wide: false,
        };
        raster::draw(this, kind, count, source, 1)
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
        if (*this).state.frequencies[0] != 1 || data.is_null() || stride == 0 {
            return INVALID;
        }
        // The caller supplies exactly the vertices that the count needs.
        let Some(needed) = raster::vertex_count(kind, count) else {
            return INVALID;
        };
        if needed
            .checked_mul(stride as usize)
            .is_none_or(|n| n > isize::MAX as usize)
        {
            return INVALID;
        }
        let source = raster::Source {
            instance: 0,
            streams: raster::Input::single(data, stride),
            vertices: needed,
            minimum: 0,
            indices: ptr::null(),
            wide: false,
        };
        let result = raster::draw(this, kind, count, source, 1);
        // Documented: user-pointer draws leave stream 0 unbound.
        Stream::clear(this, 0);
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
        if (*this).state.frequencies[0] != 1
            || data.is_null()
            || indices.is_null()
            || stride == 0
            || !matches!(format, FMT_INDEX16 | FMT_INDEX32)
        {
            return INVALID;
        }
        let Some(offset) = stream_offset(0, min_index, stride as usize) else {
            return INVALID;
        };
        if (vertices as usize)
            .checked_mul(stride as usize)
            .and_then(|n| n.checked_add(offset))
            .is_none_or(|n| n > isize::MAX as usize)
        {
            return INVALID;
        }
        let source = raster::Source {
            instance: 0,
            streams: raster::Input::single(data.wrapping_add(offset), stride),
            vertices: vertices as usize,
            minimum: min_index as usize,
            indices,
            wide: format == FMT_INDEX32,
        };
        let result = raster::draw(this, kind, count, source, 1);
        Stream::clear(this, 0);
        resource::unbind(core::mem::replace(&mut (*this).indices, ptr::null_mut()));
        #[cfg(target_arch = "x86")]
        {
            (*this).base_index = 0;
        }
        result
    }
}
unsafe extern "system" fn set_stream(
    this: *mut Device,
    stream: u32,
    buffer: *mut Resource,
    offset: u32,
    stride: u32,
) -> i32 {
    unsafe {
        if stream as usize >= STREAMS
            || offset % 4 != 0
            || stride > 255
            || (!buffer.is_null()
                && ((*buffer).device != this || (*buffer).kind != RTYPE_VERTEXBUFFER))
        {
            return INVALID;
        }
        let _guard = lock(this);
        let old = core::mem::replace(
            &mut (*this).streams[stream as usize],
            Stream {
                buffer,
                offset,
                stride,
            },
        );
        resource::bind(buffer);
        resource::unbind(old.buffer);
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
    if stream as usize >= STREAMS || buffer.is_null() || offset.is_null() || stride.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        let selected = (*this).streams[stream as usize];
        let current = selected.buffer;
        if !current.is_null() {
            resource::add(current);
        }
        buffer.write(current);
        offset.write(selected.offset);
        stride.write(selected.stride);
    }
    OK
}
unsafe extern "system" fn set_frequency(this: *mut Device, stream: u32, setting: u32) -> i32 {
    if stream as usize >= STREAMS || !frequency::valid(stream, setting) {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        (*this).state.frequencies[stream as usize] = setting;
    }
    OK
}
unsafe extern "system" fn get_frequency(this: *mut Device, stream: u32, out: *mut u32) -> i32 {
    if stream as usize >= STREAMS {
        return INVALID;
    }
    unsafe {
        let _guard = lock(this);
        write(out, (*this).state.frequencies[stream as usize])
    }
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
    Method(resource::create_buffer::<false> as _),
    Method(resource::create_buffer::<true> as _),
    Method(resource::create_render_target as _),
    Method(resource::create_depth as _),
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
    Method(lighting::set as _),
    Method(lighting::get as _),
    Method(lighting::enable as _),
    Method(lighting::enabled as _),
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
    Method(draw_indexed as _),
    Method(draw_primitive_up as _),
    Method(draw_indexed_up as _),
    Method(no7 as _), // ProcessVertices
    Method(declaration::create as _),
    Method(declaration::set as _),
    Method(declaration::get as _),
    Method(declaration::set_fvf as _),
    Method(declaration::get_fvf as _),
    Method(shader::create::<true> as _),
    Method(shader::set_vertex as _),
    Method(shader::get_vertex as _),
    Method(shader::constants::<true, true, { shader::FLOAT }> as _),
    Method(shader::constants::<true, false, { shader::FLOAT }> as _),
    Method(shader::constants::<true, true, { shader::INTEGER }> as _),
    Method(shader::constants::<true, false, { shader::INTEGER }> as _),
    Method(shader::constants::<true, true, { shader::BOOLEAN }> as _),
    Method(shader::constants::<true, false, { shader::BOOLEAN }> as _),
    Method(set_stream as _),
    Method(get_stream as _),
    Method(set_frequency as _),
    Method(get_frequency as _),
    Method(set_indices as _),
    Method(get_indices as _),
    Method(shader::create::<false> as _),
    Method(shader::set_pixel as _),
    Method(shader::get_pixel as _),
    Method(shader::constants::<false, true, { shader::FLOAT }> as _),
    Method(shader::constants::<false, false, { shader::FLOAT }> as _),
    Method(shader::constants::<false, true, { shader::INTEGER }> as _),
    Method(shader::constants::<false, false, { shader::INTEGER }> as _),
    Method(shader::constants::<false, true, { shader::BOOLEAN }> as _),
    Method(shader::constants::<false, false, { shader::BOOLEAN }> as _),
    Method(no4 as _), // DrawRectPatch
    Method(no4 as _), // DrawTriPatch
    Method(no2 as _), // DeletePatch
    Method(queries::create as _),
];

static DEVICE_EX_METHODS: Extended<119, 15> = Extended {
    base: DEVICE_METHODS,
    extra: [
        Method(no5 as _), // SetConvolutionMonoKernel
        Method(no9 as _), // ComposeRects
        Method(present_ex as _),
        Method(no2 as _), // GetGPUThreadPriority
        Method(no2 as _), // SetGPUThreadPriority
        Method(no2 as _), // WaitForVBlank
        Method(no3 as _), // CheckResourceResidency
        Method(ex::set_latency as _),
        Method(ex::get_latency as _),
        Method(ex::check_state as _),
        Method(ex::create_surface::<false> as _),
        Method(ex::create_offscreen as _),
        Method(ex::create_surface::<true> as _),
        Method(reset_ex as _),
        Method(ex::device_mode as _),
    ],
};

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
        if id.is_null() {
            return NO_INTERFACE;
        }
        let iid = id.read_unaligned();
        if !matches!(iid, UNKNOWN | SWAP_CHAIN)
            && !(iid == SWAP_CHAIN_EX && (*chain_device(this)).api == Api::Ex)
        {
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

unsafe extern "system" fn chain_mode_ex(
    _: *mut Chain,
    out: *mut DisplayModeEx,
    rotation: *mut u32,
) -> i32 {
    unsafe { ex::mode(out, rotation) }
}

static CHAIN_EX_METHODS: Extended<10, 3> = Extended {
    base: CHAIN_METHODS,
    extra: [
        Method(no2 as _), // GetLastPresentCount requires presentation statistics
        Method(no2 as _), // GetPresentStats
        Method(chain_mode_ex as _),
    ],
};
