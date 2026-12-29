//! Two independent fenced requests. Split virtqueue, no event
//! index, indirect descriptors, MSI-X or notification data (Virtio 1.2 §2.7).
use super::super::{
    clock::{Clock, ticks},
    hal::{MmioMapping, Pages},
    pci,
};
use super::profile::{Profile, Stage, Start};
use core::sync::atomic::{Ordering, fence};
use deados_kernel::{
    graphics::{
        memory::{Pool, gpu::Backing},
        virtio::{
            CHAINS, Command, Control, HEADER, REPLY_WORDS, REQUEST_WORDS, Registers, Request, virgl,
        },
    },
    memory::PhysicalMemory,
};

const COUNT: u16 = 8;
const AVAIL: usize = 128;
const USED: usize = 192;
const REQUEST: usize = 320;
const RESOURCE_WORDS: usize = HEADER + 12;
const RESPONSE: usize = 400;
const STRIDE: usize = 1872;
const _: () = {
    assert!(COUNT as usize * 16 <= AVAIL && AVAIL % 2 == 0);
    assert!(AVAIL + 6 + COUNT as usize * 2 <= USED && USED % 4 == 0);
    assert!(USED + 6 + COUNT as usize * 8 <= REQUEST);
    assert!(REQUEST + REQUEST_WORDS * 4 <= RESPONSE);
    assert!(REQUEST + RESOURCE_WORDS * 4 <= RESPONSE);
    assert!(2 * CHAINS <= COUNT as usize);
    assert!(RESPONSE + REPLY_WORDS * 4 <= REQUEST + STRIDE);
    assert!(REQUEST + CHAINS * STRIDE <= 4096);
};

pub(super) struct Queue {
    pci: pci::Function,
    saved: u16,
    registers: Registers,
    base: u64,
    doorbell: u64,
    buffer: Pages,
    hz: u64,
    control: Control,
    pub(super) profile: Profile,
    pub(super) cursor: virgl::CursorCache,
}

#[cold]
fn report_timeout(ticket: u64, request: Request, elapsed: u64, hz: u64) {
    use core::fmt::Write;
    let mut serial = super::Serial::emergency();
    let _ = write!(serial, "deados: VirtIO-GPU deadline fence={ticket:#x}");
    if let Request::Virgl(opcode) = request {
        let _ = write!(serial, " type={opcode:#x}");
    }
    let _ = writeln!(serial, " elapsed_ticks={elapsed} hz={hz}");
}

