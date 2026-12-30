//! Capture native VM operands; memory owns reservations and committed frames.
use crate::{arch::user::Context, process::desktop::World};
use core::fmt::Write;
use deados_abi::{self as abi, MemoryBasicInformation};
use deados_kernel::memory::{Access, Protection, RegionError, SpaceError};
const INVALID: u32 = 0xc000000d;
const FAULT: u32 = 0xc0000005;
const UNSUPPORTED: u32 = 0xc00000bb;
const CONFLICT: u32 = 0xc0000018;
fn region_error(error: RegionError) -> u32 {
    match error {
        RegionError::Capacity => 0xc0000017,
        RegionError::Conflict => CONFLICT,
        _ => INVALID,
    }
}
fn space_error(error: SpaceError) -> u32 {
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: VM mapping refused {error:?}"
    );
    match error {
        SpaceError::Capacity | SpaceError::Physical(_) => 0xc0000017,
        SpaceError::Initialization => INVALID,
        SpaceError::NotCommitted => 0xc000002d,
        _ => 0xc000009a,
    }
}
fn protect(value: u64) -> Result<Protection, u32> {
    match value {
        1 => Ok(Protection::NoAccess),
        2 => Ok(Protection::Read),
        4 => Ok(Protection::ReadWrite),
        0x10 => Ok(Protection::Execute),
        0x20 => Ok(Protection::ExecuteRead),
        0x40 => Ok(Protection::ExecuteReadWrite),
        0x8 | 0x80 => Err(0xc0000045),
        _ if value == 0 || value & 0xff == 0 || (value & 0xff).count_ones() != 1 => Err(0xc0000045),
        _ => Err(UNSUPPORTED),
    }
}
struct RangeOperands {
    base: u64,
    size: u64,
    word: u64,
}

impl RangeOperands {
    fn new(frame: &Context, size: u64) -> Self {
        Self {
            base: frame.arg(1),
            size,
            word: if frame.is_compat() { 4 } else { 8 },
        }
    }

    fn capture(&self, world: &World, slot: usize) -> Result<(u64, u64), u32> {
        let space = world.task(slot).space.as_ref().unwrap();
        if (self.base | self.size) & (self.word - 1) != 0 {
            return Err(0x80000002);
        }
        if !space.permits(self.base, self.word, Access::Write)
            || !space.permits(self.size, self.word, Access::Write)
        {
            return Err(FAULT);
        }
        if overlaps(self.base, self.word, self.size, self.word) {
            return Err(INVALID);
        }
        let read = |address| {
            if self.word == 4 {
                world.read::<u32>(slot, address).map(u64::from)
            } else {
                world.read::<u64>(slot, address)
            }
            .map_err(|_| FAULT)
        };
        Ok((read(self.base)?, read(self.size)?))
    }

    fn prepare(&self, world: &mut World, caller: usize) -> Result<(), u32> {
        for address in [self.base, self.size] {
            world.prepare_user_write(caller, address, self.word).map_err(|_| FAULT)?;
        }
        Ok(())
    }

    fn check_width(&self, base: u64, size: u64) -> Result<(), u32> {
        if self.word == 4 && (base | size) > u64::from(u32::MAX) {
            return Err(CONFLICT);
        }
        Ok(())
    }

    fn overlaps(&self, base: u64, size: u64) -> bool {
        overlaps(self.base, self.word, base, size) || overlaps(self.size, self.word, base, size)
    }

