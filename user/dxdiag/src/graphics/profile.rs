//! The interactive preview and the unattended hardware check share the
//! device creation, draw calls, sample positions and readback checks.
use super::{Activity, TestResult, Timing, d3d, gl, modern, scene};
use alloc::string::String;
use win32::{GetClientRect, Handle, Rect};

#[derive(Clone, Copy, PartialEq)]
pub enum Api {
    D3D9,
    Gl,
    D3D10,
    D3D101,
    D3D11,
    Compute,
    D3D9Indexed,
    Gl20,
    Gl30,
    Gl31,
}
pub const APIS: [Api; 10] = [
    Api::D3D9,
    Api::Gl,
    Api::D3D10,
    Api::D3D101,
    Api::D3D11,
    Api::Compute,
    Api::D3D9Indexed,
    Api::Gl20,
    Api::Gl30,
    Api::Gl31,
];

#[derive(Default)]
pub struct Report {
    pub(super) result: String,
    pub(super) renderer: String,
    pub(super) activity: Option<Activity>,
    pub(super) timed_activity: Option<Activity>,
    pub(super) timing: Option<Timing>,
    pub(super) checks: u32,
    pub(super) frames: u64,
    pub(super) elapsed: u64,
    pub(super) cancelled: bool,
    pub(super) compute: Option<(usize, bool)>,
}

pub(super) enum Renderer {
    D3D9(d3d::Device),
    Gl(gl::Context),
    Modern(modern::Pipeline),
}

impl Renderer {
    pub(super) fn new(api: Api, window: Handle, name: &mut String) -> TestResult<(Self, [i32; 2])> {
        let mut rect = Rect::default();
        if unsafe { GetClientRect(window, &mut rect) } == 0 || rect.right < 64 || rect.bottom < 64 {
            return Err("Invalid graphics window".into());
        }
        let size = [rect.right, rect.bottom];
        let renderer = match api {
            Api::D3D9 | Api::D3D9Indexed => Renderer::D3D9(d3d::Device::new(window, name)?),
            Api::Gl | Api::Gl20 | Api::Gl30 | Api::Gl31 => {
                Renderer::Gl(gl::Context::new(window, name, api)?)
            }
            Api::Compute => return Err("Compute has no preview".into()),
            api => Renderer::Modern(modern::Pipeline::new(api, window, size, name)?),
        };
        Ok((renderer, size))
    }

    pub(super) fn draw(
        &self,
        api: Api,
        size: [i32; 2],
        mesh: &scene::Mesh,
        check: Option<bool>,
    ) -> TestResult<()> {
        match self {
            Renderer::Gl(gl) => gl.draw(mesh, size, check),
            Renderer::D3D9(dev) => dev.draw(mesh, size, check, api == Api::D3D9Indexed),
            Renderer::Modern(dev) => dev.draw(mesh, size, check),
        }
    }
}
