//! An attached viewport holds a weak device pointer. The device owns one
//! reference for list membership and another while the viewport is current.
//! Both directions are changed under the DirectDraw parent's surface guard.
use super::*;
use alloc::vec::Vec;
use deados_bindings::ddraw::{Viewport as Original, Viewport2};
use light::{add_light, delete_light, next_light};

const IID1: [u8; 16] = guid(0x4417c146_33ad_11cf_816f_0000c020156e);

pub(super) const IID2: [u8; 16] = guid(0x93281500_8cf8_11d0_89ab_00a0c9054129);
const IID: [u8; 16] = guid(0xb0ab3b61_33d7_11d1_a981_00c04fd7b174);
const EMPTY: i32 = dd(772);
const UNSET: i32 = dd(773);
const DETACHED: i32 = dd(774);
const NO_CURRENT: i32 = dd(775);

static TABLE: [Method; 21] = table!(
    query_view,
    add_view,
    release_view,
    no2,
    get_original,
    set_original,
    no5,
    no3,
    set_background,
    get_background,
    no2,
    no3,
    clear_background,
    add_light,
    delete_light,
    next_light,
    get,
    set,
    no2,
    no3,
    clear2
);

#[repr(C)]
pub(super) struct View {
    table: *const Method,
    refs: AtomicU32,
    pub(super) parent: *mut Device,
    pub(super) lights: light::List,
    device: *mut HalDevice,
    data: Option<Viewport2>,
    iid: [u8; 16],
    background: u32,
}

#[derive(Default)]
pub(in crate::ddraw::seven::three) struct Viewports {
    list: Vec<*mut View>,
    current: *mut View,
}

impl Viewports {
    // The device retains the current view until it changes under the target guard.
    pub(in crate::ddraw::seven::three) unsafe fn bind_lights(&self, r: &mut Renderer) -> i32 {
        match unsafe { self.current.as_ref() } {
            Some(view) => view.lights.bind(r),
            None => r.viewport_lights(core::iter::empty()),
        }
    }

    unsafe fn select(&mut self, view: *mut View) {
        if self.current == view {
            return;
        }
        unsafe {
            if !view.is_null() {
                add_view(view);
            }
            let old = core::mem::replace(&mut self.current, view);
            if !old.is_null() {
                release_view(old);
            }
        }
    }

    pub(in crate::ddraw::seven::three) unsafe fn detach_all(&mut self) {
        unsafe {
            self.select(ptr::null_mut());
            for view in self.list.drain(..) {
                (*view).device = ptr::null_mut();
                (*view).background = 0;
                release_view(view);
            }
        }
    }
}

pub(super) unsafe extern "system" fn create_viewport(
    this: *mut *const Method,
    out: *mut *mut View,
    outer: Handle,
) -> i32 {
    unsafe { allocate(owner(this), out, outer, IID) }
}

pub(super) unsafe extern "system" fn create_original(
    this: *mut *const Method,
    out: *mut *mut View,
    outer: Handle,
) -> i32 {
    unsafe { allocate(execute::parent(this), out, outer, IID1) }
}

pub(super) unsafe fn allocate(
    parent: *mut Device,
    out: *mut *mut View,
    outer: Handle,
    iid: [u8; 16],
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if outer != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        let hr = object(
            View {
                table: TABLE.as_ptr(),
                refs: AtomicU32::new(1),
                parent,
                device: ptr::null_mut(),
                data: None,
                iid,
                background: 0,
                lights: light::List::default(),
            },
            out,
        );
        if hr == 0 {
            hold(parent);
        }
        hr
    }
}

unsafe extern "system" fn query_view(
    v: *mut View,
    iid: *const [u8; 16],
    out: *mut *mut View,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        let id = iid.read_unaligned();
        if id != IUNKNOWN && id != (*v).iid {
            return NO_INTERFACE;
        }
        add_view(v);
        out.write(v);
    }
    0
}

