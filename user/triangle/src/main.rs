//! Windowed Gen6 diagnostic. GPU modes require every submitted tile.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;

use alloc::{boxed::Box, format, vec, vec::Vec};
use core::ptr::{null, null_mut};
use deados_abi::{LAB_RENDER_SCENE, LAB_TRIANGLE_SCENE, LAB_TRIANGLE_TAG, LabRenderScene};
use win32::{gui, runtime::wide, *};

use deados_softgl::{Context, Coverage, Surface};
use deados_triangle::{geometry, mesh};
mod batch;

#[cfg(any(api_compare, texture_compare))]
#[path = "../../dxdiag/src/graphics"]
#[allow(dead_code, unused_imports)]
mod graphics {
    #[macro_use]
    mod com;
    mod d3d;
    mod evidence;
    mod gl;
    mod modern;
    mod profile;
    mod scene;
    mod timing;
    use alloc::string::String;
    use evidence::Activity;
    use profile::{Api, Report};
    use timing::{COUNT, Timing};
    type TestResult<T> = Result<T, String>;
    include!("api_compare.rs");
    #[cfg(texture_compare)]
    include!("texture_wgl.rs");
}

#[cfg(compute_compare)]
mod compute_cases;
#[cfg(compute_compare)]
mod compute_compare;
#[cfg(any(compute_compare, texture_compare))]
#[allow(dead_code, unused_imports)]
#[path = "../../win32/src/dxgi/d3d11/program.rs"]
mod dxbc;
#[cfg(compute_compare)]
#[allow(dead_code)]
#[path = "../../dxdiag/src/graphics/evidence.rs"]
mod evidence;
#[cfg(texture_compare)]
mod texture_compare;
#[cfg(texture_compare)]
mod texture_gl;

#[cfg(compute_compare)]
fn compare_dispatches(reference: bool) -> Result<(), alloc::string::String> {
    let mut before = evidence::Activity::snapshot().ok_or("runtime counters missing")?;
    compute_compare::compare(reference, |case| {
        let delta = before.since().ok_or("runtime counters reset")?;
        let expected = if reference { 0 } else { case.requests() };
        if delta.reference() != reference || delta.valid != expected || delta.rejected != 0 {
            return Err(format!(
                "expected {} requests, received {} with {} rejected",
                expected, delta.valid, delta.rejected
            ));
        }
        let line = format!(
            "gen6-compute {} matched requests={}\0",
            case.name(),
            delta.valid
        );
        // SAFETY: the string stays live through the synchronous debug call.
        unsafe { OutputDebugStringA(line.as_ptr()) };
        before = evidence::Activity::snapshot().ok_or("runtime counters missing")?;
        Ok(())
    })?;
    if !reference {
        let mut device = provider::provider::<{ provider::D3D }>();
        for case in compute_cases::CASES
            .into_iter()
            .filter(|case| case.linked())
        {
            compare_linked(case, &mut device).map_err(|why| format!("{} {why}", case.name()))?;
        }
    }
    Ok(())
}

/// Exercise compiler changes without replacing the DLL on the running laptop.
#[cfg(compute_compare)]
fn compare_linked(
    case: compute_cases::Case,
    device: &mut deados_softgl::CoverageSource,
) -> Result<(), &'static str> {
    let shader = dxbc::Compute::parse_for_level(case.code(), 0xa100)
        .map_err(|_| "invalid compute shader")?;
    let data = case.data();
    let (count, sequence) = device.stats();
    let mut output = vec![compute_cases::GUARD; data.expected.len()];
    shader
        .map_words(
            case.groups(),
            &[&data.cb],
            [&data.a[..], &data.b[..], &[], &[]],
            &mut output,
            |base, ops, values, second, result| device.words(base, ops, values, second, result),
        )
        .ok_or("compute readback failed")?;
    let (total, last) = device.stats();
    if total - count != case.requests() || data.expected != output {
        return Err("compute comparison failed");
    }
    if count != 0 && last != sequence + case.requests() as u32 {
        return Err("interrupted compute sequence");
    }
    let line = format!(
        "gen6-compute linked-{} matched requests={}\0",
        case.name(),
        total - count
    );
    // SAFETY: the string stays live through the synchronous debug call.
    unsafe { OutputDebugStringA(line.as_ptr()) };
    Ok(())
}

