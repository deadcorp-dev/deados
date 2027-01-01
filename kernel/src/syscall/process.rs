//! Capture complete startup operands before publishing a new process or handle.
use crate::process::desktop::World;
use deados_kernel::{
    io::{Kind, Node},
    memory::{Access, UserLayout},
    process::startup,
};
use deados_parameters::{PointerWidth, command, environment::View};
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
    world.capture_user(slot, address, bytes).map_err(|_| 998)
}

fn read_word(
    world: &World,
    slot: usize,
    base: u64,
    offset: u64,
    width: PointerWidth,
) -> Result<u64, u32> {
    let address = base.checked_add(offset).ok_or(998u32)?;
    match width {
        PointerWidth::Bits32 => world.read::<u32>(slot, address).map(u64::from),
        PointerWidth::Bits64 => world.read::<u64>(slot, address),
    }
    .map_err(|_| 998)
}
/// Translate native lookup failures to the Win32 process/module boundary.
pub(crate) fn lookup_status(status: u32) -> u32 {
    match status {
        0xc0000034 | 0xc000000f => 2,
        0xc0000008 => 6,
        0xc000000d => 87,
        0xc0000056 => 303,
        0xc000003a => 3,
        0xc0000033 => 123,
        0xc0000106 => 206,
        0xc0000103 => 267,
        0xc000014f => 1005,
        0xc000009a | 0xc0000017 => 8,
        0xc000007f => 112,
        0xc0000022 | 0xc0000121 => 5,
        0xc0000043 => 32,
        0xc00000bb => 50,
        0xc0000185 => 1117,
        _ => 317,
    }
}
struct ResolvedFile {
    node: Node<'static>,
    path: [u16; 512],
    len: usize,
}
fn resolve(world: &mut World, path: &[u16]) -> Result<ResolvedFile, u32> {
    let mut native = [0; 512];
    let length = super::file::dos_native(world, path, &mut native).map_err(lookup_status)?;
    // A root's trailing slash is not part of its namespace node name.
    let length = length - usize::from(native[length - 1] == 92);
    let mut canonical = [0; 512];
    let (node, mut len) =
        super::file::lookup_native(world, &native[..length], true, &mut canonical)
            .map_err(lookup_status)?;
    if len == 0 {
        let path = world.files.name(node).map_err(|_| 3u32)?;
        if path.len() > canonical.len() {
            return Err(206);
        }
        canonical[..path.len()].copy_from_slice(path);
        len = path.len();
    }
    Ok(ResolvedFile {
        node,
        path: canonical,
        len,
    })
}
pub(crate) fn lookup(world: &mut World, path: &[u16]) -> Result<Node<'static>, u32> {
    resolve(world, path).map(|resolved| resolved.node)
}
use deados_filename::path::absolute;

