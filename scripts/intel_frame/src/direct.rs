//! The kernel's Intel frame backend driving this machine's GPU directly,
//! with i915 unbound. Linux only, as root. The backend owns GGTT
//! 384-512 MiB and the render ring exactly as it would in DeadOS; this
//! file supplies what the DeadOS display owner would: MMIO, forcewake,
//! pinned pages with physical addresses, and a clock.
use crate::graphics::frame::Slot;
use crate::graphics::intel_frame::backend::{
    self, Backend, Config, Fault, Memory, Resident, TextureInfo,
};
use crate::graphics::intel_frame::gfx6::ring::{self, Registers};
use crate::graphics::intel_frame::gtt;
use crate::graphics::memory::Pool;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::sync::atomic::{Ordering, fence};
use std::time::{Duration, Instant};

const PCI: &str = "/sys/bus/pci/devices/0000:00:02.0";
const BAR_BYTES: usize = 4 << 20;
const FORCEWAKE: u32 = 0xa18c;
const FORCEWAKE_ACK: u32 = 0x130090;
const THREAD_STATUS: u32 = 0x13805c;
const RESET: u32 = 0x941c;
const RESET_RENDER: u32 = 1 << 1;
const HUGE: usize = 2 << 20;
const ARENA_BYTES: usize = 256 << 20;

unsafe extern "C" {
    fn mmap(addr: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
}
const PROT_RW: i32 = 3;
const MAP_SHARED: i32 = 1;
const MAP_PRIVATE: i32 = 2;
const MAP_ANONYMOUS: i32 = 0x20;
const MAP_POPULATE: i32 = 0x8000;
const MAP_HUGETLB: i32 = 0x40000;
const MAP_LOCKED: i32 = 0x2000;

pub struct Mmio {
    base: *mut u8,
    clock: Instant,
}

impl Registers for Mmio {
    fn read(&self, reg: u32) -> u32 {
        assert!(reg % 4 == 0 && (reg as usize) < BAR_BYTES);
        unsafe { self.base.add(reg as usize).cast::<u32>().read_volatile() }
    }
    fn write(&mut self, reg: u32, value: u32) {
        assert!(reg % 4 == 0 && (reg as usize) < BAR_BYTES);
        // Ring and object stores must be visible before a doorbell.
        fence(Ordering::SeqCst);
        unsafe {
            self.base
                .add(reg as usize)
                .cast::<u32>()
                .write_volatile(value)
        }
    }
    fn ticks(&self) -> u64 {
        self.clock.elapsed().as_nanos() as u64
    }
}

impl Mmio {
    fn wait(&self, what: &str, ready: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !ready(self) {
            assert!(start.elapsed() < Duration::from_secs(2), "{what} timeout");
            std::hint::spin_loop();
        }
    }
}

/// Pages from the hugetlb arena: virtually contiguous, physically known.
pub struct Chunk {
    ptr: *mut u8,
    pages: usize,
    first: usize,
    physical: Vec<u64>,
}

impl Memory for Chunk {
    fn bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.pages * 4096) }
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.pages * 4096) }
    }
    fn words_mut(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr.cast(), self.pages * 1024) }
    }
    fn load(&self, word: usize) -> u32 {
        assert!(word < self.pages * 1024);
        unsafe { self.ptr.cast::<u32>().add(word).read_volatile() }
    }
    fn page(&self, index: usize) -> u64 {
        self.physical[index]
    }
}

pub struct Arena {
    base: *mut u8,
    free: Vec<bool>,
    physical: Vec<u64>,
}