#[cfg(compute_compare)]
fn checked_dispatches(reference: bool) -> bool {
    if let Err(error) = compare_dispatches(reference) {
        let line = format!("gen6-compute failed {error}\0");
        // SAFETY: the string stays live through the synchronous debug call.
        unsafe { OutputDebugStringA(line.as_ptr()) };
        return false;
    }
    true
}

#[cfg(all(feature = "gen6-coverage", not(compute_compare)))]
#[allow(dead_code)]
#[path = "../../win32/src/d3d9/shader/program.rs"]
mod nine;
#[cfg(feature = "gen6-coverage")]
#[allow(dead_code, unexpected_cfgs)]
#[path = "../../win32/src/graphics_api/coverage.rs"]
mod provider;
#[cfg(all(feature = "gen6-coverage", not(any(compute_compare, texture_compare))))]
mod shader_compare;

#[cfg(feature = "gen6-coverage")]
mod iphlp {
    #[allow(non_snake_case)]
    pub(crate) fn DeadosLabRead(op: u32, cursor: u64, out: *mut u8, size: u32) -> u64 {
        // SAFETY: the provider supplies its own initialized, writable
        // frame for the synchronous request. The kernel checks the range.
        unsafe { super::DeadosLabRead(op, cursor, out, size) }
    }
}

#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadosLabRead(op: u32, cursor: u64, output: *mut u8, size: u32) -> u64;
}

const SCALE: usize = 11;
const SIDE: usize = 32 * SCALE;
const PERIOD: u32 = 32;
const STRIP: i32 = 26;
static PROCEDURE: WindowProc = procedure;
static mut DEMO: Option<Demo> = None;

struct Demo {
    pixels: Vec<u32>,
    mesh: Option<Box<(Context, Surface)>>,
    comparison: Option<Box<batch::Comparison>>,
    reference: bool,
    paused: bool,
    step: usize,
    seen: u128,
    sequence: u32,
    frames: u32,
}

fn frame(points: [[u8; 2]; 3], reference: bool) -> Option<LabRenderScene> {
    let mut frame = LabRenderScene {
        frequency: 0,
        ticks: 0,
        sequence: 0,
        scene: 0,
        rgb: [0; 3072],
    };
    if reference {
        geometry::reference(points, &mut frame.rgb);
    } else {
        let cursor = LAB_TRIANGLE_TAG | geometry::packed(points);
        let bytes = size_of::<LabRenderScene>();
        // SAFETY: the exact private lab record is writable for this synchronous call.
        let n = unsafe {
            DeadosLabRead(
                LAB_RENDER_SCENE as u32,
                cursor,
                (&raw mut frame).cast(),
                bytes as u32,
            )
        };
        if n != bytes as u64
            || frame.scene != LAB_TRIANGLE_SCENE
            || !(1..(1 << 28)).contains(&frame.sequence)
        {
            return None;
        }
    }
    Some(frame)
}

fn coverage(points: [[u16; 2]; 3]) -> Option<Coverage> {
    // This diagnostic deliberately exercises only the 32x32 engine.
    if points.iter().flatten().any(|&v| v > 255) {
        return None;
    }
    let points = points.map(|p| p.map(|v| v as u8));
    let frame = frame(points, false)?;
    // The moving red primitive is always in front of the built-in green
    // primitive. Only red samples belong to the requested geometry.
    let mut rows = [0; 64];
    for (i, p) in frame.rgb.chunks_exact(3).enumerate() {
        match p {
            [255, 0, 0] => rows[i / 32] |= 1 << (i % 32),
            [0, 255, 0] | [17, 34, 51] => (),
            _ => return None,
        }
    }
    Some(Coverage {
        sequence: frame.sequence,
        rows,
    })
}

