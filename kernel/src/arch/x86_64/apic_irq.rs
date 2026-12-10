//! BSP-targeted deferred device interrupts; the ISR only masks a wired
//! source, latches its vector and acknowledges the local APIC. No driver
//! callback, allocator, GS state or floating-point state runs in the ISR.
use super::interrupts::{self, LegacyIrq};
use crate::drivers::{
    hal::{BootMmio, MmioMapping},
    serial::Serial,
};
use core::{
    fmt::Write,
    sync::atomic::{AtomicU32, AtomicU64, Ordering},
};
use deados_bootinfo::BootInfo;
use deados_kernel::drivers::{
    acpi::madt::{MAX_IO_APICS, Topology},
    interrupt::{FIRST_VECTOR, GsiRoute, Message, VECTOR_COUNT},
};

const MASKED: u32 = 1 << 16;
const STATUS: u32 = (1 << 12) | (1 << 14); // read-only delivery status / remote IRR
static ALLOCATED: AtomicU32 = AtomicU32::new(0);
#[unsafe(no_mangle)]
static apic_irq_active: AtomicU32 = AtomicU32::new(0);
#[unsafe(no_mangle)]
static apic_irq_pending: AtomicU32 = AtomicU32::new(0);
#[unsafe(no_mangle)]
static apic_irq_mask_base: [AtomicU64; VECTOR_COUNT as usize] =
    [const { AtomicU64::new(0) }; VECTOR_COUNT as usize];
#[unsafe(no_mangle)]
static apic_irq_mask_reg: [AtomicU32; VECTOR_COUNT as usize] =
    [const { AtomicU32::new(0) }; VECTOR_COUNT as usize];
#[unsafe(no_mangle)]
static apic_irq_mask_word: [AtomicU32; VECTOR_COUNT as usize] =
    [const { AtomicU32::new(0) }; VECTOR_COUNT as usize];

/// Retired vectors are quarantined until reboot. A delayed posted message
/// can never be confused with a later owner's new interrupt.
#[must_use = "disable the source and retire the vector"]
pub(crate) struct Vector {
    slot: u8,
    destination: u8,
}
impl Vector {
    fn claim(destination: u8) -> Option<Self> {
        let old = ALLOCATED
            .try_update(Ordering::AcqRel, Ordering::Acquire, |bits| {
                (bits != u32::MAX).then(|| bits | 1 << bits.trailing_ones())
            })
            .ok()?;
        let slot = old.trailing_ones() as u8;
        let bit = 1u32 << slot;
        apic_irq_pending.fetch_and(!bit, Ordering::AcqRel);
        apic_irq_active.fetch_or(bit, Ordering::Release);
        Some(Self { slot, destination })
    }
    pub(crate) fn number(&self) -> u8 {
        FIRST_VECTOR + self.slot
    }
    pub(crate) fn message(&self) -> Message {
        Message::new(self.destination, self.number()).expect("admitted BSP vector")
    }
    fn mask_source(&self, base: u64, register: u32, value: u32) {
        let slot = self.slot as usize;
        apic_irq_mask_reg[slot].store(register, Ordering::Relaxed);
        apic_irq_mask_word[slot].store(value, Ordering::Relaxed);
        apic_irq_mask_base[slot].store(base, Ordering::Release);
    }
    pub(crate) fn take(&self) -> bool {
        let bit = 1u32 << self.slot;
        apic_irq_pending.fetch_and(!bit, Ordering::AcqRel) & bit != 0
    }
    pub(crate) fn wait(&self) -> bool {
        for _ in 0..150 {
            if self.take() {
                return true;
            }
            // Existing PIC timer provides bounded wakeups even if the
            // test/device never issues a message.
            interrupts::idle();
        }
        self.take()
    }
    /// The caller first disables/masks the specific device route. A late
    /// message to this retired number is still acknowledged, never reused.
    pub(crate) fn retire(self) {
        let bit = 1u32 << self.slot;
        apic_irq_mask_base[self.slot as usize].store(0, Ordering::Release);
        apic_irq_active.fetch_and(!bit, Ordering::AcqRel);
        apic_irq_pending.fetch_and(!bit, Ordering::AcqRel);
    }
}

