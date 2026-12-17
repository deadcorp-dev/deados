//! Linux-only physical test for the native DeadOS Sandy Bridge blitter.
//! rustc --edition 2024 -O scripts/verify_gen6.rs -o /tmp/verify-gen6
//! No arguments runs BLT. --triangles submits only the private RCS probe.
//! --dump-triangles DIRECTORY writes unrelocated packets without opening a device.
//! Run as an unprivileged user with i915 render-node access and libdrm_intel.
//! i915 owns scheduling, mapping, fences and retirement. No display access.
#![allow(dead_code)]

#[path = "../kernel/src/graphics"]
mod graphics {
    pub mod intel_3d;
    pub mod intel_blt;
    pub mod render;
    pub mod surface;
}

use graphics::{
    intel_blt::{Linear, copy_batch},
    render::{Blit, RasterOp},
    surface::{Format, Layout, Rect, Surface},
};
use std::{
    ffi::{c_char, c_void},
    fs::OpenOptions,
    os::fd::AsRawFd,
    ptr::null_mut,
};

// libdrm intel_bufmgr.h and i915_drm.h, x86-64 Linux. Opaque handles.
type Handle = *mut c_void;
const I915_EXEC_RENDER: u32 = 1;
const I915_GEM_DOMAIN_INSTRUCTION: u32 = 0x10;
const I915_GEM_DOMAIN_VERTEX: u32 = 0x20;
const I915_EXEC_BLT: u32 = 3;
const I915_GEM_DOMAIN_RENDER: u32 = 2;

#[link(name = "drm_intel")]
unsafe extern "C" {
    fn drm_intel_bufmgr_gem_init(fd: i32, batch_size: i32) -> Handle;
    fn drm_intel_bufmgr_gem_get_devid(manager: Handle) -> i32;
    fn drm_intel_bufmgr_destroy(manager: Handle);
    fn drm_intel_bo_alloc(manager: Handle, name: *const c_char, size: usize, align: u32) -> Handle;
    fn drm_intel_bo_unreference(bo: Handle);
    fn drm_intel_bo_subdata(bo: Handle, offset: usize, size: usize, data: *const c_void) -> i32;
    fn drm_intel_bo_get_subdata(bo: Handle, offset: usize, size: usize, data: Handle) -> i32;
    fn drm_intel_bo_emit_reloc(
        bo: Handle,
        offset: u32,
        target: Handle,
        delta: u32,
        read: u32,
        write: u32,
    ) -> i32;
    fn drm_intel_bo_mrb_exec(
        bo: Handle,
        used: i32,
        rects: Handle,
        count: i32,
        dr4: i32,
        flags: u32,
    ) -> i32;
    fn drm_intel_gem_bo_wait(bo: Handle, timeout_ns: i64) -> i32;
}

struct Manager(Handle);
impl Drop for Manager {
    fn drop(&mut self) {
        unsafe { drm_intel_bufmgr_destroy(self.0) };
    }
}

struct Buffer<'a>(Handle, &'a Manager, usize);
impl Drop for Buffer<'_> {
    fn drop(&mut self) {
        unsafe { drm_intel_bo_unreference(self.0) };
    }
}

fn check(status: i32, operation: &str) {
    assert_eq!(status, 0, "{operation} failed ({status})");
}

