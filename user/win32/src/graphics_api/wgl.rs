//! Double-buffered generic window formats. The drawable survives
//! ReleaseDC and context deletion, and is retired by window destruction.
use crate::{GetClientRect, GetCurrentThreadId, Handle, Rect, SetLastError, WindowFromDC};
use alloc::vec::Vec;
use deados_bindings::{PixelFormatDescriptor as Pfd, SrwLock};
use deados_softgl::{Context, Surface};

mod context;
mod pixel_format;

const FORMATS: i32 = 2;
const D24S8: i32 = 2;

struct Drawable {
    window: Handle,
    surface: Surface,
}
struct Rendering {
    id: Handle,
    // A group id outlives its first context. Exactly one member holds
    // the object tables while the other members keep their own bindings.
    group: Handle,
    owner: bool,
    thread: u32,
    dc: Handle,
    window: Handle,
    state: Context,
    initialized: bool,
}
#[derive(Clone, Copy)]
struct Pending {
    // An independent swap can outlive its context. The surface owns the
    // immutable mesh and all state needed to reconstruct color and depth.
    owner: Option<usize>,
    drawable: usize,
}
struct Store {
    next: Handle,
    draw: Vec<Drawable>,
    contexts: Vec<Rendering>,
    pending: Option<Pending>,
}
static mut STORE: Store = Store {
    next: 0x476c0001,
    draw: Vec::new(),
    contexts: Vec::new(),
    pending: None,
};
static mut LOCK: SrwLock = SrwLock { ptr: 0 };

fn with_store<T>(f: impl FnOnce(&mut Store, u32) -> T) -> T {
    // SAFETY: all access is exclusive. No callbacks or message dispatch
    // inside the guard. The synchronous bitmap upload consumes borrowed data.
    unsafe {
        crate::AcquireSRWLockExclusive(&raw mut LOCK);
        let value = f(&mut *(&raw mut STORE), GetCurrentThreadId());
        crate::ReleaseSRWLockExclusive(&raw mut LOCK);
        value
    }
}
impl Store {
    fn resolve(&mut self) {
        if let Some(p) = self.pending.take() {
            let surface = &mut self.draw[p.drawable].surface;
            match p.owner {
                Some(c) => surface.finish_list_batch(&mut self.contexts[c].state),
                None => surface.finish_independent_swap(),
            }
        }
    }

    // Flush unfinished or context-dependent work before releasing a
    // binding or moving context entries. A successful independent swap
    // has already been submitted and needs no readback until observed.
    fn unbind(&mut self) {
        if let Some(p) = &mut self.pending {
            if self.draw[p.drawable].surface.independent_swap() {
                p.owner = None;
            } else {
                self.resolve();
            }
        }
    }
}

fn locked<T>(f: impl FnOnce(&mut Store, u32) -> T) -> T {
    with_store(|s, t| {
        s.resolve();
        f(s, t)
    })
}

pub(super) fn command(cmd: deados_softgl::Command) {
    grouped(|c, s| c.submit_grouped(s, cmd))
}

// A single call can submit a sequence of display lists. Hold the same
// context and drawable through the entire sequence and its last batch.
pub(super) fn grouped(submit: impl FnOnce(&mut Context, &mut Surface) -> bool) {
    with_store(|s, t| {
        let Some(c) = s.contexts.iter().position(|c| c.thread == t) else {
            return;
        };
        if s.pending.is_some_and(|p| p.owner != Some(c)) {
            s.resolve();
        }
        s.activate(c);
        let context = &mut s.contexts[c];
        let Some(d) = s.draw.iter().position(|d| d.window == context.window) else {
            return;
        };
        let pending = submit(&mut context.state, &mut s.draw[d].surface);
        s.pending = pending.then_some(Pending {
            owner: Some(c),
            drawable: d,
        });
    })
}

pub(super) fn take_error() -> u32 {
    // Error state is updated during list execution. Reading it does not
    // observe the drawable or change the projected batch.
    with_store(|s, t| {
        s.contexts
            .iter_mut()
            .find(|c| c.thread == t)
            .map_or(0, |c| c.state.take_error())
    })
}

