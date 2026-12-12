//! Captured x64 NT registry ABI. Hives own bytes, objects own key identity,
//! process handle books retain actual access grants, and architecture copies
//! only through checked mappings. No user pointer survives a call.
use crate::{
    arch::{physical, user::Context},
    drivers::serial::Serial,
    process::desktop::World,
};
use core::fmt::Write;
use deados_kernel::{
    memory::Access,
    objects::{self, Handle, HandleFlags},
    registry::{
        Key,
        profile::Opened,
        query::{Class, Information},
    },
};
mod win32;
pub(super) use win32::win32;
const FAULT: u32 = 0xc0000005;
const INVALID: u32 = 0xc000000d;
const HANDLE: u32 = 0xc0000008;
const ALIGN: u32 = 0x80000002;
fn object_error(error: objects::Error) -> u32 {
    match error {
        objects::Error::Capacity | objects::Error::CounterExhausted => 0xc000009a,
        objects::Error::AccessDenied | objects::Error::Security(_) => 0xc0000022,
        objects::Error::ForeignOwner => 0xc0000024,
        _ => HANDLE,
    }
}
fn key(world: &World, slot: usize, raw: u64, access: u32) -> Result<Key<'static>, u32> {
    match opened(world, slot, raw, access)? {
        Opened::Machine(key) => Ok(key),
        Opened::User(_) => Err(0xc00000bb),
    }
}
fn opened(world: &World, slot: usize, raw: u64, access: u32) -> Result<Opened<'static>, u32> {
    if raw > u32::MAX as u64 {
        return Err(HANDLE);
    }
    let process = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    let reference = process
        .handles()
        .reference(Handle::from_raw(raw as u32), access)
        .map_err(object_error)?;
    world
        .registry_objects
        .inspect(reference)
        .copied()
        .map_err(object_error)
}
fn publish(
    world: &mut World,
    slot: usize,
    opened: Opened<'static>,
    access: u32,
    inherit: bool,
) -> Result<Handle, u32> {
    let reference = world
        .registry_objects
        .create(opened)
        .map_err(|(e, _)| object_error(e))?;
    let process_ref = world.process_refs[slot].as_ref().unwrap();
    let token = world
        .processes
        .inspect(process_ref)
        .unwrap()
        .token()
        .clone();
    let mut book = core::mem::take(
        world
            .processes
            .inspect_mut(process_ref)
            .unwrap()
            .handles_mut(),
    );
    let result = book.open(
        &mut world.registry_objects,
        &reference,
        &token,
        access,
        HandleFlags {
            inherit,
            protect_close: false,
        },
    );
    *world
        .processes
        .inspect_mut(process_ref)
        .unwrap()
        .handles_mut() = book;
    let _ = world
        .registry_objects
        .release(reference)
        .expect("original key owner");
    let handle = result.map_err(object_error)?;
    Ok(handle)
}
fn unicode(
    world: &World,
    slot: usize,
    address: u64,
    odd_status: u32,
) -> Result<([u16; 512], usize), u32> {
    let descriptor: [u8; 16] = world.read(slot, address).map_err(|_| FAULT)?;
    let count = u16::from_le_bytes([descriptor[0], descriptor[1]]) as usize;
    let buffer = u64::from_le_bytes(descriptor[8..].try_into().unwrap());
    if count & 1 != 0 {
        return Err(odd_status);
    }
    if count != 0 && buffer & 1 != 0 {
        return Err(ALIGN);
    }
    if count > 1024 {
        return Err(0xc0000106);
    }
    Ok((
        world.text(slot, buffer, count / 2).map_err(|_| FAULT)?,
        count / 2,
    ))
}
fn open(world: &mut World, slot: usize, frame: &Context) -> Result<(), u32> {
    world.write(slot, frame.r10, &0u64).map_err(|_| FAULT)?;
    if frame.rax == 0x12b && frame.r9 as u32 != 0 {
        return Err(0xc00000bb);
    }
    if frame.r8 & 7 != 0 {
        return Err(ALIGN);
    }
    let oa: [u8; 48] = world.read(slot, frame.r8).map_err(|_| FAULT)?;
    let dword = |at| u32::from_le_bytes(oa[at..at + 4].try_into().unwrap());
    let qword = |at| u64::from_le_bytes(oa[at..at + 8].try_into().unwrap());
    if dword(0) != 48 {
        return Err(INVALID);
    }
    let flags = dword(24);
    if flags & !0x1ff2 != 0 || flags & 0x200 != 0 {
        return Err(INVALID);
    }
    if flags & !0x1742 != 0 || qword(32) != 0 || qword(40) != 0 || flags & 0x1100 != 0 {
        return Err(0xc00000bb);
    }
    let (path, count) = unicode(world, slot, qword(16), 0xc0000033)?;
    let root = if qword(8) == 0 {
        None
    } else {
        Some(key(world, slot, qword(8), 0)?)
    };
    let opened = world
        .registry
        .open(root, &path[..count], flags & 0x40 != 0)
        .map_err(|e| e.status())?;
    let handle = publish(
        world,
        slot,
        Opened::Machine(opened),
        frame.rdx as u32,
        flags & 2 != 0,
    )?;
    world
        .write(slot, frame.r10, &u64::from(handle.raw()))
        .map_err(|_| FAULT)?;
    let _ = writeln!(
        Serial::emergency(),
        "deados: registry key opened pid={} handle={} cell={:#x}",
        world.pids[slot],
        handle.raw(),
        opened.view().cell()
    );
    Ok(())
}
fn query_value(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let class = Class::from_raw(frame.r8 as u32).ok_or(INVALID)?;
    let key = key(world, slot, frame.r10, 1)?;
    let length = world
        .read::<u64>(slot, frame.rsp.checked_add(40).ok_or(FAULT)?)
        .map_err(|_| FAULT)? as u32 as usize;
    let returned = world
        .read::<u64>(slot, frame.rsp.checked_add(48).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    // The selected Windows 26100 ABI admits four-byte alignment even for the
    // two Align64 classes; retain the observed contract rather than tightening it.
    if length != 0 && frame.r9 & 3 != 0 {
        return Err(ALIGN);
    }
    let descriptor: [u8; 16] = world.read(slot, frame.rdx).map_err(|_| FAULT)?;
    let count = u16::from_le_bytes([descriptor[0], descriptor[1]]) as usize;
    let buffer = u64::from_le_bytes(descriptor[8..].try_into().unwrap());
    if count != 0 && buffer & 1 != 0 {
        return Err(ALIGN);
    }
    if !world
        .task(slot)
        .space
        .as_ref()
        .unwrap()
        .permits(returned, 4, Access::Write)
    {
        return Err(FAULT);
    }
    if count & 1 != 0 {
        return Err(INVALID);
    }
    if count > 1024 {
        return Err(0xc0000106);
    }
    let name = world.text(slot, buffer, count / 2).map_err(|_| FAULT)?;
    let count = name[..count / 2]
        .iter()
        .rposition(|u| *u != 0)
        .map_or(0, |i| i + 1);
    let information = Information::new(
        key.value(&name[..count], true).map_err(|e| e.status())?,
        class,
    )
    .map_err(|e| e.status())?;
    world
        .write(slot, returned, &information.needed())
        .map_err(|_| FAULT)?;
    let written = information.write_length(length);
    world
        .prepare_user_write(slot, frame.r9, written as u64)
        .map_err(|_| FAULT)?;
    let mut output = [0; 256];
    let mut at = 0;
    while at < written {
        let count = information
            .copy_window(length, at, &mut output)
            .map_err(|_| 0xc000014cu32)?;
        physical::write_user(
            world.task(slot).space.as_ref().unwrap(),
            frame.r9 + at as u64,
            &output[..count],
        )
        .map_err(|_| FAULT)?;
        at += count;
    }
    let status = information.status(length);
    let _ = writeln!(
        Serial::emergency(),
        "deados: registry value query pid={} class={} bytes={} status={status:#x}",
        world.pids[slot],
        frame.r8,
        information.needed()
    );
    Ok(status)
}
fn query_key(world: &mut World, slot: usize, frame: &Context) -> Result<u32, u32> {
    let class = frame.rdx as u32;
    if class > 8 {
        return Err(INVALID);
    }
    if !matches!(class, 0 | 3 | 7) {
        return Err(0xc00000bb);
    }
    let length = frame.r9 as u32 as usize;
    if length != 0
        && (frame.r8 & 3 != 0
            || !world.task(slot).space.as_ref().unwrap().permits(
                frame.r8,
                length as u64,
                Access::Write,
            ))
    {
        return Err(if frame.r8 & 3 != 0 { ALIGN } else { FAULT });
    }
    let returned = world
        .read::<u64>(slot, frame.rsp.checked_add(40).ok_or(FAULT)?)
        .map_err(|_| FAULT)?;
    if !world
        .task(slot)
        .space
        .as_ref()
        .unwrap()
        .permits(returned, 4, Access::Write)
    {
        return Err(FAULT);
    }
    let key = key(world, slot, frame.r10, if class == 0 { 1 } else { 0 })?;
    let process = world
        .processes
        .inspect(world.process_refs[slot].as_ref().unwrap())
        .unwrap();
    if process
        .handles()
        .granted_access(Handle::from_raw(frame.r10 as u32))
        .map_err(object_error)?
        == 0
    {
        return Err(0xc0000022);
    }
    let mut output = [0u8; 1040];
    let mut name = [0u16; 512];
    let (header, units) = match class {
        0 => {
            output[..8].copy_from_slice(&key.view().last_write_time().to_le_bytes());
            (
                16,
                key.view()
                    .name()
                    .copy_to(&mut name)
                    .map_err(|_| 0xc000009au32)?,
            )
        }
        3 => (
            4,
            world
                .registry
                .full_name(key, &mut name)
                .map_err(|e| e.status())?,
        ),
        7 => (4, 0),
        _ => unreachable!(),
    };
    if class != 7 {
        let at = if class == 0 { 12 } else { 0 };
        output[at..at + 4].copy_from_slice(&((units * 2) as u32).to_le_bytes());
        for (pair, unit) in output[header..].chunks_exact_mut(2).zip(&name[..units]) {
            pair.copy_from_slice(&unit.to_le_bytes());
        }
    }
    let needed = header + units * 2;
    world
        .write(slot, returned, &(needed as u32))
        .map_err(|_| FAULT)?;
    if length < header {
        return Ok(0xc0000023);
    }
    let count = length.min(needed);
    world
        .copy_to_user(slot, frame.r8, &output[..count])
        .map_err(|_| FAULT)?;
    Ok(if length < needed { 0x80000005 } else { 0 })
}
pub(crate) fn call(world: &mut World, slot: usize, frame: &Context) -> u32 {
    let result = match frame.rax {
        0x0f => {
            if frame.r10 > u32::MAX as u64 {
                Err(HANDLE)
            } else {
                world
                    .close(slot, Handle::from_raw(frame.r10 as u32), false)
                    .map(|_| 0)
            }
        }
        0x12 | 0x12b => open(world, slot, frame).map(|_| 0),
        0x17 => query_value(world, slot, frame),
        0x16 => query_key(world, slot, frame),
        _ => Err(INVALID),
    };
    result.unwrap_or_else(|status| status)
}