impl Arena {
    fn new() -> Self {
        let want = ARENA_BYTES / HUGE;
        let mut n = String::new();
        File::open("/proc/sys/vm/nr_hugepages")
            .unwrap()
            .read_to_string(&mut n)
            .unwrap();
        if n.trim().parse::<usize>().unwrap_or(0) < want {
            std::fs::write("/proc/sys/vm/nr_hugepages", want.to_string()).unwrap();
        }
        let flags = MAP_PRIVATE | MAP_ANONYMOUS | MAP_POPULATE | MAP_HUGETLB | MAP_LOCKED;
        let base = unsafe { mmap(std::ptr::null_mut(), ARENA_BYTES, PROT_RW, flags, -1, 0) };
        assert!(base as isize != -1, "hugetlb arena: raise vm.nr_hugepages");
        let pages = ARENA_BYTES / 4096;
        unsafe { std::ptr::write_bytes(base, 0, ARENA_BYTES) };
        let pagemap = File::open("/proc/self/pagemap").unwrap();
        let mut physical = Vec::with_capacity(pages);
        for i in 0..pages {
            let virt = base as u64 + i as u64 * 4096;
            let mut entry = [0u8; 8];
            pagemap.read_exact_at(&mut entry, virt / 4096 * 8).unwrap();
            let e = u64::from_le_bytes(entry);
            assert!(e >> 63 == 1, "arena page not present");
            let pfn = e & ((1 << 55) - 1);
            assert!(pfn != 0, "pagemap needs CAP_SYS_ADMIN");
            physical.push(pfn * 4096);
        }
        Self {
            base,
            free: vec![true; pages],
            physical,
        }
    }
}

impl Pool<Chunk> for Arena {
    fn reserve(&mut self, pages: usize) -> Option<Chunk> {
        let mut run = 0;
        for i in 0..self.free.len() {
            run = if self.free[i] { run + 1 } else { 0 };
            if run == pages {
                let first = i + 1 - pages;
                self.free[first..=i].fill(false);
                let ptr = unsafe { self.base.add(first * 4096) };
                unsafe { std::ptr::write_bytes(ptr, 0, pages * 4096) };
                return Some(Chunk {
                    ptr,
                    pages,
                    first,
                    physical: self.physical[first..=i].to_vec(),
                });
            }
        }
        None
    }
    fn release(&mut self, chunk: Chunk) {
        self.free[chunk.first..chunk.first + chunk.pages].fill(true);
    }
}

pub struct Device {
    mmio: Mmio,
    arena: Arena,
    backend: Option<Backend<'static, Chunk>>,
    pub stats: Timed,
}

/// Backend counters plus host time in submit (decode, encode, queue)
/// and read (wait for the engine, then copy out).
#[derive(Debug, Default, Clone, Copy)]
pub struct Timed {
    pub backend: backend::Stats,
    pub submit: Duration,
    pub read: Duration,
    pub present: Duration,
    pub park: Duration,
    pub parks: u64,
}

const OWNER: u32 = 1;
/// Where the lab maps its stand-in scanout: below the backend's range,
/// like the panel plane DeadOS presents to at GTT 0.
const SCANOUT: u32 = 256 << 20;

/// Linear pages in the GTT at SCANOUT, for presents to land in.
pub struct Scanout {
    pub address: u32,
    pub pitch: u32,
    chunk: Chunk,
}

impl Scanout {
    pub fn bytes(&self) -> &[u8] {
        self.chunk.bytes()
    }
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        self.chunk.bytes_mut()
    }
}
const PREVIOUS: [u32; 4] = [0x1000_0000, 0x40, 0x40, 0x1000_1000];

fn report(fault: Fault) -> bool {
    match fault {
        Fault::Request(e) => eprintln!("frame request failed: {e:?}"),
        Fault::Device(reason) => eprintln!("frame device failed: {reason}"),
    }
    false
}

impl Device {
    pub fn open() -> Self {
        assert!(
            std::fs::read_link(format!("{PCI}/driver")).is_err(),
            "unbind i915 first: echo 0000:00:02.0 > /sys/bus/pci/drivers/i915/unbind"
        );
        // Memory decode and bus mastering, which i915's removal clears.
        let config = OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!("{PCI}/config"))
            .unwrap();
        let mut command = [0u8; 2];
        config.read_exact_at(&mut command, 4).unwrap();
        let value = u16::from_le_bytes(command) | 0x6;
        config.write_all_at(&value.to_le_bytes(), 4).unwrap();

