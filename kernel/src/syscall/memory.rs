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
fn operands(world: &World, slot: usize, base: u64, size: u64) -> Result<(u64, u64), u32> {
    let space = world.task(slot).space.as_ref().unwrap();
    if base & 7 != 0 || size & 7 != 0 {
        return Err(0x80000002);
    }
    if !space.permits(base, 8, Access::Write) || !space.permits(size, 8, Access::Write) {
        return Err(FAULT);
    }
    if base < size.saturating_add(8) && size < base.saturating_add(8) {
        return Err(INVALID);
    }
    Ok((
        world.read(slot, base).map_err(|_| FAULT)?,
        world.read(slot, size).map_err(|_| FAULT)?,
    ))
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
fn allocate(world: &mut World, slot: usize, frame: &Context) -> Result<(), u32> {
    if frame.r10 != u64::MAX || frame.r8 != 0 {
        return Err(UNSUPPORTED);
    }
    let (requested, bytes) = operands(world, slot, frame.rdx, frame.r9)?;
    let flags: u64 = world
        .read(slot, frame.rsp.checked_add(40).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    let protection: u64 = world
        .read(slot, frame.rsp.checked_add(48).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    if flags & !0x3000 != 0 || flags & 0x3000 == 0 {
        return Err(UNSUPPORTED);
    }
    let protection = protect(protection)?;
    let reserve = flags & 0x2000 != 0 || requested == 0;
    let (base, count, pending) = if reserve {
        let region = world
            .task(slot)
            .regions
            .choose(requested, bytes, protection)
            .map_err(region_error)?;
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
    if flags & 0x1000 != 0 {
        if !protection.writable()
            && [frame.rdx, frame.r9]
                .iter()
                .any(|&out| overlaps(out, 8, base, count))
        {
            return Err(INVALID);
        }
        let mut result = world.edit_space(slot, |edit| edit.commit_zeroed(base, count, protection));
        // Admission is transactional, including cleanup of unused metadata
        // and hardware tables. Retry once after reclaiming ordinary RAM.
        if matches!(
            result,
            Err(SpaceError::Physical(
                deados_kernel::memory::Error::Exhausted
            ))
        ) && world.reclaim_commit_metadata((count / 4096) as usize)
        {
            result = world.edit_space(slot, |edit| edit.commit_zeroed(base, count, protection));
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
    world.write(slot, frame.rdx, &base).map_err(|_| FAULT)?;
    world.write(slot, frame.r9, &count).map_err(|_| FAULT)?;
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: VM allocated pid={} base={base:#x} bytes={count} reserve={reserve} commit={}",
        world.pids[slot],
        flags & 0x1000 != 0
    );
    Ok(())
}
fn free(world: &mut World, slot: usize, frame: &Context) -> Result<(), u32> {
    if frame.r10 != u64::MAX {
        return Err(UNSUPPORTED);
    }
    let (requested, size) = operands(world, slot, frame.rdx, frame.r8)?;
    if !matches!(frame.r9, 0x4000 | 0x8000) {
        return Err(UNSUPPORTED);
    }
    let region = world
        .task(slot)
        .regions
        .containing(requested, size)
        .filter(|r| r.private())
        .ok_or(0xc000001au32)?;
    let (base, bytes) = if frame.r9 == 0x8000 || size == 0 {
        if requested != region.base || frame.r9 == 0x8000 && size != 0 {
            return Err(INVALID);
        }
        (region.base, region.bytes)
    } else {
        page_range(requested, size)?
    };
    if !region.contains(base, bytes) {
        return Err(INVALID);
    }
    // Both output operands must remain writable when the operation completes.
    for pointer in [frame.rdx, frame.r8] {
        if pointer < base + bytes && base < pointer + 8 {
            return Err(INVALID);
        }
    }
    world
        .edit_space(slot, |edit| edit.unmap_range(base, bytes))
        .map_err(space_error)?;
    if frame.r9 == 0x8000 {
        world
            .task_mut(slot)
            .regions
            .release(region.base)
            .expect("retired private reservation");
    }
    world.write(slot, frame.rdx, &base).map_err(|_| FAULT)?;
    world.write(slot, frame.r8, &bytes).map_err(|_| FAULT)?;
    let _ = writeln!(
        crate::drivers::serial::Serial::emergency(),
        "deados: VM freed pid={} base={base:#x} bytes={bytes} kind={:#x}",
        world.pids[slot],
        frame.r9
    );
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
    let protection = protect(frame.r9)?;
    let (requested, size) = operands(world, caller, frame.rdx, frame.r8)?;
    let old_pointer: u64 = world
        .read(caller, frame.rsp.checked_add(40).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    if old_pointer & 3 != 0 {
        return Err(0x80000002);
    }
    let caller_space = world.task(caller).space.as_ref().unwrap();
    if !caller_space.permits(old_pointer, 4, Access::Write) {
        return Err(FAULT);
    }
    if overlaps(old_pointer, 4, frame.rdx, 8) || overlaps(old_pointer, 4, frame.r8, 8) {
        return Err(INVALID);
    }
    let (base, bytes) = page_range(requested, size)?;
    let target = target(world, caller, frame.r10, 8)?; // PROCESS_VM_OPERATION
    let region = world
        .task(target)
        .regions
        .containing(base, bytes)
        .ok_or(CONFLICT)?;
    // Loader-owned images, resource views and managed stacks retain their
    // existing protection/lifetime policy in this initial private-VM profile.
    if !region.private() {
        return Err(UNSUPPORTED);
    }
    if target == caller
        && !protection.writable()
        && [(frame.rdx, 8), (frame.r8, 8), (old_pointer, 4)]
            .iter()
            .any(|&(out, length)| overlaps(out, length, base, bytes))
    {
        return Err(INVALID);
    }
    let old = world
        .edit_space(target, |edit| edit.protect_range(base, bytes, protection))
        .map_err(space_error)?;
    world.write(caller, frame.rdx, &base).map_err(|_| FAULT)?;
    world.write(caller, frame.r8, &bytes).map_err(|_| FAULT)?;
    world
        .write(caller, old_pointer, &old.win32())
        .map_err(|_| FAULT)?;
    Ok(())
}

fn basic_information(
    world: &World,
    slot: usize,
    address: u64,
) -> Result<MemoryBasicInformation, u32> {
    const USER_END: u64 = 1 << 47;
    const SHARED_DATA: u64 = 0x7ffe0000;
    const MEM_COMMIT: u32 = 0x1000;
    const MEM_RESERVE: u32 = 0x2000;
    const MEM_FREE: u32 = 0x10000;
    if address >= USER_END {
        return Err(INVALID);
    }
    let base = address & !4095;
    let runtime = world.task(slot);
    let space = runtime.space.as_ref().unwrap();
    if base == SHARED_DATA {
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
    let mut end = runtime.regions.next_base(base).unwrap_or(USER_END);
    if base < SHARED_DATA {
        end = end.min(SHARED_DATA);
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
    if frame.r8 != 0 {
        return Err(0xc0000003); // MemoryBasicInformation only
    }
    let length: u64 = world
        .read(caller, frame.rsp.checked_add(40).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    let returned: u64 = world
        .read(caller, frame.rsp.checked_add(48).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    const LENGTH: u64 = core::mem::size_of::<MemoryBasicInformation>() as u64;
    if length < LENGTH {
        return Err(0xc0000004);
    }
    let caller_space = world.task(caller).space.as_ref().unwrap();
    if !caller_space.permits(frame.r9, LENGTH, Access::Write)
        || returned != 0 && !caller_space.permits(returned, 8, Access::Write)
    {
        return Err(FAULT);
    }
    if returned != 0 && overlaps(frame.r9, LENGTH, returned, 8) {
        return Err(INVALID);
    }
    let target = target(world, caller, frame.r10, 0x400)?; // PROCESS_QUERY_INFORMATION
    let info = basic_information(world, target, frame.rdx)?;
    world.write(caller, frame.r9, &info).map_err(|_| FAULT)?;
    if returned != 0 {
        world.write(caller, returned, &LENGTH).map_err(|_| FAULT)?;
    }
    Ok(())
}

pub(crate) fn call(world: &mut World, slot: usize, frame: &Context) -> u32 {
    match match frame.rax {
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
                frame.rax,
                world.pids[slot],
                frame.r10,
                frame.rdx,
                frame.r8,
                frame.r9
            );
            status
        }
    }
}
