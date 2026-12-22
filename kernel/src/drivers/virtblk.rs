//! Transitional virtio PCI block transport, bounded split-virtqueue batches.
//! The initial profile supports 512-byte sectors and 4 KiB request buffers.
//! VIRTIO 1.2 sections 2.7, 4.1.4.8 and 5.2 (legacy interface).
use crate::{
    arch::{in8, in16, in32, out8, out16, out32},
    drivers::{
        pci::{self, Function},
        hal::{DmaBuffer, DmaPool},
        serial::Serial,
    },
};
use core::{
    fmt::Write,
    sync::atomic::{Ordering, fence},
};
use deados_kernel::memory::PhysicalMemory;
use deados_kernel::io::{
    storage::{Block, Error, SECTOR, check_sectors},
    virtqueue::{Batch, DESCRIPTORS, MAX_REQUESTS, depth},
};

use super::storage::DISKS;
const QUEUE_BYTES: usize = 3 * 4096;
const DMA_BYTES: usize = 4096;
const FLUSH: u32 = 1 << 9;
const READ_ONLY: u32 = 1 << 5;

// Every record is physically contiguous and aligned for the little-endian
// request header. Separate records prevent overlapping device-owned buffers.
#[repr(C, align(8))]
struct RequestDma {
    header: [u8; 16],
    data: [u8; DMA_BYTES],
    status: u8,
}
#[repr(C, align(4096))]
struct Dma {
    queue: [u8; QUEUE_BYTES],
    requests: [RequestDma; MAX_REQUESTS],
}
const _: () = assert!(
    core::mem::offset_of!(Dma, queue) == 0
        && core::mem::offset_of!(Dma, requests) == QUEUE_BYTES
        && core::mem::offset_of!(RequestDma, header) == 0
        && core::mem::offset_of!(RequestDma, data) == 16
        && core::mem::offset_of!(RequestDma, status) == 16 + DMA_BYTES
        && DMA_BYTES % SECTOR == 0
);
#[derive(Clone, Copy)]
pub(crate) struct Adapter {
    pci: Function,
    record: pci::Record,
    pub(crate) port: u16,
}
impl Adapter {
    pub(crate) fn from_record(record: pci::Record, inventory: &pci::Inventory) -> Option<Self> {
        if record.vendor != 0x1af4 || record.device_id != 0x1001 { return None; }
        let port = record.bars[0]?.ports(32, 32)?;
        Some(Self { pci: inventory.function(record), record, port })
    }
}

