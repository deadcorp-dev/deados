//! IDirect3DLight retains its original ABI record independently of the
//! prepared light used for shading. A viewport owns one reference per
//! member. The light never holds its viewport alive.
use super::*;
use crate::d3d9::legacy::ViewportLight;
use alloc::vec::Vec;
use deados_bindings::ddraw::{Light as Record, Light2};
use viewport::View;

const IID: [u8; 16] = guid(0x4417c142_33ad_11cf_816f_0000c020156e);
const ORIGINAL: u32 = size_of::<Record>() as u32;
const EXTENDED: u32 = size_of::<Light2>() as u32;
const ACTIVE: u32 = 1;
const HAS_VIEWPORT: i32 = dd(751);
const NOT_ATTACHED: i32 = dd(752);

static TABLE: [Method; 6] = table!(identify, retain_light, release_light, initialize, set, get);

#[repr(C)]
pub(super) struct Object {
    table: *const Method,
    refs: AtomicU32,
    parent: *mut Device,
    attached: AtomicBool,
    data: Light2,
    active: Option<ViewportLight>,
}

pub(super) unsafe fn create(parent: *mut Device, out: *mut *mut Object, outer: Handle) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe { out.write(ptr::null_mut()) };
    if outer != 0 {
        return UNSUPPORTED;
    }
    unsafe {
        let hr = object(
            Object {
                table: TABLE.as_ptr(),
                refs: AtomicU32::new(1),
                parent,
                attached: AtomicBool::new(false),
                data: Light2::default(),
                active: None,
            },
            out,
        );
        if hr == 0 {
            hold(parent);
        }
        hr
    }
}

unsafe extern "system" fn identify(
    p: *mut Object,
    iid: *const [u8; 16],
    out: *mut *mut Object,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        if !matches!(iid.read_unaligned(), IUNKNOWN | IID) {
            return NO_INTERFACE;
        }
        retain_light(p);
        out.write(p);
    }
    0
}

unsafe extern "system" fn retain_light(p: *mut Object) -> u32 {
    unsafe { (*p).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn release_light(p: *mut Object) -> u32 {
    let n = unsafe { (*p).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if n == 0 {
        unsafe {
            let parent = (*p).parent;
            destroy(p);
            unhold(parent);
        }
    }
    n
}

unsafe extern "system" fn initialize(_: *mut Object, _: *mut *const Method) -> i32 {
    dd(5) // DDERR_ALREADYINITIALIZED
}

fn prepare(data: Record) -> Option<ViewportLight> {
    let mut light = Light {
        kind: data.kind,
        diffuse: data.color,
        position: data.position,
        direction: data.direction,
        // The NT 10 HAL applies the range cutoff only to D3DLIGHT2.
        range: if data.size == ORIGINAL {
            f32::MAX
        } else {
            data.range
        },
        falloff: data.falloff,
        attenuation: data.attenuation,
        theta: data.theta,
        phi: data.phi,
        ..Light::default()
    };
    if data.kind == 4 {
        // D3DLIGHT_PARALLELPOINT uses the vector from the source to the origin.
        light.kind = 3;
        light.direction = data.position.map(|x| -x);
    }
    ViewportLight::new(0, light)
}

unsafe extern "system" fn set(p: *mut Object, input: *const Record) -> i32 {
    if input.is_null() {
        return INVALID;
    }
    unsafe {
        let data = match input.cast::<u32>().read_unaligned() {
            ORIGINAL => Light2 {
                light: input.read_unaligned(),
                flags: ACTIVE,
            },
            EXTENDED => input.cast::<Light2>().read_unaligned(),
            _ => return INVALID,
        };
        let Some(slot) = prepare(data.light) else {
            return INVALID;
        };
        let _guard = crate::d3d9::Guard::new(&raw const (*(*p).parent).surface_lock);
        (*p).data = data;
        (*p).active = (data.flags & ACTIVE != 0).then_some(slot);
    }
    0
}

unsafe extern "system" fn get(p: *mut Object, out: *mut Record) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        let size = out.cast::<u32>().read_unaligned();
        let _guard = crate::d3d9::Guard::new(&raw const (*(*p).parent).surface_lock);
        let data = (*p).data;
        if !matches!(size, ORIGINAL | EXTENDED) || size < data.light.size {
            return INVALID;
        }
        // Unset lights leave the caller's storage intact. An original
        // record also leaves any extra flags DWORD in the buffer alone.
        match data.light.size {
            ORIGINAL => out.write_unaligned(data.light),
            EXTENDED => out.cast::<Light2>().write_unaligned(data),
            _ => {}
        }
    }
    0
}

#[derive(Default)]
pub(super) struct List(Vec<*mut Object>);

impl List {
    // Called with the parent's surface guard held. Renderer slots are
    // values, so no reference to an object escapes a submission.
    pub(super) fn bind(&self, renderer: &mut Renderer) -> i32 {
        renderer.viewport_lights(self.0.iter().map(|&p| unsafe { (*p).active }))
    }
}

unsafe fn detach(p: *mut Object) {
    unsafe {
        (*p).attached.store(false, Ordering::Release);
        release_light(p);
    }
}

impl Drop for List {
    fn drop(&mut self) {
        // A final viewport Release can occur with or without the guard.
        // Publish detachment before dropping each membership reference.
        for p in self.0.drain(..) {
            unsafe { detach(p) };
        }
    }
}

pub(super) unsafe extern "system" fn add_light(v: *mut View, p: *mut Object) -> i32 {
    if p.is_null() || unsafe { (*p).table != TABLE.as_ptr() || (*p).parent != (*v).parent } {
        return INVALID;
    }
    unsafe {
        let _guard = viewport::guard(v);
        if (*p).attached.load(Ordering::Acquire) {
            return HAS_VIEWPORT;
        }
        let list = &mut (*v).lights.0;
        if list.try_reserve(1).is_err() {
            return MEMORY;
        }
        retain_light(p);
        (*p).attached.store(true, Ordering::Release);
        list.push(p);
    }
    0
}

pub(super) unsafe extern "system" fn delete_light(v: *mut View, p: *mut Object) -> i32 {
    if p.is_null() {
        return INVALID;
    }
    unsafe {
        let _guard = viewport::guard(v);
        let list = &mut (*v).lights.0;
        let Some(index) = list.iter().position(|&item| item == p) else {
            return NOT_ATTACHED;
        };
        detach(list.remove(index));
    }
    0
}

pub(super) unsafe extern "system" fn next_light(
    v: *mut View,
    after: *mut Object,
    out: *mut *mut Object,
    flags: u32,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        let _guard = viewport::guard(v);
        let list = &(*v).lights.0;
        let item = match flags {
            1 => {
                let Some(i) = list.iter().position(|&p| p == after) else {
                    return NOT_ATTACHED;
                };
                list.get(i + 1)
            }
            2 => list.first(),
            4 => list.last(),
            _ => return INVALID,
        };
        if let Some(&p) = item {
            retain_light(p);
            out.write(p);
        }
    }
    0
}
