//! High-speed isochronous IN. The controller owns the periodic schedule.
//! Only the BSP services or publishes descriptors, never a user mapping.
use super::*;
use deados_kernel::drivers::uvc::{self, Endpoint};

const COUNT: usize = 64;
const STRIDE: usize = 6 * 4096;
const ITD: usize = 128; // includes the optional upper address words
const DATA_START: usize = 1024 * ITD;
const IMAGE: usize = DATA_START + COUNT * STRIDE;
type Memory = DmaBuffer<[u8; IMAGE + 2 * uvc::BYTES]>;

#[derive(Default)]
pub(super) struct Camera {
    pub(super) device: Option<Device>,
    memory: Option<Memory>,
    stream: Option<Stream>,
    needs_clear: bool,
}
struct Stream {
    owner: u32,
    endpoint: Endpoint,
    next: usize,
    frame: uvc::Frame,
    back: usize,
    ready: bool,
    last_poll: u64,
    last_read: u64,
    last_frame: u64,
}

impl Camera {
    pub(super) fn detach(&mut self) {
        self.device = None;
        self.stream = None;
    }
}

fn descriptor(mem: &Memory, index: usize) -> *mut u32 {
    assert!(index < 1024);
    mem.as_ptr().cast::<u8>().wrapping_add(index * ITD).cast()
}

fn arm(mem: &Memory, dev: Device, ep: Endpoint, index: usize) {
    let at = DATA_START + index % COUNT * STRIDE;
    let words = ep.itd(dev.address, mem.bus_address() as u32 + at as u32);
    let ptr = descriptor(mem, index);
    // SAFETY: this inactive iTD lies ahead of the current frame. The old
    // slot sharing its buffer has completed or the schedule is stopped.
    unsafe {
        for i in 9..16 {
            ptr.add(i).write_volatile(words[i]);
        }
        fence(Ordering::Release);
        for i in (1..9).rev() {
            ptr.add(i).write_volatile(words[i]);
        }
    }
}

impl Controller {
    pub(crate) fn has_camera(&self) -> bool {
        self.camera.device.is_some() && !self.hot.failed && !self.async_failed.get()
    }

    pub(crate) fn camera_owner(&self) -> Option<u32> {
        self.camera.stream.as_ref().map(|s| s.owner)
    }

