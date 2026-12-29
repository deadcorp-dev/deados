//! Host-only cross-check of the window's vertices against packet replay.
//! Build crates/abi/src/lib.rs as deados_abi first. The Intel BLT scratch
//! mappings share their upper bound with the retained frame backend.
//! rustc --test --edition 2024 -O scripts/verify_triangle.rs --extern deados_abi=target/libdeados_abi.rlib -o target/triangle-check.exe
//! For the mesh, build user/softgl/src/lib.rs as deados_softgl and pass
//! --cfg mesh --extern deados_softgl=target/libdeados_softgl.rlib to rustc.
//! Optional DEADOS_GEN6_MASKS holds 512 consecutive five-digit hex masks
//! from a test gen6-turn receipt, in pose and then tile order.
//! Add --cfg window for the GUI batch path.
//! Include --cfg 'feature="gen6-coverage"' to replay the API provider.
#![allow(dead_code)]

#[cfg(all(window, word_shaders, feature = "gen6-coverage"))]
#[allow(unused_imports)]
#[path = "../user/win32/src/dxgi/d3d11/program.rs"]
mod program;
#[cfg(all(window, word_shaders, feature = "gen6-coverage"))]
use program as dxbc;
#[cfg(all(window, word_shaders, feature = "gen6-coverage"))]
#[path = "../user/triangle/src/texture_compare.rs"]
mod texture_compare;
#[cfg(all(window, feature = "gen6-coverage"))]
#[path = "../user/triangle/src/texture_gl.rs"]
mod texture_gl;

#[cfg(all(window, word_shaders, feature = "gen6-coverage"))]
#[path = "../user/win32/src/d3d9/shader/program.rs"]
mod nine;
#[cfg(all(window, word_shaders, feature = "gen6-coverage"))]
#[path = "../user/triangle/src/shader_compare.rs"]
mod shader_compare;

#[cfg(all(window, word_shaders, feature = "gen6-coverage"))]
#[path = "../user/triangle/src/compute_cases.rs"]
mod compute_cases;

#[cfg(all(window, word_shaders, feature = "gen6-coverage"))]
#[path = "../user/win32/src/dxgi/d3d11/pipeline/stream/packing.rs"]
mod packing;

#[cfg(window)]
extern crate alloc;
#[cfg(window)]
extern crate self as deados_triangle;
#[cfg(window)]
extern crate self as win32;
#[cfg(window)]
#[path = "../user/triangle/src/batch.rs"]
mod batch;
#[cfg(window)]
use graphics::window::*;
#[cfg(all(window, any(feature = "gen6-coverage", feature = "exports")))]
#[path = "../user/win32/src/graphics_api"]
mod graphics_api {
    #[allow(unused_imports)]
    pub(crate) mod coverage;
    pub(crate) mod frame;
}
#[cfg(all(window, any(feature = "gen6-coverage", feature = "exports")))]
use graphics_api::coverage as provider;

// Exercise the runtime's five-word descriptor and the kernel's exact
// admission rules before running a simulated device request.
#[cfg(all(window, any(feature = "gen6-coverage", feature = "exports")))]
#[path = "../kernel/src/graphics/tile.rs"]
mod tile;
#[cfg(all(window, any(feature = "gen6-coverage", feature = "exports")))]
#[allow(non_snake_case)]
unsafe fn Sleep(ms: u32) {
    assert_eq!(ms, 1);
    d3dkmt::YIELDS.set(d3dkmt::YIELDS.get() + 1);
}

#[cfg(all(window, any(feature = "gen6-coverage", feature = "exports")))]
mod d3dkmt {
    use std::cell::Cell;
    thread_local! {
        static VERSION: Cell<Result<u32, i32>> = const { Cell::new(Ok(1)) };
        static COUNT: Cell<usize> = const { Cell::new(0) };
        static WINDOW: Cell<Option<[u32;256]>> = const { Cell::new(None) };
        pub(super) static YIELDS: Cell<u32> = const { Cell::new(0) };
        static RETRIES: Cell<u32> = const { Cell::new(0) };
        static STORED: Cell<usize> = const { Cell::new(0) };
    }