impl<'a> Buffer<'a> {
    fn new(manager: &'a Manager, size: usize) -> Self {
        let handle = unsafe { drm_intel_bo_alloc(manager.0, c"DeadOS Gen6".as_ptr(), size, 4096) };
        assert!(!handle.is_null(), "GEM allocation failed");
        Self(handle, manager, size)
    }
    fn upload(&self, bytes: &[u8]) {
        assert!(bytes.len() <= self.2);
        check(
            unsafe { drm_intel_bo_subdata(self.0, 0, bytes.len(), bytes.as_ptr().cast()) },
            "upload",
        );
    }
    fn read(&self) -> Vec<u8> {
        let mut data = vec![0u8; self.2];
        check(
            unsafe { drm_intel_bo_get_subdata(self.0, 0, data.len(), data.as_mut_ptr().cast()) },
            "readback",
        );
        data
    }
    fn verify(&self, expected: &[u8], label: &str) {
        assert_eq!(expected.len(), self.2);
        let data = self.read();
        if let Some(i) = data.iter().zip(expected).position(|(a, b)| a != b) {
            panic!(
                "{label} byte {i}: got {}, expected {}",
                data[i], expected[i]
            );
        }
    }
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
fn blit(source: Rect, target: Rect) -> Blit {
    Blit {
        source,
        target,
        op: RasterOp::Copy,
    }
}

fn run(
    manager: &Manager,
    label: &str,
    (w, h): (u32, u32),
    pitches: (usize, usize),
    commands: &[Blit],
) {
    // These are disjoint symbolic addresses, never GEM or physical addresses.
    // Allocate an extra guard page after each image and check every byte.
    let linear = |offset, pitch| {
        let layout = Layout::new(w, h, pitch, Format::Bgrx).unwrap();
        let mapped_bytes = u32::try_from(layout.bytes().next_multiple_of(4096) + 4096).unwrap();
        Linear {
            layout,
            offset,
            mapped_bytes,
        }
    };
    let src = linear(0, pitches.0);
    let dst = linear(src.mapped_bytes, pitches.1);
    let input: Vec<u8> = (0..src.mapped_bytes)
        .map(|i| (i * 37 ^ (i >> 5) ^ (i >> 13) ^ 0x5a) as u8)
        .collect();
    let mut expected = vec![0xa5; dst.mapped_bytes as usize];
    let from = Buffer::new(manager, input.len());
    let to = Buffer::new(manager, expected.len());
    let batch = Buffer::new(manager, 4096);
    from.upload(&input);
    to.upload(&expected);
    let mut surface = Surface::bind(&mut expected, dst.layout).unwrap();
    let mut pixels = 0;
    for &command in commands {
        pixels += surface.blit(&input, src.layout, command).unwrap();
    }
    assert!(pixels > 0 && expected.iter().any(|&v| v != 0xa5));
    let mut staging = [0; 1024];
    let mut words = copy_batch(src, dst, commands, &mut staging)
        .unwrap()
        .to_vec();
    // Relocations replace only BR09 and BR12. Both targets are fresh private
    // linear objects. Never submit the native ring or a caller-provided stream.
    for (i, packet) in words.chunks_exact_mut(6).enumerate() {
        for (field, base, bo, write) in [
            (3, dst.offset, &to, I915_GEM_DOMAIN_RENDER),
            (5, src.offset, &from, 0),
        ] {
            let delta = packet[field].checked_sub(base).unwrap();
            assert!((delta as usize) < bo.2);
            packet[field] = delta;
            let position = ((i * 6 + field) * 4) as u32;
            check(
                unsafe {
                    drm_intel_bo_emit_reloc(
                        batch.0,
                        position,
                        bo.0,
                        delta,
                        I915_GEM_DOMAIN_RENDER,
                        write,
                    )
                },
                "relocation",
            );
        }
    }
    let bytes: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
    batch.upload(&bytes);
    check(
        unsafe {
            drm_intel_bo_mrb_exec(batch.0, bytes.len() as i32, null_mut(), 0, 0, I915_EXEC_BLT)
        },
        "BLT exec",
    );
    check(
        unsafe { drm_intel_gem_bo_wait(batch.0, 2_000_000_000) },
        "BLT wait",
    );
    to.verify(&expected, "destination");
    from.verify(&input, "source");
    println!(
        "PASS {label}: commands={}, pixels={pixels}, verified bytes={}",
        commands.len(),
        input.len() + expected.len()
    );
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let triangles = match args.as_slice() {
        [] => false,
        [option] if option == "--triangles" => true,
        [option, directory] if option == "--dump-triangles" => return dump_triangles(directory),
        _ => panic!("usage: verify-gen6 [--triangles | --dump-triangles DIRECTORY]"),
    };
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/dri/renderD128")
        .unwrap();
    let handle = unsafe { drm_intel_bufmgr_gem_init(file.as_raw_fd(), 4096) };
    assert!(!handle.is_null());
    let manager = Manager(handle);
    assert_eq!(unsafe { drm_intel_bufmgr_gem_get_devid(manager.0) }, 0x0126);
    if triangles {
        for case in Case::ALL {
            run_triangles(&manager, case);
        }
        return;
    }
    run(
        &manager,
        "checkpoint",
        (32, 24),
        (144, 160),
        &[blit(rect(2, 1, 29, 22), rect(-2, 2, 29, 22))],
    );
    let panel = rect(0, 0, 1366, 768);
    run(
        &manager,
        "LVDS geometry",
        (1366, 768),
        (5464, 5504),
        &[blit(panel, panel)],
    );
    run(
        &manager,
        "dirty rectangles",
        (1366, 768),
        (5504, 5504),
        &[
            blit(rect(13, 20, 401, 264), rect(-8, -9, 401, 264)),
            blit(rect(0, 0, 640, 480), rect(630, 243, 640, 480)),
            blit(rect(15, 9, 147, 90), rect(1289, 703, 147, 90)),
            blit(rect(19, 5, 1, 1), rect(1365, 767, 1, 1)),
        ],
    );
    // Fill one 4 KiB command page to its 170-copy limit. Later
    // rectangles overlap earlier destinations, so ordering matters.
    let mut dirty = Vec::new();
    for i in 0..170 {
        let w = 1 + (i * 73 % 303);
        let h = 1 + (i * 19 % 199);
        let x = (i * 37) % (1367 - w);
        let y = (i * 71) % (769 - h);
        let left = (i * 101) % 1366 - w / 2;
        let top = (i * 97) % 768 - h / 2;
        dirty.push(blit(rect(x, y, w, h), rect(left, top, w, h)));
    }
    run(
        &manager,
        "full command page",
        (1366, 768),
        (5504, 5536),
        &dirty,
    );
}

use graphics::intel_3d::{self, Case, Object, Page, Probe};

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().copied().flat_map(u32::to_le_bytes).collect()
}