fn executable(
    world: &mut World,
    name: &[u16],
    cwd: &[u16],
    environment: View<'_>,
) -> Result<ResolvedFile, u32> {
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
        return resolve(world, &path[..length]);
    }
    if let Ok(node) = resolve(world, &path[..length]) {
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
        if let Ok(node) = resolve(world, &path[..length]) {
            return Ok(node);
        }
    }
    Err(2)
}
fn perform(world: &mut World, slot: usize, address: u64, extra: u64) -> Result<(), u32> {
    let mut options: deados_abi::SpawnOptions = if extra == 0 {
        Default::default()
    } else {
        world.read(slot, extra).map_err(|_| 998u32)?
    };
    if options.desktop_units>255 || (options.desktop==0)!=(options.desktop_units==0){return Err(87)}
    if options.suspended>1 || !options.valid_window() || options.handle_count as usize > options.handles.len() {
        return Err(87);
    }
    let packet: deados_abi::Spawn = world.read(slot, address).map_err(|_| 998u32)?;
    if packet.flags & !(0x400 | deados_abi::PRIORITY_CLASS_MASK) != 0
        || packet.inherit_all > 1
        || packet.child_policy > 1
        || packet.reserved3 != 0
    {
        return Err(87);
    }
    if packet.inherit_all != 0 {
        // Preserve the indices of requested standard streams. The common
        // transfer path verifies their grants and inherit flags and rolls
        // back all child handles on the first failure.
        let parent = world.processes.inspect(world.process_refs[slot].as_ref().unwrap()).unwrap();
        for handle in parent.handles().inheritable() {
            let count = options.handle_count as usize;
            if !options.handles[..count].contains(&handle.raw()) {
                *options.handles.get_mut(count).ok_or(8u32)? = handle.raw();
                options.handle_count += 1;
            }
        }
    }
    let task = world.task(slot);
    let (width, parameters_offset, output_size) = if task.layout == UserLayout::Compat32 {
        (
            PointerWidth::Bits32,
            startup::PEB32_PARAMETERS,
            size_of::<deados_abi::Spawned32>(),
        )
    } else {
        (
            PointerWidth::Bits64,
            startup::PEB64_PARAMETERS,
            size_of::<deados_abi::Spawned>(),
        )
    };
    if !task
        .space
        .as_ref()
        .unwrap()
        .permits(packet.output, output_size as u64, Access::Write)
    {
        return Err(998);
    }
    let mut desktop=[0;255];
    if options.desktop_units!=0{capture(world,slot,options.desktop,options.desktop_units as usize,&mut desktop)?}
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
    let parameters = read_word(world, slot, world.task(slot).peb, parameters_offset, width)?;
    let mut inherited_directory = [0; 260];
    let descriptor = parameters
        .checked_add(width.current_directory_offset() as u64)
        .ok_or(998u32)?;
    let dir_bytes = world
        .read::<u16>(slot, descriptor)
        .map_err(|_| 998u32)?;
    if dir_bytes % 2 != 0 {
        return Err(87);
    }
    let dir_pointer = read_word(world, slot, descriptor, width.buffer_offset() as u64, width)?;
    let mut dir_count = usize::from(dir_bytes / 2);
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
        let (pointer_offset, size_offset) = width.environment_fields();
        environment_pointer = read_word(world, slot, parameters, pointer_offset as u64, width)?;
        let bytes = read_word(world, slot, parameters, size_offset as u64, width)?;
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
    let resolved = executable(world, name, &directory[..dir_count], environment)?;
    if resolved.node.kind() != Kind::File {
        return Err(5);
    }
    let native_path = &resolved.path[..resolved.len];
    let mut image = [0; 512];
    let count = deados_kernel::io::paths::native_to_dos(native_path, &mut image)?;
    let input = deados_parameters::Input {
        directory: &directory[..dir_count],
        dll_path: &[],
        image_path: &image[..count],
        command_line: &line[..line_len],
        window_title: &[],
        desktop: &desktop[..options.desktop_units as usize],
        shell: &[],
        environment: environment.units(),
    };
    let class = deados_kernel::process::PriorityClass::from_flags(packet.flags);
    let information = world.spawn_image(
        resolved.node,
        native_path,
        input,
        Some(slot),
        class,
        &options,
        packet.child_policy != 0,
    )?;
    match width {
        PointerWidth::Bits32 => world.write(
            slot,
            packet.output,
            &deados_abi::Spawned32 {
                process: information.process as u32,
                thread: information.thread as u32,
                pid: information.pid,
                tid: information.tid,
            },
        ),
        PointerWidth::Bits64 => world.write(slot, packet.output, &information),
    }
    .map_err(|_| 998u32)?;
    Ok(())
}
pub(crate) fn spawn(world: &mut World, slot: usize, address: u64, extra: u64) -> u64 {
    let result = perform(world, slot, address, extra);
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
pub(crate) fn query(world: &mut World, slot: usize, frame: &crate::arch::user::Context) -> u32 {
    (|| -> Result<u32, u32> {
        // ProcessHandleTable
        if frame.arg(1) as u32 == 58 {
            let returned: u64 = world.arg(slot, frame, 4).map_err(|_| 0xc0000005u32)?;
            let length = frame.arg(3) as u32 as usize;
            let bytes = world.query_handle_table(slot, frame.arg(0), frame.arg(2), length)?;
            if returned != 0 {
                world
                    .write(slot, returned, &bytes)
                    .map_err(|_| 0xc0000005u32)?;
            }
            return Ok(0);
        }
        if frame.arg(1) as u32 != 0 {
            return Err(0xc00000bb);
        }
        if frame.arg(3) as u32 != 48 {
            return Err(0xc0000004);
        }
        if frame.arg(2) & 7 != 0 {
            return Err(0x80000002);
        }
        let returned: u64 = world.arg(slot, frame, 4).map_err(|_| 0xc0000005u32)?;
        let space = world.task(slot).space.as_ref().unwrap();
        if !space.permits(frame.arg(2), 48, Access::Write)
            || returned != 0 && (!space.permits(returned, 4, Access::Write) || returned & 3 != 0)
        {
            return Err(0xc0000005);
        }
        if returned != 0
            && world
                .user_aliases(slot, returned, 4, frame.arg(2), 48)
                .map_err(|_| 0xc0000005u32)?
        {
            return Err(0xc00000bb);
        }
        let (status, pid, parent) = world.process_status(slot, frame.arg(0))?;
        let mut output = [0u8; 48];
        output[..4].copy_from_slice(&status.to_le_bytes());
        output[8..16].copy_from_slice(&startup::BASE.to_le_bytes());
        output[16..24].copy_from_slice(&1u64.to_le_bytes());
        output[24..28].copy_from_slice(&8i32.to_le_bytes());
        output[32..40].copy_from_slice(&u64::from(pid).to_le_bytes());
        output[40..48].copy_from_slice(&u64::from(parent).to_le_bytes());
        world
            .write(slot, frame.arg(2), &output)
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
        let flags = if frame.arg(1) as u8 != 0 { deados_abi::WAIT_ALERTABLE } else { 0 };
        let now = world.clock.milliseconds();
        let deadline = if frame.arg(2) == 0 {
            None
        } else {
            let ticks: i64 = world.read(slot, frame.arg(2)).map_err(|_| 0xc0000005u32)?;
            if ticks > 0 {
                return Err(0xc00000bb);
            }
            Some(
                now.checked_add(ticks.unsigned_abs().div_ceil(10000))
                    .ok_or(0xc000000du32)?,
            )
        };
        Ok(world.wait_handles(slot, &[frame.arg(0)], flags, deadline))
    })();
    match result {
        Ok(status) => status,
        Err(status) => Some(status),
    }
}