    #[cfg(not(feature = "gen6-coverage"))]
    #[test]
    fn standard_texture_reuses_then_replaces_immutable_window() {
        let mut gl = crate::provider::provider::<{ crate::provider::GL }>();
        let mut data = core::array::from_fn(|i| 0xff012300 | i as u32);
        let mut out = [0; 4096];
        for i in 0..4 {
            if i == 3 {
                data[255] = 0xffabcdef;
            }
            gl.fetch(&data, &mut out).unwrap();
            for row in 0..16 {
                assert_eq!(
                    &out[row * 64..row * 64 + 16],
                    &data[row * 16..row * 16 + 16]
                );
            }
            assert_eq!(STORED.get(), i.min(2));
            assert_eq!(WINDOW.get().is_some(), matches!(i, 1 | 2));
        }
    }

    #[cfg(not(feature = "gen6-coverage"))]
    #[test]
    fn standard_provider_checks_version_and_handles_retirement() {
        use crate::provider::{D3D9, GL, provider};
        let tri = [[0.125, 1.], [63.625, 1.125], [1.125, 39.75]];
        for mode in [Ok(0), Err(-1), Ok(2)] {
            VERSION.set(mode);
            let mut gl = provider::<GL>();
            assert!(gl.tile(tri).is_none());
            assert!(!gl.accepts_words());
            assert!(provider::<D3D9>().tile(tri).is_none());
            assert_eq!(COUNT.get(), 0);
        }
        VERSION.set(Ok(1));
        let mut gl = provider::<GL>();
        let mut nine = provider::<D3D9>();
        assert!(gl.tile(tri).unwrap().contains(2, 2));
        assert!(nine.tile(tri).unwrap().contains(2, 2));
        assert_eq!(COUNT.get(), 2);
        VERSION.set(Ok(0));
        assert!(gl.tile(tri).is_none());
        assert!(gl.tile(tri).is_none());
        assert_eq!(COUNT.get(), 3);
        assert!(provider::<D3D9>().tile(tri).is_none());
        assert_eq!(COUNT.get(), 3);
    }

    #[test]
    fn presentation_yields_only_for_pending_composition_and_has_a_bound() {
        use deados_softgl::Present;
        let present = crate::graphics_api::frame::API.present;
        YIELDS.set(0);
        RETRIES.set(2);
        assert_eq!(present(7, 8), Present::Shown);
        assert_eq!(YIELDS.get(), 2);
        assert_eq!(present(7, 9), Present::Busy);
        assert_eq!(present(7, 10), Present::Unsupported);
        assert_eq!(present(7, 11), Present::Busy);
        assert_eq!(YIELDS.get(), 2);
        RETRIES.set(12);
        assert_eq!(present(7, 8), Present::Busy);
        assert_eq!(YIELDS.get(), 10);
        assert_eq!(RETRIES.get(), 3);
    }

    std::thread_local!(static FINISH: core::cell::Cell<u32> = const { core::cell::Cell::new(0) });

    #[test]
    fn frame_fence_includes_ordinary_draws_and_retries_failed_completion() {
        use crate::graphics_api::{coverage::finish_streams, frame::API};
        FINISH.set(0);
        assert!((API.submit)(7, &[42]));
        assert!(!finish_streams());
        assert!(finish_streams());
        assert!(finish_streams());
        assert_eq!(FINISH.get(), 2);
    }