fn dump_triangles(directory: &str) {
    let dir = std::path::Path::new(directory);
    std::fs::create_dir(dir).unwrap();
    for case in Case::ALL {
        let probe = Probe::new(case);
        for (name, data) in [("batch", probe.commands()), ("state", &probe.state()[..])] {
            std::fs::write(dir.join(format!("{case:?}.{name}")), bytes(data)).unwrap();
        }
        println!("{case:?} {:#?}", probe.relocations());
    }
}

const PAGE_BYTES: usize = size_of::<Page>();
const GUARD: u8 = 0xa5;

fn target(manager: &Manager, initial: u32) -> Buffer<'_> {
    let buffer = Buffer::new(manager, 2 * PAGE_BYTES);
    let mut data = bytes(&[initial; intel_3d::WORDS]);
    data.resize(2 * PAGE_BYTES, GUARD);
    buffer.upload(&data);
    buffer
}

fn read_target(buffer: &Buffer<'_>, name: &str) -> Page {
    let data = buffer.read();
    assert!(
        data[PAGE_BYTES..].iter().all(|&b| b == GUARD),
        "{name} guard damaged"
    );
    std::array::from_fn(|i| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap()))
}

fn run_triangles(manager: &Manager, case: Case) {
    let probe = Probe::new(case);
    let color = target(manager, intel_3d::CLEAR);
    let depth = target(manager, intel_3d::ONE);
    let sync = target(manager, 0);
    let state = Buffer::new(manager, PAGE_BYTES);
    // SNB PRM Vol 1 Part 3 p. 100 requires another valid translation
    // after a virtual batch for overfetch. Keep the extra page all MI_NOOP.
    let batch = Buffer::new(manager, 2 * PAGE_BYTES);
    state.upload(&bytes(probe.state()));
    let commands = bytes(probe.commands());
    let mut image = vec![0; 2 * PAGE_BYTES];
    image[..commands.len()].copy_from_slice(&commands);
    batch.upload(&image);

    // All five GEM objects are private to this draw. Only approved fields
    // in the batch and state may be relocated, never a GPU-written page.
    for patch in probe.relocations() {
        let owner = match patch.owner {
            Object::Batch => &batch,
            Object::State => &state,
            _ => unreachable!(),
        };
        let (bo, read, write) = match patch.target {
            Object::Batch => unreachable!(),
            Object::State => (
                &state,
                I915_GEM_DOMAIN_INSTRUCTION | I915_GEM_DOMAIN_VERTEX,
                0,
            ),
            target => {
                let buffer = match target {
                    Object::Color => &color,
                    Object::Depth => &depth,
                    Object::Sync => &sync,
                    _ => unreachable!(),
                };
                (buffer, I915_GEM_DOMAIN_RENDER, I915_GEM_DOMAIN_RENDER)
            }
        };
        let limit = if patch.owner == Object::Batch {
            commands.len()
        } else {
            PAGE_BYTES
        };
        assert!(patch.word < limit / 4 && (patch.delta as usize) < PAGE_BYTES);
        // SAFETY: all handles remain referenced until after retirement.
        check(
            unsafe {
                drm_intel_bo_emit_reloc(
                    owner.0,
                    (patch.word * 4) as u32,
                    bo.0,
                    patch.delta,
                    read,
                    write,
                )
            },
            "RCS relocation",
        );
    }
    println!("Submitting {case:?}, {} command bytes", commands.len());
    // SAFETY: initialized batch prefix, no cliprects. Only i915 owns the ring
    // and may retire in-flight mappings if waiting fails or times out.
    check(
        unsafe {
            drm_intel_bo_mrb_exec(
                batch.0,
                commands.len() as i32,
                null_mut(),
                0,
                0,
                I915_EXEC_RENDER,
            )
        },
        "RCS exec",
    );
    check(
        unsafe { drm_intel_gem_bo_wait(batch.0, 2_000_000_000) },
        "RCS wait",
    );
    // i915 rewrites relocation fields in the submitted prefix only.
    assert!(batch.read()[commands.len()..].iter().all(|&b| b == 0));
    let sync = read_target(&sync, "post-sync");
    let color = read_target(&color, "color");
    let depth = read_target(&depth, "depth");
    let [red, green, clear] = intel_3d::verify(case, &color, &depth, &sync).unwrap();
    println!("PASS {case:?} red={red} green={green} clear={clear}, depth, markers and guards");
}