impl Demo {
    fn triangle(&mut self) -> bool {
        let Some(frame) = frame(geometry::vertices(self.step), self.reference) else {
            return false;
        };
        if !self.reference && frame.sequence <= self.sequence {
            return false;
        }
        self.sequence = frame.sequence;
        for (y, row) in frame.rgb.chunks_exact(32 * 3).enumerate() {
            let base = y * SCALE * SIDE;
            for (x, pixel) in row.chunks_exact(3).enumerate() {
                let start = base + x * SCALE;
                let color = u32::from_be_bytes([0, pixel[0], pixel[1], pixel[2]]);
                self.pixels[start..start + SCALE].fill(color);
            }
            for dy in 1..SCALE {
                self.pixels.copy_within(base..base + SIDE, base + dy * SIDE);
            }
        }
        true
    }

    fn render(&mut self) -> bool {
        let scene = if let Some(pair) = &mut self.mesh {
            let (ctx, surface) = pair.as_mut();
            let (pixels, name) = if let Some(batch) = &mut self.comparison {
                let name = batch.name();
                let Some((pixels, sequence)) = batch.render(ctx, surface, self.step) else {
                    return false;
                };
                self.sequence = sequence;
                (pixels, name)
            } else {
                let before = surface.coverage_stats().0;
                if !mesh::draw(ctx, surface, self.step) {
                    return false;
                }
                let (tiles, seq) = surface.coverage_stats();
                if !self.reference && tiles - before != mesh::TRIANGLES {
                    return false;
                }
                self.sequence = seq;
                (surface.pixels(), "mesh")
            };
            const ZOOM: usize = SIDE / mesh::SIDE;
            const _: () = assert!(ZOOM * mesh::SIDE == SIDE);
            for (row, target) in pixels
                .chunks_exact(mesh::SIDE)
                .zip(self.pixels.chunks_exact_mut(SIDE * ZOOM))
            {
                for (p, block) in row.iter().zip(target[..SIDE].chunks_exact_mut(ZOOM)) {
                    block.fill(*p);
                }
                for i in 1..ZOOM {
                    target.copy_within(..SIDE, i * SIDE);
                }
            }
            name
        } else {
            if !self.triangle() {
                return false;
            }
            "triangle"
        };
        self.frames += 1;
        let complete = self.seen == u128::MAX;
        self.seen |= 1u128 << self.step;
        if self.frames == 1 || (!complete && self.seen == u128::MAX) || self.frames % 1024 == 0 {
            let backend = if self.reference { "reference" } else { "GPU" };
            let msg = format!(
                "{scene} {backend} frames={} sequence={} step={} unique={}\0",
                self.frames,
                self.sequence,
                self.step,
                self.seen.count_ones()
            );
            unsafe { OutputDebugStringA(msg.as_ptr()) };
        }
        true
    }

    fn title(&self) -> &'static str {
        if let Some(batch) = &self.comparison {
            if batch.mode == batch::Mode::Canvas {
                return if self.paused {
                    "Icosahedron  -  Intel GPU 64x64  (paused)"
                } else {
                    "Icosahedron  -  Intel GPU 64x64"
                };
            }
            if batch.mode == batch::Mode::Visible {
                return if self.paused {
                    "Icosahedron  -  Intel GPU visible faces  (paused)"
                } else {
                    "Icosahedron  -  Intel GPU visible faces"
                };
            }
            if batch.mode == batch::Mode::Front {
                return if self.paused {
                    "Icosahedron  -  Intel GPU culled  (paused)"
                } else {
                    "Icosahedron  -  Intel GPU culled"
                };
            }
            return if self.paused {
                "Icosahedron  -  Intel GPU batch  (paused)"
            } else {
                "Icosahedron  -  Intel GPU batch"
            };
        }
        if self.mesh.is_some() {
            return match (self.reference, self.paused) {
                (false, false) => "Icosahedron  -  Intel GPU coverage",
                (false, true) => "Icosahedron  -  Intel GPU coverage  (paused)",
                (true, false) => "Icosahedron  -  CPU reference",
                (true, true) => "Icosahedron  -  CPU reference  (paused)",
            };
        }
        match (self.reference, self.paused) {
            (false, false) => "Triangle  -  Intel Gen6 GPU",
            (false, true) => "Triangle  -  Intel Gen6 GPU  (paused)",
            (true, false) => "Triangle  -  CPU reference",
            (true, true) => "Triangle  -  CPU reference  (paused)",
        }
    }
}