    pub(crate) fn call(code: u64, words: &[u32]) -> Result<u32, i32> {
        use deados_abi as abi;
        if code == abi::graphics::TILE_VERSION {
            assert!(words.is_empty());
            return VERSION.get();
        }
        let words = match (code, words) {
            (abi::graphics::frame::SUBMIT, [7, _, _, 1]) => return Ok(0),
            (abi::graphics::WORD_STREAM, [abi::graphics::STREAM_WAIT]) => {
                let n = FINISH.get();
                FINISH.set(n + 1);
                return if n == 0 { Err(-1) } else { Ok(1) };
            }
            (abi::graphics::frame::PRESENT, [7, 8]) => {
                if RETRIES.get() == 0 {
                    return Ok(0);
                }
                RETRIES.set(RETRIES.get() - 1);
                return Err(0xc000022du32 as i32);
            }
            (abi::graphics::frame::PRESENT, [7, 9]) => return Err(0x80000011u32 as i32),
            (abi::graphics::frame::PRESENT, [7, 10]) => return Err(0xc00000bbu32 as i32),
            (abi::graphics::frame::PRESENT, [7, 11]) => return Err(0xc00002b6u32 as i32),
            (abi::graphics::COMPUTE_WORDS, [abi::WORD_WRITE_SECOND]) => return Ok(1),
            (abi::graphics::CREATE_TEXTURE_WINDOW, [lo, hi]) => {
                let address = u64::from(*lo) | (u64::from(*hi) << 32);
                // SAFETY: the provider lends the complete source array for this call.
                let data = unsafe { (address as *const [u32; 256]).read() };
                assert!(WINDOW.replace(Some(data)).is_none());
                return Ok(42);
            }
            (abi::graphics::RELEASE_TEXTURE_WINDOW, [42]) => {
                assert!(WINDOW.take().is_some());
                return Ok(0);
            }
            (abi::graphics::RENDER_TEXTURE_WINDOW, [args @ .., 42]) => {
                let tile = super::tile::Request::texture(args).unwrap();
                // SAFETY: the provider lends the validated frame until the
                // replay completes. Reconstitute the original inline image.
                let frame = unsafe { &mut *(tile.address as *mut abi::LabRgbaCanvas) };
                let at = core::mem::offset_of!(abi::LabTexture, texels);
                for (bytes, word) in frame.rgb[at..]
                    .chunks_exact_mut(4)
                    .zip(WINDOW.get().unwrap())
                {
                    assert_eq!(bytes, [0; 4]);
                    bytes.copy_from_slice(&word.to_le_bytes());
                }
                STORED.set(STORED.get() + 1);
                args
            }
            (abi::graphics::RENDER_TILE, _) => words,
            _ => panic!("unexpected graphics call"),
        };
        COUNT.set(COUNT.get() + 1);
        if VERSION.get() != Ok(abi::graphics::TILE_V1) {
            return Err(-1);
        }
        let request = super::tile::Request::decode(words).expect("valid provider descriptor");
        // SAFETY: only the included provider calls this stub. Its local
        // frame stays live and writable throughout the synchronous replay.
        let copied = unsafe {
            super::DeadosLabRead(
                abi::LAB_RENDER_SCENE as u32,
                request.tag,
                request.address as *mut u8,
                request.bytes as u32,
            )
        };
        if copied == request.bytes {
            Ok(copied as u32)
        } else {
            Err(-1)
        }
    }
}

#[cfg(all(window, feature = "gen6-coverage", not(feature = "exports")))]
mod iphlp {
    #[allow(non_snake_case)]
    pub(crate) fn DeadosLabRead(op: u32, cursor: u64, out: *mut u8, size: u32) -> u64 {
        // Only the included provider calls this host shim. It supplies
        // an initialized lab frame of the exact size checked by the shim.
        unsafe { super::DeadosLabRead(op, cursor, out, size) }
    }
}
#[cfg(window)]
#[path = "../user/triangle/src/visibility.rs"]
mod visibility;

#[cfg(mesh)]
#[path = "fixtures/gen6_driver.rs"]
mod gen6_driver;
#[path = "../user/triangle/src/geometry.rs"]
mod geometry;
#[cfg(mesh)]
#[path = "../user/triangle/src/mesh.rs"]
mod mesh;

#[path = "../kernel/src/graphics"]
mod graphics {
    pub mod adapter;
    pub mod device;
    pub mod frame;
    pub mod intel_3d;
    pub mod intel_blt;
    pub mod intel_frame;
    pub mod memory;
    pub mod render;
    pub mod scheduler;
    pub mod surface;
    #[cfg(window)]
    #[path = "../../../scripts/fixtures/visible_window.rs"]
    pub mod window;

    #[cfg(mesh)]
    #[test]
    fn entire_mesh_matches_software() {
        use crate::mesh;
        use deados_softgl::{Context, Coverage, Surface};
        use intel_3d::{Case, Triangle, ring};
        use std::cell::RefCell;

        const DMA: u64 = 0x0800_0000;
        thread_local! {
            static RING: RefCell<(ring::Plan, ring::Backing)> = RefCell::new((
                ring::Plan::new(DMA, core::array::from_fn(|i| 0x1000_0000 + i as u32 * 0x4000)).unwrap(),
                ring::tests::blank(),
            ));
        }
        fn rasterize(points: [[u16; 2]; 3]) -> Option<Coverage> {
            // This diagnostic deliberately exercises only the 32x32 engine.
            if points.iter().flatten().any(|&v| v > 255) {
                return None;
            }
            let points = points.map(|p| p.map(|v| v as u8));
            RING.with(|state| {
                let (plan, memory) = &mut *state.borrow_mut();
                let case = Case::Moving(Triangle::new(points).unwrap());
                let sequence = plan.advance(DMA).unwrap();
                let n = plan.stage(memory, case).unwrap();
                plan.replay(memory, n).unwrap();
                plan.check_device(memory, case).unwrap();
                let mut rows = [0; 64];
                for (p, &pixel) in memory.colors().iter().enumerate() {
                    if pixel == 0xffff0000 {
                        rows[p / 32] |= 1 << (p % 32);
                    }
                }
                Some(Coverage { sequence, rows })
            })
        }

        let mut reference = Surface::default();
        let mut actual = Surface::default();
        actual.set_coverage_source(Some(rasterize));
        let mut cpu = Context::new(mesh::SIDE, mesh::SIDE);
        let mut hybrid = Context::new(mesh::SIDE, mesh::SIDE);
        for step in 0..128 {
            assert!(mesh::draw(&mut cpu, &mut reference, step));
            assert!(mesh::draw(&mut hybrid, &mut actual, step));
            assert_eq!(
                actual.coverage_stats().0,
                (step + 1) as u64 * mesh::TRIANGLES
            );
            assert!(reference.pixels() == actual.pixels(), "step {step}");
        }
    }

