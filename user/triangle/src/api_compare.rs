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
    target_at(0, side)
}

fn target_at(x: i32, side: i32) -> TestResult<Target> {
    // SAFETY: STATIC is a predefined class. Neither class nor title
    // needs to outlive the call. The popup belongs to this thread.
    let handle = unsafe {
        CreateWindowExW(
            0,
            runtime::wide("STATIC").as_ptr(),
            null(),
            WS_POPUP,
            x,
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

fn exercise(api: Api, backend: Backend) -> TestResult<([u64; 2], bool)> {
    let target = target(128)?;
    let (device, size) = Renderer::new(api, target.0, &mut String::new())?;
    if size != [128, 128] {
        return Err("unexpected client dimensions".into());
    }
    let mut counts = [0; 2];
    let mut frames = false;
    for (i, phase) in [0., 0.5].into_iter().enumerate() {
        let mesh = scene::mesh(phase);
        let before = Activity::snapshot().ok_or("counters unavailable")?;
        device.draw(api, size, &mesh, Some(i == 1))?;
        let delta = before.since().ok_or("counters reset")?;
        let retained = delta.frame_submits().is_some();
        if i != 0 && retained != frames {
            return Err("device path changed between views".into());
        }
        frames = retained;
        let modern = matches!(api, Api::D3D10 | Api::D3D101 | Api::D3D11);
        let valid = match backend {
            Backend::Virgl | Backend::StandardHardware if retained => {
                !modern
                    && delta.frame_submits() == Some(1)
                    && delta.valid == 1
                    && delta.presents == 0
            }
            Backend::Hardware | Backend::StandardHardware => {
                !retained
                    && !delta.reference()
                    && !delta.software()
                    && !delta.virgl()
                    && delta.valid > 0
            }
            Backend::Reference => delta.reference() && delta.valid == 0,
            Backend::Virgl => modern && delta.virgl() && delta.valid == 1 && delta.presents == 0,
            Backend::Software => delta.software() && delta.valid == 0,
        };
        if !valid || delta.rejected != 0 {
            return Err(format!("view {i} {}", delta.label()));
        }
        counts[i] = delta.valid;
    }
    Ok((counts, frames))
}

// Compare 44 separate Draw calls against the single-list view checks.
// Time through staging readback, pixel validation and presentation.
fn split_draws(backend: Backend) -> TestResult<()> {
    let target = target(128)?;
    let (Renderer::Modern(device), size) = Renderer::new(Api::D3D11, target.0, &mut String::new())?
    else {
        return Err("Missing D3D11 renderer".into());
    };
    let views = [scene::mesh(0.), scene::mesh(0.5)];
    let check = |i: usize| {
        device.draw_lists(&views[i], size, Some(i == 1), 3, None)?;
        device.present()
    };
    check(0)?;
    check(1)?;
    let mut time = Timing::new()?;
    let before = Activity::snapshot().ok_or("counters unavailable")?;
    let mut counts = [0; COUNT];
    for (i, count) in counts.iter_mut().enumerate() {
        let frame = Activity::snapshot().ok_or("counters unavailable")?;
        time.measure(|| check(i % 2))?;
        *count = frame.since().ok_or("counters reset")?.valid;
    }
    let delta = before.since().ok_or("counters reset")?;
    let stats = time.summary().ok_or("missing timing")?;
    let line = format!(
        "d3d11-split frames={COUNT} draws={} readbacks={} rejected={} median_us={} p95_us={}\0",
        scene::TRIANGLES,
        delta.valid,
        delta.rejected,
        stats.median_us,
        stats.p95_us
    );
    unsafe { OutputDebugStringA(line.as_ptr()) };
    let gpu = backend == Backend::Virgl;
    if delta.rejected != 0
        || !(if gpu { delta.virgl() } else { delta.software() })
        || counts != [u64::from(gpu); COUNT]
    {
        return Err(delta.label());
    }
    Ok(())
}

// Four submissions share one color/depth pair. Then overwrite that pair
// from a second device between submissions and check both images.
fn retained_draws(backend: Backend) -> TestResult<()> {
    let target_a = target(128)?;
    let target_b = target(128)?;
    let (other, size) = Renderer::new(Api::D3D11, target_b.0, &mut String::new())?;
    let front = scene::mesh(0.);
    let back = scene::mesh(0.5);
    let gpu = backend == Backend::Virgl;
    for api in [Api::D3D10, Api::D3D101, Api::D3D11] {
        let (Renderer::Modern(device), _) = Renderer::new(api, target_a.0, &mut String::new())?
        else {
            return Err("Missing modern renderer".into());
        };
        let before = Activity::snapshot().ok_or("counters unavailable")?;
        let mut flushes = 0;
        device.draw_lists(
            &front,
            size,
            Some(false),
            33,
            Some(&mut || {
                flushes += 1;
                let d = before.since().ok_or("counters reset")?;
                if d.valid != 0 || d.rejected != 0 {
                    return Err(format!("early readback at Flush {flushes}"));
                }
                Ok(())
            }),
        )?;
        device.present()?;
        let d = before.since().ok_or("counters reset")?;
        if flushes != 3 || d.valid != u64::from(gpu) || d.rejected != 0 {
            return Err(format!("retained draw {}", d.label()));
        }
        let before = Activity::snapshot().ok_or("counters unavailable")?;
        device.draw_lists(
            &front,
            size,
            Some(false),
            66,
            Some(&mut || other.draw(Api::D3D11, size, &back, Some(true))),
        )?;
        device.present()?;
        let d = before.since().ok_or("counters reset")?;
        if d.valid != u64::from(gpu) || d.rejected != u64::from(gpu) {
            return Err(format!("eviction {}", d.label()));
        }
    }
    Ok(())
}

// Verify the published window through GDI, independently of GetBuffer.
// GetPixel forces the desktop to restore a directly presented client.
fn swap_draws(backend: Backend) -> TestResult<()> {
    let target = target(128)?;
    let neighbor = target_at(128, 32)?;
    unsafe {
        ShowWindow(neighbor.0, 5);
        UpdateWindow(neighbor.0);
        ShowWindow(target.0, 5);
        UpdateWindow(target.0);
    }
    let gpu = backend == Backend::Virgl;
    for (name, api) in [
        ("10", Api::D3D10),
        ("10.1", Api::D3D101),
        ("11", Api::D3D11),
    ] {
        let (Renderer::Modern(device), size) = Renderer::new(api, target.0, &mut String::new())?
        else {
            return Err("Missing swap renderer".into());
        };
        let before = Activity::snapshot().ok_or("counters unavailable")?;
        // Present a continuation, an entire inline list and an already
        // flushed target. Alternate the poses to catch stale scanout.
        for (back, flushed) in [(false, false), (true, false), (false, true)] {
            let mesh = scene::mesh(if back { 0.5 } else { 0. });
            if flushed {
                device.draw_lists(&mesh, size, None, mesh.len(), None)?;
                device.flush();
                device.present()?;
            } else if back {
                device.draw_lists(&mesh, size, None, mesh.len(), None)?;
                // Keep one changed pixel immediately beyond the right edge
                // unpublished across Present. Neither window may lose data.
                let dc = unsafe { GetDC(neighbor.0) };
                if dc.is_null() {
                    return Err("Missing adjacent DC".into());
                }
                let ink = 0x7f31af;
                let set = unsafe { SetPixel(dc, 0, 0, ink) };
                let result = device.present();
                let read = unsafe { GetPixel(dc, 0, 0) };
                unsafe { ReleaseDC(neighbor.0, dc) };
                result?;
                if set != ink || read != ink {
                    return Err(format!("D3D{name} adjacent pixel {set:x} {read:x}"));
                }
            } else {
                device.draw_lists(&mesh, size, None, 33, Some(&mut || Ok(())))?;
                device.present()?;
            }
            let dc = unsafe { GetDC(target.0) };
            if dc.is_null() {
                return Err("Missing client DC".into());
            }
            let colors = scene::samples(size[0], size[1], back).map(|(x, y)| {
                let [r, g, b, _] = unsafe { GetPixel(dc, x, y) }.to_le_bytes();
                [r, g, b]
            });
            unsafe { ReleaseDC(target.0, dc) };
            if !scene::matches(colors) {
                return Err(format!("D3D{name} swap pixels {colors:?}"));
            }
        }
        let d = before.since().ok_or("counters reset")?;
        if d.presents != 3 * u64::from(gpu) || d.valid != 0 || d.rejected != 0 {
            return Err(format!("D3D{name} swap {}", d.label()));
        }
        // A hidden window must revert to the ordinary composition path.
        unsafe { ShowWindow(target.0, 0) };
        let before = Activity::snapshot().ok_or("counters unavailable")?;
        device.draw(&scene::mesh(0.), size, None)?;
        let d = before.since().ok_or("counters reset")?;
        if d.presents != 0 || d.valid != u64::from(gpu) || d.rejected != 0 {
            return Err(format!("hidden swap {}", d.label()));
        }
        unsafe {
            ShowWindow(target.0, 5);
            UpdateWindow(target.0);
        }
    }
    unsafe {
        OutputDebugStringA(
            c"d3d-swap restored adjacent, inline and flushed views and hidden fallback"
                .as_ptr()
                .cast(),
        )
    };
    Ok(())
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
            Ok(([front, back], frames)) => {
                let path = if *frames { " frames" } else { "" };
                format!("{tag} {name} matched{path} front={front} back={back}\0")
            }
            Err(error) => format!("{tag} {name} failed {error}\0"),
        };
        // SAFETY: the string stays live through the synchronous debug call.
        unsafe { OutputDebugStringA(line.as_ptr()) };
        if result.is_err() {
            return false;
        }
    }
    if matches!(backend, Backend::Virgl | Backend::Software)
        && let Err(why) = split_draws(backend)
            .and_then(|_| retained_draws(backend))
            .and_then(|_| swap_draws(backend))
    {
        let line = format!("d3d11-split failed {why}\0");
        unsafe { OutputDebugStringA(line.as_ptr()) };
        return false;
    }
    if matches!(backend, Backend::Virgl | Backend::Software) {
        unsafe { OutputDebugStringA(c"d3d-retained flush and eviction passed".as_ptr().cast()) };
    }
    true
}
