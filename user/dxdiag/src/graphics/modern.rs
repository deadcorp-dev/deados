//! Windowed DXGI tests using the SDK's d3d10.h, d3d10_1.h, d3d11.h and
//! dxgi.h interfaces. D3D10.x has one device. D3D11 splits commands off
//! into an immediate context. Their resource and shader lifetimes overlap.
mod compute;
mod render;

use super::{
    Api, Report, TestResult,
    com::{Com, check},
    evidence, scene,
};
use alloc::{format, string::String};
pub(super) use compute::{WORDS, compute};
use core::{
    ffi::c_void,
    mem::offset_of,
    ptr::{null, null_mut},
};
pub(super) use render::Pipeline;
use win32::Handle;

const WARP: u32 = 5;
const LEVEL_10_0: u32 = 0xa000;
const LEVEL_10_1: u32 = 0xa100;
const RGBA8: u32 = 28;
const STAGING: u32 = 3;
const READ: u32 = 0x20000;

#[repr(C)]
struct ChainDesc {
    width: u32,
    height: u32,
    refresh: [u32; 2],
    format: u32,
    scan: u32,
    scaling: u32,
    samples: [u32; 2],
    usage: u32,
    count: u32,
    window: Handle,
    windowed: i32,
    effect: u32,
    flags: u32,
}
#[repr(C)]
struct Initial {
    data: *const u8,
    pitch: u32,
    slice_pitch: u32,
}
#[repr(C)]
struct Mapped {
    data: *const u8,
    row: u32,
    slice: u32,
}
const _: () = {
    assert!(
        size_of::<ChainDesc>() == 72
            && offset_of!(ChainDesc, window) == 48
            && offset_of!(ChainDesc, flags) == 64
    );
    assert!(size_of::<Initial>() == 16 && offset_of!(Initial, pitch) == 8);
    assert!(size_of::<Mapped>() == 16 && offset_of!(Mapped, row) == 8);
};

