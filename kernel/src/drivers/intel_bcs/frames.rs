//! Retained frames (deados_abi::graphics::frame) on the Gen6 render engine.
//! The copy engine and the tile renderer share the GT: each call holds
//! forcewake only while it runs, and the display parks the ring, which
//! restores the registers the other render user left, before either of
//! them runs. The backend owns GGTT 384-512 MiB for the rest of the boot.
use super::super::{
    clock::{Clock, ticks},
    hal::Pages,
};
use core::sync::atomic::{AtomicBool, Ordering};
use deados_abi::graphics::frame as f;
use deados_kernel::{
    graphics::{
        device::Error,
        frame::Slot,
        intel_frame::{
            backend::{
                Backend, Config, Fault, GTT_FIRST, GTT_PAGES, Memory, Resident, TEXTURES,
                TextureInfo,
            },
            gfx6::ring::Registers,
        },
        memory::{Pool, gpu::Backing},
    },
    memory::PhysicalMemory,
};

const WAKE: u32 = 0xa18c;
const ACK: u32 = 0x13_0090;
const THREAD: u32 = 0x13_805c;
const GTT_ALIAS: u32 = 0x20_0000;
const STAGING: usize = f::MAX_WORDS * 4;

// The backend borrows both texture tables for the rest of the boot.
static mut SLOTS: [Slot<TextureInfo>; TEXTURES] = [TextureInfo::EMPTY; TEXTURES];
static mut TEXELS: [Option<Resident<Pages>>; TEXTURES] = [const { None }; TEXTURES];
static TAKEN: AtomicBool = AtomicBool::new(false);

struct Mmio {
    registers: u64,
}

impl Registers for Mmio {
    fn read(&self, reg: u32) -> u32 {
        assert!(reg % 4 == 0 && reg < 0x40_0000);
        // SAFETY: a 32-bit register or GGTT alias entry in the permanent
        // 4 MiB BAR mapping the display owner donated.
        unsafe { ((self.registers + u64::from(reg)) as *const u32).read_volatile() }
    }
    fn write(&mut self, reg: u32, value: u32) {
        let first = GTT_ALIAS + GTT_FIRST * 4;
        assert!(
            matches!(
                reg,
                // Forcewake, ARB_MODE, the GGTT flush and the render ring:
                // tail, head, start, control, MI_MODE, INSTPM and status.
                WAKE | 0x4030
                    | 0x10_1008
                    | 0x2030
                    | 0x2034
                    | 0x2038
                    | 0x203c
                    | 0x209c
                    | 0x20c0
                    | 0x4080
            ) || (reg % 4 == 0 && (first..first + GTT_PAGES * 4).contains(&reg))
        );
        // SAFETY: the set excludes display registers, the copy engine and
        // every translation outside the backend's own range.
        unsafe { ((self.registers + u64::from(reg)) as *mut u32).write_volatile(value) }
    }
    fn ticks(&self) -> u64 {
        ticks()
    }
}

impl Memory for Pages {
    fn bytes(&self) -> &[u8] {
        self.as_ref()
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        self.as_mut()
    }
    fn words_mut(&mut self) -> &mut [u32] {
        let bytes = self.as_mut();
        // SAFETY: page-aligned exclusive storage of whole words.
        unsafe { core::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast(), bytes.len() / 4) }
    }
    fn load(&self, word: usize) -> u32 {
        let bytes = self.as_ref();
        assert!(word < bytes.len() / 4);
        // SAFETY: an aligned word inside the loan, which the engine writes.
        unsafe { bytes.as_ptr().cast::<u32>().add(word).read_volatile() }
    }
    fn page(&self, index: usize) -> u64 {
        self.physical() + index as u64 * 4096
    }
}

pub(crate) struct Frames {
    mmio: Mmio,
    timeout: u64,
    backend: Backend<'static, Pages>,
    staging: Pages,
    /// Linear copy of one plane for READ and WRITE, grown on demand.
    plane: Option<Pages>,
}

type Result<T> = core::result::Result<T, Error>;

fn wait(mmio: &Mmio, timeout: u64, ready: impl Fn(&Mmio) -> bool) -> bool {
    let start = ticks();
    while !ready(mmio) {
        if ticks().wrapping_sub(start) >= timeout {
            return ready(mmio);
        }
        core::hint::spin_loop();
    }
    true
}

