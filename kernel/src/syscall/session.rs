//! Validate resumable user frames and route native service numbers to owners.
use crate::{
    arch::{physical, user::Context},
    drivers::serial::Serial,
    process::desktop::{Held, World},
};
use core::fmt::Write;
use deados_abi as abi;
use deados_kernel::memory::Access;

fn tcp_service(world: &mut World, slot: usize, frame: &Context) -> Result<u64, u32> {
    if frame.arg(0) == abi::TCP_SNAPSHOT {
        let mut rows = [abi::TcpEndpoint::default(); abi::TCP_ENDPOINTS];
        if frame.arg(2) != core::mem::size_of_val(&rows) as u64 {
            return Err(10022);
        }
        let adapters = world
            .devices
            .networks
            .iter()
            .flatten()
            .flat_map(|(_, port)| port.ip.client.endpoints());
        let mut count = 0;
        for endpoint in world.loopback.endpoints().chain(adapters) {
            *rows.get_mut(count).ok_or(10055u32)? = endpoint;
            count += 1;
        }
        world
            .write(slot, frame.arg(1), &rows)
            .map_err(|_| 10014u32)?;
        return Ok(count as u64);
    }
    if frame.arg(0) == abi::TCP_WATCH {
        return world.watch_sockets(slot, frame.arg(2)).map(|()| 0).map_err(|()| 6);
    }
    let owner = world.pids[slot];
    let now = world.clock.milliseconds();
    let token = frame.arg(1) as u32;
    let mut buffer = [0; 4096];
    let operation = frame.arg(0) & !abi::TCP_LOOPBACK;
    if frame.arg(0) & abi::TCP_LOOPBACK != 0 {
        let n = (frame.arg(3) as usize).min(buffer.len());
        if operation == abi::TCP_SEND && n != 0 {
            world.capture_user(slot, frame.arg(2), &mut buffer[..n]).map_err(|_| 10014u32)?;
        }
        let local = &mut world.loopback;
        return match operation {
            abi::TCP_OPEN => local.bind_available(owner, frame.arg(2), frame.arg(3) as usize, |p| {
                !world.devices.networks.iter().flatten().any(|(_, net)| net.ip.client.port_in_use(p))
            }).map(u64::from),
            abi::TCP_STATUS => local.status(owner, token),
            abi::TCP_LISTEN => local.listen(owner, token, frame.arg(2) as usize).map(|_| 0),
            abi::TCP_CONNECT => local.connect(owner, token, frame.arg(2)).map(|_| 0),
            abi::TCP_ACCEPT => local.accept(owner, token, frame.arg(2)!=0).map(u64::from),
            abi::TCP_NAME | abi::TCP_PEER => local.name(owner, token, operation == abi::TCP_PEER),
            abi::TCP_RECV_LIMIT => local.set_limit(owner, token, frame.arg(2) as usize).map(|_| 0),
            abi::TCP_SEND => local.send(owner, token, &buffer[..n]).map(|n| n as u64),
            abi::TCP_RECV | abi::TCP_PEEK => {
                let bytes = local.recv(owner, token, &mut buffer[..n], true)?;
                if bytes != 0 {
                    world.copy_to_user(slot, frame.arg(2), &buffer[..bytes]).map_err(|_| 10014u32)?;
                    if operation == abi::TCP_RECV {
                        world.loopback.recv(owner, token, &mut buffer[..bytes], false)?;
                    }
                }
                Ok(bytes as u64)
            }
            abi::TCP_SHUTDOWN => local.shutdown(owner, token).map(|_| 0),
            abi::TCP_CLOSE => local.close(owner, token).map(|_| 0),
            _ => Err(10022),
        };
    }
    // A preferred adapter can change while a process owns a socket.
    // Always use its original stack, including the receive commit below.
    let index = world.devices.networks.iter().position(|slot| {
        slot.as_ref().is_some_and(|(_, net)| net.ip.client.owns_stream(owner, token))
    }).or_else(|| world.devices.preferred_network()).ok_or(10051u32)?;
    if matches!(operation, abi::TCP_OPEN | abi::TCP_SEND | abi::TCP_SHUTDOWN | abi::TCP_CLOSE) {
        // Send the result before this processor halts.
        world.last_network_service = None;
    }
    let (_, port) = world.devices.networks[index].as_mut().unwrap();
    let stack = &mut port.ip.client;
    match frame.arg(0) {
        abi::TCP_OPEN => {
            // The high half is a binding token, never a caller-selected port.
            let binding = (frame.arg(3) >> 32) as u32;
            let bound = if binding == 0 { None } else {
                Some(world.loopback.adapter_port(owner, binding)?)
            };
            let (ip, local) = stack.connect_from(now, owner, token, (frame.arg(2) as u32).to_ne_bytes(),
                (frame.arg(2) >> 32) as u16, frame.arg(3) as u32, bound,
                |p| !world.loopback.wildcard_bound(p))?;
            Ok(u64::from(u32::from_ne_bytes(ip)) | (u64::from(local) << 32))
        }
        abi::TCP_STATUS => {
            let (count, eof, ready) = stack.stream_status(owner, token)?;
            Ok(count as u64 | (u64::from(eof) * abi::TCP_EOF) | (u64::from(ready) * abi::TCP_WRITABLE))
        }
        abi::TCP_SEND => {
            let wanted = (frame.arg(3) as usize).min(stack.send_room(owner, token)?);
            let mut done = 0;
            while done < wanted {
                let part = &mut buffer[..(wanted - done).min(4096)];
                if world.capture_user(slot, frame.arg(2).wrapping_add(done as u64), part).is_err() {
                    // Earlier parts are on their way. Report those first.
                    return if done == 0 { Err(10014) } else { Ok(done as u64) };
                }
                let (_, port) = world.devices.networks[index].as_mut().unwrap();
                done += port.ip.client.send(now, owner, token, part)?;
            }
            Ok(done as u64)
        }
        abi::TCP_RECV | abi::TCP_PEEK => {
            let wanted = frame.arg(3) as usize;
            let mut done = 0;
            loop {
                let (_, port) = world.devices.networks[index].as_mut().unwrap();
                let part = &mut buffer[..(wanted - done).min(4096)];
                let n = port.ip.client.peek(owner, token, done, part)?;
                if n == 0 {
                    break;
                }
                // A fault must leave the whole receive queue untouched.
                world
                    .copy_to_user(slot, frame.arg(2).wrapping_add(done as u64), &part[..n])
                    .map_err(|_| 10014u32)?;
                done += n;
            }
            if operation == abi::TCP_RECV {
                let (_, port) = world.devices.networks[index].as_mut().unwrap();
                if port.ip.client.consume(owner, token, done)? {
                    world.last_network_service = None;
                }
            }
            Ok(done as u64)
        }
        abi::TCP_NODELAY => stack.set_nodelay(owner, token, frame.arg(2) != 0).map(|_| 0),
        abi::TCP_KEEPALIVE => {
            let timing = match frame.arg(2) {
                0 => None,
                1 => Some((7_200_000, 1_000)),
                2 => Some((frame.arg(3) as u32, (frame.arg(3) >> 32) as u32)),
                _ => return Err(10022),
            };
            stack.set_keepalive(now, owner, token, timing).map(|_| 0)
        }
        abi::TCP_SHUTDOWN => stack.shutdown(now, owner, token).map(|_| 0),
        abi::TCP_CLOSE => stack.close_stream(now, owner, token).map(|_| 0),
        _ => Err(10022),
    }
}

