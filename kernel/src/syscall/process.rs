//! Capture complete startup operands before publishing a new process or handle.
use crate::{arch::physical, process::desktop::World};
use deados_kernel::{
    io::{Kind, Node},
    memory::Access,
    process::startup,
};
use deados_parameters::{command, environment::View};
fn capture(
    world: &World,
    slot: usize,
    address: u64,
    count: usize,
    output: &mut [u16],
) -> Result<(), u32> {
    if count > output.len() {
        return Err(206);
    }
    if count != 0 && address & 1 != 0 {
        return Err(998);
    }
    let bytes =
        unsafe { core::slice::from_raw_parts_mut(output.as_mut_ptr().cast::<u8>(), count * 2) };
    physical::read_user(world.task(slot).space.as_ref().unwrap(), address, bytes).map_err(|_| 998)
}
pub(crate) fn lookup(world: &World, path: &[u16]) -> Result<Node<'static>, u32> {
    if path.len() < 3 || !matches!(path[0], 67 | 99) || path[1] != 58 || path[2] != 92 {
        return Err(3);
    }
    let path = if path.last() == Some(&92) {
        &path[..path.len() - 1]
    } else {
        path
    };
    const PREFIX: [u16; 18] = deados_abi::ascii_wide("\\Device\\BootVolume");
    let mut native = [0; 1024];
    let length = PREFIX.len() + path.len() - 2;
    if length > native.len() {
        return Err(206);
    }
    native[..PREFIX.len()].copy_from_slice(&PREFIX);
    native[PREFIX.len()..length].copy_from_slice(&path[2..]);
    world
        .files
        .lookup(None, &native[..length], true)
        .map_err(|e| match e {
            deados_kernel::io::Error::MissingName => 2,
            deados_kernel::io::Error::Name => 123,
            _ => 3,
        })
}
use deados_filename::path::absolute;

