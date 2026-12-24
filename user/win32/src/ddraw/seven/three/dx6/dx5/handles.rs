//! Direct3D 2 texture and Direct3D 1/2/3 material handles are weak,
//! per-device names. The parent's surface guard serializes lookup,
//! rendering and removal from either endpoint's final Release.
use super::*;
use alloc::vec::Vec;
use deados_bindings::ddraw::Material as Record;

const MATERIAL1: [u8; 16] = guid(0x4417c144_33ad_11cf_816f_0000c020156e);
const MATERIAL2: [u8; 16] = guid(0x93281503_8cf8_11d0_89ab_00a0c9054129);
const MATERIAL3: [u8; 16] = guid(0xca9c46f4_d3c5_11d1_b75a_00600852b312);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Resource {
    Texture(*mut Surface),
    Material(*mut Object),
}
struct Entry {
    device: *mut HalDevice,
    resource: Resource,
    name: u32,
}

#[derive(Default)]
pub(in crate::ddraw) struct Handles {
    entries: Vec<Entry>,
    last: u32,
}
impl Handles {
    fn lookup(&self, device: *mut HalDevice, name: u32) -> Option<Resource> {
        if name == 0 {
            return None;
        }
        self.entries
            .iter()
            .find(|e| e.device == device && e.name == name)
            .map(|e| e.resource)
    }
    fn register(&mut self, device: *mut HalDevice, resource: Resource) -> Result<u32, i32> {
        if let Some(e) = self
            .entries
            .iter()
            .find(|e| e.device == device && e.resource == resource)
        {
            return Ok(e.name);
        }
        self.entries.try_reserve(1).map_err(|_| MEMORY)?;
        let name = self.next_name()?;
        self.entries.push(Entry {
            device,
            resource,
            name,
        });
        Ok(name)
    }

    // Matrices share the parent's name space with materials and textures.
    // Allocate the name after reserving the object's storage under the guard.
    pub(in crate::ddraw::seven::three::dx6) fn next_name(&mut self) -> Result<u32, i32> {
        self.last = self.last.checked_add(1).ok_or(MEMORY)?;
        Ok(self.last)
    }
}

// Callers hold the parent guard. Entries never outlive either endpoint.
pub(in crate::ddraw::seven::three) unsafe fn remove_device(p: *mut HalDevice) {
    unsafe {
        (*(*(*(*p).target).owner).handles.get())
            .entries
            .retain(|e| e.device != p)
    }
}
pub(in crate::ddraw::seven) unsafe fn remove_texture(tex: *mut Surface) {
    unsafe {
        (*(*(*tex).owner).handles.get())
            .entries
            .retain(|e| e.resource != Resource::Texture(tex))
    }
}

unsafe fn resource(p: *mut HalDevice, name: u32) -> Option<Resource> {
    unsafe { (*(*(*(*p).target).owner).handles.get()).lookup(p, name) }
}
unsafe fn register(
    p: *mut HalDevice,
    parent: *mut Device,
    iid: [u8; 16],
    item: Resource,
    out: *mut u32,
) -> i32 {
    if p.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        let table = match iid {
            MATERIAL1 => execute::DEVICE_TABLE.as_ptr(),
            MATERIAL2 | TEXTURE2 => DEVICE_TABLE.as_ptr(),
            _ => dx6::DEVICE_TABLE.as_ptr(),
        };
        if (*p).table != table || (*(*p).target).owner != parent {
            return INVALID;
        }
        let _guard = (*(*p).target).guard();
        match (*(*parent).handles.get()).register(p, item) {
            Ok(name) => {
                out.write_unaligned(name);
                0
            }
            Err(hr) => hr,
        }
    }
}

pub(in crate::ddraw::seven::three::dx6) unsafe extern "system" fn texture_handle(
    this: Texture,
    p: *mut HalDevice,
    out: *mut u32,
) -> i32 {
    unsafe {
        let tex = surface_of(this);
        if (*tex).version != surface::Version::One || (*tex).desc.caps[0] & surface::TEXTURE == 0 {
            return INVALID;
        }
        register(p, (*tex).owner, TEXTURE2, Resource::Texture(tex), out)
    }
}

// A removed texture invalidates its name immediately. Lazy unbinding also
// clears the renderer's cached upload before sampling a replacement.
pub(in crate::ddraw::seven::three) unsafe fn bound_texture(
    p: *mut HalDevice,
    r: &mut Renderer,
) -> Result<*mut Surface, i32> {
    unsafe {
        let name = (*p).texture_handle;
        if name != 0 {
            if let Some(Resource::Texture(tex)) = resource(p, name) {
                return Ok(tex);
            }
            let hr = r.unbind(0);
            if hr != 0 {
                return Err(hr);
            }
            (*p).texture_handle = 0;
        }
    }
    Ok(ptr::null_mut())
}

pub(super) unsafe fn get_binding(p: *mut HalDevice, out: *mut u32) -> i32 {
    unsafe {
        with_target(p, |r, _| {
            if let Err(hr) = bound_texture(p, r) {
                return hr;
            }
            out.write_unaligned((*p).texture_handle);
            0
        })
    }
}
pub(super) unsafe fn set_binding(p: *mut HalDevice, name: u32) -> i32 {
    unsafe {
        with_target(p, |r, _| {
            if name != 0 && !matches!(resource(p, name), Some(Resource::Texture(_))) {
                return INVALID;
            }
            if (*p).texture_handle == name {
                return 0;
            }
            let hr = r.unbind(0);
            if hr == 0 {
                (*p).texture_handle = name;
            }
            hr
        })
    }
}