    #[cfg(mesh)]
    #[derive(PartialEq)]
    enum Mode {
        All,
        Front,
        Visible,
    }

    #[cfg(mesh)]
    #[test]
    fn four_gpu_tiles_match_software_depth_and_shading() {
        check_mesh(Mode::All);
    }

    #[cfg(mesh)]
    #[test]
    fn culled_tiles_match_all_twenty_faces() {
        check_mesh(Mode::Front);
    }

    #[cfg(mesh)]
    #[test]
    fn visible_tiles_match_all_twenty_faces() {
        check_mesh(Mode::Visible);
    }

    #[cfg(mesh)]
    #[test]
    fn visibility_rejects_bad_input_and_keeps_first_at_equal_depth() {
        use crate::gen6_driver::Gen6VisibleV1;
        let near = [1, 8, 201, 9, 9, 202, 0x3456, 0x078];
        let mut far = near;
        far[7] |= 256;
        let mask = |tile, faces: &[[u16; 8]]| {
            // SAFETY: the DLL borrows the initialized slice until return.
            unsafe { Gen6VisibleV1(tile, faces.len() as u32, faces.as_ptr()) }
        };
        assert_eq!(mask(0, &[far, near, near]), 2);
        assert_eq!(mask(0, &[near, far, near]), 1);
        assert_eq!(mask(0, &[far; 20]), 1);
        assert_eq!(mask(3, &[near, far]), 0);
        assert_eq!(mask(4, &[near]), u32::MAX);
        assert_eq!(mask(0, &[]), u32::MAX);
        assert_eq!(mask(0, &[near; 21]), u32::MAX);
        for invalid in [
            [0; 8],
            [4, 4, 80, 4, 4, 80, 0, 0],
            [1, 8, 201, 9, 9, 202, 0, 512],
        ] {
            assert_eq!(mask(0, &[invalid]), u32::MAX);
        }
    }

