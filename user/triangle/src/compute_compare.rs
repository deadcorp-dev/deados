//! Fixed D3D11 compute workload shared by Windows WARP and the private
//! DeadOS benchmark. Slots and records follow the x64 Windows SDK d3d11.h.
use crate::compute_cases::{CASES, Case, GUARD};
use alloc::{format, string::String, vec};
use core::{
    mem::offset_of,
    ptr::{null, null_mut},
};
use win32::Handle;
type TestResult<T> = Result<T, String>;

#[macro_use]
#[path = "../../dxdiag/src/graphics/com.rs"]
mod com;
use com::{Com, check};

#[repr(C)]
struct Transfer {
    data: *const u32,
    pitch: u32,
    slice: u32,
}

const _: () = {
    // D3D11_SUBRESOURCE_DATA and D3D11_MAPPED_SUBRESOURCE.
    assert!(size_of::<Transfer>() == 16 && offset_of!(Transfer, pitch) == 8);
    assert!(size_of::<Handle>() == 8);
};

#[link(name = "d3d11", kind = "raw-dylib")]
unsafe extern "system" {
    fn D3D11CreateDevice(
        adapter: Handle,
        driver: u32,
        software: Handle,
        flags: u32,
        levels: *const u32,
        count: u32,
        sdk: u32,
        device: *mut Handle,
        level: *mut u32,
        context: *mut Handle,
    ) -> i32;
}

fn output(label: &str, call: impl FnOnce(*mut Handle) -> i32) -> TestResult<Com> {
    let mut ptr = null_mut();
    let hr = call(&mut ptr);
    let obj = Com::new(ptr);
    check(label, hr)?;
    obj
}

struct Device {
    context: Com,
    device: Com,
}

impl Device {
    fn create() -> TestResult<Self> {
        let (mut d, mut c, mut level) = (null_mut(), null_mut(), 0);
        // SAFETY: explicit 10_1 profile, WARP, single-threaded context.
        let hr = unsafe {
            D3D11CreateDevice(
                null_mut(),
                5,
                null_mut(),
                1,
                &0xa100,
                1,
                7,
                &mut d,
                &mut level,
                &mut c,
            )
        };
        let device = (!d.is_null()).then(|| Com(d));
        let context = (!c.is_null()).then(|| Com(c));
        check("D3D11CreateDevice", hr)?;
        if level != 0xa100 {
            return Err("unexpected device profile".into());
        }
        Ok(Self {
            device: device.ok_or("missing device")?,
            context: context.ok_or("missing context")?,
        })
    }

    fn buffer(&self, bind: u32, stride: u32, words: &[u32]) -> TestResult<Com> {
        let d = &self.device;
        let staging = bind == 0;
        let misc = match bind {
            8 | 128 if stride == 0 => 0x20, // BUFFER_ALLOW_RAW_VIEWS
            8 | 128 => 0x40,                // BUFFER_STRUCTURED
            _ => 0,
        };
        let bytes = u32::try_from(size_of_val(words)).map_err(|_| "oversized buffer")?;
        let desc = [
            bytes,
            if staging { 3 } else { 0 },
            bind,
            if staging { 0x20000 } else { 0 },
            misc,
            stride,
        ];
        let init = Transfer {
            data: words.as_ptr(),
            pitch: 0,
            slice: 0,
        };
        // SAFETY: the six DWORD descriptor describes the entire live slice.
        output("CreateBuffer", |out| unsafe {
            method!(d,3,(*const u32,*const Transfer,*mut Handle)->i32)(
                d.0,
                desc.as_ptr(),
                if staging { null() } else { &init },
                out,
            )
        })
    }

