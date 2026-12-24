//! D3D10 resources map through their own vtable. Keep the smaller
//! descriptors separate from D3D11 stride and depth-pitch fields.
use super::*;

const RESOURCE10: Guid = guid(0x9b7e4c01_342c_4106_a19f_4f2704f689f0);
const BUFFER10: Guid = guid(0x9b7e4c02_342c_4106_a19f_4f2704f689f0);
const TEXTURE1D10: Guid = guid(0x9b7e4c03_342c_4106_a19f_4f2704f689f0);
const VOLUME10: Guid = guid(0x9b7e4c05_342c_4106_a19f_4f2704f689f0);
const TEXTURE10: Guid = guid(0x9b7e4c04_342c_4106_a19f_4f2704f689f0);

pub(super) fn supports(desc: Desc, id: Guid) -> bool {
    matches!(id, TEN_CHILD | RESOURCE10)
        || id
            == match desc {
                Desc::Buffer(_) => BUFFER10,
                Desc::Line(_) => TEXTURE1D10,
                Desc::Texture(_) => TEXTURE10,
                Desc::Volume(_) => VOLUME10,
            }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(in crate::dxgi::d3d11) struct Buffer10 {
    bytes: u32,
    usage: u32,
    bind: u32,
    cpu: u32,
    misc: u32,
}

#[repr(C)]
pub(in crate::dxgi::d3d11) struct Mapped10 {
    data: *mut u8,
    pitch: u32,
}

const _: () = {
    assert!(size_of::<Buffer10>() == 20 && core::mem::offset_of!(Buffer10, misc) == 16);
    let p = size_of::<usize>();
    assert!(size_of::<Mapped10>() == 2 * p && core::mem::offset_of!(Mapped10, pitch) == p);
};

pub(in crate::dxgi::d3d11) unsafe extern "system" fn buffer10(
    d: *mut Device,
    desc: *const Buffer10,
    init: *const Data,
    out: *mut *mut Resource,
) -> i32 {
    unsafe {
        if !out.is_null() {
            out.write(ptr::null_mut());
        }
        let Some(&b) = desc.as_ref() else { return ARG };
        if b.misc != 0 {
            return UNSUPPORTED;
        }
        let converted = BufferDesc {
            bytes: b.bytes,
            usage: b.usage,
            bind: b.bind,
            cpu: b.cpu,
            misc: 0,
            stride: 0,
        };
        buffer(d, &converted, init, out)
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn buffer_desc10(
    r: *mut Resource,
    out: *mut Buffer10,
) {
    unsafe {
        if let Desc::Buffer(b) = (*r).desc {
            out.write(Buffer10 {
                bytes: b.bytes,
                usage: b.usage,
                bind: b.bind,
                cpu: b.cpu,
                misc: b.misc,
            });
        }
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn map_buffer10(
    r: *mut Resource,
    kind: u32,
    flags: u32,
    out: *mut *mut u8,
) -> i32 {
    if out.is_null() {
        return ARG;
    }
    unsafe {
        let mut data = core::mem::MaybeUninit::uninit();
        let hr = map(
            &raw mut (*(*r).device).context,
            r,
            0,
            kind,
            flags,
            data.as_mut_ptr(),
        );
        if hr == 0 {
            out.write(data.assume_init().bytes);
        }
        hr
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn map_texture10(
    r: *mut Resource,
    index: u32,
    kind: u32,
    flags: u32,
    out: *mut c_void,
) -> i32 {
    if out.is_null() {
        return ARG;
    }
    unsafe {
        let mut data = core::mem::MaybeUninit::uninit();
        let hr = map(
            &raw mut (*(*r).device).context,
            r,
            index,
            kind,
            flags,
            data.as_mut_ptr(),
        );
        if hr == 0 {
            let data = data.assume_init();
            // The Texture1D slot writes one pointer. Only 2D and 3D
            // mappings return a row pitch, and only 3D has a depth pitch.
            if matches!((*r).desc, Desc::Line(_)) {
                out.cast::<*mut u8>().write(data.bytes);
                return hr;
            }
            if matches!((*r).desc, Desc::Volume(_)) {
                out.cast::<Data>().write(data);
                return hr;
            }
            out.cast::<Mapped10>().write(Mapped10 {
                data: data.bytes,
                pitch: data.pitch,
            });
        }
        hr
    }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn unmap_buffer10(r: *mut Resource) {
    unsafe { unmap_texture10(r, 0) }
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn unmap_texture10(r: *mut Resource, index: u32) {
    unsafe { unmap(&raw mut (*(*r).device).context, r, index) }
}