unsafe extern "system" fn add_view(v: *mut View) -> u32 {
    unsafe { (*v).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn release_view(v: *mut View) -> u32 {
    let n = unsafe { (*v).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if n == 0 {
        unsafe {
            let parent = (*v).parent;
            destroy(v);
            unhold(parent);
        }
    }
    n
}

pub(super) unsafe fn guard(v: *mut View) -> crate::d3d9::Guard {
    unsafe { crate::d3d9::Guard::new(&raw const (*(*v).parent).surface_lock) }
}

pub(super) unsafe extern "system" fn add_viewport(p: *mut HalDevice, v: *mut View) -> i32 {
    if v.is_null()
        || unsafe {
            (*v).table != TABLE.as_ptr()
                || (*v).parent != (*(*p).target).owner
                || (*v).iid
                    != if (*p).table == dx5::DEVICE_TABLE.as_ptr() {
                        IID2
                    } else if (*p).table == execute::DEVICE_TABLE.as_ptr() {
                        IID1
                    } else {
                        IID
                    }
        }
    {
        return INVALID;
    }
    unsafe {
        let _guard = guard(v);
        if !(*v).device.is_null() {
            return INVALID;
        }
        let list = &mut (*p).viewports.list;
        if list.try_reserve(1).is_err() {
            return MEMORY;
        }
        add_view(v);
        list.push(v);
        (*v).device = p;
    }
    0
}

pub(super) unsafe extern "system" fn delete_viewport(p: *mut HalDevice, v: *mut View) -> i32 {
    unsafe {
        let _guard = (*(*p).target).guard();
        let views = &mut (*p).viewports;
        let Some(index) = views.list.iter().position(|&entry| entry == v) else {
            return INVALID;
        };
        if views.current == v {
            views.select(ptr::null_mut());
        }
        views.list.remove(index);
        (*v).device = ptr::null_mut();
        (*v).background = 0;
        release_view(v);
    }
    0
}

pub(super) unsafe extern "system" fn next_viewport(
    p: *mut HalDevice,
    after: *mut View,
    out: *mut *mut View,
    flags: u32,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = (*(*p).target).guard();
        out.write(ptr::null_mut());
        let list = &(*p).viewports.list;
        if list.is_empty() {
            return EMPTY;
        }
        let next = match flags {
            1 => {
                let Some(i) = list.iter().position(|&v| v == after) else {
                    return INVALID;
                };
                list.get(i + 1)
            }
            2 => list.first(),
            4 => list.last(),
            _ => return INVALID,
        };
        if let Some(&v) = next {
            add_view(v);
            out.write(v);
        }
    }
    0
}

pub(super) unsafe extern "system" fn get_current(p: *mut HalDevice, out: *mut *mut View) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = (*(*p).target).guard();
        let v = (*p).viewports.current;
        out.write(v);
        if v.is_null() {
            return NO_CURRENT;
        }
        add_view(v);
    }
    0
}

fn viewport(v: Viewport2) -> Viewport {
    Viewport {
        x: v.x,
        y: v.y,
        width: v.width,
        height: v.height,
        min_z: v.min_z,
        max_z: v.max_z,
    }
}

pub(super) unsafe extern "system" fn set_current(p: *mut HalDevice, v: *mut View) -> i32 {
    unsafe {
        with_target(p, |r, _| {
            let views = &mut (*p).viewports;
            if !views.list.contains(&v) {
                return INVALID;
            }
            // Windows allows selecting an attached view before SetViewport2.
            if let Some(data) = (*v).data {
                let hr = r.set_viewport(&viewport(data));
                if hr != 0 {
                    return hr;
                }
            }
            views.select(v);
            0
        })
    }
}

// Execute buffers support the centered, unit homogeneous viewport.
// Preserve the original ABI and keep the normalized clip box internal.
unsafe extern "system" fn set_original(v: *mut View, input: *const Original) -> i32 {
    if input.is_null() || unsafe { (*input).size } as usize != size_of::<Original>() {
        return INVALID;
    }
    let a = unsafe { input.read() };
    if unsafe { (*v).iid != IID1 }
        || a.scale_x != a.width as f32 * 0.5
        || a.scale_y != a.height as f32 * 0.5
        || a.max_x != 1.
        || a.max_y != 1.
    {
        return UNSUPPORTED;
    }
    let normalized = Viewport2 {
        size: size_of::<Viewport2>() as u32,
        x: a.x,
        y: a.y,
        width: a.width,
        height: a.height,
        clip_x: -1.,
        clip_y: 1.,
        clip_width: 2.,
        clip_height: 2.,
        min_z: a.min_z,
        max_z: a.max_z,
    };
    unsafe { set(v, &normalized) }
}

unsafe extern "system" fn get_original(v: *mut View, out: *mut Original) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<Original>() {
        return INVALID;
    }
    if unsafe { (*v).iid != IID1 } {
        return UNSUPPORTED;
    }
    let mut a = Viewport2 {
        size: size_of::<Viewport2>() as u32,
        ..Default::default()
    };
    let hr = unsafe { get(v, &mut a) };
    if hr == 0 {
        unsafe {
            out.write(Original {
                size: size_of::<Original>() as u32,
                x: a.x,
                y: a.y,
                width: a.width,
                height: a.height,
                scale_x: a.width as f32 * 0.5,
                scale_y: a.height as f32 * 0.5,
                max_x: 1.,
                max_y: 1.,
                min_z: a.min_z,
                max_z: a.max_z,
            })
        }
    }
    hr
}