#[link(name = "d3d10", kind = "raw-dylib")]
unsafe extern "system" {
    fn D3D10CreateDeviceAndSwapChain(
        adapter: Handle,
        driver: u32,
        software: Handle,
        flags: u32,
        sdk: u32,
        desc: *mut ChainDesc,
        chain: *mut Handle,
        device: *mut Handle,
    ) -> i32;
}
#[link(name = "d3d10_1", kind = "raw-dylib")]
unsafe extern "system" {
    fn D3D10CreateDeviceAndSwapChain1(
        adapter: Handle,
        driver: u32,
        software: Handle,
        flags: u32,
        level: u32,
        sdk: u32,
        desc: *mut ChainDesc,
        chain: *mut Handle,
        device: *mut Handle,
    ) -> i32;
}
#[link(name = "d3d11", kind = "raw-dylib")]
unsafe extern "system" {
    fn D3D11CreateDeviceAndSwapChain(
        adapter: Handle,
        driver: u32,
        software: Handle,
        flags: u32,
        levels: *const u32,
        count: u32,
        sdk: u32,
        desc: *const ChainDesc,
        chain: *mut Handle,
        device: *mut Handle,
        level: *mut u32,
        context: *mut Handle,
    ) -> i32;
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

fn output(stage: &str, create: impl FnOnce(*mut Handle) -> i32) -> TestResult<Com> {
    let mut raw = null_mut();
    check(stage, create(&mut raw))?;
    Com::new(raw)
}

struct Device {
    device: Com,
    immediate: Option<Com>,
}

impl Device {
    fn create(
        api: Api,
        desc: Option<&mut ChainDesc>,
        renderer: &mut String,
    ) -> TestResult<(Self, Option<Com>)> {
        let (mut device, mut ctx, mut chain) = (null_mut(), null_mut(), null_mut());
        let mut level = 0;
        let sd = desc.map_or(null_mut(), |p| p as *mut ChainDesc);
        // Request the explicit profiles the private DeadOS runtime implements.
        // WARP is the creation selector, not evidence of a particular driver.
        let hr = unsafe {
            match api {
                Api::D3D10 => D3D10CreateDeviceAndSwapChain(
                    null_mut(),
                    WARP,
                    null_mut(),
                    1,
                    29,
                    sd,
                    &mut chain,
                    &mut device,
                ),
                Api::D3D101 => D3D10CreateDeviceAndSwapChain1(
                    null_mut(),
                    WARP,
                    null_mut(),
                    1,
                    LEVEL_10_1,
                    32,
                    sd,
                    &mut chain,
                    &mut device,
                ),
                Api::D3D11 => D3D11CreateDeviceAndSwapChain(
                    null_mut(),
                    WARP,
                    null_mut(),
                    1,
                    &LEVEL_10_1,
                    1,
                    7,
                    sd,
                    &mut chain,
                    &mut device,
                    &mut level,
                    &mut ctx,
                ),
                Api::Compute => D3D11CreateDevice(
                    null_mut(),
                    WARP,
                    null_mut(),
                    1,
                    &LEVEL_10_1,
                    1,
                    7,
                    &mut device,
                    &mut level,
                    &mut ctx,
                ),
                _ => unreachable!(),
            }
        };
        let device = (!device.is_null()).then(|| Com(device));
        let immediate = (!ctx.is_null()).then(|| Com(ctx));
        let swap = (!chain.is_null()).then(|| Com(chain));
        if hr as u32 == 0x887a0004 {
            return Err("Unavailable in this runtime (DXGI_ERROR_UNSUPPORTED)".into());
        }
        check("CreateDevice", hr)?;
        let device = device.ok_or("Missing device")?;
        if immediate.is_some() != matches!(api, Api::D3D11 | Api::Compute) {
            return Err("Unexpected device context".into());
        }
        let actual = unsafe {
            match api {
                Api::D3D10 => LEVEL_10_0,
                Api::D3D101 => method!(device,100,()->u32)(device.0),
                _ => method!(device,37,()->u32)(device.0),
            }
        };
        if actual
            != if api == Api::D3D10 {
                LEVEL_10_0
            } else {
                LEVEL_10_1
            }
            || (immediate.is_some() && level != actual)
        {
            return Err("Unexpected feature profile".into());
        }
        *renderer = format!(
            "DeadOS test device ({} profile)",
            if actual == LEVEL_10_0 { "10_0" } else { "10_1" }
        );
        Ok((Self { device, immediate }, swap))
    }

    fn ctx(&self) -> &Com {
        self.immediate.as_ref().unwrap_or(&self.device)
    }

    // Only select between slots with the same ABI.
    fn slot(&self, ten: usize, eleven: usize) -> usize {
        if self.immediate.is_some() {
            eleven
        } else {
            ten
        }
    }
    fn status(&self) -> TestResult<()> {
        let d = &self.device;
        check("GetDeviceRemovedReason", unsafe {
            method!(d,self.slot(63,39),()->i32)(d.0)
        })
    }
    fn clear(&self) {
        let c = self.ctx();
        unsafe { method!(c,self.slot(69,110),()->())(c.0) }
    }

    fn buffer(
        &self,
        bytes: u32,
        bind: u32,
        structured: bool,
        initial: Option<&[u32]>,
    ) -> TestResult<Com> {
        let d = &self.device;
        // The D3D10 buffer descriptor ends at MiscFlags, before StructureByteStride.
        let desc = [
            bytes,
            if bind == 0 { STAGING } else { 0 },
            bind,
            if bind == 0 { READ } else { 0 },
            if structured { 0x40 } else { 0 },
            if structured { 4 } else { 0 },
        ];
        let init = initial.map(|words| Initial {
            data: words.as_ptr().cast(),
            pitch: 0,
            slice_pitch: 0,
        });
        if initial.is_some_and(|s| size_of_val(s) != bytes as usize) {
            return Err("Buffer size mismatch".into());
        }
        output("CreateBuffer", |out| unsafe {
            method!(d,self.slot(71,3),(*const u32,*const Initial,*mut Handle)->i32)(
                d.0,
                desc.as_ptr(),
                init.as_ref().map_or(null(), |v| v),
                out,
            )
        })
    }

    fn view(&self, resource: &Com, kind: View) -> TestResult<Com> {
        let d = &self.device;
        let (name, slot) = match kind {
            View::Color => ("CreateRenderTargetView", self.slot(76, 9)),
            View::Depth => ("CreateDepthStencilView", self.slot(77, 10)),
            View::Input => ("CreateShaderResourceView", 7),
            View::Output => ("CreateUnorderedAccessView", 8),
        };
        output(name, |out| unsafe {
            method!(d,slot,(Handle,*const c_void,*mut Handle)->i32)(d.0, resource.0, null(), out)
        })
    }

    fn shader(&self, stage: Stage, code: &[u8]) -> TestResult<Com> {
        let d = &self.device;
        let (name, slot) = match stage {
            Stage::Vertex => ("CreateVertexShader", self.slot(79, 12)),
            Stage::Pixel => ("CreatePixelShader", self.slot(82, 15)),
            Stage::Compute => ("CreateComputeShader", 18),
        };
        output(name, |out| unsafe {
            if self.immediate.is_some() {
                method!(d,slot,(*const u8,usize,Handle,*mut Handle)->i32)(
                    d.0,
                    code.as_ptr(),
                    code.len(),
                    null_mut(),
                    out,
                )
            } else {
                method!(d,slot,(*const u8,usize,*mut Handle)->i32)(
                    d.0,
                    code.as_ptr(),
                    code.len(),
                    out,
                )
            }
        })
    }

    fn read<T>(
        &self,
        staging: &Com,
        source: &Com,
        inspect: impl FnOnce(&Mapped) -> TestResult<T>,
    ) -> TestResult<T> {
        let c = self.ctx();
        let mut data = Mapped {
            data: null(),
            row: 0,
            slice: 0,
        };
        unsafe {
            method!(c,self.slot(33,47),(Handle,Handle)->())(c.0, staging.0, source.0);
            self.status()?;
            let hr = if self.immediate.is_some() {
                method!(c,14,(Handle,u32,u32,u32,*mut Mapped)->i32)(
                    c.0, staging.0, 0, 1, 0, &mut data,
                )
            } else {
                // ID3D10Texture2D::Map returns the pointer and row pitch only.
                method!(staging,10,(u32,u32,u32,*mut Mapped)->i32)(staging.0, 0, 1, 0, &mut data)
            };
            check("Map", hr)?;
            let result = if data.data.is_null() {
                Err("Empty staging map".into())
            } else {
                inspect(&data)
            };
            if self.immediate.is_some() {
                method!(c,15,(Handle,u32)->())(c.0, staging.0, 0);
            } else {
                method!(staging,11,(u32)->())(staging.0, 0);
            }
            self.status()?;
            result
        }
    }
}

enum View {
    Color,
    Depth,
    Input,
    Output,
}
enum Stage {
    Vertex,
    Pixel,
    Compute,
}