    #[cfg(mesh)]
    fn check_mesh(mode: Mode) {
        use crate::mesh;
        use deados_softgl::{Context, Surface};
        use intel_3d::{Batch, Case, ring};
        const DMA: u64 = 0x0800_0000;
        let mut plan = ring::Plan::new(
            DMA,
            core::array::from_fn(|i| 0x1000_0000 + i as u32 * 0x4000),
        )
        .unwrap();
        let mut memory = ring::tests::blank();
        let mut canvas: ring::Canvas = ring::tests::blank_target();
        let mut session = ring::engine::CanvasSession::new(&mut canvas, DMA).unwrap();
        let mut tile_cost = (0, 0);
        let mut canvas_cost = (0, 0);
        let mut cpu = Context::new(mesh::SIDE, mesh::SIDE);
        let mut reference = Surface::default();
        let captured = std::env::var_os("DEADOS_GEN6_MASKS").map(|value| {
            let digits = value.into_string().expect("hexadecimal Gen6 masks");
            assert_eq!(digits.len(), 128 * 4 * 5);
            assert!(digits.bytes().all(|b| b.is_ascii_hexdigit()));
            digits
        });
        for step in 0..128 {
            assert!(mesh::draw(&mut cpu, &mut reference, step));
            let mut all = mesh::batch(step);
            let faces = if mode == Mode::Front {
                let front = mesh::cull(&mut all);
                assert!((1..20).contains(&front.len()));
                assert!(front.iter().all(|face| face[7] < 256));
                front
            } else {
                &all[..]
            };
            let mut union = 0u32;
            for tile in 0..4 {
                let selected;
                let faces = if mode == Mode::Visible {
                    // SAFETY: the DLL borrows this initialized 20-face array.
                    let mask = unsafe {
                        crate::gen6_driver::Gen6VisibleV1(
                            tile as u32,
                            faces.len() as u32,
                            faces.as_ptr(),
                        )
                    };
                    assert!(mask > 0 && mask < (1 << faces.len()));
                    union |= mask;
                    if let Some(digits) = &captured {
                        let at = (step * 4 + usize::from(tile)) * 5;
                        let guest = u32::from_str_radix(&digits[at..at + 5], 16).unwrap();
                        assert_eq!(mask, guest, "guest visibility at pose {step}, tile {tile}");
                    }
                    if step == 2 && tile == 1 {
                        assert_eq!(mask, 0x4181f);
                    }
                    selected = faces
                        .iter()
                        .enumerate()
                        .filter_map(|(i, f)| (mask & (1 << i) != 0).then_some(*f))
                        .collect::<Vec<_>>();
                    &selected[..]
                } else {
                    faces
                };
                let case = Case::Batch(Batch::new(tile, faces).unwrap());
                plan.advance(DMA).unwrap();
                let n = plan.stage(&mut memory, case).unwrap();
                tile_cost.0 += faces.len();
                tile_cost.1 += n;
                plan.replay(&mut memory, n).unwrap();
                plan.check_device(&memory, case).unwrap();
                for (p, &pixel) in memory.colors().iter().enumerate() {
                    let x = usize::from(tile & 1) * 32 + p % 32;
                    let y = usize::from(tile >> 1) * 32 + p / 32;
                    let expected = reference.pixels()[(y + 12) * mesh::SIDE + x + 12];
                    let actual = if pixel == intel_3d::CLEAR {
                        0x0a1425
                    } else {
                        pixel & 0xffffff
                    };
                    assert_eq!(actual, expected, "pose {step}, {x},{y}");
                }
            }
            if mode == Mode::Visible {
                // A face crossing a tile boundary must appear only once.
                // Filtering in source order keeps ties deterministic.
                let selected = faces
                    .iter()
                    .enumerate()
                    .filter_map(|(i, f)| (union & (1 << i) != 0).then_some(*f))
                    .collect::<Vec<_>>();
                let (pixels, n) = session.submit(&selected).unwrap();
                canvas_cost.0 += selected.len();
                canvas_cost.1 += n;
                assert_eq!(pixels.len(), 4096);
                for (p, &pixel) in pixels.iter().enumerate() {
                    let (x, y) = (p % 64, p / 64);
                    let expected = reference.pixels()[(y + 12) * mesh::SIDE + x + 12];
                    let actual = if pixel == intel_3d::CLEAR {
                        0x0a1425
                    } else {
                        pixel & 0xffffff
                    };
                    assert_eq!(actual, expected, "canvas pose {step}, {x},{y}");
                }
            }
        }
        if mode == Mode::Visible {
            assert!(canvas_cost.0 < tile_cost.0 && canvas_cost.1 < tile_cost.1);
            println!("128 poses (faces, batch dwords) tiles {tile_cost:?}, canvas {canvas_cost:?}");
        }
    }

    #[test]
    fn entire_turn_matches_window_reference() {
        use crate::geometry;
        use intel_3d::{Case, Triangle, ring};
        const DMA: u64 = 0x0800_0000;
        let mut plan = ring::Plan::new(
            DMA,
            core::array::from_fn(|i| 0x1000_0000 + i as u32 * 0x4000),
        )
        .unwrap();
        let mut memory = ring::tests::blank();
        let mut images = std::collections::BTreeSet::new();
        for step in 0..128 {
            let points = geometry::vertices(step);
            assert_eq!(points, geometry::vertices(step + 128));
            let encoded = geometry::packed(points);
            assert_eq!(encoded >> 48, 0);
            let bytes = encoded.to_le_bytes();
            let decoded = core::array::from_fn(|i| [bytes[i * 2], bytes[i * 2 + 1]]);
            let case = Case::Moving(Triangle::new(decoded).unwrap());
            plan.advance(DMA).unwrap();
            let used = plan.stage(&mut memory, case).unwrap();
            plan.replay(&mut memory, used).unwrap();
            plan.check_device(&memory, case).unwrap();
            let mut reference = [0; 3072];
            geometry::reference(points, &mut reference);
            assert!(images.insert(reference), "duplicate image at step {step}");
            for (p, &pixel) in memory.colors().iter().enumerate() {
                assert_eq!(
                    &pixel.to_be_bytes()[1..],
                    &reference[p * 3..p * 3 + 3],
                    "step {step} pixel {p}"
                );
            }
        }
    }
}
