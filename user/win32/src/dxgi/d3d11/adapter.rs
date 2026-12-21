//! IDXGIDevice shares the ID3D11Device identity and owns one adapter reference.
use super::*;
use crate::dxgi;

const DXGI_DEVICE: Guid = guid(0x54ec77fa_1377_44e6_8c32_88fd5f44c84c);

#[repr(C)]
pub(super) struct DxgiDevice {
    table: *const Method,
    pub(super) device: *mut Device,
    adapter: This,
}

impl DxgiDevice {
    pub(super) unsafe fn new(api: Api, requested: Handle) -> Result<Self, i32> {
        let adapter = if api != Api::Eleven {
            ptr::null_mut()
        } else if requested == 0 {
            // WARP selects the render-only adapter, never the display adapter.
            unsafe { render_adapter()? }
        } else {
            let a = requested as This;
            // SAFETY: the caller supplies a live IDXGIAdapter. Only read the
            // COM vtable pointer until we recognize our own adapter layout.
            unsafe {
                if a.cast::<*const Method>().read() != dxgi::ADAPTER_METHODS.as_ptr()
                    || !(*a).software
                {
                    return Err(UNSUPPORTED);
                }
                dxgi::add(a);
            }
            a
        };
        Ok(Self {
            table: METHODS.as_ptr(),
            device: ptr::null_mut(),
            adapter,
        })
    }

    pub(super) unsafe fn factory(&self, out: dxgi::Out) -> i32 {
        if self.adapter.is_null() {
            // D3D10 devices still use an independent factory.
            unsafe { dxgi::CreateDXGIFactory1(&dxgi::FACTORY1, out) }
        } else {
            unsafe { dxgi::parent(self.adapter, &dxgi::FACTORY1, out) }
        }
    }
}

impl Drop for DxgiDevice {
    fn drop(&mut self) {
        if !self.adapter.is_null() {
            unsafe { dxgi::release(self.adapter) };
        }
    }
}

unsafe fn render_adapter() -> Result<This, i32> {
    let mut factory = ptr::null_mut();
    unsafe {
        let hr = dxgi::CreateDXGIFactory1(&dxgi::FACTORY1, &mut factory);
        if hr != 0 {
            return Err(hr);
        }
        let mut result = Err(UNSUPPORTED);
        for i in 0..(*factory).count {
            let mut adapter = ptr::null_mut();
            let hr = dxgi::enumerate(factory, i, &mut adapter);
            if hr != 0 {
                result = Err(hr);
                break;
            }
            if (*adapter).software {
                result = Ok(adapter);
                break;
            }
            dxgi::release(adapter);
        }
        dxgi::release(factory);
        result
    }
}

pub(super) unsafe extern "system" fn device_query(
    d: *mut Device,
    id: *const Guid,
    out: *mut *mut Device,
) -> i32 {
    unsafe {
        if !out.is_null()
            && !id.is_null()
            && (*d).api == Api::Eleven
            && matches!(id.read(), DXGI_DEVICE | dxgi::OBJECT)
        {
            add(d);
            out.write((&raw mut (*d).dxgi).cast());
            return 0;
        }
        query(d, id, out)
    }
}

unsafe extern "system" fn query_dxgi(
    this: *mut DxgiDevice,
    id: *const Guid,
    out: *mut *mut Device,
) -> i32 {
    unsafe { device_query((*this).device, id, out) }
}
unsafe extern "system" fn retain(this: *mut DxgiDevice) -> u32 {
    unsafe { add((*this).device) }
}
unsafe extern "system" fn release_dxgi(this: *mut DxgiDevice) -> u32 {
    unsafe { release((*this).device) }
}
unsafe extern "system" fn parent(this: *mut DxgiDevice, id: *const Guid, out: dxgi::Out) -> i32 {
    unsafe { dxgi::query((*this).adapter, id, out) }
}
unsafe extern "system" fn get_adapter(this: *mut DxgiDevice, out: dxgi::Out) -> i32 {
    if out.is_null() {
        return ARG;
    }
    unsafe { parent(this, &dxgi::ADAPTER, out) }
}
unsafe extern "system" fn create_surface(
    _: *mut DxgiDevice,
    _: *const c_void,
    count: u32,
    _: u32,
    _: *const c_void,
    surfaces: *mut *mut c_void,
) -> i32 {
    if !surfaces.is_null() {
        // The SDK requires an output array of NumSurfaces pointers.
        unsafe { surfaces.write_bytes(0, count as usize) };
    }
    UNSUPPORTED
}

// SDK dxgi.h, IDXGIObject followed by the five IDXGIDevice methods.
static METHODS: [Method; 12] = [
    Method(query_dxgi as _),
    Method(retain as _),
    Method(release_dxgi as _),
    Method(dxgi::set_data as _),
    Method(dxgi::set_interface as _),
    Method(dxgi::get_data as _),
    Method(parent as _),
    Method(get_adapter as _),
    Method(create_surface as _),
    Method(tables::unsupported4 as _), // QueryResourceResidency
    Method(tables::unsupported2 as _), // SetGPUThreadPriority
    Method(tables::unsupported2 as _), // GetGPUThreadPriority
];