    fn publish(&self, world: &mut World, slot: usize, base: u64, size: u64) -> Result<(), u32> {
        // Every operation checks the rounded outputs before changing mappings.
        if self.word == 4 {
            world.write(slot, self.base, &(base as u32)).map_err(|_| FAULT)?;
            world.write(slot, self.size, &(size as u32)).map_err(|_| FAULT)
        } else {
            world.write(slot, self.base, &base).map_err(|_| FAULT)?;
            world.write(slot, self.size, &size).map_err(|_| FAULT)
        }
    }
}
fn page_range(base: u64, bytes: u64) -> Result<(u64, u64), u32> {
    if bytes == 0 {
        return Err(INVALID);
    }
    let start = base & !4095;
    let end = base
        .checked_add(bytes)
        .and_then(|end| end.checked_add(4095))
        .map(|end| end & !4095)
        .filter(|end| *end <= 1 << 47)
        .ok_or(INVALID)?;
    Ok((start, end - start))
}
/// Keep operand storage in the caller's address space even when a
/// creator supplies a private startup buffer to a suspended child.
fn allocation_owner(world: &World, caller: usize, handle: u64) -> Result<usize, u32> {
    if handle == u64::MAX {
        return Ok(caller);
    }
    let child = target(world, caller, handle, 8)?; // PROCESS_VM_OPERATION
    if child == caller {
        return Err(UNSUPPORTED);
    }
    world.check_startup_child(caller, child)?;
    Ok(child)
}

