//! One double-buffered generic window format. The drawable survives
//! ReleaseDC and context deletion, and is retired by window destruction.
use crate::{GetClientRect, GetCurrentThreadId, Handle, Rect, SetLastError, WindowFromDC};
use alloc::vec::Vec;
use deados_bindings::{PixelFormatDescriptor as Pfd, SrwLock};
use deados_softgl::{Context, Surface};

#[cfg(all(
    target_arch = "x86_64",
    not(any(feature = "reference-coverage", feature = "gen6-coverage"))
))]
mod lists {
    use deados_abi::graphics as op;
    use deados_softgl::{ListTexture, LitGroup};
    fn submit(
        code: u64,
        base: &[u32],
        texture: Option<ListTexture<'_>>,
        groups: &[LitGroup],
        buffer: Option<u32>,
        expected: u32,
    ) -> bool {
        let send = |args: &[u32]| {
            if groups.is_empty() {
                return crate::d3dkmt::call(code, args) == Ok(expected);
            }
            if groups.len() > op::TRIANGLE_GROUPS {
                return false;
            }
            let mut request = [0; op::MAX_WORDS];
            let n = args.len();
            request[..n].copy_from_slice(args);
            let (code, n) = if let Some(id) = buffer {
                request[..2].copy_from_slice(&[id, 0]);
                let op = if code == op::PRESENT_TRIANGLES {
                    op::PRESENT_GEOMETRY
                } else {
                    op::DRAW_GEOMETRY
                };
                // A retained textured mesh already owns its UV stream.
                if n > base.len() {
                    request.copy_within(base.len() + 2..n, base.len());
                    (op, n - 2)
                } else {
                    (op, n)
                }
            } else {
                (code, n)
            };
            let ptr = groups.as_ptr() as u64;
            request[n..n + 3].copy_from_slice(&[
                ptr as u32,
                (ptr >> 32) as u32,
                groups.len() as u32,
            ]);
            crate::d3dkmt::call(code, &request[..n + 3]) == Ok(expected)
        };
        let Some(t) = texture else {
            return send(base);
        };
        if t.coords.len() != base[2] as usize
            || !t
                .size
                .iter()
                .all(|n| (1..=op::TRIANGLE_TEXTURE_SIDE).contains(n))
        {
            return false;
        }
        let mut words = [0; op::MAX_WORDS];
        let uv = t.coords.as_ptr() as u64;
        let [w, h] = t.size;
        let last = if t.mip_linear.is_some() {
            w.max(h).ilog2() as usize
        } else {
            0
        };
        let mut pointers = [0u64; op::TRIANGLE_TEXTURE_LEVELS];
        for (i, ptr) in pointers[..=last].iter_mut().enumerate() {
            let pixels = t.levels[i];
            if pixels.len() != (w >> i).max(1) * (h >> i).max(1) {
                return false;
            }
            *ptr = pixels.as_ptr() as u64;
        }
        let image = if t.mip_linear.is_some() {
            pointers.as_ptr() as u64
        } else {
            pointers[0]
        };
        let flags = (w as u32 & 255)
            | (h as u32 & 255) << 8
            | u32::from(w == 256) * op::TEXTURE_WIDTH_256
            | u32::from(h == 256) * op::TEXTURE_HEIGHT_256
            | u32::from(t.linear) * op::TEXTURE_LINEAR
            | u32::from(t.mag_linear != t.linear) * op::TEXTURE_MAG_DIFFERENT
            | u32::from(t.clamp[0]) * op::TEXTURE_EDGE_S
            | u32::from(t.clamp[1]) * op::TEXTURE_EDGE_T
            | match t.mip_linear {
                None => 0,
                Some(false) => op::TEXTURE_MIP_NEAREST,
                Some(true) => op::TEXTURE_MIP_LINEAR,
            };
        let handle = t.retain_image(
            || {
                crate::d3dkmt::call(
                    op::CREATE_IMAGE,
                    &[image as u32, (image >> 32) as u32, flags],
                )
                .ok()
            },
            |id| {
                let _ = crate::d3dkmt::call(op::RELEASE_IMAGE, &[id]);
            },
        );
        let (image, flags) = match handle {
            Some(id) => (u64::from(id), flags | op::TEXTURE_HANDLE),
            None => (image, flags),
        };
        let n = base.len();
        words[..n].copy_from_slice(base);
        words[n..n + 5].copy_from_slice(&[
            uv as u32,
            (uv >> 32) as u32,
            image as u32,
            (image >> 32) as u32,
            flags,
        ]);
        send(&words[..n + 5])
    }
    fn create(vertices: &[[u32; 8]], uv: &[[u32; 2]]) -> Option<u32> {
        let v = vertices.as_ptr() as u64;
        let t = uv.as_ptr() as u64;
        let words = [
            v as u32,
            (v >> 32) as u32,
            vertices.len() as u32,
            t as u32,
            (t >> 32) as u32,
        ];
        let n = if uv.is_empty() { 3 } else { 5 };
        crate::d3dkmt::call(op::CREATE_GEOMETRY, &words[..n])
            .ok()
            .filter(|&id| id != 0)
    }