        let bar = OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!("{PCI}/resource0"))
            .unwrap();
        let base = unsafe {
            mmap(
                std::ptr::null_mut(),
                BAR_BYTES,
                PROT_RW,
                MAP_SHARED,
                bar.as_raw_fd(),
                0,
            )
        };
        assert!(base as isize != -1, "map BAR0");
        std::mem::forget(bar);
        let mut mmio = Mmio {
            base,
            clock: Instant::now(),
        };
        // SNB forcewake for the whole session (PRM Vol 1 Part 3, GT power).
        mmio.write(FORCEWAKE, 1);
        mmio.wait("forcewake", |m| m.read(FORCEWAKE_ACK) & 1 != 0);
        mmio.wait("GT threads", |m| m.read(THREAD_STATUS) & 7 == 0);
        let regs = |m: &Mmio| {
            format!(
                "ctl={:#x} head={:#x} tail={:#x} start={:#x} hws={:#x} mode={:#x} instpm={:#x} gfx_mode={:#x} fault={:#x}",
                m.read(ring::CONTROL),
                m.read(ring::HEAD),
                m.read(ring::TAIL),
                m.read(ring::START),
                m.read(ring::STATUS_PAGE),
                m.read(ring::MODE),
                m.read(ring::INSTPM),
                m.read(ring::GRAPHICS_MODE),
                m.read(ring::FAULT),
            )
        };
        eprintln!("rcs before: {}", regs(&mmio));
        // Start from a reset render engine, as i915 would after a hang.
        mmio.write(RESET, RESET_RENDER);
        mmio.wait("render reset", |m| m.read(RESET) & RESET_RENDER == 0);
        if mmio.read(ring::GRAPHICS_MODE) & (1 << 9) != 0 {
            mmio.write(ring::GRAPHICS_MODE, 1 << 25);
        }
        // Stand in for the old tile renderer: a disabled ring it will
        // resume from its own position. Parking must restore all of it.
        for (reg, value) in [ring::START, ring::HEAD, ring::TAIL, ring::STATUS_PAGE]
            .into_iter()
            .zip(PREVIOUS)
        {
            mmio.write(reg, value);
        }
        eprintln!("rcs reset:  {}", regs(&mmio));

        let mut arena = Arena::new();
        let slots =
            Box::leak(vec![Slot::<TextureInfo>::default(); backend::TEXTURES].into_boxed_slice());
        let texels: &'static mut [Option<Resident<Chunk>>] = Box::leak(
            (0..backend::TEXTURES)
                .map(|_| None)
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );
        let swizzle = std::env::var("LAB_SWIZZLE").is_ok_and(|v| v == "1");
        let config = Config {
            swizzle,
            timeout: 2_000_000_000,
        };
        let backend = match Backend::start(&mut mmio, &mut arena, config, slots, texels) {
            Ok(b) => b,
            Err(reason) => panic!("backend start: {reason}; {}", regs(&mmio)),
        };
        eprintln!("rcs started: {}", regs(&mmio));
        Self {
            mmio,
            arena,
            backend: Some(backend),
            stats: Timed::default(),
        }
    }

    pub fn create_surface(&mut self, w: u32, h: u32) -> Option<u32> {
        let (mmio, arena) = (&mut self.mmio, &mut self.arena);
        let b = self.backend.as_mut().unwrap();
        b.create_surface(mmio, arena, OWNER, w, h)
            .map_err(report)
            .ok()
    }

    pub fn release_surface(&mut self, s: u32) {
        let (mmio, arena) = (&mut self.mmio, &mut self.arena);
        let b = self.backend.as_mut().unwrap();
        let _ = b.release_surface(mmio, arena, OWNER, s).map_err(report);
    }

    pub fn create_texture(&mut self, w: u32, h: u32, levels: u32) -> Option<u32> {
        let (mmio, arena) = (&mut self.mmio, &mut self.arena);
        let b = self.backend.as_mut().unwrap();
        b.create_texture(mmio, arena, OWNER, [w, h, levels])
            .map_err(report)
            .ok()
    }

    pub fn upload_texture(&mut self, t: u32, level: u32, pixels: &[[u8; 4]]) -> bool {
        let mmio = &self.mmio;
        let b = self.backend.as_mut().unwrap();
        b.upload_rows(mmio, OWNER, t, level, 0, pixels.as_flattened())
            .map_err(report)
            .is_ok()
    }

    pub fn release_texture(&mut self, t: u32) {
        let (mmio, arena) = (&mut self.mmio, &mut self.arena);
        let b = self.backend.as_mut().unwrap();
        let _ = b.release_texture(mmio, arena, OWNER, t).map_err(report);
    }

    pub fn submit(&mut self, s: u32, words: &[u32]) -> bool {
        let mmio = &mut self.mmio;
        let b = self.backend.as_mut().unwrap();
        let start = Instant::now();
        let ok = b.submit(mmio, OWNER, s, words).map_err(report).is_ok();
        self.stats.submit += start.elapsed();
        self.stats.backend = b.stats;
        ok
    }

    pub fn read(&mut self, s: u32, plane: u32, out: &mut [u8]) -> bool {
        let mmio = &mut self.mmio;
        let b = self.backend.as_mut().unwrap();
        let start = Instant::now();
        let mut ok = b.read(&*mmio, OWNER, s, plane, out).map_err(report).is_ok();
        self.stats.read += start.elapsed();
        if plane == deados_abi::graphics::frame::COLOR {
            // DeadOS parks before every desktop copy.
            let start = Instant::now();
            ok &= b.park(mmio).map_err(report).is_ok();
            self.stats.park += start.elapsed();
            let left = ring::Ring::snapshot(&*mmio);
            if left != PREVIOUS || mmio.read(ring::CONTROL) != 0 {
                eprintln!(
                    "park left {left:x?}, control {:#x}",
                    mmio.read(ring::CONTROL)
                );
                ok = false;
            }
            self.stats.parks += 1;
        }
        ok
    }

    pub fn write(&mut self, s: u32, plane: u32, data: &[u8]) -> bool {
        let mmio = &self.mmio;
        let b = self.backend.as_mut().unwrap();
        b.write(mmio, OWNER, s, plane, data).map_err(report).is_ok()
    }

    /// Map a 64-byte aligned linear plane of `width` by `height` pixels.
    pub fn scanout(&mut self, width: u32, height: u32) -> Scanout {
        let pitch = (width * 4).next_multiple_of(64);
        let pages = (pitch * height).div_ceil(4096) as usize;
        let chunk = self.arena.reserve(pages).expect("scanout pages");
        for page in 0..pages {
            let pte = gtt::entry(chunk.page(page)).unwrap();
            self.mmio
                .write(0x20_0000 + (SCANOUT / 4096 + page as u32) * 4, pte);
        }
        self.mmio.write(0x10_1008, 1);
        let _ = self.mmio.read(0x10_1008);
        Scanout {
            address: SCANOUT,
            pitch,
            chunk,
        }
    }

    /// Queue a copy of surface `s` with its top-left pixel at (x, y).
    pub fn present(&mut self, s: u32, scanout: &Scanout, x: u32, y: u32) -> bool {
        let (mmio, arena) = (&mut self.mmio, &mut self.arena);
        let b = self.backend.as_mut().unwrap();
        let address = scanout.address + y * scanout.pitch + x * 4;
        let start = Instant::now();
        let ok = b
            .present(mmio, arena, OWNER, s, address, scanout.pitch)
            .map_err(report)
            .is_ok();
        self.stats.present += start.elapsed();
        self.stats.backend = b.stats;
        ok
    }

    /// The backend's copy of the last present, after the engine wrote it.
    pub fn presented(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        let b = self.backend.as_mut().unwrap();
        let start = Instant::now();
        let copy = b
            .presented(&self.mmio)
            .map(|(w, h, bytes)| (w, h, bytes.to_vec()))
            .map_err(report)
            .ok();
        self.stats.read += start.elapsed();
        copy
    }

    /// Stop the ring and release forcewake.
    pub fn close(&mut self) {
        if let Some(b) = self.backend.take() {
            if let Err(reason) = b.shutdown(&mut self.mmio, &mut self.arena) {
                eprintln!("shutdown: {reason}");
            }
        }
        self.mmio.write(FORCEWAKE, 0);
    }
}