fn allocate(world: &mut World, caller: usize, frame: &Context) -> Result<(), u32> {
    if frame.arg(2) != 0 {
        return Err(UNSUPPORTED);
    }
    let slot = allocation_owner(world, caller, frame.arg(0))?;
    let operands = RangeOperands::new(frame, frame.arg(3));
    let (requested, bytes) = operands.capture(world, caller)?;
    let flags: u64 = world.arg(caller, frame, 4).map_err(|_| FAULT)?;
    let protection: u64 = world.arg(caller, frame, 5).map_err(|_| FAULT)?;
    const MEM_RESET: u64 = 0x80000;
    if flags & MEM_RESET != 0 {
        if flags != MEM_RESET || bytes == 0 {
            return Err(INVALID);
        }
        if slot != caller {
            return Err(UNSUPPORTED);
        }
        // Validate the protection without applying it. Write-copy values
        // are valid here even though private commits cannot use them.
        if !matches!(protection, 8 | 0x80) {
            protect(protection)?;
        }
        // Build 26100 selects only pages wholly inside the supplied range.
        let base = requested.checked_next_multiple_of(4096).ok_or(INVALID)?;
        let end = requested.checked_add(bytes).ok_or(INVALID)? & !4095;
        let count = end.checked_sub(base).filter(|&n| n != 0).ok_or(CONFLICT)?;
        if !world.task(slot).regions.containing(base, count).is_some_and(|r| r.private()) {
            return Err(CONFLICT);
        }
        operands.check_width(base, count)?;
        if operands.overlaps(base, count) {
            return Err(UNSUPPORTED);
        }
        operands.prepare(world, caller)?;
        world.edit_space(slot, |edit| edit.reset_private(base, count)).map_err(space_error)?;
        return operands.publish(world, caller, base, count);
    }
    const MEM_TOP_DOWN: u64 = 0x0010_0000;
    let top_down = flags & MEM_TOP_DOWN != 0;
    let flags = flags & !MEM_TOP_DOWN;
    if flags & !0x3000 != 0 || flags & 0x3000 == 0 {
        return Err(UNSUPPORTED);
    }
    let protection = protect(protection)?;
    if protection.executable() && world.task(slot).prohibit_dynamic_code {
        return Err(0xc0000604);
    }
    if slot != caller {
        // The separate reservation may acquire demand-zero pages, but
        // never becomes a destination for transfers from another process.
        let child = world.task(slot);
        let allowed = match (flags, protection) {
            (0x1000, _) if requested != 0 => !protection.executable(),
            (0x1000 | 0x3000, Protection::ReadWrite) => {
                child.startup_data.is_none() && requested == 0
            }
            (0x2000, Protection::NoAccess) => child.startup_reservation.is_none(),
            _ => false,
        };
        if !allowed || bytes > 65536 {
            if crate::init::trace_loader() {
                let _ = writeln!(
                    crate::drivers::serial::Serial::emergency(),
                    "deados: unsupported startup allocation pid={} bytes={bytes} flags={flags:#x} protection={protection:?}",
                    world.pids[slot]
                );
            }
            return Err(UNSUPPORTED);
        }
        operands.prepare(world, caller)?;
    }
    let priority = world.allocation_priority(slot);
    let reserve = flags & 0x2000 != 0 || requested == 0;
    let (base, count, pending) = if reserve {
        let regions = &world.task(slot).regions;
        let region = if top_down && requested == 0 {
            regions.choose_top_down(bytes, protection)
        } else {
            regions.choose(requested, bytes, protection)
        }.map_err(region_error)?;
        (region.base, region.bytes, Some(region))
    } else {
        let (base, count) = page_range(requested, bytes)?;
        if !world
            .task(slot)
            .regions
            .containing(base, count)
            .is_some_and(|r| r.private())
        {
            return Err(CONFLICT);
        }
        (base, count, None)
    };
    operands.check_width(base, count)?;
    let mut added = 0u16;
    if slot != caller {
        if count > 65536 {
            return Err(UNSUPPORTED);
        }
        if !reserve {
            let child = world.task(slot);
            if !child.startup_reservation.is_some_and(|region| region.contains(base, count)) {
                return Err(CONFLICT);
            }
            // Only admit zero-filled pages and identical recommits. On
            // output failure retire just the newly charged pages.
            let space = child.space.as_ref().unwrap();
            for (index, page) in (base..base + count).step_by(4096).enumerate() {
                match space.protection_run(page, page + 4096).0 {
                    None => added |= 1 << index,
                    Some(old) if old == protection => {}
                    Some(_) => return Err(UNSUPPORTED),
                }
            }
        }
    }
    if flags & 0x1000 != 0 {
        if slot == caller && !protection.writable() && operands.overlaps(base, count) {
            return Err(INVALID);
        }
        let mut result = world.edit_space(slot, |edit| edit.commit_private(base, count, protection, priority));
        // Admission is transactional, including cleanup of unused metadata
        // and hardware tables. Retry once after reclaiming ordinary RAM.
        if matches!(
            result,
            Err(SpaceError::Physical(
                deados_kernel::memory::Error::Exhausted
            ))
        ) && world.reclaim_commit_metadata((count / 4096) as usize)
        {
            result = world.edit_space(slot, |edit| edit.commit_private(base, count, protection, priority));
        }
        result.map_err(space_error)?;
    }
    if let Some(region) = pending {
        world
            .task_mut(slot)
            .regions
            .insert(region)
            .expect("admitted reservation on sole syscall lane");
    }
    if let Err(status) = operands.publish(world, caller, base, count) {
        if slot != caller && reserve {
            world.edit_space(slot, |edit| edit.unmap_range(base, count))
                .map_err(space_error)?;
            world.task_mut(slot).regions.release(base).map_err(region_error)?;
        } else if added != 0 {
            world.edit_space(slot, |edit| {
                for (index, page) in (base..base + count).step_by(4096).enumerate() {
                    if added & (1 << index) != 0 {
                        edit.unmap_range(page, 4096)?;
                    }
                }
                Ok(())
            }).map_err(space_error)?;
        }
        return Err(status);
    }
    if slot != caller && reserve {
        if protection == Protection::NoAccess {
            world.task_mut(slot).startup_reservation = pending;
        } else {
            world.task_mut(slot).startup_data = pending;
        }
    }
    if crate::init::trace_vm() {
        let _ = writeln!(
            crate::drivers::serial::Serial::emergency(),
            "deados: VM allocated pid={} base={base:#x} bytes={count} reserve={reserve} commit={}",
            world.pids[slot],
            flags & 0x1000 != 0
        );
    }
    Ok(())
}
fn free(world: &mut World, caller: usize, frame: &Context) -> Result<(), u32> {
    let slot = allocation_owner(world, caller, frame.arg(0))?;
    let operands = RangeOperands::new(frame, frame.arg(2));
    let (requested, size) = operands.capture(world, caller)?;
    if !matches!(frame.arg(3), 0x4000 | 0x8000) {
        return Err(UNSUPPORTED);
    }
    let region = world
        .task(slot)
        .regions
        .containing(requested, size)
        .filter(|r| r.private())
        .ok_or(0xc000001au32)?;
    let (base, bytes) = if frame.arg(3) == 0x8000 || size == 0 {
        if requested != region.base || frame.arg(3) == 0x8000 && size != 0 {
            return Err(INVALID);
        }
        (region.base, region.bytes)
    } else {
        page_range(requested, size)?
    };
    if !region.contains(base, bytes) {
        return Err(INVALID);
    }
    operands.check_width(base, bytes)?;
    // Both output operands must remain writable when the operation completes.
    if slot != caller {
        let child = world.task(slot);
        if frame.arg(3) != 0x8000
            || !(child.startup_data == Some(region) || child.startup_reservation == Some(region))
        {
            return Err(UNSUPPORTED);
        }
        operands.prepare(world, caller)?;
    } else if operands.overlaps(base, bytes) {
        return Err(INVALID);
    }
    world
        .edit_space(slot, |edit| edit.unmap_range(base, bytes))
        .map_err(space_error)?;
    if frame.arg(3) == 0x8000 {
        world
            .task_mut(slot)
            .regions
            .release(region.base)
            .expect("retired private reservation");
    }
    if slot != caller {
        let child = world.task_mut(slot);
        if child.startup_reservation == Some(region) {
            child.startup_reservation = None;
        } else {
            child.startup_data = None;
        }
    }
    operands.publish(world, caller, base, bytes)?;
    if crate::init::trace_vm() {
        let _ = writeln!(
            crate::drivers::serial::Serial::emergency(),
            "deados: VM freed pid={} base={base:#x} bytes={bytes} kind={:#x}",
            world.pids[slot],
            frame.arg(3)
        );
    }
    Ok(())
}
fn overlaps(a: u64, a_bytes: u64, b: u64, b_bytes: u64) -> bool {
    a < b.saturating_add(b_bytes) && b < a.saturating_add(a_bytes)
}