#[repr(C)]
pub(in crate::ddraw::seven::three::dx6) struct Object {
    table: *const Method,
    refs: AtomicU32,
    parent: *mut Device,
    iid: [u8; 16],
    data: Record,
}

static ORIGINAL: [Method; 9] = table!(
    identify_material,
    retain_material,
    release_material,
    no2,
    set,
    get,
    get_handle,
    no1,
    no1
);
pub(in crate::ddraw::seven::three::dx6) unsafe extern "system" fn create_material1(
    this: Api,
    out: *mut *mut Object,
    outer: Handle,
) -> i32 {
    unsafe { create(execute::parent(this), MATERIAL1, out, outer) }
}
static METHODS: [Method; 6] = table!(
    identify_material,
    retain_material,
    release_material,
    set,
    get,
    get_handle
);
pub(super) unsafe extern "system" fn create_material2(
    this: Api,
    out: *mut *mut Object,
    outer: Handle,
) -> i32 {
    unsafe { create(parent(this), MATERIAL2, out, outer) }
}
pub(in crate::ddraw::seven::three::dx6) unsafe extern "system" fn create_material3(
    this: Api,
    out: *mut *mut Object,
    outer: Handle,
) -> i32 {
    unsafe { create(owner(this), MATERIAL3, out, outer) }
}
unsafe fn create(parent: *mut Device, iid: [u8; 16], out: *mut *mut Object, outer: Handle) -> i32 {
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
                table: if iid == MATERIAL1 {
                    ORIGINAL.as_ptr()
                } else {
                    METHODS.as_ptr()
                },
                refs: AtomicU32::new(1),
                parent,
                iid,
                data: Record {
                    size: size_of::<Record>() as u32,
                    ..Default::default()
                },
            },
            out,
        );
        if hr == 0 {
            hold(parent);
        }
        hr
    }
}
unsafe extern "system" fn identify_material(
    m: *mut Object,
    iid: *const [u8; 16],
    out: *mut *mut Object,
) -> i32 {
    if iid.is_null() || out.is_null() {
        return INVALID;
    }
    unsafe {
        out.write(ptr::null_mut());
        let id = iid.read_unaligned();
        if id != IUNKNOWN && id != (*m).iid {
            return NO_INTERFACE;
        }
        retain_material(m);
        out.write(m);
    }
    0
}
unsafe extern "system" fn retain_material(m: *mut Object) -> u32 {
    unsafe { (*m).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe fn guard(m: *mut Object) -> crate::d3d9::Guard {
    unsafe { crate::d3d9::Guard::new(&raw const (*(*m).parent).surface_lock) }
}
unsafe extern "system" fn release_material(m: *mut Object) -> u32 {
    unsafe {
        let parent = (*m).parent;
        let guard = guard(m);
        let n = (*m).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if n == 0 {
            (*(*parent).handles.get())
                .entries
                .retain(|e| e.resource != Resource::Material(m));
            drop(guard);
            destroy(m);
            unhold(parent);
        }
        n
    }
}
unsafe extern "system" fn set(m: *mut Object, input: *const Record) -> i32 {
    if input.is_null() || unsafe { (*input).size } as usize != size_of::<Record>() {
        return INVALID;
    }
    unsafe {
        let data = input.read();
        if data.texture != 0 || data.ramp_size != 0 {
            return UNSUPPORTED;
        }
        let _guard = guard(m);
        (*m).data = data;
    }
    0
}
unsafe extern "system" fn get(m: *mut Object, out: *mut Record) -> i32 {
    if out.is_null() || unsafe { (*out).size } as usize != size_of::<Record>() {
        return INVALID;
    }
    unsafe {
        let _guard = guard(m);
        out.write((*m).data);
    }
    0
}
unsafe extern "system" fn get_handle(m: *mut Object, dev: *mut HalDevice, out: *mut u32) -> i32 {
    unsafe { register(dev, (*m).parent, (*m).iid, Resource::Material(m), out) }
}

pub(in crate::ddraw::seven::three::dx6) unsafe fn material(
    p: *mut HalDevice,
    name: u32,
) -> Option<Record> {
    match unsafe { resource(p, name) } {
        Some(Resource::Material(m)) => Some(unsafe { (*m).data }),
        _ => None,
    }
}
pub(in crate::ddraw::seven::three::dx6) unsafe extern "system" fn get_light_state(
    p: *mut HalDevice,
    kind: u32,
    out: *mut u32,
) -> i32 {
    if out.is_null() {
        return INVALID;
    }
    unsafe {
        match kind {
            1 => with_target(p, |_, _| {
                let name = (*p).material_handle;
                out.write_unaligned(if material(p, name).is_some() { name } else { 0 });
                0
            }),
            2 => get_state(p, 139, out),
            _ => UNSUPPORTED,
        }
    }
}
pub(in crate::ddraw::seven::three::dx6) unsafe extern "system" fn set_light_state(
    p: *mut HalDevice,
    kind: u32,
    value: u32,
) -> i32 {
    unsafe {
        match kind {
            1 => with_target(p, |r, _| {
                let color = if value == 0 {
                    Material::default()
                } else if let Some(m) = material(p, value) {
                    m.color
                } else {
                    return INVALID;
                };
                let hr = r.set_material(&color);
                if hr == 0 {
                    (*p).material_handle = value;
                }
                hr
            }),
            2 => set_state(p, 139, value),
            _ => UNSUPPORTED,
        }
    }
}