struct Controller {
    registers: MmioMapping,
    first: u32,
    count: u32,
    claimed: [u64; 2],
}
impl Controller {
    // Only the stopped BSP accesses the I/O APIC selector/data pair;
    // the ISR writes the same pair with IF clear and cannot preempt this lane.
    fn read(&self, register: u32) -> u32 {
        unsafe {
            self.registers
                .write32(0, register)
                .expect("IOAPIC selector");
            self.registers.read32(0x10).expect("IOAPIC data")
        }
    }
    fn write(&self, register: u32, value: u32) {
        unsafe {
            self.registers
                .write32(0, register)
                .expect("IOAPIC selector");
            self.registers.write32(0x10, value).expect("IOAPIC data");
        }
    }
    fn pin(&self, gsi: u32) -> Option<u32> {
        gsi.checked_sub(self.first).filter(|&pin| pin < self.count)
    }
    fn busy(&self, pin: u32) -> bool {
        self.claimed[(pin / 64) as usize] & (1 << (pin % 64)) != 0
    }
    fn mark(&mut self, pin: u32, value: bool) {
        let word = &mut self.claimed[(pin / 64) as usize];
        if value {
            *word |= 1 << (pin % 64);
        } else {
            *word &= !(1 << (pin % 64));
        }
    }
}
pub(crate) struct Fabric {
    topology: Topology,
    destination: u8,
    controllers: [Option<Controller>; MAX_IO_APICS],
}
impl Fabric {
    /// Discover real selector/data registers and their hardware-reported
    /// GSI intervals. Firmware routes are left unchanged until a claim.
    pub(crate) fn discover(
        topology: &Topology,
        boot: &BootInfo<'_>,
        mapper: &mut BootMmio,
    ) -> Self {
        let destination = topology.processors()[0].apic_id;
        let mut result = Self {
            topology: *topology,
            destination,
            controllers: [const { None }; MAX_IO_APICS],
        };
        let admission = (|| -> Result<(), &'static str> {
            for (i, io) in topology.io_apics().enumerate() {
                let registers = unsafe { mapper.map(boot, io.physical, 4096) }?;
                // ISR may run under a process root; the I/O APIC is a
                // supervisor identity mapping (MADT contains a 32-bit address).
                if registers.virtual_start() != io.physical {
                    return Err("IOAPIC not identity mapped");
                }
                let mut controller = Controller {
                    registers,
                    first: io.gsi_base,
                    count: 0,
                    claimed: [0; 2],
                };
                let id = (controller.read(0) >> 24) as u8;
                let version = controller.read(1);
                if id != io.id || version == u32::MAX {
                    return Err("IOAPIC identity");
                }
                let count = ((version >> 16) & 0xff) + 1;
                let end = io
                    .gsi_base
                    .checked_add(count)
                    .ok_or("IOAPIC GSI overflow")?;
                // Redirection registers occupy 0x10..0xff in pairs.
                if count > 120
                    || result
                        .controllers
                        .iter()
                        .flatten()
                        .any(|old| io.gsi_base < old.first + old.count && old.first < end)
                {
                    return Err("IOAPIC GSI overlap/capacity");
                }
                controller.count = count;
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: IOAPIC id={} physical={:#x} gsi={}..{} version={:#x}",
                    io.id,
                    io.physical,
                    io.gsi_base,
                    end - 1,
                    version & 0xff
                );
                result.controllers[i] = Some(controller);
            }
            Ok(())
        })();
        if let Err(error) = admission {
            // No redirection was written. Reject the entire wired topology,
            // but retain a working local APIC for MSI.
            result.controllers = [const { None }; MAX_IO_APICS];
            let _ = writeln!(
                Serial::emergency(),
                "deados: IOAPIC routing unavailable: {error}"
            );
        }
        for irq in 0..16 {
            if let Some(route) = result.topology.isa_route(irq) {
                let default = GsiRoute::isa(u32::from(irq), 0).unwrap();
                if route != default {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: ISA IRQ{} override {:?}",
                        irq,
                        route
                    );
                }
            }
        }
        result
    }

    pub(crate) fn vector(&mut self) -> Option<Vector> {
        Vector::claim(self.destination)
    }

    /// SAFETY: caller owns the masked ISA device source. Claiming the
    /// legacy PIC line prevents duplicate virtual-wire delivery.
    pub(crate) unsafe fn claim_isa(&mut self, irq: u8) -> Result<IoRoute, &'static str> {
        if !self.topology.legacy_pic || matches!(irq, 0 | 2) {
            return Err("reserved ISA route");
        }
        let route = self.topology.isa_route(irq).ok_or("ISA route")?;
        if [0, 2]
            .into_iter()
            .filter_map(|line| self.topology.isa_route(line))
            .any(|r| r.gsi == route.gsi)
        {
            return Err("reserved timer/cascade GSI");
        }
        let pic = unsafe { LegacyIrq::claim(irq) }.ok_or("PIC line busy")?;
        match self.claim(route) {
            Ok(mut owner) => {
                owner.pic = Some(pic);
                Ok(owner)
            }
            Err(error) => {
                unsafe { pic.retire() };
                Err(error)
            }
        }
    }

    /// SAFETY: caller has a translated non-ISA GSI and owns its masked
    /// source; never use a raw PCI INT_LINE byte as a route.
    pub(crate) unsafe fn claim_gsi(&mut self, route: GsiRoute) -> Result<IoRoute, &'static str> {
        if (0..16)
            .filter_map(|irq| self.topology.isa_route(irq))
            .any(|r| r.gsi == route.gsi)
        {
            return Err("ISA GSI needs ISA admission");
        }
        self.claim(route)
    }
    fn claim(&mut self, route: GsiRoute) -> Result<IoRoute, &'static str> {
        if self.topology.nmi_gsi(route.gsi) {
            return Err("NMI GSI");
        }
        let (index, pin) = self
            .controllers
            .iter()
            .enumerate()
            .find_map(|(i, c)| Some((i, c.as_ref()?.pin(route.gsi)?)))
            .ok_or("GSI outside IOAPICs")?;
        let c = self.controllers[index].as_mut().unwrap();
        let register = 0x10 + 2 * pin;
        let old = (c.read(register), c.read(register + 1));
        if c.busy(pin) || old.0 & MASKED == 0 || old.0 & STATUS != 0 {
            return Err("IOAPIC route busy");
        }
        let vector = Vector::claim(self.destination).ok_or("interrupt vectors exhausted")?;
        let (low, high) = route
            .redirection(self.destination, vector.number())
            .expect("admitted GSI");
        // Keep the source masked while changing destination and vector.
        c.write(register, old.0 | MASKED);
        c.write(register + 1, high);
        c.write(register, low);
        if c.read(register) & !STATUS != low || c.read(register + 1) != high {
            c.write(register, low | MASKED);
            c.write(register + 1, old.1);
            c.write(register, old.0 | MASKED);
            // If hardware refuses rollback, quarantine the pin too.
            if c.read(register) & !STATUS != old.0 & !STATUS || c.read(register + 1) != old.1 {
                c.mark(pin, true);
            }
            vector.retire();
            return Err("IOAPIC programming");
        }
        vector.mask_source(c.registers.virtual_start(), register, low);
        c.mark(pin, true);
        Ok(IoRoute {
            index,
            pin,
            low,
            old,
            vector,
            pic: None,
        })
    }
    pub(crate) fn quiescent(&self) -> bool {
        self.controllers
            .iter()
            .flatten()
            .all(|c| c.claimed == [0; 2])
            && apic_irq_active.load(Ordering::Acquire) == 0
    }
}