pub(crate) struct Disk {
    adapter: Adapter,
    dma: DmaBuffer<Dma>,
    count: usize,
    used: usize,
    next: u16,
    depth: usize,
    // No prepared descriptor is visible until execute_prepared publishes
    // avail.idx. All device-visible requests are drained within that call.
    staged: usize,
    staged_ranges: [(u64, u64); MAX_REQUESTS],
    slot: usize,
    stats: QueueStats,
    capacity: u64,
    writable: bool,
    live: bool,
}
#[derive(Default)]
struct QueueStats {
    notifications: u64,
    submitted: u64,
    completed: u64,
    peak: usize,
    reordered: u64,
}
enum Request<'a> {
    Read(usize),
    Write(&'a [u8]),
    Flush,
}
impl Disk {
    /// The PnP owner grants the entire assigned I/O range, and each slot
    /// donates distinct permanently pinned DMA RAM mapped in the kernel window.
    pub(crate) unsafe fn start(adapter: Adapter, slot: usize, pool: &mut DmaPool, memory: &mut PhysicalMemory<'_>) -> Result<Self, Error> {
        if slot >= DISKS {
            return Err(Error::Range);
        }
        let dma = pool.allocate::<Dma>(memory, 32).map_err(|_| Error::Unsupported)?;
        let address = dma.bus_address();
        let port = adapter.port;
        adapter.pci.set_command((adapter.pci.command() | 0x401) & !4);
        unsafe {
            out8(port + 18, 0);
            if in8(port + 18) != 0 {
                adapter.pci.set_command(adapter.pci.command() & !4);
                return Err(Error::Device);
            }
            out8(port + 18, 3);
        }
        let features = unsafe { in32(port) };
        let writable = features & (READ_ONLY | FLUSH) == FLUSH;
        unsafe {
            out32(port + 4, features & (READ_ONLY | FLUSH));
            out16(port + 14, 0);
        }
        let count = usize::from(unsafe { in16(port + 12) });
        let used = (16 * count + 6 + 2 * count + 4095) & !4095usize;
        if !(3..=256).contains(&count)
            || !count.is_power_of_two()
            || used + 6 + 8 * count > QUEUE_BYTES
            || unsafe { in32(port + 8) } != 0
        {
            unsafe { out8(port + 18, 0) };
            adapter.pci.set_command(adapter.pci.command() & !4);
            return Err(Error::Unsupported);
        }
        unsafe {
            // The driver polls completion; suppress device interrupts.
            dma.as_ptr().cast::<u8>()
                .add(16 * count)
                .cast::<u16>()
                .write_volatile(1);
            fence(Ordering::SeqCst);
            out32(port + 8, (address >> 12) as u32);
            adapter.pci.set_command(adapter.pci.command() | 4);
            out8(port + 18, 7);
        }
        let capacity =
            || unsafe { u64::from(in32(port + 20)) | (u64::from(in32(port + 24)) << 32) };
        let sectors = capacity();
        let mut disk = Self {
            adapter,
            dma,
            count,
            used,
            next: 0,
            depth: depth(count),
            staged: 0,
            staged_ranges: [(0, 0); MAX_REQUESTS],
            slot,
            stats: QueueStats::default(),
            capacity: sectors,
            writable,
            live: true,
        };
        if sectors == 0 || capacity() != sectors {
            let _ = disk.stop();
            return Err(Error::Device);
        }
        let _ = writeln!(
            Serial::emergency(),
            "deados: virtio-blk queue slot={slot} size={count} depth={}",
            disk.depth
        );
        Ok(disk)
    }