fn unavailable(window: Handle) {
    unsafe {
        OutputDebugStringA(c"triangle render unavailable".as_ptr().cast());
        MessageBoxW(
            window,
            wide("The render request failed. Check the Gen6 RCS log on a development image.")
                .as_ptr(),
            wide("Triangle").as_ptr(),
            0x10,
        );
    }
}

unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: one GUI thread owns DEMO. No borrow across USER dispatch.
    unsafe {
        match msg {
            WM_KEYDOWN if wp == 27 => {
                DestroyWindow(window);
                0
            }
            WM_TIMER if wp == 1 => {
                if IsIconic(window) == 0 {
                    if let Some(d) = (*(&raw mut DEMO)).as_mut() {
                        if !d.paused {
                            // Exercise every pose even when the timer is coalesced.
                            d.step = (d.step + 1) % 128;
                            refresh(window);
                        }
                    }
                }
                0
            }
            WM_KEYDOWN if matches!(wp, 32 | 37 | 39 | 82) => {
                if let Some(d) = (*(&raw mut DEMO)).as_mut() {
                    if wp == 32 && lp & (1 << 30) != 0 {
                        return 0;
                    }
                    d.paused = wp != 32 || !d.paused;
                    d.step = match wp {
                        37 => (d.step + 127) % 128,
                        39 => (d.step + 1) % 128,
                        82 => 0,
                        _ => d.step,
                    };
                    let title = d.title();
                    gui::set_text(window, title);
                    if wp != 32 {
                        refresh(window);
                    }
                }
                0
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps = PaintStruct::new();
                let dc = BeginPaint(window, &mut ps);
                if dc.is_null() {
                    return 0;
                }
                let info = BitmapInfoHeader::top_down_32(SIDE as i32, SIDE as i32);
                let mut ok = true;
                if let Some(d) = (*(&raw const DEMO)).as_ref() {
                    let bits = d.pixels.as_ptr().cast();
                    ok = SetDIBitsToDevice(
                        dc,
                        0,
                        0,
                        SIDE as u32,
                        SIDE as u32,
                        0,
                        0,
                        0,
                        SIDE as u32,
                        bits,
                        (&raw const info).cast(),
                        0,
                    ) != 0;
                }
                let mut bar = gui::rect(0, SIDE as i32, SIDE as i32, STRIP);
                FillRect(dc, &bar, GetSysColorBrush(15));
                SetBkMode(dc, 1);
                let hint = wide("Space  Pause    Arrows  Step    R  Reset    Esc  Exit");
                DrawTextW(
                    dc,
                    hint.as_ptr(),
                    -1,
                    &mut bar,
                    1 | DT_SINGLELINE | DT_VCENTER,
                );
                EndPaint(window, &ps);
                if !ok {
                    DestroyWindow(window);
                    ExitProcess(4);
                }
                0
            }
            WM_DESTROY => {
                KillTimer(window, 1);
                gui::release_caption_icon(window);
                drop((*(&raw mut DEMO)).take());
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}

unsafe fn refresh(window: Handle) {
    // SAFETY: called by the window thread only. No drawing or message
    // dispatch while the retained pixel vector is being filled.
    unsafe {
        let Some(mut demo) = (*(&raw mut DEMO)).take() else {
            return;
        };
        if !demo.render() {
            KillTimer(window, 1);
            unavailable(window);
            DestroyWindow(window);
            ExitProcess(5);
        }
        DEMO = Some(demo);
        InvalidateRect(window, null(), 0);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let args = command::command_tail(command::command_line());
    let arg = |v: &str| args.iter().copied().eq(v.encode_utf16());
    #[cfg(compute_compare)]
    if arg("/compute") {
        let passed = checked_dispatches(true);
        unsafe { ExitProcess(if passed { 0 } else { 1 }) }
    }
    #[cfg(texture_compare)]
    if arg("/textures") {
        let passed = graphics::textures(true);
        unsafe { ExitProcess(if passed { 0 } else { 1 }) }
    }
    #[cfg(api_compare)]
    if arg("/apis") || arg("/standard") || arg("/virgl") {
        let passed = graphics::compare(if arg("/virgl") {
            graphics::Backend::Virgl
        } else if arg("/standard") {
            graphics::Backend::Software
        } else {
            graphics::Backend::Reference
        });
        unsafe { ExitProcess(if passed { 0 } else { 1 }) }
    }
    if arg("/compare") {
        // The DevLink job has redirected stdout. Never block a remote run
        // on a dialog, including when a driver request fails.
        let result = batch::compare();
        #[cfg(api_compare)]
        let result = result.filter(|_| {
            graphics::compare(if cfg!(paired_compare) {
                graphics::Backend::StandardHardware
            } else {
                graphics::Backend::Hardware
            })
        });
        #[cfg(texture_compare)]
        let result = result.filter(|_| graphics::textures(false));
        #[cfg(all(feature = "gen6-coverage", not(any(compute_compare, texture_compare))))]
        let result = result.and_then(|report| match shader_compare::compare() {
            Ok(last) => {
                let proof = format!("gen6-shaders matched=4032 requests=66 last={last}\0");
                // SAFETY: both messages are live and NUL-terminated.
                unsafe { OutputDebugStringA(proof.as_ptr()) };
                Some(report)
            }
            Err(reason) => {
                unsafe { OutputDebugStringA(reason.as_ptr().cast()) };
                None
            }
        });
        #[cfg(compute_compare)]
        let result = result.filter(|_| checked_dispatches(false));
        let line = result
            .as_deref()
            .unwrap_or("gen6-compare-v1 unavailable or verification failed\r\n");
        let mut written = 0;
        // SAFETY: stdout is borrowed and the complete line remains live
        // through this synchronous write.
        unsafe {
            let ok = WriteFile(
                GetStdHandle(-11i32 as u32),
                line.as_ptr().cast(),
                line.len() as u32,
                &mut written,
                null_mut(),
            );
            ExitProcess(if ok == 0 || written as usize != line.len() {
                4
            } else if result.is_some() {
                0
            } else {
                3
            });
        }
    }
    let reference = arg("/reference") || arg("/mesh-reference");
    let mode = if arg("/canvas") {
        Some(batch::Mode::Canvas)
    } else if arg("/visible") {
        Some(batch::Mode::Visible)
    } else if arg("/culled") {
        Some(batch::Mode::Front)
    } else if arg("/batch") {
        Some(batch::Mode::All)
    } else {
        None
    };
    let solid = arg("/mesh") || arg("/mesh-reference") || mode.is_some();
    unsafe {
        if !args.is_empty() && !reference && !solid {
            ExitProcess(87);
        }
        let mut comparison = None;
        let mut demo = Demo {
            pixels: vec![0; SIDE * SIDE],
            mesh: solid.then(|| {
                let mut surface = Surface::default();
                if let Some(mode) = mode {
                    comparison = Some(Box::new(batch::Comparison::new(&mut surface, mode)));
                } else if !reference {
                    surface.set_coverage_source(Some(coverage));
                }
                Box::new((Context::new(mesh::SIDE, mesh::SIDE), surface))
            }),
            comparison,
            reference,
            paused: false,
            step: 0,
            seen: 0,
            sequence: 0,
            frames: 0,
        };
        if !demo.render() {
            unavailable(null_mut());
            ExitProcess(3);
        }
        let title = demo.title();
        DEMO = Some(demo);
        let window = gui::Window {
            class: "DeadOS_Gen6Triangle",
            title,
            procedure: &PROCEDURE,
            width: SIDE as i32,
            height: SIDE as i32 + STRIP,
            style: WS_MINIMIZEBOX,
            background: 15,
        }
        .create();
        gui::program_icon(window, &program::DISPLAY);
        if SetTimer(window, 1, PERIOD, None) == 0 {
            DestroyWindow(window);
            ExitProcess(2);
        }
        gui::run_loop(window, |_| false, false)
    }
}
