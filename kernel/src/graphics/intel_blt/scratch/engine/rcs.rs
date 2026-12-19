//! Optional synchronous RCS transactions under the existing GT owner. No second
//! register mapping, independent forcewake owner or concurrent BCS submission.
use super::{BASE, Bus, DMA_BYTES, Engine, FIRST, FLUSH, HWS, LIMIT, PAGE, Result, pte};
use crate::graphics::intel_3d::{
    Case,
    ring::{
        self, Error, PAIRS, Plan,
        engine::{self, Port, Reg},
    },
};

/// A dedicated boot-pinned DMA run and an unpublished staging image.
/// Never expose the DMA run as an ordinary mutable slice while the GT owns it.
pub trait Memory {
    fn trace(&self, _detail: core::fmt::Arguments<'_>) {}
    fn address(&self) -> u64;
    /// True only when both pinned runs can hold a complete canvas.
    fn canvas_capacity(&self) -> bool;
    fn stage<const P: usize>(
        &mut self,
        plan: &Plan<P>,
        case: Case,
        first: bool,
    ) -> core::result::Result<(), Error>;
    fn completion(&self, pages: usize) -> u64;
    fn verify<const P: usize>(&self, plan: &Plan<P>, case: Case)
    -> core::result::Result<(), Error>;
}

pub(super) enum Lease {
    Tiles(Mappings<{ ring::PAGES }>),
    Canvas(Mappings<{ ring::CANVAS_PAGES }>),
}

pub(super) struct Mappings<const P: usize> {
    plan: Plan<P>,
    previous: u64,
    // Preserve all non-present metadata and both untouched outer guards.
    saved: [[u32; 7]; PAIRS],
}

impl<const P: usize> Mappings<P> {
    fn pages(group: usize) -> usize {
        Plan::<P>::OFFSETS[group + 1] - Plan::<P>::OFFSETS[group]
    }

    fn find(bus: &impl Bus, physical: u64) -> Result<Option<Self>> {
        let mut bases = [0; PAIRS];
        let mut saved = [[0; 7]; PAIRS];
        // Claim the scarce five-page ranges first in the candidate only.
        // Look again from the start for pairs in smaller gaps. No write
        // is allowed until every range and both its guards are checked.
        let order = if P == ring::PAGES {
            [0, 1, 2, 3, 4]
        } else {
            [2, 3, 0, 1, 4]
        };
        let mut page = FIRST + 2;
        for group in order {
            if group == 0 {
                page = FIRST + 2;
            }
            let len = Self::pages(group) as u32;
            'search: loop {
                if len == 2 {
                    page = (page + 1) & !1;
                }
                if page + len >= LIMIT {
                    return Ok(None);
                }
                for (other, &base) in bases.iter().enumerate() {
                    if base == 0 {
                        continue;
                    }
                    let start = base / PAGE;
                    let end = start + Self::pages(other) as u32;
                    if page - 1 <= end && page + len >= start - 1 {
                        page = end + 2;
                        continue 'search;
                    }
                }
                for i in 0..len + 2 {
                    let value = bus.read(pte(page - 1 + i));
                    if value == u32::MAX {
                        return Err("RCS GGTT unavailable");
                    }
                    if value & 1 != 0 {
                        page += i + 1;
                        continue 'search;
                    }
                    saved[group][i as usize] = value;
                }
                bases[group] = page * PAGE;
                page += len + 2;
                break;
            }
        }
        let plan = Plan::layout(physical, bases).map_err(|_| "RCS invalid placement")?;
        let previous = plan.expected_fence(Case::ALL[Case::ALL.len() - 1]);
        Ok(Some(Self {
            plan,
            saved,
            previous,
        }))
    }

    fn slot(&self, i: usize) -> (u32, u32) {
        let group = Plan::<P>::OFFSETS.partition_point(|&start| start <= i) - 1;
        let offset = i - Plan::<P>::OFFSETS[group];
        (
            pte(self.plan.bases[group] / PAGE + offset as u32),
            self.saved[group][1 + offset],
        )
    }

