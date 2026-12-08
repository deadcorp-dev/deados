//! Validate resumable user frames and route native service numbers to owners.
use crate::{
    arch::{physical, user::Context},
    drivers::serial::Serial,
    process::desktop::World,
};
use core::fmt::Write;
use deados_abi as abi;
use deados_kernel::memory::{Access, RootRetirement};
pub(crate) unsafe fn dispatch(world: &mut World, mut frame: Context) -> *const Context {
    world.account_cpu(1);
    let slot = world.scheduler.current_context_mut().unwrap().slot;
    let space = world.task(slot).space.as_ref().unwrap();
    assert_eq!(physical::current_root(), space.root());
    assert!(
        space.permits(frame.rip, 1, Access::Execute) && space.permits(frame.rsp, 40, Access::Write)
    );
    // Kernel physical aliases must use the unchanged boot root. The user root
    // now intentionally overlays one low identity page with read-only OS data.
    physical::Physical
        .retire(space.root())
        .expect("native kernel root");
    world.update_shared_data();
    assert_eq!(
        frame.flags & ((3 << 12) | (1 << 14) | (1 << 17)),
        0,
        "user privilege flags"
    );
    frame.flags = (frame.flags & 0x0000_0000_0024_0cd5) | 0x202;
    world.scheduler.current_context_mut().unwrap().registers = frame;
    match frame.rax {
        abi::NETWORK_INFO_SERVICE => {
            let result = match world.devices.network.as_ref() {
                Some(network) => {
                    let info = network.info(
                        world.clock.milliseconds(),
                        world.clock.file_time().unwrap_or(0) as u64,
                    );
                    if world.write(slot, frame.r10, &info).is_ok() {
                        1
                    } else {
                        u64::MAX
                    }
                }
                None => 0,
            };
            world.scheduler.current_context_mut().unwrap().registers.rax = result;
        }
        abi::DEVICE_QUERY_SERVICE => {
            let result = match usize::try_from(frame.r10)
                .ok()
                .and_then(|index| world.devices.query(index))
            {
                Some(node) if world.write(slot, frame.rdx, &node).is_ok() => 1,
                Some(_) => u64::MAX,
                None => 0,
            };
            world.scheduler.current_context_mut().unwrap().registers.rax = result;
        }
        abi::VOLUME_QUERY_SERVICE => {
            let storage = world.storage.as_ref().map(|s| &s.store);
            let result = if frame.r10 == 0 {
                (b'D'..=b'G').fold(1u64 << 2, |mask, letter| {
                    mask | if storage.is_some_and(|s| s.info(u16::from(letter)).is_some()) {
                        1 << (letter - b'A')
                    } else {
                        0
                    }
                })
            } else {
                let mut info = abi::VolumeQuery::default();
                if frame.r10 == u64::from(b'C') {
                    info.letter = u32::from(b'C');
                    info.format = 6;
                    info.mounted = 1;
                    info.writable = u32::from(storage.is_some_and(|s| s.has_boot()));
                    info.maximum_component = 255;
                    info.label[..6].copy_from_slice(&abi::ascii_wide::<6>("DeadOS"));
                } else if let Some((layout, mounted)) =
                    u16::try_from(frame.r10).ok().and_then(|l| storage?.info(l))
                {
                    info.letter = frame.r10 as u32;
                    info.format = layout.format as u32;
                    info.mounted = u32::from(mounted);
                    info.writable = u32::from(mounted);
                    info.sectors = layout.sectors;
                    info.serial = layout.serial;
                    info.maximum_component = if mounted { 255 } else { 0 };
                    info.label = layout.label;
                }
                if info.letter == 0 {
                    0
                } else if world.write(slot, frame.rdx, &info).is_ok() {
                    1
                } else {
                    u64::MAX
                }
            };
            world.scheduler.current_context_mut().unwrap().registers.rax = result;
        }
        abi::PERFORMANCE_INFO_SERVICE => {
            let data = world.performance_info();
            let result = world.write(slot, frame.r10, &data).is_ok();
            world.scheduler.current_context_mut().unwrap().registers.rax = u64::from(result);
        }
        abi::MEMORY_STATUS_SERVICE => {
            let data = world.memory_status(slot);
            let result = world.write(slot, frame.r10, &data).is_ok();
            world.scheduler.current_context_mut().unwrap().registers.rax = u64::from(result);
        }
        abi::SYSTEM_TIMES_SERVICE => {
            let times = world.system_times();
            let result = world.write(slot, frame.r10, &times).is_ok();
            world.scheduler.current_context_mut().unwrap().registers.rax = u64::from(result);
        }
        abi::PROCESS_SNAPSHOT_SERVICE => {
            let result = world.snapshot_call(slot, frame.r10, frame.rdx, frame.r8, frame.r9);
            world.scheduler.current_context_mut().unwrap().registers.rax = result;
        }
        abi::ERROR_MODE_SERVICE => {
            let result = if frame.r10 == 0 {
                u64::from(
                    world
                        .processes
                        .inspect(world.process_refs[slot].as_ref().unwrap())
                        .unwrap()
                        .error_mode(),
                )
            } else if frame.r10 == 1 && frame.rdx & !0x8003 == 0 {
                u64::from(
                    world
                        .processes
                        .inspect_mut(world.process_refs[slot].as_ref().unwrap())
                        .unwrap()
                        .replace_error_mode(frame.rdx as u32),
                )
            } else {
                u64::MAX
            };
            world.scheduler.current_context_mut().unwrap().registers.rax = result;
        }
        abi::CLOCK_SERVICE => {
            let result = match frame.r10 {
                0 => world
                    .clock
                    .file_time()
                    .map(|value| value as u64)
                    .unwrap_or(u64::MAX),
                1 => world.clock.performance_count(),
                2 => world.clock.frequency(),
                _ => u64::MAX,
            };
            world.scheduler.current_context_mut().unwrap().registers.rax = result;
        }
        abi::MODULE_SERVICE => {
            let result = crate::syscall::modules::call(world, slot, frame.r10);
            world.scheduler.current_context_mut().unwrap().registers.rax = u64::from(result);
        }
        abi::TICK_SERVICE => {
            world.scheduler.current_context_mut().unwrap().registers.rax =
                world.clock.milliseconds()
        }
        abi::GUI_SERVICE => match crate::syscall::desktop::call(world, slot, &frame) {
            Ok(Some(value)) => world.scheduler.current_context_mut().unwrap().registers.rax = value,
            Ok(None) => {}
            Err(()) => {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: GUI refused role={} op={} a={:#x} b={:#x}",
                    world.roles[slot],
                    frame.r10,
                    frame.rdx,
                    frame.r8
                );
                world.scheduler.current_context_mut().unwrap().registers.rax = u64::MAX;
            }
        },
        0x46 => {
            world.scheduler.current_context_mut().unwrap().registers.rax = 0;
            world.scheduler.yield_current().unwrap();
        }
        0x2c => {
            let status = world
                .terminate_process(slot, frame.r10, frame.rdx as u32 as i32)
                .err()
                .unwrap_or(0);
            // Self termination retires this context. A different target leaves
            // the caller runnable and receives a status in the normal frame.
            if world.scheduler.current().is_some() {
                world.scheduler.current_context_mut().unwrap().registers.rax = u64::from(status);
            }
        }
        0x1c6 => {
            let result = world.shutdown(slot, frame.r10);
            world.scheduler.current_context_mut().unwrap().registers.rax = result;
        }
        0x0f | 0x12 | 0x12b | 0x16 | 0x17 => {
            let result = crate::syscall::registry::call(world, slot, &frame);
            world.scheduler.current_context_mut().unwrap().registers.rax = u64::from(result);
        }
        abi::FILE_REPLACE_SERVICE
        | 0x06
        | 0x08
        | 0x4b
        | 0x55
        | 0x11
        | 0x27
        | 0x33
        | 0x3d
        | 0x151
        | 0x14d => {
            let result = crate::syscall::file::call(world, slot, &frame);
            world.scheduler.current_context_mut().unwrap().registers.rax = u64::from(result);
        }
        0x19 => {
            world.scheduler.current_context_mut().unwrap().registers.rax =
                u64::from(crate::syscall::process::query(world, slot, &frame));
        }
        0x18 | 0x1e => {
            let status = crate::syscall::memory::call(world, slot, &frame);
            world.scheduler.current_context_mut().unwrap().registers.rax = u64::from(status);
        }
        0x04 => {
            if let Some(status) = crate::syscall::process::wait(world, slot, &frame) {
                world.scheduler.current_context_mut().unwrap().registers.rax = u64::from(status);
            }
        }
        _ => world.scheduler.current_context_mut().unwrap().registers.rax = 0xc0000002,
    }
    if world.scheduler.current().is_some() {
        world.pump();
        // A mapping edit ends use of the old root before mutating its tables.
        // Resume only after all mutable table loans have ended.
        let root = world
            .scheduler
            .current_context_mut()
            .unwrap()
            .space
            .as_ref()
            .unwrap()
            .root();
        if physical::current_root() != root {
            unsafe { physical::activate(root) };
        }
        world.account_cpu(2);
        return &raw const world.scheduler.current_context_mut().unwrap().registers;
    }
    let (root, context) = world.next();
    unsafe {
        physical::activate(root);
    }
    context
}