fn target(world: &World, caller: usize, handle: u64, rights: u32) -> Result<usize, u32> {
    let reference = world.process_reference(caller, handle, rights)?;
    let process = world
        .processes
        .inspect(reference)
        .map_err(|_| 0xc0000024u32)?;
    let pid = process.id().raw();
    world
        .pids
        .iter()
        .position(|&p| p == pid)
        .filter(|&slot| world.process_refs[slot].is_some())
        .ok_or(0xc000010au32)
}

fn change_protection(world: &mut World, caller: usize, frame: &Context) -> Result<(), u32> {
    let protection = protect(frame.arg(3))?;
    let operands = RangeOperands::new(frame, frame.arg(2));
    let (requested, size) = operands.capture(world, caller)?;
    let old_pointer: u64 = world.arg(caller, frame, 4).map_err(|_| FAULT)?;
    if old_pointer & 3 != 0 {
        return Err(0x80000002);
    }
    let caller_space = world.task(caller).space.as_ref().unwrap();
    if !caller_space.permits(old_pointer, 4, Access::Write) {
        return Err(FAULT);
    }
    if operands.overlaps(old_pointer, 4) {
        return Err(INVALID);
    }
    let (base, bytes) = page_range(requested, size)?;
    operands.check_width(base, bytes)?;
    let target = target(world, caller, frame.arg(0), 8)?; // PROCESS_VM_OPERATION
    if protection.executable() && world.task(target).prohibit_dynamic_code {
        return Err(0xc0000604);
    }
    let region = world
        .task(target)
        .regions
        .containing(base, bytes)
        .ok_or(CONFLICT)?;
    if target != caller
        && (world.task(target).startup_reservation == Some(region)
            || (world.task(target).startup_data == Some(region) && protection.executable()))
    {
        return Err(UNSUPPORTED);
    }
    let image = region.kind == deados_kernel::memory::RegionKind::Image && target == caller;
    if !region.private() && !image {
        return Err(UNSUPPORTED);
    }
    if target == caller
        && !protection.writable()
        && (operands.overlaps(base, bytes) || overlaps(old_pointer, 4, base, bytes))
    {
        return Err(INVALID);
    }
    let old = if image {
        protect_image(world, target, base, bytes, protection)?
    } else {
        world
            .edit_space(target, |edit| edit.protect_range(base, bytes, protection))
            .map_err(space_error)?
    };
    operands.publish(world, caller, base, bytes)?;
    world
        .write(caller, old_pointer, &old.win32())
        .map_err(|_| FAULT)?;
    Ok(())
}