    /// Explicit verification on a disposable QEMU transitional VirtIO
    /// block fixture. Its BAR1 is the 4 KiB MSI-X table/PBA allocation.
    /// Exercise read-only sector completion twice, then return to polling.
    pub(crate) fn verify_msix(
        &mut self, fabric: &mut crate::arch::apic_irq::Fabric,
        boot: &deados_bootinfo::BootInfo<'_>, mapper: &mut super::hal::BootMmio,
    ) -> Result<(), &'static str> {
        use super::message_irq::{Msix, msix_layout};
        let adapter = self.adapter;
        let pci = adapter.pci;
        let record = adapter.record;
        let layout = msix_layout(pci,record)?;
        if layout.table_bar != 1 || layout.pba_bar != 1 || !layout.fits(4096,4096) {
            return Err("VirtIO test MSI-X BAR geometry");
        }
        let bar = record.bars[1].ok_or("VirtIO MSI-X BAR")?;
        let table = unsafe { mapper.map_bar(boot,bar,4096) }?;
        let binding = unsafe { Msix::bind(fabric,pci,record,table,None,0) }?;
        let vector = binding.number();
        let port = adapter.port;
        let flags = unsafe { self.dma.as_ptr().cast::<u8>().add(16*self.count).cast::<u16>() };
        let result = (|| -> Result<(), &'static str> {
            unsafe {
                out16(port+14,0);
                out16(port+20,0xffff); // configuration notifications remain disabled
                out16(port+22,0);      // queue uses MSI-X table entry zero
                if in16(port+22) != 0 || in16(port+20) != 0xffff { return Err("VirtIO MSI-X vector assignment"); }
                flags.write_volatile(0); // enable completion notification
            }
            let mut first = [0u8;SECTOR];
            let mut second = [0u8;SECTOR];
            self.read(0,&mut first).map_err(|_| "VirtIO MSI-X read")?;
            // While function/entry masked, the device records the completion
            // in the PBA; no vector is published to the CPU until unmasked.
            if !binding.pending() || binding.take() { return Err("VirtIO MSI-X masked PBA"); }
            unsafe { binding.arm()?; }
            if !binding.wait() || binding.pending() { return Err("VirtIO MSI-X first message"); }
            self.read(0,&mut second).map_err(|_| "VirtIO MSI-X read")?;
            if !binding.wait() || binding.pending() || first != second { return Err("VirtIO MSI-X second message"); }
            Ok(())
        })();
        // No pending batch on the normal path. On a transport error the
        // disk's fail_transport already reset and disabled bus mastering.
        unsafe {
            flags.write_volatile(1);
            out16(port+14,0);
            out16(port+22,0xffff);
            out16(port+20,0xffff);
            binding.retire()?;
        }
        result?;
        let _ = writeln!(Serial::emergency(),"deados: HAL MSI-X VirtIO vector={vector:#x} masked PBA and two read completions passed");
        Ok(())
    }

    fn descriptor(&self, index: usize, address: u64, bytes: u32, flags: u16, next: u16) {
        // SAFETY: preparation owns a disjoint three-descriptor chain.
        // No descriptor is modified while its published batch is live.
        unsafe {
            let p = self.dma.as_ptr().cast::<u8>().add(index * 16);
            p.cast::<u64>().write_volatile(address);
            p.add(8).cast::<u32>().write_volatile(bytes);
            p.add(12).cast::<u16>().write_volatile(flags);
            p.add(14).cast::<u16>().write_volatile(next);
        }
    }
    pub(crate) fn writable(&self) -> bool {
        self.writable
    }
    fn record(&self, slot: usize) -> *mut RequestDma {
        debug_assert!(slot < self.depth);
        // SAFETY: the pinned array contains MAX_REQUESTS distinct records.
        unsafe {
            (&raw mut (*self.dma.as_ptr()).requests)
                .cast::<RequestDma>()
                .add(slot)
        }
    }

    fn prepare(&mut self, slot: usize, sector: u64, request: Request<'_>) -> Result<(), Error> {
        if !self.live {
            return Err(Error::Poisoned);
        }
        if slot >= self.depth {
            return Err(Error::Range);
        }
        let (operation, bytes) = match request {
            Request::Read(bytes) => (0u32, bytes),
            Request::Write(data) => (1, data.len()),
            Request::Flush => (4, 0),
        };
        if operation != 4 {
            if bytes == 0 || bytes > DMA_BYTES {
                return Err(Error::Range);
            }
            check_sectors(self.capacity, sector, bytes)?;
        }
        if operation != 0 && !self.writable {
            return Err(Error::Unsupported);
        }
        let record = self.record(slot);
        let head = slot * DESCRIPTORS;
        // SAFETY: the record and descriptor chain are pinned, exclusively
        // driver-owned, and have not been exposed through avail.idx.
        unsafe {
            let header = (&raw mut (*record).header).cast::<u8>();
            header.cast::<u32>().write_volatile(operation);
            header.add(4).cast::<u32>().write_volatile(0);
            header.add(8).cast::<u64>().write_volatile(sector);
            let buffer = (&raw mut (*record).data).cast::<u8>();
            if let Request::Write(data) = request {
                core::ptr::copy_nonoverlapping(data.as_ptr(), buffer, bytes);
            } else if operation == 0 {
                // Legacy devices need not report a reliable used length.
                // Do not let an incomplete DMA overwrite expose prior data.
                buffer.write_bytes(0, bytes);
            }
            let status = &raw mut (*record).status;
            status.write_volatile(255);
            // Descriptors carry bus addresses, not the CPU window pointers.
            let header_bus = self.dma.bus_address_of(header);
            let buffer_bus = self.dma.bus_address_of(buffer);
            let status_bus = self.dma.bus_address_of(status);
            self.descriptor(
                head,
                header_bus,
                16,
                1,
                (head + if operation == 4 { 2 } else { 1 }) as u16,
            );
            if operation != 4 {
                self.descriptor(
                    head + 1,
                    buffer_bus,
                    bytes as u32,
                    1 | if operation == 0 { 2 } else { 0 },
                    (head + 2) as u16,
                );
            }
            self.descriptor(head + 2, status_bus, 1, 2, 0);
        }
        Ok(())
    }

    fn fail_transport(&mut self, error: Error) -> Result<(), Error> {
        // A timed-out or malformed batch may still be device-owned. Never
        // reuse its DMA records; reset the device and disable bus mastering.
        let _ = self.stop();
        Err(error)
    }

    /// Publish all prepared chains with one notification, then drain every
    /// completion. Normal I/O errors do not permit early return with DMA live.
    fn execute_prepared(&mut self, count: usize) -> Result<(), Error> {
        if !self.live {
            return Err(Error::Poisoned);
        }
        if count > self.depth {
            return Err(Error::Range);
        }
        let mut batch = Batch::new(self.next, count)?;
        // SAFETY: the queue geometry was validated at start, count <= depth,
        // and the prior group was drained. Hardware access is isolated from
        // Rust references and ordered at the available/used index boundaries.
        unsafe {
            let q = self.dma.as_ptr().cast::<u8>();
            let available = q.add(16 * self.count);
            let used = q.add(self.used);
            if used.add(2).cast::<u16>().read_volatile() != self.next {
                return self.fail_transport(Error::Device);
            }
            for slot in 0..count {
                let index = self.next.wrapping_add(slot as u16);
                available
                    .add(4 + 2 * (usize::from(index) % self.count))
                    .cast::<u16>()
                    .write_volatile((slot * DESCRIPTORS) as u16);
            }
            fence(Ordering::Release);
            available
                .add(2)
                .cast::<u16>()
                .write_volatile(batch.available_index());
            fence(Ordering::SeqCst);
            out16(self.adapter.port + 16, 0);
            self.stats.notifications += 1;
            self.stats.submitted += count as u64;
            self.stats.peak = self.stats.peak.max(count);
            while batch.remaining() != 0 {
                let mut reported = 0;
                for _ in 0..30_000_000 {
                    let index = used.add(2).cast::<u16>().read_volatile();
                    match batch.reported(index) {
                        Ok(n) if n != 0 => {
                            reported = n;
                            break;
                        }
                        Ok(_) => core::hint::spin_loop(),
                        Err(error) => return self.fail_transport(error),
                    }
                }
                if reported == 0 {
                    return self.fail_transport(Error::Timeout);
                }
                fence(Ordering::Acquire);
                for _ in 0..reported {
                    let item = used.add(4 + 8 * (usize::from(batch.used_index()) % self.count));
                    let id = item.cast::<u32>().read_volatile();
                    // VIRTIO 1.2 section 5.2.6.3 says to ignore used lengths
                    // for the legacy block interface.
                    let ordinal = count - batch.remaining();
                    let slot = match batch.accept_head(id) {
                        Ok(slot) => slot,
                        Err(error) => return self.fail_transport(error),
                    };
                    let status = (&raw const (*self.record(slot)).status).read_volatile();
                    if let Err(error) = batch.record_status(status) {
                        return self.fail_transport(error);
                    }
                    self.stats.completed += 1;
                    self.stats.reordered += u64::from(slot != ordinal);
                }
            }
            if used.add(2).cast::<u16>().read_volatile() != batch.available_index() {
                return self.fail_transport(Error::Device);
            }
            self.next = batch.available_index();
            let _ = in8(self.adapter.port + 19);
        }
        batch.finish()
    }

    fn submit_staged(&mut self) -> Result<(), Error> {
        // From this point there are no unsubmitted candidates even if a
        // normal device error was reported by one of the completed chains.
        let count = core::mem::take(&mut self.staged);
        if count == 0 {
            Ok(())
        } else {
            self.execute_prepared(count)
        }
    }

    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        let was_live = self.live;
        self.live = false;
        self.staged = 0;
        unsafe { out8(self.adapter.port + 18, 0) };
        let reset = unsafe { in8(self.adapter.port + 18) } == 0;
        self.adapter
            .pci
            .set_command(self.adapter.pci.command() & !4);
        if was_live {
            let _ = writeln!(
                Serial::emergency(),
                "deados: virtio-blk retired slot={} requests={} completed={} notifications={} peak={} reordered={}",
                self.slot,
                self.stats.submitted,
                self.stats.completed,
                self.stats.notifications,
                self.stats.peak,
                self.stats.reordered
            );
        }
        if reset && self.adapter.pci.command() & 4 == 0 { Ok(()) } else { Err(Error::Device) }
    }
}
impl Block for Disk {
    // Let retained pages use the same queue batch as candidate writes.
    fn replacement_pages(&self) -> usize {
        self.depth.min(deados_kernel::io::storage::READ_GROUP_PAGES)
    }