    pub(crate) fn start_camera(
        &mut self,
        owner: u32,
        now: u64,
        pool: &mut DmaPool,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<()> {
        if !self.has_camera() || self.camera.stream.is_some() {
            return Err("camera unavailable");
        }
        let dev = self.camera.device.unwrap();
        if self.camera.memory.is_none() {
            self.camera.memory = Some(pool.allocate(memory, 32)?);
        }
        let result = (|| {
            self.control(dev, [0, 9, 1, 0, 0, 0, 0, 0], &mut [])?;
            let mut probe = uvc::probe();
            self.control(dev, [0x21, 1, 0, 1, 1, 0, 26, 0], &mut probe)?;
            self.control(dev, [0xa1, 0x81, 0, 1, 1, 0, 26, 0], &mut probe)?;
            let endpoint = Endpoint::negotiated(&probe).ok_or("unsupported UVC probe")?;
            self.control(dev, [0x21, 1, 0, 2, 1, 0, 26, 0], &mut probe)?;
            self.control(dev, [1, 11, endpoint.alternate, 0, 1, 0, 0, 0], &mut [])?;
            self.camera.needs_clear = true;
            self.camera.stream = Some(Stream {
                owner,
                endpoint,
                next: 0,
                frame: uvc::Frame::default(),
                back: 0,
                ready: false,
                last_poll: now,
                last_read: now,
                last_frame: now,
            });
            self.periodic()?;
            let _ = writeln!(
                Serial::emergency(),
                "deados: UVC started alt={}",
                endpoint.alternate
            );
            Ok(())
        })();
        if result.is_err() {
            if self.camera.stream.take().is_some() {
                let _ = self.periodic();
            }
            let _ = self.control(dev, [1, 11, 0, 0, 1, 0, 0, 0], &mut []);
            let _ = self.control(dev, [0, 9, 0, 0, 0, 0, 0, 0], &mut []);
        }
        result
    }

    pub(crate) fn stop_camera(&mut self) -> Result<()> {
        if self.camera.stream.take().is_none() {
            return Ok(());
        }
        let dev = self.camera.device.unwrap();
        let unlink = self.periodic();
        let idle = self.control(dev, [1, 11, 0, 0, 1, 0, 0, 0], &mut []);
        let off = self.control(dev, [0, 9, 0, 0, 0, 0, 0, 0], &mut []);
        let result = unlink.and(idle.or(off));
        let _ = writeln!(Serial::emergency(), "deados: UVC stop {result:?}");
        result
    }

    /// Called only with the periodic schedule confirmed stopped. Each iTD
    /// precedes the existing HID/ECM heads for its particular frame.
    pub(super) fn link_camera(&mut self) -> bool {
        let start = ((self.read(12) as usize >> 3) + 4) % 1024;
        let Some(s) = &mut self.camera.stream else {
            if self.camera.needs_clear {
                // SAFETY: periodic ownership has returned and all iTDs were
                // removed from the list. Clear packets and both CPU images.
                unsafe {
                    self.camera
                        .memory
                        .as_ref()
                        .unwrap()
                        .as_ptr()
                        .write_bytes(0, 1)
                };
                self.camera.needs_clear = false;
            }
            return false;
        };
        let mem = self.camera.memory.as_ref().unwrap();
        let dev = self.camera.device.unwrap();
        // SAFETY: no hardware owns the stopped list. Clear old active
        // transactions and high words before rebuilding the frame links.
        unsafe {
            mem.as_ptr().cast::<u8>().write_bytes(0, DATA_START);
            for i in 0..1024 {
                descriptor(mem, i).write(self.dma.read(4 * i));
                self.dma
                    .write(4 * i, mem.bus_address() as u32 + (i * ITD) as u32);
            }
        }
        for i in 0..COUNT {
            arm(mem, dev, s.endpoint, (start + i) % 1024);
        }
        s.next = start;
        s.frame.lost();
        true
    }

    pub(crate) fn service_camera(&mut self, now: u64) {
        let Some(s) = self.camera.stream.as_ref() else {
            return;
        };
        if self.hot.failed
            || self.async_failed.get()
            || self.read(4) & (HSE | HALT) != 0
            || now.saturating_sub(s.last_read) > 2500
            || now.saturating_sub(s.last_frame) > 3500
        {
            let _ = self.stop_camera();
            return;
        }
        if now <= s.last_poll {
            return;
        }
        let current = (self.read(12) as usize >> 3) % 1024;
        let s = self.camera.stream.as_mut().unwrap();
        let late = now - s.last_poll > 50;
        s.last_poll = now;
        let elapsed = (current + 1024 - s.next) % 1024;
        if late || (COUNT - 4..1024 - 4).contains(&elapsed) {
            // Recover from a long BSP stall without publishing an iTD
            // under the hardware's prefetch window.
            if self.periodic().is_err() {
                let _ = self.stop_camera();
            }
            return;
        }
        if elapsed >= COUNT {
            return;
        }
        let mem = self.camera.memory.as_ref().unwrap();
        for _ in 0..elapsed {
            let index = s.next;
            let ptr = descriptor(mem, index);
            let length = (s.endpoint.packet * s.endpoint.mult) as usize;
            // SAFETY: all eight transactions have left hardware ownership
            // before sampling any data. Active descriptors are never reused.
            let words =
                core::array::from_fn::<_, 8, _>(|i| unsafe { ptr.add(i + 1).read_volatile() });
            if words.iter().any(|w| w >> 31 != 0) {
                break;
            }
            fence(Ordering::Acquire);
            for (i, w) in words.into_iter().enumerate() {
                let n = ((w >> 16) & 4095) as usize;
                if w >> 28 != 0 || n > length {
                    s.frame.lost();
                    continue;
                }
                let at = DATA_START + index % COUNT * STRIDE + i * length;
                // SAFETY: n is bounded by the negotiated microframe size.
                // Neither CPU image is ever addressed by an iTD.
                let base = mem.as_ptr().cast::<u8>();
                let complete = unsafe {
                    s.frame.packet(
                        core::slice::from_raw_parts(base.add(at), n),
                        core::slice::from_raw_parts_mut(
                            base.add(IMAGE + s.back * uvc::BYTES),
                            uvc::BYTES,
                        ),
                    )
                };
                if complete {
                    s.ready = true;
                    s.back ^= 1;
                    s.last_frame = now;
                }
            }
            arm(
                mem,
                self.camera.device.unwrap(),
                s.endpoint,
                (index + COUNT) % 1024,
            );
            s.next = (index + 1) % 1024;
        }
    }

    pub(crate) fn read_camera(&mut self, now: u64) -> Option<&[u8]> {
        let s = self.camera.stream.as_mut()?;
        s.last_read = now;
        if !core::mem::take(&mut s.ready) {
            return None;
        }
        let mem = self.camera.memory.as_ref().unwrap();
        // SAFETY: the published CPU image is immutable until the next
        // exclusive controller service. Only a complete frame is exposed.
        Some(unsafe {
            core::slice::from_raw_parts(
                mem.as_ptr()
                    .cast::<u8>()
                    .add(IMAGE + (s.back ^ 1) * uvc::BYTES),
                uvc::BYTES,
            )
        })
    }
}