fn release(c: &mut Rendering) {
    c.thread = 0;
    c.window = 0;
    c.dc = 0
}
pub(crate) fn remove_window(window: Handle) {
    let stats = with_store(|s, _| {
        // Destruction callbacks have returned. Only now can the window's
        // saved swap be discarded. Resolve any other index before retain.
        if let Some(p) = s.pending
            && s.draw[p.drawable].window == window
            && s.draw[p.drawable].surface.independent_swap()
        {
            s.pending = None;
        } else {
            s.resolve();
        }
        for c in &mut s.contexts {
            if c.window == window {
                release(c)
            }
        }
        let stats = s
            .draw
            .iter()
            .find(|d| d.window == window)
            .map(|d| (d.surface.list_stats(), d.surface.list_device_stats()));
        s.draw.retain(|d| d.window != window);
        stats
    });
    let frames = deados_softgl::frame_stats();
    if stats.is_some() && frames.presents != 0 {
        use core::fmt::Write;
        let mut line = alloc::string::String::new();
        let deados_softgl::FrameStats {
            presents,
            direct,
            submits,
            triangles,
            clears,
            reads,
            promotions,
            demotions,
            textures,
            snapshots,
            failed,
            directional,
        } = frames;
        if line.try_reserve(256).is_ok()
            && write!(
                &mut line,
                "Device frames presents={presents} direct={direct} submits={submits} triangles={triangles} \
                 clears={clears} reads={reads} promotions={promotions} demotions={demotions} \
                 textures={textures} failed={failed} snapshots={snapshots} directional={directional}\0"
            )
            .is_ok()
        {
            unsafe { crate::OutputDebugStringA(line.as_ptr()) }
        }
    }
    if let Some(((assembled, reused, vertices), (reads, swaps, replays))) = stats
        && assembled + reused != 0
    {
        use core::fmt::Write;
        let mut line = alloc::string::String::new();
        if line.try_reserve(256).is_ok()
            && write!(
                &mut line,
                "VirGL lists assembled={assembled} reused={reused} skipped_vertices={vertices} \
                 resident_reads={reads} resident_swaps={swaps} object_replays={replays}\0"
            )
            .is_ok()
        {
            unsafe { crate::OutputDebugStringA(line.as_ptr()) }
        }
    }
}
pub(crate) fn detach_thread() {
    with_store(|s, t| {
        s.unbind();
        for c in &mut s.contexts {
            if c.thread == t {
                release(c)
            }
        }
    });
}

/// Deleting lists or textures does not change an independent swap.
/// Keep its binding so a following full clear can still replace it.
pub(super) fn delete_objects(f: impl FnOnce(&mut Context)) {
    with_store(|s, t| {
        let Some(c) = s.contexts.iter().position(|c| c.thread == t) else {
            return;
        };
        if let Some(p) = s.pending
            && !s.draw[p.drawable].surface.independent_swap()
        {
            s.resolve();
        }
        s.activate(c);
        f(&mut s.contexts[c].state);
    })
}

/// Generating names cannot affect a pending swap. Defining levels of
/// the sampled image must first preserve the old framebuffer contents.
pub(super) fn texture_update(upload: bool, f: impl FnOnce(&mut Context)) {
    with_store(|s, t| {
        let Some(c) = s.contexts.iter().position(|c| c.thread == t) else {
            return;
        };
        if let Some(Pending { owner, drawable: d }) = s.pending
            && (owner != Some(c)
                || (upload && !s.draw[d].surface.can_upload_texture(&s.contexts[c].state)))
        {
            s.resolve();
        }
        s.activate(c);
        f(&mut s.contexts[c].state);
    })
}

