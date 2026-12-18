// The private API probe uses a hidden popup to give each
// renderer a fresh pixel format and swap chain without stealing focus.
use alloc::format;
use core::ptr::{null, null_mut};
use profile::Renderer;
use win32::*;

struct Target(Handle);

impl Drop for Target {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0) };
    }
}

fn target(side: i32) -> TestResult<Target> {
    // SAFETY: STATIC is a predefined class. Neither class nor title
    // needs to outlive the call. The popup belongs to this thread.
    let handle = unsafe {
        CreateWindowExW(
            0,
            runtime::wide("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            side,
            side,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        )
    };
    if handle.is_null() {
        return Err("target creation failed".into());
    }
    Ok(Target(handle))
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Backend {
    Hardware,
    StandardHardware,
    Reference,
    Software,
    Virgl,
}

fn exercise(api: Api, backend: Backend) -> TestResult<[u64; 2]> {
    let target = target(128)?;
    let (device, size) = Renderer::new(api, target.0, &mut String::new())?;
    if size != [128, 128] {
        return Err("unexpected client dimensions".into());
    }
    let mut counts = [0; 2];
    for (i, phase) in [0., 0.5].into_iter().enumerate() {
        let mesh = scene::mesh(phase);
        let before = Activity::snapshot().ok_or("counters unavailable")?;
        device.draw(api, size, &mesh, Some(i == 1))?;
        let delta = before.since().ok_or("counters reset")?;
        let valid = match backend {
            Backend::Hardware | Backend::StandardHardware => {
                !delta.reference() && !delta.software() && !delta.virgl() && delta.valid > 0
            }
            Backend::Reference => delta.reference() && delta.valid == 0,
            Backend::Virgl if matches!(api, Api::D3D10 | Api::D3D101 | Api::D3D11) => {
                delta.virgl() && delta.valid == 1
            }
            Backend::Software | Backend::Virgl => delta.software() && delta.valid == 0,
        };
        if !valid || delta.rejected != 0 {
            return Err(format!("view {i} {}", delta.label()));
        }
        counts[i] = delta.valid;
    }
    Ok(counts)
}

pub(super) fn compare(backend: Backend) -> bool {
    if matches!(backend, Backend::Software | Backend::Virgl) {
        // Verify the image type without reading any desktop pixels.
        // Only the paired fixture has access to the lab service.
        let result =
            unsafe { super::DeadosLabRead(deados_abi::LAB_SCREEN as u32, 0, null_mut(), 0) };
        let dimensions = result != u64::MAX && result as u32 != 0 && result >> 32 != 0;
        let expected = if cfg!(paired_compare) {
            dimensions
        } else {
            result == u64::MAX
        };
        if !expected {
            let error = if backend == Backend::Virgl {
                c"virgl-api unexpected lab status"
            } else {
                c"gen6-api unexpected lab status"
            };
            unsafe { OutputDebugStringA(error.as_ptr().cast()) };
            return false;
        }
    }
    for (name, api) in [
        ("d3d9", Api::D3D9),
        ("indexed9", Api::D3D9Indexed),
        ("d3d10", Api::D3D10),
        ("d3d101", Api::D3D101),
        ("d3d11", Api::D3D11),
        ("gl", Api::Gl),
        ("gl20", Api::Gl20),
        ("gl30", Api::Gl30),
        ("gl31", Api::Gl31),
    ] {
        let result = exercise(api, backend);
        let tag = if backend == Backend::Virgl {
            "virgl-api"
        } else {
            "gen6-api"
        };
        let line = match &result {
            Ok([front, back]) => format!("{tag} {name} matched front={front} back={back}\0"),
            Err(error) => format!("{tag} {name} failed {error}\0"),
        };
        // SAFETY: the string stays live through the synchronous debug call.
        unsafe { OutputDebugStringA(line.as_ptr()) };
        if result.is_err() {
            return false;
        }
    }
    true
}
