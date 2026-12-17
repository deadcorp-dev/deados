//! One double-buffered generic window format. The drawable survives
//! ReleaseDC and context deletion, and is retired by window destruction.
use crate::{GetClientRect, GetCurrentThreadId, Handle, Rect, SetLastError, WindowFromDC};
use alloc::vec::Vec;
use deados_bindings::{PixelFormatDescriptor as Pfd, SrwLock};
use deados_softgl::{Context, Surface};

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
struct Store {
    next: Handle,
    draw: Vec<Drawable>,
    contexts: Vec<Rendering>,
}
static mut STORE: Store = Store {
    next: 0x476c0001,
    draw: Vec::new(),
    contexts: Vec::new(),
};
static mut LOCK: SrwLock = SrwLock { ptr: 0 };

fn locked<T>(f: impl FnOnce(&mut Store, u32) -> T) -> T {
    // SAFETY: all access is exclusive. No callbacks or message dispatch
    // inside the guard. The synchronous bitmap upload consumes borrowed data.
    unsafe {
        crate::AcquireSRWLockExclusive(&raw mut LOCK);
        let value = f(&mut *(&raw mut STORE), GetCurrentThreadId());
        crate::ReleaseSRWLockExclusive(&raw mut LOCK);
        value
    }
}
fn release(c: &mut Rendering) {
    c.thread = 0;
    c.window = 0;
    c.dc = 0
}
pub(crate) fn remove_window(window: Handle) {
    locked(|s, _| {
        for c in &mut s.contexts {
            if c.window == window {
                release(c)
            }
        }
        s.draw.retain(|d| d.window != window);
    });
}
pub(crate) fn detach_thread() {
    locked(|s, t| {
        for c in &mut s.contexts {
            if c.thread == t {
                release(c)
            }
        }
    });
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
    locked(|s, _| {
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
    locked(|s, t| {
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
    locked(|s, t| {
        let Some(i) = s.contexts.iter().position(|c| c.id == id) else {
            return fail(6);
        };
        if s.contexts[i].thread != 0 && s.contexts[i].thread != t {
            return fail(170);
        }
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