pub(super) fn current<T: Default>(f: impl FnOnce(&mut Context, &mut Surface) -> T) -> T {
    locked(|s, t| {
        let Some(index) = s.contexts.iter().position(|c| c.thread == t) else {
            return T::default();
        };
        s.activate(index);
        let c = &mut s.contexts[index];
        let Some(d) = s.draw.iter_mut().find(|d| d.window == c.window) else {
            return T::default();
        };
        f(&mut c.state, &mut d.surface)
    })
}
fn window(dc: Handle) -> Handle {
    let w = unsafe { WindowFromDC(dc) };
    if w == crate::update::DESKTOP { 0 } else { w }
}
fn size(w: Handle) -> Option<(usize, usize)> {
    let mut r = Rect::default();
    if w == 0 || unsafe { GetClientRect(w, &mut r) } == 0 {
        return None;
    }
    Some((r.right.max(1) as usize, r.bottom.max(1) as usize))
}
pub(super) fn resize() {
    let w = locked(|s, t| s.contexts.iter().find(|c| c.thread == t).map(|c| c.window));
    if let Some((w, h)) = w.and_then(size) {
        current(|c, d| {
            if !d.resize(w, h) {
                c.error(0x505)
            }
        });
    }
}
fn fail(code: u32) -> i32 {
    unsafe { SetLastError(code) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ChoosePixelFormat(dc: Handle, p: *const Pfd) -> i32 {
    if window(dc) == 0 {
        return fail(6);
    }
    if p.is_null() {
        return fail(87);
    }
    let p = unsafe { p.read_unaligned() };
    // No bitmap, stereo, palette, composition plane or GDI drawing format.
    if p.size != 40
        || p.version != 1
        || p.pixel_type != 0
        || p.layer_type != 0
        || p.flags & (2 | 8 | 16 | 0x1000) != 0
        || p.flags & (1 | 0x40000000) == 0
    {
        return fail(2000);
    }
    // Keep the original depth-only format unless stencil is requested.
    if p.stencil_bits != 0 { D24S8 } else { 1 }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DescribePixelFormat(
    dc: Handle,
    index: i32,
    bytes: u32,
    out: *mut Pfd,
) -> i32 {
    if window(dc) == 0 {
        return fail(6);
    }
    if out.is_null() {
        return FORMATS;
    }
    if !(1..=FORMATS).contains(&index) {
        return fail(2000);
    }
    if bytes < 40 {
        return fail(87);
    }
    unsafe { out.write_unaligned(format_descriptor(index)) };
    FORMATS
}

fn format_descriptor(index: i32) -> Pfd {
    // PFD_DOUBLEBUFFER | DRAW_TO_WINDOW | SUPPORT_OPENGL | GENERIC_FORMAT | SWAP_COPY
    Pfd {
        size: 40,
        version: 1,
        flags: 0x465,
        color_bits: 24,
        red_bits: 8,
        red_shift: 16,
        green_bits: 8,
        green_shift: 8,
        blue_bits: 8,
        depth_bits: if index == D24S8 { 24 } else { 32 },
        stencil_bits: if index == D24S8 { 8 } else { 0 },
        ..Pfd::default()
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPixelFormat(dc: Handle) -> i32 {
    let w = window(dc);
    if w == 0 {
        return fail(6);
    }
    locked(|s, _| {
        s.draw
            .iter()
            .find(|d| d.window == w)
            .map_or(0, |d| if d.surface.window_stencil() { D24S8 } else { 1 })
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPixelFormat(dc: Handle, index: i32, _: *const Pfd) -> i32 {
    if !(1..=FORMATS).contains(&index) {
        return fail(2000);
    }
    let w = window(dc);
    if w == 0 {
        return fail(6);
    }
    locked(|s, _| {
        if s.draw.iter().any(|d| d.window == w) {
            return fail(2000);
        }
        if s.draw.try_reserve(1).is_err() {
            return fail(8);
        }
        let mut surface = Surface::window(index == D24S8);
        surface.set_coverage_provider(super::coverage::provider::<{ super::coverage::GL }>());
        // The list transport has a float depth plane and no stencil.
        // Packed windows use the retained frame path for lists too.
        #[cfg(not(any(feature = "reference-coverage", feature = "gen6-coverage")))]
        if index != D24S8 {
            super::triangles::install(&mut surface);
        }
        #[cfg(not(any(feature = "reference-coverage", feature = "gen6-coverage")))]
        if super::frame::available() {
            surface.enable_device(&super::frame::API);
        }
        s.draw.push(Drawable { window: w, surface });
        1
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SwapBuffers(dc: Handle) -> i32 {
    let w = window(dc);
    if w == 0 {
        return fail(6);
    }
    with_store(|s, _| {
        #[cfg(not(any(feature = "reference-coverage", feature = "gen6-coverage")))]
        if let Some(Pending {
            owner: Some(c),
            drawable: d,
        }) = s.pending
            && s.draw[d].window == w
            && super::triangles::present(&mut s.draw[d].surface, &s.contexts[c].state, dc)
        {
            return 1;
        }
        s.resolve();
        let Some(d) = s.draw.iter_mut().find(|d| d.window == w) else {
            return fail(2000);
        };
        if d.surface.present_device(w as u32) {
            return 1;
        }
        let (width, height) = d.surface.size();
        if width == 0 || unsafe { crate::dib(dc, 0, 0, width, height, d.surface.pixels()) } <= 0 {
            return fail(31);
        }
        1
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglCreateContext(dc: Handle) -> Handle {
    create_context(dc, 0)
}

fn create_context(dc: Handle, share: Handle) -> Handle {
    let w = window(dc);
    if w == 0 {
        return fail(6) as Handle;
    }
    locked(|s, _| {
        let Some(drawable) = s.draw.iter().find(|d| d.window == w) else {
            return fail(2000) as Handle;
        };
        let id = s.next;
        let group = if share == 0 {
            id
        } else if let Some(c) = s.contexts.iter().find(|c| c.id == share) {
            c.group
        } else {
            return fail(6) as Handle;
        };
        if id == Handle::MAX || s.contexts.try_reserve(1).is_err() {
            return fail(1450) as Handle;
        }
        s.next += 1;
        s.contexts.push(Rendering {
            id,
            group,
            owner: share == 0,
            thread: 0,
            dc: 0,
            window: 0,
            state: Context::window(0, 0, drawable.surface.window_stencil()),
            initialized: false,
        });
        id
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglMakeCurrent(dc: Handle, id: Handle) -> i32 {
    let w = if id == 0 { 0 } else { window(dc) };
    let dimensions = size(w);
    with_store(|s, t| {
        if id == 0 {
            s.unbind();
        } else {
            s.resolve();
        }
        // A failed switch also clears the calling thread's current context.
        for c in &mut s.contexts {
            if c.thread == t {
                release(c)
            }
        }
        if id == 0 {
            return 1;
        }
        let Some((width, height)) = dimensions else {
            return fail(6);
        };
        let Some(index) = s.contexts.iter().position(|c| c.id == id) else {
            return fail(6);
        };
        if s.contexts[index].thread != 0 {
            return fail(170);
        }
        let Some(d) = s.draw.iter_mut().find(|d| d.window == w) else {
            return fail(2000);
        };
        if !s.contexts[index].state.compatible(&d.surface) {
            return fail(2000);
        }
        if !d.surface.resize(width, height) {
            return fail(8);
        }
        s.activate(index);
        let c = &mut s.contexts[index];
        if !c.initialized {
            c.state.initial_dimensions(width, height);
            c.initialized = true
        }
        c.dc = dc;
        c.thread = t;
        c.window = w;
        1
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglDeleteContext(id: Handle) -> i32 {
    with_store(|s, t| {
        let Some(i) = s.contexts.iter().position(|c| c.id == id) else {
            return fail(6);
        };
        if s.contexts[i].thread != 0 && s.contexts[i].thread != t {
            return fail(170);
        }
        s.unbind();
        s.retire(i);
        s.contexts.swap_remove(i);
        // Submit queued work before retiring device copies of unreferenced textures.
        deados_softgl::flush_device();
        1
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglGetCurrentContext() -> Handle {
    locked(|s, t| {
        s.contexts
            .iter()
            .find(|c| c.thread == t)
            .map_or(0, |c| c.id)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglGetCurrentDC() -> Handle {
    locked(|s, t| {
        s.contexts
            .iter()
            .find(|c| c.thread == t)
            .map_or(0, |c| c.dc)
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglGetProcAddress(name: *const u8) -> usize {
    if name.is_null() {
        return fail(87) as usize;
    }
    if unsafe { wglGetCurrentContext() } == 0 {
        return fail(6) as usize;
    }
    let key = unsafe { core::ffi::CStr::from_ptr(name.cast()) }.to_bytes();
    context::address(key)
        .or_else(|| pixel_format::address(key))
        .or_else(|| super::programmable::address(key))
        .unwrap_or_else(|| fail(127) as usize)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglSwapLayerBuffers(dc: Handle, planes: u32) -> i32 {
    if planes != 1 {
        return fail(50);
    }
    unsafe { SwapBuffers(dc) }
}