/// A writable PE initializer may still be a shared clean page. Retire
/// those aliases through the normal write-fault owner before sealing data.
/// The edit itself never grants write access to an immutable image frame.
fn protect_image(
    world: &mut World,
    slot: usize,
    base: u64,
    bytes: u64,
    protection: Protection,
) -> Result<Protection, u32> {
    let end = base + bytes;
    let space = world.task(slot).space.as_ref().unwrap();
    let (old, next) = space.protection_run(base, end);
    let old = old.ok_or(0xc000002du32)?;
    if next == end && protection == old {
        return Ok(old);
    }
    if !matches!(protection, Protection::Read | Protection::ReadWrite) {
        return Err(UNSUPPORTED);
    }
    // Reject gaps and executable pages before touching any initializer.
    space
        .validate_image_data(base, bytes)
        .map_err(space_error)?;
    for page in (base..end).step_by(4096) {
        let space = world.task(slot).space.as_ref().unwrap();
        let current = space.protection_run(page, page + 4096).0;
        if current == Some(Protection::Read) {
            if space.is_image_pending(page) {
                world.resolve_image_page(slot, page, Access::Read).map_err(space_error)?;
            }
            world
                .edit_space(slot, |edit| {
                    edit.detach_image_data(page, &mut crate::arch::physical::Physical)
                })
                .map_err(space_error)?;
        } else if current == Some(Protection::WriteCopy) {
            world
                .prepare_user_write(slot, page, 4096)
                .map_err(|_| 0xc0000017u32)?;
        }
    }
    world
        .edit_space(slot, |edit| edit.protect_range(base, bytes, protection))
        .map_err(space_error)?;
    Ok(old)
}

fn basic_information(
    world: &World,
    slot: usize,
    address: u64,
) -> Result<MemoryBasicInformation, u32> {
    use deados_paging::SYSTEM_DATA;
    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_FREE: u32 = 0x10000;
    let runtime = world.task(slot);
    let user_end = runtime.regions.layout().end();
    if address >= user_end {
        return Err(INVALID);
    }
    let base = address & !4095;
    let space = runtime.space.as_ref().unwrap();
    if base == SYSTEM_DATA {
        return Ok(MemoryBasicInformation {
            base,
            allocation_base: base,
            allocation_protection: 2,
            region_size: 4096,
            state: MEM_COMMIT,
            protection: 2,
            kind: 0x20000,
            ..MemoryBasicInformation::default()
        });
    }
    if let Some(region) = runtime.regions.containing(base, 1) {
        let (protection, end) = space.protection_run(base, region.end());
        return Ok(MemoryBasicInformation {
            base,
            allocation_base: region.base,
            // Native SEC_IMAGE views retain the image allocation policy;
            // individual PTE permissions still follow the PE sections.
            allocation_protection: if region.kind == deados_kernel::memory::RegionKind::ImageSection
            {
                0x80 // PAGE_EXECUTE_WRITECOPY
            } else {
                region.allocation_protection.win32()
            },
            region_size: end - base,
            state: if protection.is_some() {
                MEM_COMMIT
            } else {
                MEM_RESERVE
            },
            protection: protection.map_or(0, Protection::win32),
            kind: region.kind.win32(),
            ..MemoryBasicInformation::default()
        });
    }
    let mut end = runtime.regions.next_base(base).unwrap_or(user_end);
    if base < SYSTEM_DATA {
        end = end.min(SYSTEM_DATA);
    }
    Ok(MemoryBasicInformation {
        base,
        region_size: end - base,
        state: MEM_FREE,
        protection: 1,
        ..MemoryBasicInformation::default()
    })
}