/// Run `work` with the GT awake. The copy engine requires forcewake to
/// be free between calls.
fn awake<T>(
    mmio: &mut Mmio,
    timeout: u64,
    work: impl FnOnce(&mut Mmio) -> T,
) -> core::result::Result<T, &'static str> {
    if mmio.read(ACK) & 1 != 0 || mmio.read(WAKE) != 0 {
        return Err("Intel frames: wake busy");
    }
    mmio.write(WAKE, 1);
    let ready = wait(mmio, timeout, |m| {
        let ack = m.read(ACK);
        ack != u32::MAX && ack & 1 != 0 && m.read(THREAD) & 7 == 0
    });
    let result = ready.then(|| work(mmio));
    mmio.write(WAKE, 0);
    let released = wait(mmio, timeout, |m| m.read(ACK) & 1 == 0);
    match (result, released) {
        (Some(value), true) => Ok(value),
        (None, _) => Err("Intel frames: wake timeout"),
        (_, false) => Err("Intel frames: wake release failed"),
    }
}

fn outcome<T>(
    result: core::result::Result<core::result::Result<T, Fault>, &'static str>,
) -> Result<T> {
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(Fault::Request(error))) => Err(error),
        Ok(Err(Fault::Device(reason))) | Err(reason) => {
            use core::fmt::Write;
            let _ = writeln!(
                super::super::serial::Serial::emergency(),
                "deados: Intel frames failed: {reason}"
            );
            Err(Error::Lost)
        }
    }
}