fn query_processor_times(
    world: &mut World,
    slot: usize,
    class: u32,
    buffer: u64,
    length: u32,
    returned: u64,
) -> u32 {
    const RECORD: u32 = 48;
    const LENGTH_MISMATCH: u32 = 0xc0000004;
    const ACCESS_VIOLATION: u32 = 0xc0000005;
    const MISALIGNMENT: u32 = 0x80000002;
    if class != 8 {
        return 0xc0000003;
    }
    let space = world.task(slot).space.as_ref().unwrap();
    if (length != 0 && buffer & 3 != 0) || returned & 3 != 0 {
        return MISALIGNMENT;
    }
    if !space.permits(buffer, u64::from(length), Access::Write)
        || (returned != 0 && !space.permits(returned, 4, Access::Write))
    {
        return ACCESS_VIOLATION;
    }
    let (records, count) = world.processor_times();
    let needed = count as u32 * RECORD;
    // Windows NT 10 class 8 permits a whole-record partial result, but
    // rejects a non-multiple of the record size (including sub-record sizes).
    let (status, actual) = if length < RECORD || length % RECORD != 0 {
        (LENGTH_MISMATCH, needed)
    } else {
        let actual = needed.min(length);
        for (i, record) in records[..(actual / RECORD) as usize].iter().enumerate() {
            if world
                .write(slot, buffer + i as u64 * u64::from(RECORD), record)
                .is_err()
            {
                return ACCESS_VIOLATION;
            }
        }
        (0, actual)
    };
    if returned != 0 && world.write(slot, returned, &actual).is_err() {
        return ACCESS_VIOLATION;
    }
    status
}
/// Services that change no other thread's context or scheduling state run
/// while AP slices continue. They see user memory as any other thread does,
/// and each page-table edit parks the slices on the edited root first.
/// Process exit stops every AP itself. Thread control, exception dispatch,
/// module loading and unlisted services stop every AP on entry.
pub(crate) fn runs_beside_users(frame: &Context) -> bool {
    matches!(
        frame.service(),
        abi::FILE_REPLACE_SERVICE
            | 0x06
            | 0x08
            | 0x4b
            | 0x55
            | 0x11
            | 0x27
            | 0x28
            | 0x2a
            | 0x33
            | 0x37
            | 0x3a
            | 0x3f
            | 0x4a
            | 0x3d
            | 0x151
            | 0x14d
            | 0x04
            | 0x46
            | 0x0f
            | 0x12
            | 0x12b
            | 0x16
            | 0x17
            | 0x18
            | 0x1e
            | abi::MEMORY_PROTECT_SERVICE
            | abi::MEMORY_QUERY_SERVICE
            | abi::SYNC_SERVICE
            | abi::WAIT_MANY_SERVICE
            | abi::ADDRESS_WAIT_SERVICE
            | abi::ADDRESS_WAKE_SERVICE
            | abi::TICK_SERVICE
            | abi::CLOCK_SERVICE
            | abi::HANDLE_SERVICE
            | abi::SECTION_SERVICE
            | abi::STREAM_SERVICE
            | abi::DEBUG_STRING_SERVICE
            | abi::CHANNEL_SERVICE
            | abi::COMPLETION_SERVICE
            | abi::GUI_SERVICE
    )
}
pub(crate) unsafe fn dispatch(held: &mut Held, frame: Context) -> *const Context {
    let world = held.world();
    let slot = world.scheduler.current_context_mut().unwrap().slot;
    let root = world.task(slot).space.as_ref().unwrap().root();
    match world.serve_on_bsp(&frame) {
        Some(true) => return &raw const world.scheduler.current_context_mut().unwrap().registers,
        Some(false) => physical::leave_user_root(root),
        None => {
            if runs_beside_users(&frame) {
                world.reap_users();
            } else {
                world.stop_users();
            }
            world.account_cpu(1);
            // Kernel services run on the boot root while they edit or alias
            // user memory; user roots share only the supervisor upper-half
            // slots.
            physical::leave_user_root(root);
            if world.scheduler.current().is_none() {
                return resume_next(held);
            }
            service(world, frame);
        }
    }
    if world.can_resume_bsp() {
        world.pump();
        let current = world.scheduler.current_context_mut().unwrap();
        let (slot, teb) = (current.slot, current.teb);
        let root = world.task(slot).space.as_ref().unwrap().root();
        crate::arch::user::select_user_base(teb);
        world.account_cpu(2);
        let context = &raw const world.scheduler.current_context_mut().unwrap().registers;
        world.launch_users();
        unsafe { physical::activate(root) };
        return context;
    }
    if world.scheduler.current().is_some() {
        world.scheduler.yield_current().expect("BSP handoff");
    }
    resume_next(held)
}