    pub(super) fn install(surface: &mut deados_softgl::Surface) {
        if crate::d3dkmt::call(op::TRIANGLE_LIMIT, &[]) == Ok(op::TRIANGLE_VERTICES as u32) {
            surface.set_list_renderer(op::TRIANGLE_SIDE, op::TRIANGLE_VERTICES, triangles);
            surface.set_list_buffers(create, |id| {
                let _ = crate::d3dkmt::call(op::RELEASE_GEOMETRY, &[id]);
            });
        }
    }
    pub(super) fn present(
        surface: &mut deados_softgl::Surface,
        c: &super::Context,
        dc: super::Handle,
    ) -> bool {
        let Ok(dc) = u32::try_from(dc) else {
            return false;
        };
        surface.present_lists(c, |vertices, [w, h], texture, groups, buffer| {
            let input = vertices.as_ptr() as u64;
            submit(
                op::PRESENT_TRIANGLES,
                &[
                    input as u32,
                    (input >> 32) as u32,
                    vertices.len() as u32,
                    dc,
                    w as u32,
                    h as u32,
                ],
                texture,
                groups,
                buffer,
                1,
            )
        })
    }
    fn triangles(
        vertices: &[[u32; 8]],
        [w, h]: [usize; 2],
        texture: Option<ListTexture<'_>>,
        groups: &[LitGroup],
        buffer: Option<u32>,
        output: &mut [u32],
    ) -> bool {
        let input = vertices.as_ptr() as u64;
        let result = output.as_mut_ptr() as u64;
        let bytes = core::mem::size_of_val(output) as u32;
        submit(
            op::DRAW_TRIANGLES,
            &[
                input as u32,
                (input >> 32) as u32,
                vertices.len() as u32,
                result as u32,
                (result >> 32) as u32,
                bytes,
                w as u32,
                h as u32,
            ],
            texture,
            groups,
            buffer,
            bytes,
        )
    }
}

struct Drawable {
    window: Handle,
    surface: Surface,
}
struct Rendering {
    id: Handle,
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
    with_store(|s, t| {
        let Some(c) = s.contexts.iter().position(|c| c.thread == t) else {
            return;
        };
        if s.pending.is_some_and(|p| p.owner != Some(c)) {
            s.resolve();
        }
        let context = &mut s.contexts[c];
        let Some(d) = s.draw.iter().position(|d| d.window == context.window) else {
            return;
        };
        let pending = context.state.submit_grouped(&mut s.draw[d].surface, cmd);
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
            .map(|d| d.surface.list_stats());
        s.draw.retain(|d| d.window != window);
        stats
    });
    if let Some((assembled, reused, vertices)) = stats
        && assembled + reused != 0
    {
        use core::fmt::Write;
        let mut line = alloc::string::String::new();
        if line.try_reserve(128).is_ok()
            && write!(
                &mut line,
                "VirGL lists assembled={assembled} reused={reused} skipped_vertices={vertices}\0"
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
        f(&mut s.contexts[c].state);
    })
}