// Called under the target guard. Execute uses its viewport argument
// without acquiring an additional selection reference.
pub(super) unsafe fn for_execute(p: *mut HalDevice, v: *mut View) -> Result<Viewport, i32> {
    unsafe {
        if !(*p).viewports.list.contains(&v) {
            return Err(INVALID);
        }
        (*v).data.map(viewport).ok_or(UNSET)
    }
}

unsafe extern "system" fn get(v: *mut View, out: *mut Viewport2) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<Viewport2>() {
        return INVALID;
    }
    unsafe {
        let _guard = guard(v);
        let Some(data) = (*v).data else {
            return UNSET;
        };
        out.write(data);
    }
    0
}

unsafe extern "system" fn set(v: *mut View, input: *const Viewport2) -> i32 {
    if input.is_null() || unsafe { (*input).size } as usize != size_of::<Viewport2>() {
        return INVALID;
    }
    unsafe {
        let _guard = guard(v);
        let p = (*v).device;
        if p.is_null() {
            return DETACHED;
        }
        let data = input.read();
        if [data.clip_x, data.clip_y, data.clip_width, data.clip_height] != [-1., 1., 2., 2.] {
            return UNSUPPORTED;
        }
        let target = &(*(*p).target).desc;
        if data.x.saturating_add(data.width) > target.width
            || data.y.saturating_add(data.height) > target.height
            || !(0.0..=1.0).contains(&data.min_z)
            || !(0.0..=1.0).contains(&data.max_z)
        {
            return INVALID;
        }
        if (*p).viewports.current == v {
            let hr = with_locked_target(p, |r, _| r.set_viewport(&viewport(data)));
            if hr != 0 {
                return hr;
            }
        }
        (*v).data = Some(data);
    }
    0
}

unsafe extern "system" fn set_background(v: *mut View, handle: u32) -> i32 {
    unsafe {
        let _guard = guard(v);
        let p = (*v).device;
        if p.is_null() {
            return DETACHED;
        }
        if dx5::material(p, handle).is_none() {
            return INVALID;
        }
        (*v).background = handle;
    }
    0
}

unsafe extern "system" fn get_background(v: *mut View, handle: *mut u32, valid: *mut i32) -> i32 {
    if handle.is_null() || valid.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = guard(v);
        let p = (*v).device;
        let h = (*v).background;
        let found = !p.is_null() && dx5::material(p, h).is_some();
        handle.write(if found { h } else { 0 });
        valid.write(i32::from(found));
    }
    0
}

unsafe extern "system" fn clear_background(
    v: *mut View,
    count: u32,
    rects: *const Rect,
    flags: u32,
) -> i32 {
    if flags & !3 != 0 {
        return INVALID;
    }
    unsafe {
        let _guard = guard(v);
        let p = (*v).device;
        if p.is_null() {
            return DETACHED;
        }
        let color = match dx5::material(p, (*v).background) {
            Some(m) => {
                let d = m.color.diffuse;
                let channel = |x: f32| (x.clamp(0., 1.) * 255.) as u32;
                (channel(d.a) << 24) | (channel(d.r) << 16) | (channel(d.g) << 8) | channel(d.b)
            }
            None => 0,
        };
        // The original Clear skips a missing depth attachment.
        let mask = if (*p).depth.is_null() {
            flags & !2
        } else {
            flags
        };
        clear_view(v, count, rects, mask, color, 1., 0)
    }
}

unsafe extern "system" fn clear2(
    v: *mut View,
    count: u32,
    rects: *const Rect,
    flags: u32,
    color: u32,
    depth: f32,
    stencil: u32,
) -> i32 {
    unsafe {
        let _guard = guard(v);
        clear_view(v, count, rects, flags, color, depth, stencil)
    }
}

// The parent guard keeps the weak device pointer valid for the clear.
unsafe fn clear_view(
    v: *mut View,
    count: u32,
    rects: *const Rect,
    flags: u32,
    color: u32,
    depth: f32,
    stencil: u32,
) -> i32 {
    unsafe {
        let p = (*v).device;
        if p.is_null() {
            return DETACHED;
        }
        with_locked_target(p, |r, _| {
            if let Err(hr) = clear_planes(r, flags) {
                return hr;
            }
            let Some(data) = (*v).data else {
                return UNSET;
            };
            if (*p).viewports.current == v {
                return r.clear(count, rects, flags, color, depth, stencil);
            }
            // Clear2 clips to its receiver, even when a different viewport
            // is current. Restore the rendering state on every clear result.
            let mut previous = Viewport::default();
            let hr = r.get_viewport(&mut previous);
            if hr != 0 {
                return hr;
            }
            let hr = r.set_viewport(&viewport(data));
            if hr != 0 {
                return hr;
            }
            let result = r.clear(count, rects, flags, color, depth, stencil);
            let restored = r.set_viewport(&previous);
            if result != 0 { result } else { restored }
        })
    }
}