    fn matches(&self, bus: &impl Bus, installed: bool) -> bool {
        self.saved.iter().enumerate().all(|(group, original)| {
            let first = self.plan.bases[group] / PAGE;
            let len = Self::pages(group);
            original[..len + 2].iter().enumerate().all(|(i, &old)| {
                let expected = if installed && (1..=len).contains(&i) {
                    self.plan.entries[Plan::<P>::OFFSETS[group] + i - 1]
                } else {
                    old
                };
                bus.read(pte(first - 1 + i as u32)) == expected
            })
        })
    }

    fn restore(&self, bus: &mut impl Bus, attempted: usize) -> Result<()> {
        for i in (0..attempted).rev() {
            let (reg, original) = self.slot(i);
            if bus.read(reg) == self.plan.entries[i] {
                bus.write(reg, original);
            }
        }
        flush_table(bus)?;
        if !self.matches(bus, false) {
            return Err("RCS GGTT restore failed");
        }
        Ok(())
    }
}

fn flush_table(bus: &mut impl Bus) -> Result<()> {
    bus.write(FLUSH, 1);
    if bus.read(FLUSH) == u32::MAX {
        return Err("RCS GGTT flush failed");
    }
    Ok(())
}

impl<B: Bus> Engine<B> {
    fn owns_copy(&self) -> bool {
        self.copy_idle()
            && self.bus.read(BASE) == self.base
            && self.bus.read(HWS) == self.slot(2) * PAGE
            && (0..self.pages()).all(|i| self.bus.read(pte(self.slot(i))) == self.mapping(i))
    }

    /// The caller retains the render DMA run for this entire boot, even on
    /// failure. A failed transfer of ownership retires desktop acceleration.
    pub fn render_checkpoint(&mut self, memory: &mut impl Memory) -> Result<()> {
        let addr = memory.address();
        let wide = memory.canvas_capacity();
        let size = if wide {
            core::mem::size_of::<ring::Canvas>()
        } else {
            ring::BYTES
        } as u64;
        let stolen = u64::from(self.stolen);
        if self.render.is_some() {
            return Err("RCS already initialized");
        }
        if !self.active || !self.started {
            return Err("RCS needs active BCS owner");
        }
        if addr == 0
            || addr % u64::from(PAGE) != 0
            || addr > (1u64 << 32) - size
            || (addr < self.physical + DMA_BYTES as u64 && self.physical < addr + size)
            || (addr < stolen + (32 << 20) && stolen < addr + size)
        {
            return Err("RCS invalid DMA run");
        }
        self.active = false;
        let lease = self.awake(|owner| {
            if !owner.eligible() || !owner.owns_copy() {
                return Err("RCS copy ownership lost");
            }
            if wide {
                if let Some(lease) = Mappings::<{ ring::CANVAS_PAGES }>::find(&owner.bus, addr)? {
                    memory.trace(format_args!("64x64 and 32x32 targets, 16 pages"));
                    return owner.publish(memory, lease).map(Lease::Canvas);
                }
                memory.trace(format_args!("no guarded 64x64 space, 32x32 only"));
            }
            let lease = Mappings::find(&owner.bus, addr)?.ok_or("RCS no guarded GGTT space")?;
            owner.publish(memory, lease).map(Lease::Tiles)
        })?;
        self.render = Some(lease);
        self.active = true;
        Ok(())
    }

    fn publish<const P: usize>(
        &mut self,
        memory: &mut impl Memory,
        lease: Mappings<P>,
    ) -> Result<Mappings<P>> {
        let owner = self;
        let timeout = owner.timeout;
        let mut device = Device {
            initial_status: owner.bus.read(Reg::Status as u32),
            owner,
            memory,
            lease: &lease,
        };
        device.snapshot("initial");
        device
            .install(timeout)
            .inspect_err(|_| device.snapshot("install"))?;
        // From here onward the mappings remain pinned even if the first
        // status or ring register write takes effect but reports failure.
        engine::run(&mut device, &lease.plan, timeout)
            .inspect_err(|_| device.snapshot("run"))
            .map_err(reason)?;
        if !device.owner.eligible() || !device.intact() {
            return Err("RCS final ownership lost");
        }
        Ok(lease)
    }