impl Queue {
    pub(super) fn new(
        pci: pci::Function,
        mapping: MmioMapping,
        registers: Registers,
        memory: &mut PhysicalMemory<'_>,
    ) -> Result<Self, &'static str> {
        let hz = Clock::calibrate_tsc()?;
        Ok(Self {
            pci,
            saved: pci.command(),
            registers,
            base: mapping.virtual_start(),
            doorbell: 0,
            buffer: Pool::reserve(memory, 1).ok_or("queue allocation")?,
            hz,
            control: Control::default(),
            profile: Profile::default(),
            cursor: Default::default(),
        })
    }

    // Only the fixed, naturally aligned fields of the validated 56-byte
    // common configuration are accessed, at their specified widths.
    fn register<T>(&self, offset: u64) -> *mut T {
        (self.base + u64::from(self.registers.common) + offset) as *mut T
    }

    fn wait(&self, mut done: impl FnMut() -> bool) -> bool {
        let start = ticks();
        for _ in 0..50_000_000 {
            if done() {
                return true;
            }
            if ticks().wrapping_sub(start) >= self.hz {
                break;
            }
            core::hint::spin_loop();
        }
        false
    }

    pub(super) fn retired(&self) -> u16 {
        self.control.used()
    }

    #[cfg(feature = "virgl-reset-test")]
    pub(super) fn idle(&self) -> bool {
        self.control.idle()
    }

    pub(super) fn reset(&self) -> bool {
        let status = self.register::<u8>(20);
        // SAFETY: this driver owns the entire PCI transport until reset.
        unsafe { status.write_volatile(0) };
        self.wait(|| unsafe { status.read_volatile() } == 0)
    }

    // PCI config access requires the boot root. Restore the command
    // register at terminal handoff.
    pub(super) fn release(self, memory: &mut PhysicalMemory<'_>) {
        self.pci.set_command(self.saved);
        Pool::release(memory, self.buffer);
    }

    pub(super) fn start(&mut self, allow_3d: bool) -> Result<bool, &'static str> {
        self.pci.set_command(self.saved | 0x402);
        if self.pci.command() & 2 == 0 {
            return Err("PCI memory disabled");
        }
        if !self.reset() {
            return Err("initial reset");
        }
        self.configure(allow_3d, true)
    }

    /// Reinitialize after confirmed reset. PCI memory decoding and bus
    /// mastering remain enabled. Do not access PCI config in a process root.
    pub(super) fn restart(&mut self, allow_3d: bool) -> Result<bool, &'static str> {
        self.configure(allow_3d, false)
    }

    fn configure(&mut self, allow_3d: bool, boot: bool) -> Result<bool, &'static str> {
        self.control.reset();
        self.cursor = Default::default();
        self.buffer.as_mut().fill(0);
        let status = self.register::<u8>(20);
        let bus = self.buffer.physical();
        // SAFETY: validated modern BAR, BSP-only startup. The zeroed,
        // page-aligned queue loan remains exclusive until confirmed reset.
        unsafe {
            status.write_volatile(1);
            status.write_volatile(3);
            self.register::<u32>(0).write_volatile(0);
            let virgl = allow_3d && self.register::<u32>(4).read_volatile() & 1 != 0;
            self.register::<u32>(0).write_volatile(1);
            if self.register::<u32>(4).read_volatile() & 1 == 0 {
                return Err("VERSION_1 missing");
            }
            for bank in [0u32, 1] {
                self.register::<u32>(8).write_volatile(bank);
                self.register::<u32>(12).write_volatile(if bank == 0 {
                    u32::from(virgl)
                } else {
                    1
                });
            }
            status.write_volatile(11);
            if status.read_volatile() != 11 {
                return Err("features rejected");
            }
            self.register::<u16>(22).write_volatile(0);
            let size = self.register::<u16>(24);
            let enable = self.register::<u16>(28);
            if size.read_volatile() < COUNT || enable.read_volatile() != 0 {
                return Err("control queue unavailable");
            }
            size.write_volatile(COUNT);
            if size.read_volatile() != COUNT {
                return Err("queue size");
            }
            let notify = self.register::<u16>(30).read_volatile();
            self.doorbell =
                self.base + u64::from(self.registers.doorbell(notify).ok_or("notify offset")?);
            for (field, offset) in [(32, 0), (40, AVAIL), (48, USED)] {
                let address = bus + offset as u64;
                self.register::<u32>(field).write_volatile(address as u32);
                self.register::<u32>(field + 4)
                    .write_volatile((address >> 32) as u32);
            }
            crate::arch::physical::window::<u8>(bus)
                .add(AVAIL)
                .cast::<u16>()
                .write_volatile(1);
            fence(Ordering::SeqCst);
            enable.write_volatile(1);
            if boot {
                self.pci.set_command(self.saved | 0x406);
            }
            if (boot && self.pci.command() & 6 != 6) || enable.read_volatile() != 1 {
                return Err("queue enable");
            }
            status.write_volatile(15);
            if status.read_volatile() != 15 {
                return Err("driver not ready");
            }
            Ok(virgl)
        }
    }

    #[cfg(feature = "virgl-profile")]
    pub(super) fn report_streams(&self, owner: u32) {
        self.profile.report_streams(self.hz, owner);
    }

    #[cfg(feature = "virgl-profile")]
    pub(super) fn report(&self) {
        self.profile.report(self.hz);
    }

    pub(super) fn render(
        &mut self,
        op: virgl::Op<'_>,
        packets: &mut [Pages; CHAINS],
    ) -> Result<(), &'static str> {
        if !self.control.idle() {
            return Err("synchronous request during presentation");
        }
        self.submit_render(0, op, packets)?;
        let draw = matches!(op, virgl::Op::Draw(_) | virgl::Op::Stage(..));
        let start = draw.then(Start::now);
        self.finish()?;
        if let Some(start) = start {
            self.profile.record(Stage::DrawWait, start);
        }
        Ok(())
    }

    pub(super) fn submit_render(
        &mut self,
        slot: usize,
        op: virgl::Op<'_>,
        packets: &mut [Pages; CHAINS],
    ) -> Result<(), &'static str> {
        let ticket = self.control.ticket(slot)?;
        // Select the packet by the validated chain so a caller cannot
        // accidentally reuse the other chain's outstanding DMA loan.
        let packet = &mut packets[slot];
        let bytes = packet.as_mut();
        // SAFETY: the idle packet is page aligned. Only whole u32s are
        // encoded and published through this chain's first descriptor.
        let words = unsafe {
            core::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<u32>(), bytes.len() / 4)
        };
        let draw = matches!(
            op,
            virgl::Op::Draw(_) | virgl::Op::Stage(..) | virgl::Op::SecondDraw(_)
        );
        let encode = draw.then(Start::now);
        let mut cursor = self.cursor;
        let n = op
            .encode_cached(ticket, words, &mut cursor)
            .ok_or("VirGL command bounds")?;
        if let Some(start) = encode {
            self.profile.record(Stage::Encode, start);
        }
        let publish = draw.then(Start::now);
        let request = Request::Virgl(words[0]);
        self.publish(slot, packet.physical(), n, request)?;
        // Blits are serialized through flush completion. A failed
        // submission or a reset must never authorize a later cache hit.
        self.cursor = cursor;
        if let Some(start) = publish {
            self.profile.record(Stage::Publish, start);
        }
        Ok(())
    }

    /// Encode one request into a private packet, then wait for it. The
    /// closure receives the fence ticket and returns the word count.
    pub(super) fn render_words(
        &mut self,
        packet: &mut Pages,
        encode: impl FnOnce(u64, &mut [u32]) -> Option<usize>,
    ) -> Result<(), &'static str> {
        if !self.control.idle() {
            return Err("synchronous request during presentation");
        }
        self.enqueue_words(0, packet, encode)?;
        self.finish().map(|_| ())
    }

    /// The stream scheduler can also lend slot one for disjoint damage.
    /// The caller pins a separate packet per chain until retirement.
    pub(super) fn enqueue_words(
        &mut self,
        slot: usize,
        packet: &mut Pages,
        encode: impl FnOnce(u64, &mut [u32]) -> Option<usize>,
    ) -> Result<(), &'static str> {
        if slot == 1 && !self.control.packet_active() {
            return Err("unpaired secondary packet");
        }
        if slot == 0
            && let Some((_, request)) = self.control.outstanding(1)
            && !matches!(request, Some(Command::Transfer(_) | Command::Flush(_)))
        {
            return Err("packet during resource setup");
        }
        let ticket = self.control.ticket(slot)?;
        let bytes = packet.as_mut();
        // SAFETY: the idle packet is page aligned and holds whole words.
        let words = unsafe {
            core::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<u32>(), bytes.len() / 4)
        };
        let n = encode(ticket, words).ok_or("frame command bounds")?;
        if slot == 1 && words[0] != virgl::SUBMIT_3D {
            return Err("invalid secondary packet");
        }
        let request = Request::Virgl(words[0]);
        self.publish(slot, packet.physical(), n, request)
    }

    pub(super) fn compute_groups_x(&self) -> u32 {
        self.control.compute_groups_x
    }

    pub(super) fn image_store(&self) -> bool {
        self.control.image_store
    }

    pub(super) fn vertex_storage(&self) -> bool {
        self.control.vertex_storage
    }

    pub(super) fn compute(&mut self) -> Result<bool, &'static str> {
        if let Some(ok) = self.control.compute() {
            return Ok(ok);
        }
        let Some(at) = self.registers.capsets else {
            return Ok(false);
        };
        // SAFETY: the aligned four-byte field is inside the mapped
        // device configuration. No untrusted count sizes an allocation.
        let count = unsafe { ((self.base + u64::from(at)) as *const u32).read_volatile() };
        for index in 0..count.min(16) {
            self.send(Command::CapsetInfo(index), 1, 1)?;
            if let Some(caps) = self.control.capset() {
                self.send(Command::VirglCaps2(caps), 1, 1)?;
                return Ok(self.control.compute() == Some(true));
            }
        }
        Ok(false)
    }

    pub(super) fn formats_known(&self) -> bool {
        self.control.formats().is_some()
    }

    /// Query once per queue for optional formats or mip filtering.
    pub(super) fn formats(&mut self) -> Result<virgl::frame::Formats, &'static str> {
        if self.control.formats().is_none() {
            self.send(Command::VirglCaps, 1, 1)?;
        }
        self.control.formats().ok_or("missing virgl format masks")
    }

    /// On any error the caller must reset before reusing queue or backing.
    pub(super) fn send(
        &mut self,
        command: Command,
        width: u32,
        height: u32,
    ) -> Result<(), &'static str> {
        if !self.control.idle() {
            return Err("synchronous request during presentation");
        }
        self.submit_send(0, command, width, height)?;
        self.finish().map(|_| ())
    }

    /// Only a scheduler-owned offscreen draw may share this transport
    /// with a desktop transfer. Ordinary callers require the idle queue.
    pub(super) fn submit_desktop(
        &mut self,
        parallel: bool,
        command: Command,
        width: u32,
        height: u32,
    ) -> Result<(), &'static str> {
        if self.control.available().wrapping_sub(self.control.used()) != u16::from(parallel) {
            return Err("desktop transfer queue conflict");
        }
        self.submit_send(usize::from(parallel), command, width, height)
    }

    pub(super) fn submit_send(
        &mut self,
        slot: usize,
        command: Command,
        width: u32,
        height: u32,
    ) -> Result<(), &'static str> {
        let ticket = self.control.ticket(slot)?;
        let mut words = [0; REQUEST_WORDS];
        let count = command
            .encode(width, height, ticket, &mut words)
            .ok_or("command bounds")?;
        let bus = self.buffer.physical();
        let base = crate::arch::physical::window::<u8>(bus);
        // SAFETY: ticket verified the selected chain is idle. Each
        // request area holds REQUEST_WORDS and has its own reply.
        for (i, &word) in words[..count].iter().enumerate() {
            unsafe {
                base.add(REQUEST + STRIDE * slot + i * 4)
                    .cast::<u32>()
                    .write_volatile(word)
            };
        }
        self.publish(
            slot,
            bus + (REQUEST + STRIDE * slot) as u64,
            count,
            Request::Standard(command),
        )
    }

    /// Buffer reads take over chain zero after the producing packet.
    /// Allocation commands on chain one can overlap either kind of work.
    pub(super) fn allocate_resource(
        &mut self,
        c: virgl::frame::Control,
    ) -> Result<(), &'static str> {
        let slot = usize::from(!matches!(c, virgl::frame::Control::ReadBuffer { .. }));
        let ticket = self.control.ticket(slot)?;
        let mut words = [0; RESOURCE_WORDS];
        let count = c
            .encode(ticket, &mut words)
            .ok_or("resource request size")?;
        let bus = self.buffer.physical() + (REQUEST + STRIDE * slot) as u64;
        let base = crate::arch::physical::window::<u32>(bus);
        // SAFETY: ticket verified the chain is idle. The aligned request
        // area holds RESOURCE_WORDS and does not overlap the reply.
        for (i, &word) in words[..count].iter().enumerate() {
            unsafe { base.add(i).write_volatile(word) };
        }
        self.publish(slot, bus, count, Request::Virgl(words[0]))
    }

    fn publish(
        &mut self,
        slot: usize,
        request: u64,
        count: usize,
        kind: Request,
    ) -> Result<(), &'static str> {
        let response = kind.command().map_or(HEADER, Command::response_words);
        let bus = self.buffer.physical();
        let base = crate::arch::physical::window::<u8>(bus);
        let ring = (self.control.available() % COUNT) as usize;
        let head = (slot * 2) as u16;
        // SAFETY: ticket() checked this slot is idle. Each chain owns a
        // disjoint descriptor pair and request/response area.
        unsafe {
            if self.register::<u8>(20).read_volatile() != 15 {
                return Err("device lost");
            }
            self.control.begin(slot, kind, ticks())?;
            for (desc, address, len, flags, link) in [
                (0, request, count, 1u16, head + 1),
                (16, bus + (RESPONSE + STRIDE * slot) as u64, response, 2, 0),
            ] {
                let d = base.add(32 * slot + desc);
                d.cast::<u64>().write_volatile(address);
                d.add(8).cast::<u32>().write_volatile((len * 4) as u32);
                d.add(12).cast::<u16>().write_volatile(flags);
                d.add(14).cast::<u16>().write_volatile(link);
            }
            base.add(AVAIL + 4 + ring * 2)
                .cast::<u16>()
                .write_volatile(head);
            fence(Ordering::Release);
            base.add(AVAIL + 2)
                .cast::<u16>()
                .write_volatile(self.control.available());
            fence(Ordering::SeqCst);
            (self.doorbell as *mut u16).write_volatile(0);
        }
        Ok(())
    }

    pub(super) fn response_visible(&self) -> bool {
        self.control.response_visible(|| {
            let base = crate::arch::physical::window::<u8>(self.buffer.physical());
            // SAFETY: pinned, aligned used index. Only poll reads the
            // element and reply after the acquire fence.
            unsafe { base.add(USED + 2).cast::<u16>().read_volatile() }
        })
    }

    /// Reap at most one completion, in device order.
    pub(super) fn poll(&mut self) -> Result<Option<usize>, &'static str> {
        let base = crate::arch::physical::window::<u8>(self.buffer.physical());
        let ring = (self.control.used() % COUNT) as usize;
        // SAFETY: the queue is pinned. Control validates the head and
        // length before the closure uses either to address a response.
        let ready = self.control.poll(
            || unsafe { base.add(USED + 2).cast::<u16>().read_volatile() },
            ticks,
            self.hz,
            |ticket, kind, age| report_timeout(ticket, kind, age, self.hz),
        )?;
        let Some(used) = ready else {
            return Ok(None);
        };
        fence(Ordering::Acquire);
        let (head, len) = unsafe {
            let entry = base.add(USED + 4 + ring * 8).cast::<u32>();
            (entry.read_volatile(), entry.add(1).read_volatile())
        };
        let mut status = 0;
        let result = self.control.complete(head, len, |slot, reply| {
            for (i, word) in reply.iter_mut().enumerate() {
                *word = unsafe {
                    base.add(RESPONSE + STRIDE * slot + i * 4)
                        .cast::<u32>()
                        .read_volatile()
                };
            }
            status = reply[0];
        });
        if let Err(reason) = result
            && let Some((ticket, command)) = self.control.outstanding((head / 2) as usize)
        {
            use core::fmt::Write;
            let _ = writeln!(
                super::Serial::emergency(),
                "deados: VirtIO-GPU {} response={status:#x} fence={ticket} used={used} {reason}",
                if matches!(command, Some(Command::Create)) {
                    "Create"
                } else {
                    "control"
                }
            );
        }
        result.map(Some)
    }

    pub(super) fn finish(&mut self) -> Result<usize, &'static str> {
        // Poll throughput varies across hosts. A spin budget can detect
        // a stopped clock but must not shorten a live fence's deadline.
        let mut previous = ticks();
        loop {
            for _ in 0..50_000_000 {
                if let Some(slot) = self.poll()? {
                    return Ok(slot);
                }
                core::hint::spin_loop();
            }
            let now = ticks();
            if now == previous {
                return Err("control clock stalled");
            }
            previous = now;
        }
    }
}