pub(super) fn current<T: Default>(f: impl FnOnce(&mut Context, &mut Surface) -> T) -> T {
    locked(|s, t| {
        let Some(c) = s.contexts.iter_mut().find(|c| c.thread == t) else {
            return T::default();
        };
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
    1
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
        return 1;
    }
    if index != 1 {
        return fail(2000);
    }
    if bytes < 40 {
        return fail(87);
    }
    // PFD_DOUBLEBUFFER | DRAW_TO_WINDOW | SUPPORT_OPENGL | GENERIC_FORMAT | SWAP_COPY
    let p = Pfd {
        size: 40,
        version: 1,
        flags: 0x465,
        color_bits: 24,
        red_bits: 8,
        red_shift: 16,
        green_bits: 8,
        green_shift: 8,
        blue_bits: 8,
        depth_bits: 32,
        ..Pfd::default()
    };
    unsafe { out.write_unaligned(p) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetPixelFormat(dc: Handle) -> i32 {
    let w = window(dc);
    if w == 0 {
        return fail(6);
    }
    locked(|s, _| i32::from(s.draw.iter().any(|d| d.window == w)))
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetPixelFormat(dc: Handle, index: i32, _: *const Pfd) -> i32 {
    if index != 1 {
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
        let mut surface = Surface::default();
        surface.set_coverage_provider(super::coverage::provider::<{ super::coverage::GL }>());
        #[cfg(all(
            target_arch = "x86_64",
            not(any(feature = "reference-coverage", feature = "gen6-coverage"))
        ))]
        lists::install(&mut surface);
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
        #[cfg(all(
            target_arch = "x86_64",
            not(any(feature = "reference-coverage", feature = "gen6-coverage"))
        ))]
        if let Some(Pending {
            owner: Some(c),
            drawable: d,
        }) = s.pending
            && s.draw[d].window == w
            && lists::present(&mut s.draw[d].surface, &s.contexts[c].state, dc)
        {
            return 1;
        }
        s.resolve();
        let Some(d) = s.draw.iter().find(|d| d.window == w) else {
            return fail(2000);
        };
        let (width, height) = d.surface.size();
        if width == 0 || unsafe { crate::dib(dc, 0, 0, width, height, d.surface.pixels()) } <= 0 {
            return fail(31);
        }
        1
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglCreateContext(dc: Handle) -> Handle {
    let w = window(dc);
    if w == 0 {
        return fail(6) as Handle;
    }
    locked(|s, _| {
        if !s.draw.iter().any(|d| d.window == w) {
            return fail(2000) as Handle;
        }
        let id = s.next;
        if id == Handle::MAX || s.contexts.try_reserve(1).is_err() {
            return fail(8) as Handle;
        }
        s.next += 1;
        s.contexts.push(Rendering {
            id,
            thread: 0,
            dc: 0,
            window: 0,
            state: Context::new(0, 0),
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
        let Some(c) = s.contexts.iter_mut().find(|c| c.id == id) else {
            return fail(6);
        };
        if c.thread != 0 {
            return fail(170);
        }
        let Some(d) = s.draw.iter_mut().find(|d| d.window == w) else {
            return fail(2000);
        };
        if !d.surface.resize(width, height) {
            return fail(8);
        }
        if !c.initialized {
            c.state = Context::new(width, height);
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
        s.contexts.swap_remove(i);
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
    super::programmable::address(key).unwrap_or_else(|| fail(127) as usize)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn wglSwapLayerBuffers(dc: Handle, planes: u32) -> i32 {
    if planes != 1 {
        return fail(50);
    }
    unsafe { SwapBuffers(dc) }
}