/// Execute a captured syscall under the stopped World owner. A 32-bit
/// caller that blocked receives its split result when its wait completes.
pub(crate) fn service(world: &mut World, frame: Context) {
    let tid = world.scheduler.current().unwrap();
    service_call(world, frame);
    world.drain_job_exits();
    let stray = frame.service() != abi::EXCEPTION_SERVICE
        && world.scheduler.current() == Some(tid)
        && world.failed_strict_handle_check(frame.service());
    // A resumed exception context has its own registers.
    if frame.is_compat()
        && frame.service() != abi::EXCEPTION_SERVICE
        && world.scheduler.current() == Some(tid)
        && let Ok(task) = world.scheduler.context_mut(tid)
    {
        task.registers.split_result();
    }
    if stray {
        let slot = world.scheduler.current_context_mut().unwrap().slot;
        world.raise_invalid_handle(slot);
    }
}

/// Dispatcher objects, address waits and yields for the current thread. An AP
/// calls this only after `World::admit_in_place` limits it to calls that touch
/// only the World and resident user memory.
pub(crate) fn dispatcher_service(world: &mut World, slot: usize, frame: &Context) {
    match frame.service() {
        abi::SYNC_SERVICE if frame.arg(0) == abi::SYNC_YIELD => {
            let ready = world.scheduler.has_ready_where(|_| true);
            world.set_result(u64::from(ready));
            if ready {
                world.scheduler.yield_current().unwrap();
            }
        }
        abi::SYNC_SERVICE => {
            let status =
                world.sync_call(slot, frame.arg(0), frame.arg(1), frame.arg(2), frame.arg(3));
            world.set_result(u64::from(status));
        }
        abi::WAIT_MANY_SERVICE => {
            let count = usize::try_from(frame.arg(0)).unwrap_or(0);
            let mut handles = [0u64; abi::MAX_WAIT_OBJECTS];
            let messages = frame.arg(2) & abi::WAIT_MESSAGES != 0;
            let allowed = abi::WAIT_ALL | abi::WAIT_ALERTABLE | if messages {
                abi::WAIT_MESSAGES | abi::WAIT_INPUT_AVAILABLE | abi::WAIT_QUEUE_MASK
            } else {
                0
            };
            let valid = (1..=abi::MAX_WAIT_OBJECTS).contains(&count.saturating_add(usize::from(messages)))
                && frame.arg(2) & !allowed == 0
                && frame.arg(3) <= u32::MAX as u64;
            let status = if !valid {
                Some(0xc000000d)
            } else {
                let end = frame.arg(1).checked_add((count * 8) as u64);
                if end.is_none() {
                    Some(0xc0000005)
                } else {
                    let captured = handles[..count].iter_mut().enumerate().all(|(i, out)| {
                        world
                            .read(slot, frame.arg(1) + (i * 8) as u64)
                            .map(|v| *out = v)
                            .is_ok()
                    });
                    if !captured {
                        Some(0xc0000005)
                    } else if handles[..count].iter().any(|&handle| handle >= u64::MAX - 1) {
                        // Unlike a single-object wait, NT 10.0.26100 rejects
                        // the current-process and current-thread pseudo
                        // handles here with STATUS_INVALID_HANDLE.
                        Some(0xc0000008)
                    } else {
                        let deadline = (frame.arg(3) != u32::MAX as u64)
                            .then(|| world.clock.milliseconds().saturating_add(frame.arg(3)));
                        world.wait_handles(slot, &handles[..count], frame.arg(2), deadline)
                    }
                }
            };
            if let Some(status) = status {
                world.set_result(u64::from(status));
            }
        }
        abi::ADDRESS_WAIT_SERVICE => {
            if let Some(status) =
                world.wait_address(slot, frame.arg(0), frame.arg(1), frame.arg(2), frame.arg(3) as u32)
            {
                world.set_result(u64::from(status));
            }
        }
        abi::ADDRESS_WAKE_SERVICE => {
            world.wake_address(slot, frame.arg(0), frame.arg(1) != 0);
            world.set_result(0);
        }
        0x46 => {
            world.set_result(0);
            world.scheduler.yield_current().unwrap();
        }
        0x04 => {
            if let Some(status) = crate::syscall::process::wait(world, slot, frame) {
                world.set_result(u64::from(status));
            }
        }
        _ => unreachable!("not a dispatcher service"),
    }
}