fn query(world: &mut World, caller: usize, frame: &Context) -> Result<(), u32> {
    if frame.arg(2) != 0 {
        return Err(0xc0000003); // MemoryBasicInformation only
    }
    let length: u64 = world.arg(caller, frame, 4).map_err(|_| FAULT)?;
    let returned: u64 = world.arg(caller, frame, 5).map_err(|_| FAULT)?;
    let (required, word) = if frame.is_compat() {
        (size_of::<abi::MemoryBasicInformation32>() as u64, 4)
    } else {
        (size_of::<MemoryBasicInformation>() as u64, 8)
    };
    if length < required {
        return Err(0xc0000004);
    }
    if returned != 0 && overlaps(frame.arg(3), required, returned, word) {
        return Err(INVALID);
    }
    world
        .prepare_user_write(caller, frame.arg(3), required)
        .map_err(|_| FAULT)?;
    if returned != 0 {
        world
            .prepare_user_write(caller, returned, word)
            .map_err(|_| FAULT)?;
    }
    let target = target(world, caller, frame.arg(0), 0x400)?;
    let info = basic_information(world, target, frame.arg(1))?;
    if frame.is_compat() {
        let narrow = |value| u32::try_from(value).map_err(|_| 0xc0000095u32);
        let info = abi::MemoryBasicInformation32 {
            base: narrow(info.base)?,
            allocation_base: narrow(info.allocation_base)?,
            allocation_protection: info.allocation_protection,
            region_size: narrow(info.region_size)?,
            state: info.state,
            protection: info.protection,
            kind: info.kind,
        };
        world
            .write(caller, frame.arg(3), &info)
            .map_err(|_| FAULT)?;
    } else {
        world
            .write(caller, frame.arg(3), &info)
            .map_err(|_| FAULT)?;
    }
    if returned != 0 {
        world
            .copy_to_user(caller, returned, &required.to_le_bytes()[..word as usize])
            .map_err(|_| FAULT)?;
    }
    Ok(())
}

pub(crate) fn call(world: &mut World, slot: usize, frame: &Context) -> u32 {
    match match frame.service() {
        0x18 => allocate(world, slot, frame),
        0x1e => free(world, slot, frame),
        abi::MEMORY_PROTECT_SERVICE => change_protection(world, slot, frame),
        abi::MEMORY_QUERY_SERVICE => query(world, slot, frame),
        _ => Err(UNSUPPORTED),
    } {
        Ok(()) => 0,
        Err(status) => {
            let _ = writeln!(
                crate::drivers::serial::Serial::emergency(),
                "deados: VM refused service={:#x} pid={} status={status:#x} process={:#x} base_ptr={:#x} arg3={:#x} arg4={:#x}",
                frame.service(),
                world.pids[slot],
                frame.arg(0),
                frame.arg(1),
                frame.arg(2),
                frame.arg(3)
            );
            status
        }
    }
}