    fn sectors(&self) -> u64 {
        self.capacity
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.read_sectors(sector, output)
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        self.write_sectors(sector, input)
    }
    fn read_sectors(&mut self, sector: u64, output: &mut [u8]) -> Result<(), Error> {
        check_sectors(self.capacity, sector, output.len())?;
        self.submit_staged()?;
        let group_bytes = self.depth * DMA_BYTES;
        for (group_index, group) in output.chunks_mut(group_bytes).enumerate() {
            let base = sector + (group_index * (group_bytes / SECTOR)) as u64;
            for (slot, chunk) in group.chunks(DMA_BYTES).enumerate() {
                self.prepare(
                    slot,
                    base + (slot * (DMA_BYTES / SECTOR)) as u64,
                    Request::Read(chunk.len()),
                )?;
            }
            self.execute_prepared(group.len().div_ceil(DMA_BYTES))?;
            // All device-owned records have returned, and every completion
            // succeeded. Only now copy this group's exact bytes to its owner.
            for (slot, chunk) in group.chunks_mut(DMA_BYTES).enumerate() {
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        (&raw const (*self.record(slot)).data).cast::<u8>(),
                        chunk.as_mut_ptr(),
                        chunk.len(),
                    )
                };
            }
        }
        Ok(())
    }
    fn write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        check_sectors(self.capacity, sector, input.len())?;
        self.submit_staged()?;
        let group_bytes = self.depth * DMA_BYTES;
        for (group_index, group) in input.chunks(group_bytes).enumerate() {
            let base = sector + (group_index * (group_bytes / SECTOR)) as u64;
            for (slot, chunk) in group.chunks(DMA_BYTES).enumerate() {
                self.prepare(
                    slot,
                    base + (slot * (DMA_BYTES / SECTOR)) as u64,
                    Request::Write(chunk),
                )?;
            }
            self.execute_prepared(group.len().div_ceil(DMA_BYTES))?;
        }
        Ok(())
    }
    fn stage_write_sectors(&mut self, sector: u64, input: &[u8]) -> Result<(), Error> {
        check_sectors(self.capacity, sector, input.len())?;
        for (i, chunk) in input.chunks(DMA_BYTES).enumerate() {
            let start = sector + (i * (DMA_BYTES / SECTOR)) as u64;
            let end = start + (chunk.len() / SECTOR) as u64;
            // Separate sector ranges can complete in any order. Preserve
            // write-after-write ordering if a caller stages an overlap.
            if self.staged_ranges[..self.staged]
                .iter()
                .any(|&(a, b)| start < b && a < end)
            {
                self.submit_staged()?;
            }
            let slot = self.staged;
            self.prepare(slot, start, Request::Write(chunk))?;
            self.staged_ranges[slot] = (start, end);
            self.staged += 1;
            if self.staged == self.depth {
                self.submit_staged()?;
            }
        }
        Ok(())
    }
    fn abort_staged_writes(&mut self) {
        // Only prepared buffers can still exist between transport calls.
        self.staged = 0;
    }
    fn complete_staged_writes(&mut self) -> Result<(), Error> {
        self.submit_staged()
    }
    fn flush(&mut self) -> Result<(), Error> {
        if self.writable {
            // Flush is a separate command, never mixed with writes in flight.
            self.submit_staged()?;
            self.prepare(0, 0, Request::Flush)?;
            self.execute_prepared(1)
        } else {
            Ok(())
        }
    }
}