fn service_call(world: &mut World, mut frame: Context) {
    let slot = world.scheduler.current_context_mut().unwrap().slot;
    let task = world.task(slot);
    let space = task.space.as_ref().unwrap();
    // A system call does not access the user stack. A leaf may enter before
    // touching a newly allocated stack page. Services that take stack
    // arguments capture those slots separately. INT 0x2E uses the home slots.
    if !space.permits(frame.pc(), 1, Access::Execute)
        || !task.layout.contains(frame.sp(), 1)
        || (frame.is_compat() && !space.permits(frame.sp(), 40, Access::Write))
    {
        world.exit(slot, 0xc0000005u32 as i32);
        return;
    }
    world.update_shared_data();
    assert!(frame.is_unprivileged(), "user privilege flags");
    frame.restrict_flags();
    if frame.is_compat() {
        // A 32-bit caller cannot set R8-R10 or 64-bit register halves. It
        // stores the four register arguments as 64-bit values in the x64
        // home slots at [ESP+8..ESP+40); later arguments follow at ESP+40
        // exactly as for a native caller. Every service then sees one ABI.
        match world.read(slot, frame.sp() + 8) {
            Ok(args) => frame.set_args(args),
            Err(()) => {
                frame.set_result(0xc000_0005);
                world.scheduler.current_context_mut().unwrap().registers = frame;
                return;
            }
        }
    }
    world.scheduler.current_context_mut().unwrap().registers = frame;
    match frame.service() {
        abi::WLAN_LAB_SERVICE => {
            let code: u32 = if (u64::from(abi::WIFI_STATUS)..=u64::from(abi::WIFI_AUTO))
                .contains(&frame.arg(0))
            {
                world.wifi(slot, frame.arg(0) as u32, frame.arg(1), frame.arg(2))
            } else if frame.arg(0) == u64::from(abi::WLAN_LAB_REPORT) {
                let report = world.devices.wlan_lab;
                let legacy = frame.arg(2) == core::mem::size_of::<abi::WlanLabReport>() as u64;
                let second = frame.arg(2) == core::mem::size_of::<abi::WlanLabReportV2>() as u64;
                let third = frame.arg(2) == core::mem::size_of::<abi::WlanLabReportV3>() as u64;
                let full = frame.arg(2) == core::mem::size_of::<abi::WlanLabReportV4>() as u64;
                if !(legacy || second || third || full)
                    || frame.arg(1) & 3 != 0
                    || frame.arg(1) == 0
                {
                    87
                } else if report.v3.v2.v1.slot == 0 {
                    50
                } else {
                    let result = if legacy {
                        world.write(slot, frame.arg(1), &report.v3.v2.v1)
                    } else if second {
                        world.write(slot, frame.arg(1), &report.v3.v2)
                    } else if third {
                        world.write(slot, frame.arg(1), &report.v3)
                    } else {
                        world.write(slot, frame.arg(1), &report)
                    };
                    if result.is_err() { 13 } else { 0 }
                }
            } else if world.devices.wifi_enabled {
                50
            } else if frame.arg(0) <= u64::from(abi::WLAN_LAB_LISTEN_5G)
                && frame.arg(1) == 0
                && frame.arg(2) == 0
            {
                world
                    .devices
                    .wlan_lab_action(frame.arg(0) as u32, None, None)
            } else if frame.arg(0) == u64::from(abi::WLAN_LAB_DHCP)
                && frame.arg(2) == core::mem::size_of::<abi::WlanDhcp>() as u64
                && frame.arg(1) != 0 && frame.arg(1) & 3 == 0
            {
                world.lab_dhcp(slot, frame.arg(1))
            } else if frame.arg(0) == u64::from(abi::WLAN_LAB_LINK_STATUS)
                && frame.arg(2) == core::mem::size_of::<abi::WlanLink>() as u64
                && frame.arg(1) != 0 && frame.arg(1) & 3 == 0
            {
                world.lab_link(slot, frame.arg(1))
            } else if frame.arg(0) == u64::from(abi::WLAN_LAB_DISCONNECT)
                && frame.arg(1) == 0
                && frame.arg(2) == 0
            {
                world.lab_link(slot, 0)
            } else if (frame.arg(0) == u64::from(abi::WLAN_LAB_WPA2_2G)
                || frame.arg(0) == u64::from(abi::WLAN_LAB_CONNECT_2G))
                && frame.arg(2) == core::mem::size_of::<abi::WlanHandshake>() as u64
                && frame.arg(1) != 0 && frame.arg(1) & 3 == 0
            {
                world.lab_handshake(slot, frame.arg(1), frame.arg(0) as u32)
            } else if (u64::from(abi::WLAN_LAB_FIND_2G)..=u64::from(abi::WLAN_LAB_EAPOL_2G))
                .contains(&frame.arg(0))
                && frame.arg(2) == core::mem::size_of::<abi::WlanLookup>() as u64
                && frame.arg(1) != 0 && frame.arg(1) & 3 == 0
            {
                match world.read::<abi::WlanLookup>(slot, frame.arg(1)) {
                    Err(_) => 13,
                    Ok(input) if !(1..=32).contains(&input.len) => 87,
                    Ok(input) => {
                        let mut out = abi::WlanLookup { len: input.len, ..Default::default() };
                        let n = input.len as usize;
                        out.name[..n].copy_from_slice(&input.name[..n]);
                        // Validate write access and clear old results before touching the card.
                        if world.write(slot, frame.arg(1), &out).is_err() {
                            13
                        } else {
                            let code = world.devices.wlan_lab_action(
                                frame.arg(0) as u32,
                                Some(&mut out),
                                None,
                            );
                            if code == 0 && world.write(slot, frame.arg(1), &out).is_err() {
                                13
                            } else {
                                code
                            }
                        }
                    }
                }
            } else { 87 };
            world.set_result(u64::from(code));
        }
        abi::WLAN_RESUME_SERVICE => {
            let code = match frame.arg(0).checked_sub(1) {
                Some(index) if index < abi::WLAN_LIMIT as u64 => world.resume_wlan(index as usize),
                _ => 87,
            };
            world.set_result(u64::from(code));
        }
        abi::WLAN_INVENTORY_SERVICE => {
            let mut wlan = world.devices.wlan;
            let written = if frame.arg(1) == core::mem::size_of::<abi::WlanInventory>() as u64 {
                world.write(slot, frame.arg(0), &wlan.inventory).is_ok()
            } else if frame.arg(1) == core::mem::size_of::<abi::WlanInventoryV2>() as u64
                || frame.arg(1) == core::mem::size_of::<abi::WlanInventoryV3>() as u64
                || frame.arg(1) == core::mem::size_of::<abi::WlanInventoryV4>() as u64
                || frame.arg(1) == core::mem::size_of::<abi::WlanInventoryV5>() as u64
                || frame.arg(1) == core::mem::size_of::<abi::WlanInventoryV6>() as u64 {
                let fault = frame.arg(1) == core::mem::size_of::<abi::WlanInventoryV6>() as u64;
                let detail =
                    fault || frame.arg(1) == core::mem::size_of::<abi::WlanInventoryV5>() as u64;
                let trace =
                    detail || frame.arg(1) == core::mem::size_of::<abi::WlanInventoryV4>() as u64;
                let extended =
                    trace || frame.arg(1) == core::mem::size_of::<abi::WlanInventoryV3>() as u64;
                let mut scan = abi::WlanScan::default();
                for (i, port) in world.devices.radios.iter_mut().enumerate() {
                    if let Some((_, radio)) = port {
                        wlan.radios[i].rf_switch = radio.switch();
                        if extended && scan.slot == 0 && let Some(found) = &radio.scan {
                            scan.slot = (i + 1) as u8;
                            scan.channels = found.channels;
                            scan.count = found.count;
                            scan.truncated = u8::from(found.truncated);
                            for (dst, src) in scan.entries.iter_mut().zip(&found.entries) {
                                *dst = abi::WlanName { ssid: src.ssid, len: src.len, bands: src.bands };
                            }
                        }
                    }
                }
                if trace {
                    let startup = world.devices.wlan_startup.map(|s| s.startup);
                    let v3 = abi::WlanInventoryV3 { v2: wlan, scan };
                    let v4 = abi::WlanInventoryV4 { v3, startup };
                    if detail {
                        let progress = world.devices.wlan_startup.map(|s| s.progress);
                        let v5 = abi::WlanInventoryV5 { v4, progress };
                        if fault {
                            let faults = world.devices.wlan_startup.map(|s| s.fault);
                            world
                                .write(slot, frame.arg(0), &abi::WlanInventoryV6 { v5, faults })
                                .is_ok()
                        } else {
                            world.write(slot, frame.arg(0), &v5).is_ok()
                        }
                    } else {
                        world.write(slot, frame.arg(0), &v4).is_ok()
                    }
                } else if extended {
                    world
                        .write(slot, frame.arg(0), &abi::WlanInventoryV3 { v2: wlan, scan })
                        .is_ok()
                } else {
                    world.write(slot, frame.arg(0), &wlan).is_ok()
                }
            } else {
                false
            };
            let result = if written { 1 } else { u64::MAX };
            world.set_result(result);
        }
        abi::NETWORK_LIST_SERVICE => {
            let mut list = abi::NetworkList::default();
            let now = world.clock.milliseconds();
            let wall = world.clock.file_time().unwrap_or(0) as u64;
            for (i, port) in world.devices.networks.iter().enumerate() {
                if let Some((_, network)) = port {
                    list.active |= 1 << i;
                    list.slots[i] = network.info(now, wall);
                }
            }
            let result = if frame.arg(1) == core::mem::size_of::<abi::NetworkList>() as u64
                && world.write(slot, frame.arg(0), &list).is_ok()
            { 1 } else { u64::MAX };
            world.set_result(result);
        }
        abi::NETWORK_DIAGNOSTICS_SERVICE | abi::ADAPTER_DIAGNOSTICS_SERVICE => {
            let v1 = core::mem::size_of::<abi::NetworkDiagnostics>() as u64;
            let v2 = core::mem::size_of::<abi::NetworkDiagnosticsV2>() as u64;
            let v3 = core::mem::size_of::<abi::NetworkDiagnosticsV3>() as u64;
            let index = if frame.service() == abi::NETWORK_DIAGNOSTICS_SERVICE {
                world.devices.preferred_network()
            } else {
                frame.arg(2).checked_sub(1).map(|i| i as usize)
            };
            let port = index.and_then(|i| world.devices.networks.get_mut(i)).and_then(Option::as_mut);
            let result = match port {
                Some((_, network)) if [v1, v2, v3].contains(&frame.arg(1)) => {
                    let info = network.diagnostics();
                    let written = if frame.arg(1) == v1 {
                        world.write(slot, frame.arg(0), &info.v2.base)
                    } else if frame.arg(1) == v2 {
                        world.write(slot, frame.arg(0), &info.v2)
                    } else {
                        world.write(slot, frame.arg(0), &info)
                    };
                    if written.is_ok() { 1 } else { u64::MAX }
                }
                Some(_) => u64::MAX,
                None => 0,
            };
            world.set_result(result);
        }
        abi::LAB_SERVICE => {
            let value =
                world.lab_read(slot, frame.arg(0), frame.arg(1), frame.arg(2), frame.arg(3));
            world.set_result(value.unwrap_or(u64::MAX));
        }
        abi::TCP_SERVICE if frame.arg(0) == abi::TCP_WAIT => {
            if let Some(result) =
                world.wait_streams(slot, frame.arg(1), frame.arg(2), frame.arg(3))
            {
                world.set_result(result);
            }
        }
        abi::TCP_SERVICE => {
            let result = tcp_service(world, slot, &frame);
            world.set_result(result.unwrap_or_else(|error| abi::TCP_ERROR | u64::from(error)));
        }
        abi::DNS_SERVICE => {
            let result = (|| -> Result<u64, u32> {
                let owner = world.pids[slot];
                let now = world.clock.milliseconds();
                let token = frame.arg(1) as u32;
                let mut name = [0; 254];
                if frame.arg(0) == 0 {
                    let bytes = name.get_mut(..frame.arg(3) as usize).ok_or(11001u32)?;
                    world.capture_user(slot, frame.arg(2), bytes).map_err(|_| 10014u32)?;
                }
                let index = world.devices.networks.iter().position(|slot| {
                    slot.as_ref().is_some_and(|(_, net)| net.ip.client.owns_lookup(owner, token))
                }).or_else(|| world.devices.preferred_network()).ok_or(11001u32)?;
                if frame.arg(0) == 0 {
                    world.last_network_service = None;
                }
                let (_, network) = world.devices.networks[index].as_mut().unwrap();
                match frame.arg(0) {
                    0 => network.ip.client.lookup(now, owner, token, &name[..frame.arg(3) as usize]).map(|_| 0),
                    1 => network.ip.client.lookup_result(now, owner, token)
                        .map(|r| r.map_or(0, |ip| abi::DNS_ADDRESS | u64::from(u32::from_ne_bytes(ip)))),
                    _ => Err(10022),
                }
            })();
            world.set_result(result.unwrap_or_else(u64::from));
        }
        abi::NETWORK_INFO_SERVICE => {
            let result = match world.devices.preferred_network().and_then(|i| world.devices.networks[i].as_ref()) {
                Some((_, network)) => {
                    let info = network.info(
                        world.clock.milliseconds(),
                        world.clock.file_time().unwrap_or(0) as u64,
                    );
                    if world.write(slot, frame.arg(0), &info).is_ok() {
                        1
                    } else {
                        u64::MAX
                    }
                }
                None => 0,
            };
            world.set_result(result);
        }
        abi::DEVICE_PARENT_SERVICE => {
            let parent = u32::try_from(frame.arg(0))
                .ok()
                .and_then(|id| world.devices.manager.parent(id));
            world.set_result(parent.map_or(u64::MAX, u64::from));
        }
        abi::DEVICE_QUERY_SERVICE => {
            let result = match usize::try_from(frame.arg(0))
                .ok()
                .and_then(|index| world.devices.query(index))
            {
                Some(node) if world.write(slot, frame.arg(1), &node).is_ok() => 1,
                Some(_) => u64::MAX,
                None => 0,
            };
            world.set_result(result);
        }
        abi::VOLUME_SPACE_SERVICE => {
            let space = world
                .storage
                .as_ref()
                .zip(u16::try_from(frame.arg(0)).ok())
                .ok_or(3u32)
                .and_then(|(storage, letter)| storage.store.borrow().external_space(letter));
            let status = match space {
                Ok(units) => {
                    if world.write(slot, frame.arg(1), &units).is_ok() {
                        0
                    } else {
                        998
                    }
                }
                Err(error) => error,
            };
            world.set_result(u64::from(status));
        }
        abi::BOOT_SPACE_SERVICE => {
            let store = world.storage.as_ref()
                .map_or(Ok((0, 0)), |s| s.store.borrow().boot_space());
            let status = match store {
                Ok((total, free)) => {
                    let units = [world.files.boot_sectors() + total, free];
                    if world.write(slot, frame.arg(0), &units).is_ok() { 0 } else { 998 }
                }
                Err(_) => 1117,
            };
            world.set_result(status);
        }
        abi::VOLUME_EJECT_SERVICE => {
            let status = world.eject_volume(frame.arg(0));
            world.set_result(status);
        }
        abi::VOLUME_QUERY_SERVICE => {
            let storage = world.storage.as_ref().map(|s| &s.store);
            let result = if frame.arg(0) == 0 {
                (b'D'..b'D' + deados_kernel::io::foreign::VOLUME_SLOTS as u8).fold(
                    1u64 << 2,
                    |mask, letter| {
                        mask | if storage
                            .is_some_and(|s| s.borrow().info(u16::from(letter)).is_some())
                        {
                            1 << (letter - b'A')
                        } else {
                            0
                        }
                    },
                )
            } else {
                let mut info = abi::VolumeQuery::default();
                if frame.arg(0) == u64::from(b'C') {
                    info.letter = u32::from(b'C');
                    info.format = 6;
                    info.mounted = 1;
                    info.writable = u32::from(storage.is_some_and(|s| s.borrow().has_boot()));
                    info.maximum_component = 255;
                    info.label[..6].copy_from_slice(&abi::ascii_wide::<6>("DeadOS"));
                } else if let Some((layout, mounted, writable)) = u16::try_from(frame.arg(0))
                    .ok()
                    .and_then(|l| storage?.borrow().info(l))
                {
                    info.letter = frame.arg(0) as u32;
                    info.format = layout.format as u32;
                    info.mounted = u32::from(mounted);
                    info.writable = u32::from(writable);
                    info.sectors = layout.sectors;
                    info.serial = layout.serial;
                    info.maximum_component = if mounted { 255 } else { 0 };
                    info.label = layout.label;
                }
                if info.letter == 0 {
                    0
                } else if world.write(slot, frame.arg(1), &info).is_ok() {
                    1
                } else {
                    u64::MAX
                }
            };
            world.set_result(result);
        }
        abi::PERFORMANCE_INFO_SERVICE => {
            let data = world.performance_info();
            let result = world.write(slot, frame.arg(0), &data).is_ok();
            world.set_result(u64::from(result));
        }
        abi::MEMORY_STATUS_SERVICE => {
            let data = world.memory_status(slot);
            let result = world.write(slot, frame.arg(0), &data).is_ok();
            world.set_result(u64::from(result));
        }
        abi::SYSTEM_TIMES_SERVICE => {
            let times = world.system_times();
            let result = world.write(slot, frame.arg(0), &times).is_ok();
            world.set_result(u64::from(result));
        }
        abi::PROCESSOR_TIMES_SERVICE => {
            let status = query_processor_times(
                world,
                slot,
                frame.arg(0) as u32,
                frame.arg(1),
                frame.arg(2) as u32,
                frame.arg(3),
            );
            world.set_result(u64::from(status));
        }
        abi::PROCESS_SNAPSHOT_SERVICE => {
            let result =
                world.snapshot_call(slot, frame.arg(0), frame.arg(1), frame.arg(2), frame.arg(3));
            world.set_result(result);
        }
        abi::ERROR_MODE_SERVICE => {
            let result = if frame.arg(0) == 0 {
                u64::from(
                    world
                        .processes
                        .inspect(world.process_refs[slot].as_ref().unwrap())
                        .unwrap()
                        .error_mode(),
                )
            } else if frame.arg(0) == 1 && frame.arg(1) & !0x8003 == 0 {
                u64::from(
                    world
                        .processes
                        .inspect_mut(world.process_refs[slot].as_ref().unwrap())
                        .unwrap()
                        .replace_error_mode(frame.arg(1) as u32),
                )
            } else if frame.arg(0)==2{
                u64::from(world.job_suppresses_fault_box(slot))
            } else {
                u64::MAX
            };
            world.set_result(result);
        }
        abi::CLOCK_SERVICE => {
            let result = match frame.arg(0) {
                0 => world
                    .clock
                    .file_time()
                    .map(|value| value as u64)
                    .unwrap_or(u64::MAX),
                1 => world.clock.performance_count(),
                2 => world.clock.frequency(),
                abi::CLOCK_SET_RESOLUTION | abi::CLOCK_QUERY_RESOLUTION => {
                    world.timer_resolution(slot, &frame)
                }
                _ => u64::MAX,
            };
            world.set_result(result);
        }
        abi::STREAM_SERVICE => {
            let result = crate::syscall::file::streams::call(world, slot, &frame);
            world.set_result(result);
        }
        abi::MODULE_SERVICE => {
            let result = crate::syscall::modules::call(world, slot, frame.arg(0));
            world.set_result(u64::from(result));
        }
        abi::TICK_SERVICE => {
            world.set_result(world.clock.milliseconds());
        }
        abi::WORKING_SET_SERVICE => {
            let result = match frame.arg(1) {
                0 | 1 => world
                    .trim_working_set(slot, frame.arg(0), frame.arg(1) == 1)
                    .err()
                    .unwrap_or(0),
                _ => 0xc000000d,
            };
            world.set_result(u64::from(result));
        }
        abi::SECTION_SERVICE => {
            let result = world.section_call(slot, frame.arg(0), frame.arg(1), frame.arg(2));
            world.set_result(u64::from(result));
        }
        0x28 | 0x2a | 0x37 | 0x4a => {
            let status = world.native_section_call(slot, &frame);
            world.set_result(u64::from(status));
        }
        0x0d | 0x24 | 0x26 | 0x2f | 0x30 | 0x133 | 0x139 => {
            let status = world.native_call(slot, &frame);
            world.set_result(u64::from(status));
        }
        abi::SYNC_SERVICE if frame.arg(0) == abi::SYNC_FLUSH_WRITES => {
            // The BSP has already stopped and acquired all AP user contexts.
            // Order the caller before releasing any thread to user mode.
            core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
            world.set_result(0);
        }
        abi::SYNC_SERVICE
        | abi::WAIT_MANY_SERVICE
        | abi::ADDRESS_WAIT_SERVICE
        | abi::ADDRESS_WAKE_SERVICE
        | 0x04
        | 0x46 => dispatcher_service(world, slot, &frame),
        abi::APC_SERVICE => {
            let result = match frame.arg(0) {
                0 => world
                    .queue_user_apc(slot, frame.arg(1), frame.arg(2), frame.arg(3))
                    .map(|()| 0),
                1 | 2 => world.receive_user_apc(slot, frame.arg(1), frame.arg(0) == 2),
                _ => Err(0xc000000d),
            };
            world.set_result(u64::from(result.unwrap_or_else(|status| status)));
        }
        abi::ADMIN_MEMBERSHIP_SERVICE => {
            let member = world.effective_token(slot).is_member(deados_kernel::security::Sid::ADMINISTRATORS);
            world.set_result(u64::from(member));
        }
        abi::REGISTRY_SERVICE => {
            let result = super::registry::win32(world, slot, frame.arg(0), frame.arg(1));
            world.set_result(u64::from(result.err().unwrap_or(0)));
        }
        abi::ATOM_SERVICE => {
            let result = world.atom_service(slot, frame.arg(0), frame.arg(1), frame.arg(2));
            world.set_result(u64::from(result.map(u32::from).unwrap_or_else(|status| status)));
        }
        abi::DEBUG_STRING_SERVICE => {
            let status =
                super::debug::output(world, slot, frame.arg(0), frame.arg(1), frame.arg(2));
            world.set_result(u64::from(status));
        }
        abi::HANDLE_SERVICE => {
            let result = match frame.arg(0) {
                abi::HANDLE_DUPLICATE => world.duplicate_handle(slot, frame.arg(1)),
                abi::HANDLE_QUERY_OBJECT => world.query_object(slot, frame.arg(1), frame.arg(2)),
                abi::HANDLE_GET_INFORMATION => {
                    world.handle_information(slot, frame.arg(1), frame.arg(2))
                }
                abi::HANDLE_SET_INFORMATION => {
                    world.set_handle_information(slot, frame.arg(1), frame.arg(2), frame.arg(3))
                }
                _ => Err(0xc000000d),
            };
            world.set_result(u64::from(result.err().unwrap_or(0)));
        }
        abi::CHANNEL_SERVICE => {
            let status = if frame.arg(0) == abi::CHANNEL_CREATE_UNNAMED {
                super::file::create_unnamed_pipe(world, slot, frame.arg(1))
            } else {
                world.channel_service(slot, frame.arg(0), frame.arg(1), frame.arg(2), frame.arg(3))
            }.unwrap_or_else(|s| s);
            world.set_result(u64::from(status));
        }
        abi::COMPLETION_SERVICE if frame.arg(0) == abi::COMPLETION_WAIT => {
            if let Some(status) = world.completion_wait(slot, frame.arg(1), frame.arg(2)) {
                world.set_result(u64::from(status));
            }
        }
        abi::COMPLETION_SERVICE => {
            let status = world
                .completion_service(slot, frame.arg(0), frame.arg(1), frame.arg(2), frame.arg(3))
                .unwrap_or_else(|s| s);
            world.set_result(u64::from(status));
        }
        abi::PROTECTION_KEY_SERVICE => {
            let status = world.protection_key(slot, frame.arg(0), frame.arg(1), frame.arg(2))
                .err().unwrap_or(0);
            world.set_result(u64::from(status));
        }
        abi::JOB_SERVICE => {
            let status = world
                .job_service(slot, frame.arg(0), frame.arg(1), frame.arg(2), frame.arg(3))
                .unwrap_or_else(|s| s);
            world.set_result(u64::from(status));
        }
        abi::POWER_REQUEST_SERVICE => {
            let status = world
                .power_request(slot, frame.arg(0), frame.arg(1), frame.arg(2), frame.arg(3))
                .unwrap_or_else(|s| s);
            world.set_result(u64::from(status));
        }
        abi::PROCESS_POLICY_SERVICE => {
            let status = crate::syscall::memory::policy(world, slot, &frame)
                .unwrap_or_else(|status| status);
            world.set_result(u64::from(status));
        }
        abi::MEMORY_RESIDENCY_SERVICE => {
            let status = crate::syscall::memory::residency(world, slot, &frame);
            world.set_result(u64::from(status.err().unwrap_or(0)));
        }
        abi::CONSOLE_SERVICE => {
            let status = world.console_service(slot, frame.arg(0), frame.arg(1), frame.arg(2))
                .unwrap_or_else(|e| e);
            world.set_result(u64::from(status));
        }
        abi::SELF_PROCESS_SERVICE => {
            let status = world
                .self_process_service(slot, frame.arg(0), frame.arg(1))
                .err()
                .unwrap_or(0);
            world.set_result(u64::from(status));
        }
        // NtWriteVirtualMemory and NtReadVirtualMemory
        0x3a | 0x3f => {
            let copy = if frame.service() == 0x3a {
                World::write_process_memory
            } else {
                World::read_process_memory
            };
            let status = world
                .arg(slot, &frame, 4)
                .map_err(|_| 0xc0000005u32)
                .and_then(|count| {
                    copy(
                        world,
                        slot,
                        frame.arg(0),
                        frame.arg(1),
                        frame.arg(2),
                        frame.arg(3),
                        count,
                    )
                })
                .err()
                .unwrap_or(0);
            world.set_result(u64::from(status));
        }
        abi::AFFINITY_SERVICE => {
            let status = world
                .affinity_service(slot, frame.arg(0), frame.arg(1), frame.arg(2), frame.arg(3))
                .err()
                .unwrap_or(0);
            world.set_result(u64::from(status));
        }
        abi::THREAD_SERVICE => match frame.arg(0) {
            0 => {
                let result = world
                    .create_thread(slot, frame.arg(1), frame.arg(2))
                    .unwrap_or_else(|error| error);
                world.set_result(u64::from(result));
            }
            1 => world.exit_thread(slot, frame.arg(1) as u32 as i32),
            abi::THREAD_TERMINATE => {
                let caller = world.scheduler.current();
                let result =
                    world.terminate_thread_handle(slot, frame.arg(1), frame.arg(2) as u32 as i32);
                if world.scheduler.current() == caller {
                    world.set_result(u64::from(result.err().unwrap_or(0)));
                }
            }
            3 => {
                let task = world.scheduler.current_context_mut().unwrap();
                task.registers.set_result(u64::from(task.error_mode));
            }
            4 => {
                let mode = frame.arg(1);
                let old = world.scheduler.current_context_mut().unwrap().error_mode;
                let status: u32 = if mode & !0x8003 != 0 {
                    0xc000000d
                } else if frame.arg(2) != 0 && world.write(slot, frame.arg(2), &old).is_err() {
                    0xc0000005
                } else {
                    world.scheduler.current_context_mut().unwrap().error_mode = mode as u32;
                    0
                };
                world.set_result(u64::from(status));
            }
            5..=8 => {
                let result = world
                    .tls_call(slot, frame.arg(0), frame.arg(1), frame.arg(2))
                    .unwrap_or_else(|e| e);
                world.set_result(u64::from(result));
            }
            9 | 10 => {
                let caller = world.scheduler.current().unwrap();
                let result = world
                    .suspend_resume(slot, frame.arg(1), frame.arg(0) == 9)
                    .unwrap_or_else(|e| e);
                let task = world.scheduler.context_mut(caller).unwrap();
                task.registers.set_result(u64::from(result));
            }
            11 => {
                let status = world
                    .thread_priority(slot, frame.arg(1), None)
                    .and_then(|priority| {
                        world
                            .write(slot, frame.arg(2), &priority)
                            .map_err(|_| 0xc0000005u32)
                    })
                    .err()
                    .unwrap_or(0);
                world.set_result(u64::from(status));
            }
            12 => {
                let status = world
                    .thread_priority(slot, frame.arg(1), Some(frame.arg(2) as u32 as i32))
                    .err()
                    .unwrap_or(0);
                world.set_result(u64::from(status));
            }
            13 => world.wait_for_loader(slot),
            2 | 18..=30 | 32 => {
                let value = world
                    .thread_information(slot, frame.arg(0), frame.arg(1), frame.arg(2))
                    .unwrap_or_else(|status| status);
                world.set_result(u64::from(value));
            }
            16 => {
                let state = world.thread_execution_state(frame.arg(1) as u32);
                world.set_result(u64::from(state));
            }
            14 | 15 => {
                let request = (frame.arg(0) == 15).then_some(frame.arg(2) as u32);
                let result = world
                    .process_priority(slot, frame.arg(1), request)
                    .unwrap_or_else(|status| status);
                world.set_result(u64::from(result));
            }
            _ => world.set_result(0xc000000d),
        },
        abi::EXCEPTION_SERVICE => {
            let result = match frame.arg(0) {
                0 => world.continue_context(slot, frame.arg(1)),
                1 => world.raise_exception(
                    slot,
                    frame.arg(1),
                    frame.arg(2),
                    frame.arg(3) & 0xff != 0,
                ),
                _ => Err(0xc000000d),
            };
            // Success replaced the caller's context; failure returns a status.
            if let Err(status) = result
                && let Ok(task) = world.scheduler.current_context_mut()
            {
                task.registers.set_result(u64::from(status));
            }
        }
        abi::GUI_SERVICE
            if !crate::syscall::desktop::admitted(world, slot, frame.arg(0)) =>
        {
            world.set_result(u64::MAX);
        }
        abi::GUI_SERVICE => match crate::syscall::desktop::call(world, slot, &frame) {
            Ok(Some(value)) => world.set_result(value),
            Ok(None) => {}
            Err(()) => {
                if world.task_mut(slot).first_refusal(frame.arg(0)) {
                    let _ = writeln!(
                        Serial::emergency(),
                        "deados: GUI refused role={} op={} a={:#x} b={:#x}",
                        world.roles[slot],
                        frame.arg(0),
                        frame.arg(1),
                        frame.arg(2)
                    );
                }
                world.set_result(u64::MAX);
            }
        },
        0x2c => {
            let status = world
                .terminate_process(slot, frame.arg(0), frame.arg(1) as u32 as i32)
                .err()
                .unwrap_or(0);
            // Self termination retires this context. A different target leaves
            // the caller runnable and receives a status in the normal frame.
            if world.scheduler.current().is_some() {
                world.set_result(u64::from(status));
            }
        }
        0x1c6 => {
            let refusal = world.shutdown(slot, frame.arg(0), false);
            world.set_result(refusal.status.into());
        }
        0x0f | 0x12 | 0x12b | 0x16 | 0x17 => {
            let result = crate::syscall::registry::call(world, slot, &frame);
            world.set_result(u64::from(result));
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
            world.set_result(u64::from(result));
        }
        0x19 => {
            let status = crate::syscall::process::query(world, slot, &frame);
            world.set_result(u64::from(status));
        }
        0x18 | 0x1e | abi::MEMORY_PROTECT_SERVICE | abi::MEMORY_QUERY_SERVICE => {
            let status = crate::syscall::memory::call(world, slot, &frame);
            world.set_result(u64::from(status));
        }
        _ => world.set_result(0xc0000002),
    }
}

fn resume_next(held: &mut Held) -> *const Context {
    let (root, context, teb) = World::next(held);
    crate::arch::user::select_user_base(teb);
    unsafe {
        physical::activate(root);
    }
    context
}