/// Private residency transport. Query writes one pointer-sized PSAPI
/// attribute word. Other operations take a byte count in the same slot.
pub(crate) fn residency(world: &mut World, caller: usize, frame: &Context) -> Result<(), u32> {
    let op = frame.arg(1);
    let slot = match op {
        0 => target(world, caller, frame.arg(0), 0x400)?,
        3 => target(world, caller, frame.arg(0), 0x8)?,
        1 | 2 | 4 if frame.arg(0) == u64::MAX => caller,
        _ => return Err(INVALID),
    };
    let address = frame.arg(2);
    let task = world.task(slot);
    let space = task.space.as_ref().unwrap();
    if op == 0 {
        let flags = if address & !4095 == deados_paging::SYSTEM_DATA {
            1 | (2 << 4) | (1 << 15)
        } else if let Some((protection, locked, shared)) = space.residency(address) {
            1 | (protection.win32() << 4) | (u32::from(shared) << 15) | (u32::from(locked) << 22)
        } else {
            0
        };
        return if frame.is_compat() {
            world.write(caller, frame.arg(3), &flags)
        } else {
            world.write(caller, frame.arg(3), &u64::from(flags))
        }.map_err(|_| FAULT);
    }
    let (base, bytes) = page_range(address, frame.arg(3))?;
    if !task.regions.containing(base, bytes).is_some_and(|region| region.private()) {
        return Err(INVALID);
    }
    if op == 2 {
        return world.edit_space(slot, |e| e.set_private_lock(base, bytes, false))
            .map_err(|_| 0xc000002au32); // STATUS_NOT_LOCKED
    }
    if op == 4 {
        if address != base || frame.arg(3) != bytes {
            return Err(INVALID);
        }
        let (protection, end) = space.protection_run(base, base + bytes);
        if protection != Some(Protection::ReadWrite) || end != base + bytes
            || (base..end).step_by(4096).any(|p| space.residency(p).is_some_and(|v| v.1))
        {
            return Err(INVALID);
        }
        // Keep the commitment and invalidate the old contents. Demand-zero
        // pages already have the desired state and require no physical page.
        let zero = [0u8; 4096];
        for page in (base..end).step_by(4096) {
            if !world.task(slot).space.as_ref().unwrap().is_demand(page) {
                world.copy_to_user(slot, page, &zero).map_err(|_| FAULT)?;
            }
        }
        return Ok(());
    }
    if op == 1 && bytes > 256 * 4096 {
        return Err(0xc00000a1); // STATUS_WORKING_SET_QUOTA
    }
    world.prepare_user_access(slot, base, bytes, Access::Read).map_err(|_| FAULT)?;
    if op == 1 {
        world.edit_space(slot, |e| e.set_private_lock(base, bytes, true))
            .map_err(|e| match e {
                SpaceError::Capacity => 0xc00000a1,
                _ => INVALID,
            })?;
    }
    Ok(())
}

/// Access-checked process policies, indexed by live process identity.
pub(crate) fn policy(world: &mut World, caller: usize, frame: &Context) -> Result<u32, u32> {
    let arg = u32::try_from(frame.arg(2)).map_err(|_| INVALID)?;
    let op = frame.arg(1);
    let slot = match op {
        0 | 5 => target(world, caller, frame.arg(0), 0x1000 | 0x400)?,
        1 => target(world, caller, frame.arg(0), 0x200)?,
        2 | 6 => target(world, caller, frame.arg(0), 0x400)?,
        3 | 4 if frame.arg(0) == u64::MAX => caller,
        _ => return Err(INVALID),
    };
    if op == 6 {
        let reference = world.process_refs[slot].as_ref().ok_or(INVALID)?;
        let process = world.processes.inspect(reference).map_err(|_| INVALID)?;
        return Ok(u32::from(process.token().child_processes_blocked()));
    }
    let task = world.task_mut(slot);
    match op {
        0 => return Ok(u32::from(task.memory_priority)),
        1 if (1..=5).contains(&arg) => task.memory_priority = arg as u8,
        2 => return Ok(u32::from(task.prohibit_dynamic_code)),
        3 if arg > 1 => return Err(UNSUPPORTED),
        3 if arg == 0 && task.prohibit_dynamic_code => return Err(0xc0000022),
        3 => task.prohibit_dynamic_code = arg != 0,
        4 if arg <= 0x3ff && frame.arg(3) <= 1 => task.shutdown_level = arg,
        5 => return Ok(match task.layout {
            deados_kernel::memory::UserLayout::Native64 => 0x8664,
            deados_kernel::memory::UserLayout::Compat32 => 0x14c,
        }),
        _ => return Err(INVALID),
    }
    Ok(0)
}