    fn view(&self, buffer: &Com, output_view: bool, raw: bool, words: usize) -> TestResult<Com> {
        let d = &self.device;
        // Raw SRV uses BUFFEREX and raw UAV uses BUFFER. Both specify
        // R32_TYPELESS and count DWORDs. Structured views use defaults.
        let desc = [
            39u32,
            if output_view { 1 } else { 11 },
            0,
            words as u32,
            1,
            0,
        ];
        let ptr = if raw { desc.as_ptr() } else { null() };
        let (slot, label) = if output_view {
            (8, "CreateUnorderedAccessView")
        } else {
            (7, "CreateShaderResourceView")
        };
        // SAFETY: the UAV reads five DWORDs and the SRV reads six.
        output(label, |out| unsafe {
            method!(d,slot,(Handle,*const u32,*mut Handle)->i32)(d.0, buffer.0, ptr, out)
        })
    }

    fn dispatch(&self, case: Case) -> TestResult<()> {
        let (d, c) = (&self.device, &self.context);
        let code = case.code();
        // SAFETY: the shader bytes are immutable SDK compiler output.
        let shader = output("CreateComputeShader", |out| unsafe {
            method!(d,18,(*const u8,usize,Handle,*mut Handle)->i32)(
                d.0,
                code.as_ptr(),
                code.len(),
                null_mut(),
                out,
            )
        })?;
        let data = case.data();
        let stride = case.stride();
        let raw = stride == 0;
        let input = |words: &[u32]| {
            let buffer = self.buffer(8, stride, words)?;
            self.view(&buffer, false, raw, words.len())
        };
        let a = input(&data.a)?;
        let b = (!data.b.is_empty()).then(|| input(&data.b)).transpose()?;
        let views = [a.0, b.as_ref().map_or(null_mut(), |view| view.0)];
        let cb = self.buffer(4, 0, &data.cb)?;
        let init = vec![GUARD; data.expected.len()];
        let target = self.buffer(128, stride, &init)?;
        let uav = self.view(&target, true, raw, init.len())?;
        let stage = self.buffer(0, 0, &init)?;
        let mut mapped = Transfer {
            data: null(),
            pitch: 0,
            slice: 0,
        };
        // SAFETY: the immediate context owns the bindings until ClearState.
        // Copy and map use equal-sized buffers and subresource zero.
        unsafe {
            method!(c,69,(Handle,*const Handle,u32)->())(c.0, shader.0, null(), 0);
            method!(c,67,(u32,u32,*const Handle)->())(c.0, 0, 2, views.as_ptr());
            method!(c,68,(u32,u32,*const Handle,*const u32)->())(c.0, 0, 1, &uav.0, null());
            method!(c,71,(u32,u32,*const Handle)->())(c.0, 0, 1, &cb.0);
            let [x, y] = case.groups();
            method!(c,41,(u32,u32,u32)->())(c.0, x, y, 1);
            method!(c,110,()->())(c.0);
            check("Dispatch status", method!(d,39,()->i32)(d.0))?;
            method!(c,47,(Handle,Handle)->())(c.0, stage.0, target.0);
            check(
                "Map",
                method!(c,14,(Handle,u32,u32,u32,*mut Transfer)->i32)(
                    c.0,
                    stage.0,
                    0,
                    1,
                    0,
                    &mut mapped,
                ),
            )?;
        }
        let mut result = Ok(());
        if mapped.data.is_null() {
            result = Err("empty staging mapping".into());
        } else {
            for (i, &expected) in data.expected.iter().enumerate() {
                // SAFETY: mapping is live and covers exactly init.len() DWORDs.
                let actual = unsafe { mapped.data.add(i).read_unaligned() };
                if actual != expected {
                    result = Err(format!("word {i} expected {expected:08x} got {actual:08x}"));
                    break;
                }
            }
        }
        // SAFETY: every successful map is paired, including failed comparisons.
        unsafe { method!(c,15,(Handle,u32)->())(c.0, stage.0, 0) };
        result
    }
}

pub fn compare(
    include_linked: bool,
    mut verified: impl FnMut(Case) -> TestResult<()>,
) -> TestResult<()> {
    let gpu = Device::create()?;
    for case in CASES {
        if !include_linked && case.linked() {
            continue;
        }
        gpu.dispatch(case)
            .and_then(|()| verified(case))
            .map_err(|reason| format!("{} {reason}", case.name()))?;
    }
    Ok(())
}