fn executable(
    world: &World,
    name: &[u16],
    cwd: &[u16],
    environment: View<'_>,
) -> Result<Node<'static>, u32> {
    let mut filename = [0; 512];
    if name.is_empty() || name.len() + 4 > filename.len() {
        return Err(206);
    }
    filename[..name.len()].copy_from_slice(name);
    let leaf = name.rsplit(|u| matches!(*u, 92 | 47)).next().unwrap();
    let mut count = name.len();
    if !leaf.contains(&46) {
        filename[count..count + 4].copy_from_slice(&[46, 101, 120, 101]);
        count += 4;
    }
    let name = &filename[..count];
    let mut path = [0; 512];
    let length = absolute(name, cwd, &mut path)?;
    if name.contains(&92) || name.contains(&47) || name.contains(&58) {
        return lookup(world, &path[..length]);
    }
    if let Ok(node) = lookup(world, &path[..length]) {
        return Ok(node);
    }
    let search = environment.get(&[80, 65, 84, 72]).unwrap_or(&[]);
    for directory in search.split(|u| *u == 59).filter(|s| !s.is_empty()) {
        let directory = if directory.len() >= 2
            && directory.first() == Some(&34)
            && directory.last() == Some(&34)
        {
            &directory[1..directory.len() - 1]
        } else {
            directory
        };
        let mut full = [0; 1024];
        if directory.len() + name.len() + 1 > full.len() {
            continue;
        }
        full[..directory.len()].copy_from_slice(directory);
        full[directory.len()] = 92;
        full[directory.len() + 1..directory.len() + 1 + name.len()].copy_from_slice(name);
        let length = absolute(&full[..directory.len() + 1 + name.len()], cwd, &mut path)?;
        if let Ok(node) = lookup(world, &path[..length]) {
            return Ok(node);
        }
    }
    Err(2)
}
fn perform(world: &mut World, slot: usize, address: u64) -> Result<(), u32> {
    let packet: deados_abi::Spawn = world.read(slot, address).map_err(|_| 998u32)?;
    if packet.flags & !0x400 != 0
        || packet.reserved != 0
        || packet.reserved2 != 0
        || packet.reserved3 != 0
    {
        return Err(87);
    }
    if !world
        .task(slot)
        .space
        .as_ref()
        .unwrap()
        .permits(packet.output, 24, Access::Write)
    {
        return Err(998);
    }
    let mut application = [0; 512];
    let mut line = [0; 32767];
    let mut directory = [0; 260];
    let mut environment = [0; 4096];
    capture(
        world,
        slot,
        packet.application,
        packet.application_units as usize,
        &mut application,
    )?;
    capture(
        world,
        slot,
        packet.command,
        packet.command_units as usize,
        &mut line,
    )?;
    let app = &application[..packet.application_units as usize];
    let mut line_len = packet.command_units as usize;
    if app.contains(&0) || line[..line_len].contains(&0) {
        return Err(87);
    }
    if line_len == 0 {
        if app.is_empty() {
            return Err(87);
        }
        line[0] = 34;
        line[1..1 + app.len()].copy_from_slice(app);
        line[1 + app.len()] = 34;
        line_len = app.len() + 2;
    }
    let parameters: u64 = world.read(slot, startup::BASE + 0x20).map_err(|_| 998u32)?;
    let mut inherited_directory = [0; 260];
    let descriptor: [u8; 16] = world
        .read(slot, parameters.checked_add(0x38).ok_or(998u32)?)
        .map_err(|_| 998u32)?;
    let dir_bytes = u16::from_le_bytes([descriptor[0], descriptor[1]]) as usize;
    if dir_bytes % 2 != 0 {
        return Err(87);
    }
    let dir_pointer = u64::from_le_bytes(descriptor[8..].try_into().unwrap());
    let mut dir_count = dir_bytes / 2;
    capture(
        world,
        slot,
        dir_pointer,
        dir_count,
        &mut inherited_directory,
    )?;
    if packet.directory != 0 {
        let mut requested = [0; 260];
        capture(
            world,
            slot,
            packet.directory,
            packet.directory_units as usize,
            &mut requested,
        )?;
        dir_count = absolute(
            &requested[..packet.directory_units as usize],
            &inherited_directory[..dir_count],
            &mut application,
        )?;
        if dir_count + 1 > directory.len() {
            return Err(206);
        }
        directory[..dir_count].copy_from_slice(&application[..dir_count]);
    } else {
        directory[..dir_count].copy_from_slice(&inherited_directory[..dir_count]);
    }
    if lookup(world, &directory[..dir_count])?.kind() != Kind::Directory {
        return Err(267);
    }
    if directory[..dir_count].last() != Some(&92) {
        if dir_count == 259 {
            return Err(206);
        }
        directory[dir_count] = 92;
        dir_count += 1;
    }
    let environment_pointer;
    let environment_count;
    if packet.environment != 0 {
        if packet.flags & 0x400 == 0 {
            return Err(50);
        }
        environment_pointer = packet.environment;
        environment_count = packet.environment_units as usize;
    } else {
        environment_pointer = world
            .read::<u64>(slot, parameters.checked_add(0x80).ok_or(998u32)?)
            .map_err(|_| 998u32)?;
        let bytes: u64 = world
            .read(slot, parameters.checked_add(0x3f0).ok_or(998u32)?)
            .map_err(|_| 998u32)?;
        if bytes % 2 != 0 || bytes > 8192 {
            return Err(10);
        }
        environment_count = bytes as usize / 2;
    }
    capture(
        world,
        slot,
        environment_pointer,
        environment_count,
        &mut environment,
    )?;
    let environment = View::parse(&environment[..environment_count]).map_err(|_| 10u32)?;
    let mut parsed = [0; 512];
    let (parsed_len, _) = command::argument(&line[..line_len], &mut parsed).map_err(|_| 206u32)?;
    // The application capture must survive canonicalizing a supplied directory.
    capture(
        world,
        slot,
        packet.application,
        packet.application_units as usize,
        &mut application,
    )?;
    let name = if packet.application_units == 0 {
        &parsed[..parsed_len]
    } else {
        &application[..packet.application_units as usize]
    };
    let node = executable(world, name, &directory[..dir_count], environment)?;
    let bytes = world.files.data(node).map_err(|_| 193u32)?;
    deados_pe::File::parse(bytes).map_err(|_| 193u32)?;
    let mut image = [0; 512];
    let relative = world.files.relative_name(node).map_err(|_| 3u32)?;
    if relative.len() + 2 > image.len() {
        return Err(206);
    }
    image[..2].copy_from_slice(&[67, 58]);
    image[2..2 + relative.len()].copy_from_slice(relative);
    let input = deados_parameters::Input {
        directory: &directory[..dir_count],
        dll_path: &[],
        image_path: &image[..relative.len() + 2],
        command_line: &line[..line_len],
        window_title: &[],
        desktop: &[],
        shell: &[],
        environment: environment.units(),
    };
    let information = world.spawn_image(node, input, Some(slot))?;
    world
        .write(slot, packet.output, &information)
        .map_err(|_| 998u32)?;
    Ok(())
}
pub(crate) fn spawn(world: &mut World, slot: usize, address: u64) -> u64 {
    let result = perform(world, slot, address);
    if let Err(error) = result {
        use core::fmt::Write;
        let _ = writeln!(
            crate::drivers::serial::Serial::emergency(),
            "deados: create process refused pid={} error={error}",
            world.pids[slot]
        );
    }
    match result {
        Ok(()) => 0,
        Err(error) => u64::from(error),
    }
}
pub(crate) fn query(world: &World, slot: usize, frame: &crate::arch::user::Context) -> u32 {
    (|| -> Result<u32, u32> {
        if frame.rdx as u32 != 0 {
            return Err(0xc00000bb);
        }
        if frame.r9 as u32 != 48 {
            return Err(0xc0000004);
        }
        if frame.r8 & 7 != 0 {
            return Err(0x80000002);
        }
        let returned: u64 = world
            .read(slot, frame.rsp.checked_add(40).ok_or(0xc0000005u32)?)
            .map_err(|_| 0xc0000005u32)?;
        let space = world.task(slot).space.as_ref().unwrap();
        if !space.permits(frame.r8, 48, Access::Write)
            || returned != 0 && (!space.permits(returned, 4, Access::Write) || returned & 3 != 0)
        {
            return Err(0xc0000005);
        }
        if returned != 0
            && physical::user_aliases(space, returned, 4, frame.r8, 48)
                .map_err(|_| 0xc0000005u32)?
        {
            return Err(0xc00000bb);
        }
        let (status, pid, parent) = world.process_status(slot, frame.r10)?;
        let mut output = [0u8; 48];
        output[..4].copy_from_slice(&status.to_le_bytes());
        output[8..16].copy_from_slice(&startup::BASE.to_le_bytes());
        output[16..24].copy_from_slice(&1u64.to_le_bytes());
        output[24..28].copy_from_slice(&8i32.to_le_bytes());
        output[32..40].copy_from_slice(&u64::from(pid).to_le_bytes());
        output[40..48].copy_from_slice(&u64::from(parent).to_le_bytes());
        world
            .write(slot, frame.r8, &output)
            .map_err(|_| 0xc0000005u32)?;
        if returned != 0 {
            world
                .write(slot, returned, &48u32)
                .map_err(|_| 0xc0000005u32)?;
        }
        Ok(0)
    })()
    .unwrap_or_else(|status| status)
}
pub(crate) fn wait(
    world: &mut World,
    slot: usize,
    frame: &crate::arch::user::Context,
) -> Option<u32> {
    let result = (|| -> Result<Option<u32>, u32> {
        if frame.rdx as u8 != 0 {
            return Err(0xc00000bb);
        }
        let now = world.clock.milliseconds();
        let deadline = if frame.r8 == 0 {
            None
        } else {
            let ticks: i64 = world.read(slot, frame.r8).map_err(|_| 0xc0000005u32)?;
            if ticks > 0 {
                return Err(0xc00000bb);
            }
            Some(
                now.checked_add(ticks.unsigned_abs().div_ceil(10000))
                    .ok_or(0xc000000du32)?,
            )
        };
        if world.wait_signaled(slot, frame.r10)? {
            return Ok(Some(0));
        }
        if deadline.is_some_and(|deadline| now >= deadline) {
            return Ok(Some(0x102));
        }
        world.scheduler.current_context_mut().unwrap().pending =
            Some(crate::process::desktop::Pending::Wait {
                handle: frame.r10,
                deadline,
            });
        let tid = world.scheduler.current().unwrap();
        world
            .scheduler
            .wait_current(u64::from(tid.raw()))
            .map_err(|_| 0xc000000du32)?;
        Ok(None)
    })();
    match result {
        Ok(status) => status,
        Err(status) => Some(status),
    }
}