#[must_use = "mask the source and return the route to the fabric"]
pub(crate) struct IoRoute {
    index: usize,
    pin: u32,
    low: u32,
    old: (u32, u32),
    vector: Vector,
    pic: Option<LegacyIrq>,
}
impl IoRoute {
    /// SAFETY: device has cleared any pending cause and IF is clear.
    pub(crate) unsafe fn arm(&self, fabric: &Fabric) -> Result<(), &'static str> {
        let c = fabric.controllers[self.index]
            .as_ref()
            .ok_or("retired IOAPIC")?;
        let register = 0x10 + 2 * self.pin;
        c.write(register, self.low & !MASKED);
        if c.read(register) & !STATUS != self.low & !MASKED {
            return Err("IOAPIC unmask");
        }
        Ok(())
    }
    pub(crate) fn wait(&self) -> bool {
        self.vector.wait()
    }
    pub(crate) fn number(&self) -> u8 {
        self.vector.number()
    }
    pub(crate) fn take(&self) -> bool {
        self.vector.take()
    }
    pub(crate) fn masked(&self, fabric: &Fabric) -> bool {
        fabric.controllers[self.index]
            .as_ref()
            .is_some_and(|c| c.read(0x10 + 2 * self.pin) & MASKED != 0)
    }
    /// SAFETY: device source is quiesced and BSP is stopped. Restore only
    /// the original masked firmware entry; quarantine uncertain hardware.
    pub(crate) unsafe fn retire(self, fabric: &mut Fabric) -> Result<(), &'static str> {
        let c = fabric.controllers[self.index]
            .as_mut()
            .ok_or("retired IOAPIC")?;
        let register = 0x10 + 2 * self.pin;
        c.write(register, self.low);
        let result = if c.read(register) & (MASKED | STATUS) != MASKED {
            Err("IOAPIC source not quiesced")
        } else {
            c.write(register + 1, self.old.1);
            c.write(register, self.old.0 | MASKED);
            if c.read(register) & !STATUS == self.old.0 & !STATUS
                && c.read(register + 1) == self.old.1
            {
                c.mark(self.pin, false);
                Ok(())
            } else {
                Err("IOAPIC retirement")
            }
        };
        self.vector.retire();
        if let Some(pic) = self.pic {
            unsafe { pic.retire() };
        }
        result
    }
}