    /// One scene between desktop copies. Never reinstall mappings or retry
    /// an uncertain operation. Only hand ownership back after forcewake drops.
    /// A completed but rejected batch consumes a sequence and yields no pixels.
    /// A canvas request on a tile-only lease consumes no sequence or wake.
    pub fn render_scene(&mut self, memory: &mut impl Memory, case: Case) -> Result<Option<u32>> {
        if !self.active || !self.started {
            return Err("RCS needs active BCS owner");
        }
        if case.side() == 64 && matches!(self.render, Some(Lease::Tiles(_))) {
            return Ok(None);
        }
        let mut lease = self.render.take().ok_or("RCS unavailable")?;
        self.active = false;
        let result = match &mut lease {
            Lease::Tiles(m) => self.submit(memory, case, m)?,
            Lease::Canvas(m) => self.submit(memory, case, m)?,
        };
        self.render = Some(lease);
        self.active = true;
        Ok(result)
    }

    fn submit<const P: usize>(
        &mut self,
        memory: &mut impl Memory,
        case: Case,
        lease: &mut Mappings<P>,
    ) -> Result<Option<u32>> {
        if P == ring::CANVAS_PAGES && !memory.canvas_capacity() {
            return Err("RCS DMA capacity changed");
        }
        let sequence = lease.plan.advance(memory.address()).map_err(reason)?;
        let output = self.awake(|owner| {
            let timeout = owner.timeout;
            let mut device = Device {
                initial_status: 0,
                owner,
                memory,
                lease,
            };
            if !device.owner.eligible() || !device.intact() {
                return Err("RCS resume ownership lost");
            }
            if sequence == 1 {
                device.snapshot("first resume");
            }
            let output = engine::resume(&mut device, &lease.plan, timeout, lease.previous, case)
                .inspect_err(|_| device.snapshot("resume"))
                .map_err(reason)?;
            if !device.owner.eligible() || !device.intact() {
                return Err("RCS final ownership lost");
            }
            Ok(output)
        })?;
        // Keep only the completion value, never the borrowed vertex data.
        lease.previous = lease.plan.expected_fence(case);
        match output {
            engine::Output::Verified => Ok(Some(sequence)),
            engine::Output::Rejected => {
                memory.trace(format_args!(
                    "batch rejected sequence={sequence}, both engines retained"
                ));
                Ok(None)
            }
        }
    }
}

fn reason(e: Error) -> &'static str {
    match e {
        Error::Busy => "RCS already configured",
        Error::Timeout => "RCS timeout",
        Error::Ownership => "RCS ownership lost",
        Error::Shutdown => "RCS shutdown failed",
        Error::Fault => "RCS translation fault",
        Error::Guard => "RCS guard changed",
        Error::Readback | Error::Depth => "RCS pixel or completion mismatch",
        Error::Ring => "RCS invalid ring",
        Error::Translation | Error::Placement => "RCS mapping changed",
        _ => "RCS setup failed",
    }
}

struct Device<'a, B, M, const P: usize> {
    initial_status: u32,
    owner: &'a mut Engine<B>,
    memory: &'a mut M,
    lease: &'a Mappings<P>,
}