impl Frames {
    /// SAFETY: `registers` is the GT owner's permanent BAR mapping, the
    /// copy engine has started, and GGTT 384-512 MiB belongs to no one.
    pub(crate) unsafe fn start(
        registers: u64,
        memory: &mut PhysicalMemory<'_>,
    ) -> core::result::Result<Self, &'static str> {
        if TAKEN.swap(true, Ordering::AcqRel) {
            return Err("Intel frames already started");
        }
        let hz = Clock::calibrate_tsc()?;
        let mut mmio = Mmio { registers };
        let staging =
            Pool::reserve(memory, STAGING / 4096).ok_or("Intel frames: no staging memory")?;
        // SAFETY: TAKEN hands both tables out once, to this backend only.
        let (slots, texels) = unsafe { (&mut *(&raw mut SLOTS), &mut *(&raw mut TEXELS)) };
        let config = Config {
            swizzle: false,
            timeout: hz * 2,
        };
        let started = awake(&mut mmio, hz / 20, |m| {
            Backend::start(m, memory, config, slots, texels)
        });
        match started {
            Ok(Ok(backend)) => Ok(Self {
                mmio,
                timeout: hz / 20,
                backend,
                staging,
                plane: None,
            }),
            Ok(Err(reason)) | Err(reason) => {
                Pool::release(memory, staging);
                Err(reason)
            }
        }
    }

    fn run<T>(
        &mut self,
        work: impl FnOnce(&mut Mmio, &mut Backend<'static, Pages>) -> core::result::Result<T, Fault>,
    ) -> Result<T> {
        let backend = &mut self.backend;
        outcome(awake(&mut self.mmio, self.timeout, |m| work(m, backend)))
    }

    /// Wait for the engine and hand the ring back. Without forcewake or
    /// register access while already parked.
    pub(crate) fn park(&mut self) -> Result<()> {
        if !self.backend.active() {
            return Ok(());
        }
        self.run(|m, b| b.park(m))
    }

    pub(crate) fn retire(&mut self, memory: &mut PhysicalMemory<'_>, owner: u32) {
        let _ = self.run(|m, b| b.retire(m, memory, owner));
    }

    pub(crate) fn create_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        width: u32,
        height: u32,
    ) -> Result<u32> {
        self.run(|m, b| b.create_surface(m, memory, owner, width, height))
    }

    pub(crate) fn release_surface(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<()> {
        self.run(|m, b| b.release_surface(m, memory, owner, id))
    }

    pub(crate) fn create_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        size: [u32; 3],
    ) -> Result<u32> {
        self.run(|m, b| b.create_texture(m, memory, owner, size))
    }

    /// Width, height and staged rows per chunk of one level.
    pub(crate) fn texture_level(
        &mut self,
        owner: u32,
        id: u32,
        level: u32,
    ) -> Result<(u32, u32, u32)> {
        let (w, h) = outcome(Ok(self.backend.texture_level(owner, id, level)))?;
        Ok((w, h, (STAGING / (w as usize * 4)) as u32))
    }

    pub(crate) fn staging(&mut self) -> &mut [u8] {
        self.staging.as_mut()
    }

    /// Store rows `y..y + n` already captured into staging.
    pub(crate) fn upload_rows(
        &mut self,
        owner: u32,
        id: u32,
        level: u32,
        rows: [u32; 2],
    ) -> Result<()> {
        let [y, n] = rows;
        let (w, _, chunk) = self.texture_level(owner, id, level)?;
        if n > chunk {
            return Err(Error::InvalidParameter);
        }
        let data = &self.staging.as_ref()[..(w * n * 4) as usize];
        let backend = &mut self.backend;
        outcome(awake(&mut self.mmio, self.timeout, |m| {
            backend.upload_rows(&*m, owner, id, level, y, data)
        }))
    }

    pub(crate) fn release_texture(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        id: u32,
    ) -> Result<()> {
        self.run(|m, b| b.release_texture(m, memory, owner, id))
    }

    pub(crate) fn finish(&mut self) -> Result<()> {
        self.run(|m, b| b.finish(m))
    }

    /// Execute `count` words already captured into staging.
    pub(crate) fn submit(&mut self, owner: u32, surface: u32, count: usize) -> Result<()> {
        let bytes = self.staging.as_ref();
        if count > bytes.len() / 4 {
            return Err(Error::InvalidParameter);
        }
        // SAFETY: page-aligned private storage of whole words.
        let words = unsafe { core::slice::from_raw_parts(bytes.as_ptr().cast::<u32>(), count) };
        let backend = &mut self.backend;
        outcome(awake(&mut self.mmio, self.timeout, |m| {
            backend.submit(m, owner, surface, words)
        }))
    }

    pub(crate) fn surface_size(&self, owner: u32, surface: u32) -> Result<(u32, u32)> {
        outcome(Ok(self.backend.surface_size(owner, surface)))
    }

    /// Queue a copy of the color plane to the panel plane, top-left pixel
    /// at GTT byte `address` with `pitch` bytes a row, and to the copy
    /// `presented` returns. The caller owns that part of the panel plane.
    pub(crate) fn present(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        address: u32,
        pitch: u32,
    ) -> Result<()> {
        self.run(|m, b| b.present(m, memory, owner, surface, address, pitch))
    }

    /// Width, height and pixels of the last present once the engine has
    /// written them, `width * 4` bytes a row.
    pub(crate) fn presented(&mut self) -> Result<(u32, u32, &[u8])> {
        let backend = &mut self.backend;
        outcome(awake(&mut self.mmio, self.timeout, move |m| {
            backend.presented(&*m)
        }))
    }

    /// The linear copy of one plane, without device access.
    pub(crate) fn plane(
        &mut self,
        memory: &mut PhysicalMemory<'_>,
        owner: u32,
        surface: u32,
        plane: u32,
    ) -> Result<&mut [u8]> {
        let (w, h) = outcome(Ok(self.backend.surface_size(owner, surface)))?;
        if plane != f::COLOR && plane != f::DEPTH {
            return Err(Error::InvalidParameter);
        }
        let bytes = (w * h * 4) as usize;
        if self.plane.as_ref().is_none_or(|p| p.as_ref().len() < bytes) {
            if let Some(old) = self.plane.take() {
                Pool::release(memory, old);
            }
            self.plane = Some(Pool::reserve(memory, bytes.div_ceil(4096)).ok_or(Error::NoMemory)?);
        }
        Ok(&mut self.plane.as_mut().unwrap().as_mut()[..bytes])
    }

    /// Copy between the engine's plane and its linear copy.
    pub(crate) fn transfer(
        &mut self,
        owner: u32,
        surface: u32,
        plane: u32,
        to_device: bool,
    ) -> Result<()> {
        let (w, h) = outcome(Ok(self.backend.surface_size(owner, surface)))?;
        let bytes = (w * h * 4) as usize;
        let copy = self.plane.as_mut().ok_or(Error::InvalidParameter)?.as_mut();
        if copy.len() < bytes {
            return Err(Error::InvalidParameter);
        }
        let copy = &mut copy[..bytes];
        let backend = &mut self.backend;
        outcome(awake(&mut self.mmio, self.timeout, |m| {
            if to_device {
                backend.write(&*m, owner, surface, plane, copy)
            } else {
                backend.read(&*m, owner, surface, plane, copy)
            }
        }))
    }
}
