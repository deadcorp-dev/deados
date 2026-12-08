//! Transitional virtio PCI block transport, split virtqueue, one request
//! outstanding per disk. The initial profile supports 512-byte sectors.
//! VIRTIO 1.2 sections 2.7, 4.1.4.8 and 5.2 (legacy interface).
use crate::{
    arch::{in8, in16, in32, out8, out16, out32},
    drivers::pci::{self, Function},
};
use core::sync::atomic::{Ordering, fence};
use deados_kernel::io::storage::{Block, Error, SECTOR};

pub(crate) const DISKS: usize = 4;
const QUEUE_BYTES: usize = 3 * 4096;
const FLUSH: u32 = 1 << 9;
const READ_ONLY: u32 = 1 << 5;

#[repr(C, align(4096))]
struct Dma {
    queue: [u8; QUEUE_BYTES],
    header: [u8; 16],
    data: [u8; SECTOR],
    status: u8,
}
static mut DMA: [Dma; DISKS] = [const {
    Dma {
        queue: [0; QUEUE_BYTES],
        header: [0; 16],
        data: [0; SECTOR],
        status: 0,
    }
}; DISKS];

#[derive(Clone, Copy)]
pub(crate) struct Adapter {
    pci: Function,
    pub(crate) port: u16,
}
pub(crate) fn adapters() -> impl Iterator<Item = Adapter> {
    pci::functions().filter_map(|pci| {
        if pci.read(0) != 0x1001_1af4 {
            return None;
        }
        let bar = pci.read(0x10);
        let port = bar & !3;
        if bar & 1 == 0 || !(0x1000..=0xffe0).contains(&port) {
            return None;
        }
        Some(Adapter {
            pci,
            port: port as u16,
        })
    })
}

pub(crate) struct Disk {
    adapter: Adapter,
    dma: *mut Dma,
    count: usize,
    used: usize,
    next: u16,
    capacity: u64,
    writable: bool,
    live: bool,
}
impl Disk {
    /// The PnP owner grants the entire assigned I/O range, and each slot
    /// donates distinct permanently pinned, supervisor identity-mapped DMA RAM.
    pub(crate) unsafe fn start(adapter: Adapter, slot: usize) -> Result<Self, Error> {
        if slot >= DISKS {
            return Err(Error::Range);
        }
        let dma = unsafe { (&raw mut DMA).cast::<Dma>().add(slot) };
        let address = dma as u64;
        if address & 4095 != 0 || address + core::mem::size_of::<Dma>() as u64 > 1 << 32 {
            return Err(Error::Unsupported);
        }
        let port = adapter.port;
        adapter.pci.set_command(adapter.pci.command() | 0x405);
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
            core::ptr::write_bytes(dma.cast::<u8>(), 0, core::mem::size_of::<Dma>());
            // The driver polls completion; suppress device interrupts.
            dma.cast::<u8>()
                .add(16 * count)
                .cast::<u16>()
                .write_volatile(1);
            fence(Ordering::SeqCst);
            out32(port + 8, (address >> 12) as u32);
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
            capacity: sectors,
            writable,
            live: true,
        };
        if sectors == 0 || capacity() != sectors {
            let _ = disk.stop();
            return Err(Error::Device);
        }
        Ok(disk)
    }

    fn descriptor(&self, index: usize, address: u64, bytes: u32, flags: u16, next: u16) {
        // SAFETY: the current request exclusively owns descriptors 0..3
        // until the device returns their head on the used ring.
        unsafe {
            let p = self.dma.cast::<u8>().add(index * 16);
            p.cast::<u64>().write_volatile(address);
            p.add(8).cast::<u32>().write_volatile(bytes);
            p.add(12).cast::<u16>().write_volatile(flags);
            p.add(14).cast::<u16>().write_volatile(next);
        }
    }
    pub(crate) fn writable(&self) -> bool {
        self.writable
    }
    fn request(
        &mut self,
        operation: u32,
        sector: u64,
        data: Option<&[u8; SECTOR]>,
    ) -> Result<(), Error> {
        if !self.live {
            return Err(Error::Poisoned);
        }
        if operation != 4 && sector >= self.capacity {
            return Err(Error::Range);
        }
        if operation != 0 && !self.writable {
            return Err(Error::Unsupported);
        }
        unsafe {
            let header = (&raw mut (*self.dma).header).cast::<u8>();
            header.cast::<u32>().write_volatile(operation);
            header.add(4).cast::<u32>().write_volatile(0);
            header.add(8).cast::<u64>().write_volatile(sector);
            let buffer = (&raw mut (*self.dma).data).cast::<u8>();
            if let Some(bytes) = data {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, SECTOR);
            }
            let status = &raw mut (*self.dma).status;
            status.write_volatile(255);
            self.descriptor(0, header as u64, 16, 1, if operation == 4 { 2 } else { 1 });
            if operation != 4 {
                self.descriptor(
                    1,
                    buffer as u64,
                    SECTOR as u32,
                    1 | if operation == 0 { 2 } else { 0 },
                    2,
                );
            }
            self.descriptor(2, status as u64, 1, 2, 0);
            let q = self.dma.cast::<u8>();
            let available = q.add(16 * self.count);
            available
                .add(4 + 2 * (usize::from(self.next) % self.count))
                .cast::<u16>()
                .write_volatile(0);
            fence(Ordering::Release);
            available
                .add(2)
                .cast::<u16>()
                .write_volatile(self.next.wrapping_add(1));
            fence(Ordering::SeqCst);
            out16(self.adapter.port + 16, 0);
            let used = q.add(self.used);
            for _ in 0..30_000_000 {
                let index = used.add(2).cast::<u16>().read_volatile();
                if index != self.next {
                    fence(Ordering::Acquire);
                    let item = used.add(4 + 8 * (usize::from(self.next) % self.count));
                    let id = item.cast::<u32>().read_volatile();
                    let len = item.add(4).cast::<u32>().read_volatile();
                    self.next = self.next.wrapping_add(1);
                    let _ = in8(self.adapter.port + 19);
                    if index != self.next || id != 0 || len != if operation == 0 { 513 } else { 1 }
                    {
                        let _ = self.stop();
                        return Err(Error::Device);
                    }
                    return match status.read_volatile() {
                        0 => Ok(()),
                        2 => Err(Error::Unsupported),
                        _ => Err(Error::Device),
                    };
                }
                core::hint::spin_loop();
            }
        }
        let _ = self.stop();
        Err(Error::Timeout)
    }
    pub(crate) fn stop(&mut self) -> Result<(), Error> {
        self.live = false;
        unsafe { out8(self.adapter.port + 18, 0) };
        let reset = unsafe { in8(self.adapter.port + 18) } == 0;
        self.adapter
            .pci
            .set_command(self.adapter.pci.command() & !4);
        if reset { Ok(()) } else { Err(Error::Device) }
    }
}
impl Block for Disk {
    fn sectors(&self) -> u64 {
        self.capacity
    }
    fn read(&mut self, sector: u64, output: &mut [u8; SECTOR]) -> Result<(), Error> {
        self.request(0, sector, None)?;
        unsafe {
            core::ptr::copy_nonoverlapping(
                (&raw const (*self.dma).data).cast::<u8>(),
                output.as_mut_ptr(),
                SECTOR,
            )
        };
        Ok(())
    }
    fn write(&mut self, sector: u64, input: &[u8; SECTOR]) -> Result<(), Error> {
        self.request(1, sector, Some(input))
    }
    fn flush(&mut self) -> Result<(), Error> {
        if self.writable {
            self.request(4, 0, None)
        } else {
            Ok(())
        }
    }
}
