//! Capture the module-provider transport before process loader mutations.
use crate::process::desktop::World;
use deados_abi::ModuleRequest;
use deados_kernel::memory::Access;
use deados_pe::Symbol;
fn containing_module(world: &World, slot: usize, address: u64) -> u64 {
    let modules = &world.modules[slot];
    (0..modules.len())
        .filter_map(|index| modules.get(index))
        .find(|image| {
            address >= image.base && address - image.base < u64::from(image.file.image_bytes)
        })
        .map_or(0, |image| image.base)
}
fn perform(world: &mut World, slot: usize, address: u64) -> Result<(), u32> {
    let packet: ModuleRequest = world.read(slot, address).map_err(|_| 998u32)?;
    if (!matches!(packet.operation, 4 | 16) && packet.units > 512)
        || !world
            .task(slot)
            .space
            .as_ref()
            .unwrap()
            .permits(packet.output, 8, Access::Write)
    {
        return Err(998);
    }
    let result = match packet.operation {
        0 | 1 => {
            if packet.module != 0
                || packet.ordinal != 0
                || packet.operation == 0 && packet.flags != 0
            {
                return Err(87);
            }
            if packet.name == 0 {
                if packet.operation != 0 || packet.units != 0 {
                    return Err(87);
                }
                world.module_handle(slot, None)?
            } else {
                if packet.name & 1 != 0 {
                    return Err(87);
                }
                let text = world
                    .text(slot, packet.name, packet.units as usize)
                    .map_err(|_| 998u32)?;
                let text = &text[..packet.units as usize];
                if text.contains(&0) {
                    return Err(87);
                }
                if packet.operation == 0 {
                    world.module_handle(slot, Some(text))?
                } else {
                    world.load_library(slot, text, packet.flags).inspect_err(|error| {
                        if crate::init::trace_loader() && *error != deados_abi::LOADER_BUSY {
                            use core::fmt::Write;
                            let mut serial = crate::drivers::serial::Serial::emergency();
                            let _ = write!(serial, "deados: load pid={} flags={:#x} error={} name=",
                                world.pids[slot], packet.flags, error);
                            for &unit in text {
                                let _ = serial.write_char(if (32..127).contains(&unit) {
                                    unit as u8 as char
                                } else {
                                    '?'
                                });
                            }
                            let _ = writeln!(serial);
                        }
                    })?
                }
            }
        }
        2 => {
            if packet.flags != 0 || packet.ordinal > 65535 {
                return Err(87);
            }
            if packet.name == 0 {
                if packet.units != 0 {
                    return Err(87);
                }
                world.procedure_address(
                    slot,
                    packet.module,
                    Symbol::Ordinal(packet.ordinal as u16),
                ).inspect_err(|error| {
                    if crate::init::trace_loader() && *error != deados_abi::LOADER_BUSY {
                        use core::fmt::Write;
                        let _ = writeln!(crate::drivers::serial::Serial::emergency(),
                            "deados: procedure pid={} module={:#x} error={} name=#{}",
                            world.pids[slot], packet.module, error, packet.ordinal);
                    }
                })?
            } else {
                if packet.ordinal != 0 || packet.units == 0 {
                    return Err(87);
                }
                let mut bytes = [0u8; 512];
                world
                    .capture_user(slot, packet.name, &mut bytes[..packet.units as usize])
                    .map_err(|_| 998u32)?;
                let name =
                    core::str::from_utf8(&bytes[..packet.units as usize]).map_err(|_| 127u32)?;
                if !name.is_ascii() || name.contains('\0') {
                    return Err(127);
                }
                world.procedure_address(slot, packet.module, Symbol::Name(name)).inspect_err(|error| {
                    if crate::init::trace_loader() && *error != deados_abi::LOADER_BUSY {
                        use core::fmt::Write;
                        let _ = writeln!(crate::drivers::serial::Serial::emergency(),
                            "deados: procedure pid={} module={:#x} error={} name={name:?}",
                            world.pids[slot], packet.module, error);
                    }
                })?
            }
        }
        3 => {
            if packet.flags != 0 || packet.name != 0 || packet.units != 0 || packet.ordinal != 0 {
                return Err(87);
            }
            world.free_library(slot, packet.module, packet.output)?;
            1
        }
        4 | 5 => {
            if packet.flags != 0 {
                return Err(87);
            }
            if packet.module & 3 != 0 {
                let result = if packet.operation == 5 {
                    if packet.name != 0 || packet.units != 0 {
                        return Err(87);
                    }
                    world.resource_directory(slot, packet.module, packet.ordinal)?
                } else {
                    if packet.ordinal != 0 {
                        return Err(87);
                    }
                    world.resource_pointer(slot, packet.module, packet.name, packet.units)?
                };
                world
                    .write(slot, packet.output, &result)
                    .map_err(|_| 998u32)?;
                return Ok(());
            }
            let modules = &world.modules[slot];
            let index = modules.index(packet.module).map_err(|_| 6u32)?;
            let image = modules.get(index).ok_or(6u32)?;
            if packet.operation == 5 {
                if packet.name != 0 || packet.units != 0 || packet.ordinal > 17 {
                    return Err(87);
                }
                if packet.ordinal == 16 {
                    u64::from(image.file.image_bytes)
                } else if packet.ordinal == 17 {
                    if image.file.entry_rva == 0 {
                        0
                    } else {
                        image.base + u64::from(image.file.entry_rva)
                    }
                } else {
                    image
                        .file
                        .directory(packet.ordinal as usize)
                        .map_or(0, |directory| {
                            u64::from(directory.rva) | (u64::from(directory.bytes) << 32)
                        })
                }
            } else {
                if packet.ordinal != 0 {
                    return Err(87);
                }
                let end = packet
                    .name
                    .checked_add(u64::from(packet.units))
                    .ok_or(998u32)?;
                if end > u64::from(image.file.image_bytes) {
                    return Err(998);
                }
                let pointer = image.base.checked_add(packet.name).ok_or(998u32)?;
                if packet.units != 0
                    && !world.task(slot).space.as_ref().unwrap().permits(
                        pointer,
                        u64::from(packet.units),
                        Access::Read,
                    )
                {
                    return Err(998);
                }
                pointer
            }
        }
        6 => {
            if packet.flags > 1
                || packet.module != 0
                || packet.ordinal != 0
                || packet.units != 0
                || !world.task(slot).space.as_ref().unwrap().permits(
                    packet.name,
                    core::mem::size_of::<deados_abi::ModuleInitialization>() as u64,
                    Access::Write,
                )
            {
                return Err(87);
            }
            match world.next_module_callback(slot, packet.flags != 0)? {
                Some(call) => {
                    world.write(slot, packet.name, &call).map_err(|_| 998u32)?;
                    1
                }
                None => 0,
            }
        }
        7 => {
            if packet.flags > 1 || packet.name != 0 || packet.units != 0 || packet.ordinal != 0 {
                return Err(87);
            }
            world.acknowledge_module_callback(slot, packet.module, packet.flags != 0)?;
            1
        }
        8 => {
            if packet.flags > 1
                || packet.module != 0
                || packet.name != 0
                || packet.units != 0
                || packet.ordinal != 0
            {
                return Err(87);
            }
            world.finish_module_transaction(slot, packet.flags != 0, packet.output)?;
            1
        }
        9 | 10 => {
            if packet.flags != 0
                || packet.module != 0
                || packet.name != 0
                || packet.units != 0
                || packet.ordinal != 0
            {
                return Err(87);
            }
            if packet.operation == 9 {
                world.begin_module_shutdown(slot)?;
                1
            } else {
                world.loader_phase(slot)
            }
        }
        11 => {
            if packet.flags != 0 || packet.module != 0 || packet.units != 0 || packet.ordinal != 0 {
                return Err(87);
            }
            containing_module(world, slot, packet.name)
        }
        17 => {
            if packet.flags & !7 != 0
                || packet.flags & 3 == 3
                || packet.module != 0
                || packet.ordinal != 0
            {
                return Err(87);
            }
            if world.loader_waits(slot, world.scheduler.current().expect("module caller")) {
                return Err(deados_abi::LOADER_BUSY);
            }
            let base = if packet.flags & 4 != 0 || packet.name == 0 {
                if packet.units != 0 {
                    return Err(87);
                }
                if packet.flags & 4 == 0 {
                    world.module_handle(slot, None)?
                } else {
                    containing_module(world, slot, packet.name)
                }
            } else {
                if packet.name & 1 != 0 {
                    return Err(87);
                }
                let text = world
                    .text(slot, packet.name, packet.units as usize)
                    .map_err(|_| 998u32)?;
                let text = &text[..packet.units as usize];
                if text.contains(&0) {
                    return Err(87);
                }
                world.module_handle(slot, Some(text))?
            };
            if base == 0 {
                return Err(126);
            }
            if packet.flags & 2 == 0 {
                world
                    .prepare_user_write(slot, packet.output, 8)
                    .map_err(|_| 998u32)?;
                let catalog = &mut world.modules[slot];
                catalog.retain(base).map_err(|_| 8u32)?;
                if packet.flags & 1 != 0 {
                    catalog.pin(base).expect("retained module");
                }
            }
            base
        }
        12 => {
            if packet.flags != 0 || packet.ordinal != 0 || packet.name & 1 != 0 || packet.units == 0
            {
                return Err(87);
            }
            let base = if packet.module == 0 {
                world.module_handle(slot, None)?
            } else {
                packet.module
            };
            let mut dos = [0u16; 512];
            let length = world.module_file_name(slot, base, &mut dos)?;
            if length >= dos.len() {
                return Err(206);
            }
            let count = (packet.units as usize).min(length + 1);
            if !world.task(slot).space.as_ref().unwrap().permits(
                packet.name,
                count as u64 * 2,
                Access::Write,
            ) {
                return Err(998);
            }
            for (at, value) in dos[..count].iter().enumerate() {
                let value = if at == count - 1 { 0 } else { *value };
                world
                    .write(slot, packet.name + at as u64 * 2, &value)
                    .map_err(|_| 998u32)?;
            }
            // Return the full required character count. The public wrapper
            // applies native nSize/truncation/error behavior.
            length as u64
        }
        13 => {
            if packet.flags != 0 || packet.units != 0 || packet.module != 0 && packet.ordinal != 0 {
                return Err(87);
            }
            if let Some(tls) = world.startup_tls(slot, packet.ordinal as usize, packet.module) {
                world.write(slot, packet.name, &tls).map_err(|_| 998u32)?;
                1
            } else {
                0
            }
        }
        14 | 15 => {
            if packet.name != 0 || packet.units != 0 || packet.ordinal != 0 {
                return Err(87);
            }
            if packet.operation == 14 {
                if packet.flags > 1 || packet.module != 0 {
                    return Err(87);
                }
                u64::from(world.begin_thread_notification(slot, packet.flags != 0)?)
            } else {
                if packet.flags != 0 {
                    return Err(87);
                }
                world.disable_thread_calls(slot, packet.module)?;
                1
            }
        }
        16 => {
            if packet.flags != 0 || packet.module != 0 || packet.ordinal != 0 {
                return Err(87);
            }
            world.set_dll_directory(slot, packet.name, packet.units)?;
            1
        }
        18 => {
            if packet.flags == 0 || packet.flags & !0x1e00 != 0 || packet.module != 0 ||
                packet.name != 0 || packet.units != 0 || packet.ordinal != 0 {
                return Err(87);
            }
            world.task_mut(slot).dll_search = if packet.flags & 0x1000 != 0 {
                0xe00
            } else {
                packet.flags
            };
            1
        }
        _ => return Err(87),
    };
    world
        .write(slot, packet.output, &result)
        .map_err(|_| 998u32)?;
    Ok(())
}
pub(crate) fn call(world: &mut World, slot: usize, address: u64) -> u32 {
    match perform(world, slot, address) {
        Ok(()) => 0,
        Err(error) => error,
    }
}