impl<B: Bus, M: Memory, const P: usize> Device<'_, B, M, P> {
    // Sample only the registers already used by the protocol, inside the
    // owner's forcewake interval. Never access the DMA image on failure.
    fn snapshot(&self, step: &str) {
        use Reg::*;
        self.memory.trace(format_args!(
            "{step} head={:08x} tail={:08x} base={:08x} ctl={:08x} hws={:08x}",
            self.read(Head),
            self.read(Tail),
            self.read(Base),
            self.read(Control),
            self.read(Status)
        ));
        self.memory.trace(format_args!(
            "{step} mode={:08x} instpm={:08x} pending={:08x} gfx={:08x} fault={:08x}",
            self.read(Mode),
            self.read(Parser),
            self.read(Pending),
            self.read(Graphics),
            self.read(Fault)
        ));
    }

    fn intact(&self) -> bool {
        self.owner.owns_copy() && self.lease.matches(&self.owner.bus, true)
    }

    fn install(&mut self, timeout: u64) -> Result<()> {
        let lease = self.lease;
        if !engine::pristine(self, &lease.plan, timeout)
            || !self.owner.owns_copy()
            || !lease.matches(&self.owner.bus, false)
        {
            return Err("RCS busy or translation changed");
        }
        let mut attempted = 0;
        let result = (|| {
            for (i, &entry) in lease.plan.entries.iter().enumerate() {
                let (reg, original) = lease.slot(i);
                if self.owner.bus.read(reg) != original {
                    return Err("RCS GGTT changed");
                }
                attempted = i + 1;
                self.owner.bus.write(reg, entry);
                if self.owner.bus.read(reg) != entry {
                    return Err("RCS GGTT write failed");
                }
            }
            flush_table(&mut self.owner.bus)?;
            if !self.intact() {
                return Err("RCS GGTT readback failed");
            }
            engine::invalidate(self, &lease.plan, timeout).map_err(reason)?;
            if !self.intact() {
                return Err("RCS GGTT changed");
            }
            Ok(())
        })();
        // Before ring publication we may restore only entries that are still
        // ours. Never change translations under a foreign or active engine.
        if result.is_err()
            && attempted != 0
            && self.owner.owns_copy()
            && engine::pristine(self, &lease.plan, timeout)
        {
            lease.restore(&mut self.owner.bus, attempted)?;
            engine::invalidate(self, &lease.plan, timeout).map_err(reason)?;
        }
        result
    }
}

impl<B: Bus, M: Memory, const P: usize> Port<P> for Device<'_, B, M, P> {
    fn unclaimed_status(&self) -> bool {
        // SNB PRM Vol 1 Part 3 sec 1.1.2.1 gives HWS_PGA an undefined
        // upper half and requires a page-aligned GGTT address. Part 2
        // sec 4.6 caps the global range at 512 MiB. On this exclusive
        // boot path only, tolerate a stable out-of-range value on the
        // disabled empty ring. Never translate or restore that address.
        let initial = self.initial_status;
        (initial == 0 || (initial >= super::super::LIMIT && initial % PAGE == 0))
            && self.read(Reg::Status) == initial
    }

    fn read(&self, reg: Reg) -> u32 {
        self.owner.bus.read(reg as u32)
    }
    fn ticks(&self) -> u64 {
        self.owner.bus.ticks()
    }
    fn write(&mut self, reg: Reg, value: u32) -> core::result::Result<(), Error> {
        if matches!((reg, value), (Reg::Control, 1) | (Reg::Tail, ring::TAIL)) && !self.intact() {
            return Err(Error::Translation);
        }
        self.owner.gt(reg as u32, value).map_err(|_| Error::Setup)
    }
    fn prepare(
        &mut self,
        plan: &Plan<P>,
        case: Case,
        first: bool,
    ) -> core::result::Result<(), Error> {
        if !self.intact() {
            return Err(Error::Ownership);
        }
        self.memory.stage(plan, case, first)
    }
    fn completion(&self) -> u64 {
        self.memory.completion(P)
    }
    fn verify(&self, plan: &Plan<P>, case: Case) -> core::result::Result<(), Error> {
        if !self.intact() {
            return Err(Error::Ownership);
        }
        self.memory.verify(plan, case)
    }
}
