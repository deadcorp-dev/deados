//! Capture native VM operands; memory owns reservations and committed frames.
use crate::{
    arch::{physical::Physical, user::Context},
    process::desktop::World,
};
use core::fmt::Write;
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
        _ => 0xc000009a,
    }
}
fn protect(value: u64) -> Result<Protection, u32> {
    match value {
        2 => Ok(Protection::Read),
        4 => Ok(Protection::ReadWrite),
        0x20 => Ok(Protection::ExecuteRead),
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
            .choose(requested, bytes)
            .map_err(region_error)?;
        (region.base, region.bytes, Some(region))
    } else {
        let (base, count) = page_range(requested, bytes)?;
        if !world
            .task(slot)
            .regions
            .containing(base, count)
            .is_some_and(|r| r.private)
        {
            return Err(CONFLICT);
        }
        (base, count, None)
    };
    if flags & 0x1000 != 0 {
        world
            .edit_space(slot, |edit| {
                edit.zeroed(base, count, protection, &mut Physical)
            })
            .map_err(space_error)?;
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
        .filter(|r| r.private)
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
pub(crate) fn call(world: &mut World, slot: usize, frame: &Context) -> u32 {
    match if frame.rax == 0x18 {
        allocate(world, slot, frame)
    } else {
        free(world, slot, frame)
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
