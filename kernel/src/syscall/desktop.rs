//! Capture the selected GUI/provider ABI, validate process-owned user buffers,
//! and dispatch to the USER/GDI, process, object and security owners.
use crate::{
    arch::{physical, user::Context},
    drivers::serial::Serial,
    process::desktop::World,
};
use core::fmt::Write;
#[cfg(feature = "virgl-profile")]
use deados_kernel::graphics::virtio::cadence::Mark;
use deados_abi as abi;
use deados_kernel::{
    executive::ThreadId,
    memory::Access,
    objects::Handle,
    win32k::session::{Error as SessionError, Notification, Source},
};
/// One thread owns desktop input. Additional queues can dispatch posted
/// messages to their own message-only and hidden top-level windows.
/// Identity, screen queries and PCM transport do not acquire the queue.
pub(crate) fn admitted(world: &World, slot: usize, op: u64) -> bool {
    if matches!(
        op,
        abi::GUI_THREAD | abi::WINDOW_INFO | abi::ENUM_WINDOWS | abi::CLOCK | abi::LAST_INPUT_TIME | abi::POINTER_CAPS | abi::GUI_RESOURCES | abi::SPAWN | abi::SCREEN | abi::AUDIO_RENDER | abi::GRAPHICS | abi::COMPOSITOR
            | abi::CREATE | abi::DESTROY | abi::RECEIVE | abi::PEEK_MESSAGE
            | abi::POST | abi::QUEUE_STATUS | abi::LAST_MESSAGE | abi::TIMER | abi::KILL_TIMER
            | abi::WINDOW_RECT | abi::CLIENT_RECT | abi::IS_VISIBLE | abi::WINDOW_GEOMETRY
            | abi::GET_DC | abi::RELEASE_DC | abi::STRETCH_MODE | abi::BLIT | abi::READ_BLIT
            | abi::WINDOW_REGION | abi::FONT_SOURCE | abi::FONT_DETAILS | abi::FONT_MASK | abi::CURRENT_OBJECT
            | abi::SCREEN_DC | abi::DELETE_DISPLAY_DC | abi::TEXT_EXTENT
            | abi::ADD_FONT_FILE | abi::CREATE_FONT | abi::SELECT_FONT | abi::DELETE_OBJECT | abi::STOCK_OBJECT
            | abi::RAW_INPUT | abi::DC_ATTRIBUTES | abi::WIN_EVENT
    ) {
        return true;
    }
    let current = world.scheduler.current().unwrap();
    match world.task(slot).gui_thread {
        Some(owner) => owner == current,
        None => {
            matches!(op, abi::CREATE | abi::RECEIVE | abi::PEEK_MESSAGE)
                || world.scheduler.context(current).unwrap().primary
        }
    }
}

// A rendering subprocess can acquire its own common client DC on a child
// window of its parent. Keep this subset on the same interactive desktop
// and logon, with equal integrity and unrestricted primary tokens.
fn parent_client_dc(world: &mut World, slot: usize, window: u32) -> Result<u32, ()> {
    let process = world
        .processes
        .inspect(world.process_refs[slot].as_ref().ok_or(())?)
        .map_err(|_| ())?;
    let parent = process.parent().ok_or(())?.raw();
    let target = world.pids.iter().position(|&pid| pid == parent).ok_or(())?;
    let host = world
        .processes
        .inspect(world.process_refs[target].as_ref().ok_or(())?)
        .map_err(|_| ())?;
    let source = process.token();
    let dest = host.token();
    if !core::ptr::eq(source, world.effective_token(slot))
        || source.filtered()
        || dest.filtered()
        || source.user() != dest.user()
        || source.session != dest.session
        || source.authentication_id != dest.authentication_id
        || source.integrity() != dest.integrity()
        || !world.interactive_station(slot)
        || !world.interactive_station(target)
        || world.private_desktop(slot)
        || world.private_desktop(target)
    {
        return Err(());
    }
    world
        .gui
        .acquire_child_dc(world.pids[slot], parent, window)
        .map_err(|_| ())
}

/// A process confined to its own windows, by a job or a private desktop,
/// observes only its own events.
fn win_event(world: &mut World, slot: usize, current: ThreadId, a: u64, b: u64, c: u64) -> Result<u64, ()> {
    let source = Source { process: world.pids[slot], thread: current.raw() };
    Ok(match a {
        abi::WIN_EVENT_HOOK => {
            let request: abi::WinEventHook = world.read(slot, b)?;
            let target = world.process_of_thread(request.thread);
            if request.thread != 0 && target.is_none() {
                return Ok(1444);
            }
            let confined = world.private_desktop(slot) || world.job_ui(slot) & 1 != 0;
            if confined
                && request.process != source.process
                && target != Some(slot)
            {
                return Ok(50);
            }
            match world.gui.hook_events(source, request, confined) {
                Ok(id) => u64::from(id),
                Err(SessionError::Capacity) => 8,
                Err(_) => return Err(()),
            }
        }
        abi::WIN_EVENT_UNHOOK => u64::from(
            u32::try_from(b).is_ok_and(|id| world.gui.unhook_events(source.thread, id)),
        ),
        abi::WIN_EVENT_NOTIFY => {
            let notification = Notification {
                code: (b >> 32) as u32,
                window: b as u32,
                object: c as i32,
                child: (c >> 32) as i32,
            };
            // A private desktop has no windows that a hook could observe.
            if !world.private_desktop(slot) && world.job_window_allowed(slot, notification.window) {
                world.gui.notify_event(notification);
            }
            0
        }
        abi::WIN_EVENT_INSTALLED => u64::from(world.gui.event_hooked(b as u32)),
        _ => return Err(()),
    })
}

pub(crate) fn call(world: &mut World, slot: usize, frame: &Context) -> Result<Option<u64>, ()> {
    let owner = world.pids[slot];
    let op = frame.arg(0);
    if world.private_desktop(slot) && !matches!(op,abi::CLOCK|abi::SPAWN|abi::CLOSE|abi::IMAGE_BASE|abi::AUDIO_RENDER){
        world.connect_desktop(slot).map_err(|_|())?;
    }
    // Bound noninteractive desktops have no display/input backend.
    // Never route a private request to the session desktop.
    if world.private_desktop(slot) && !matches!(op,
        abi::CLOCK|abi::SPAWN|abi::CLOSE|abi::IMAGE_BASE|abi::GUI_RESOURCES|abi::AUDIO_RENDER|
        abi::GUI_THREAD|abi::FONT_SOURCE|abi::FONT_DETAILS|abi::QUEUE_STATUS|abi::LAST_MESSAGE|
        abi::RECEIVE|abi::PEEK_MESSAGE|abi::POST|abi::TIMER|abi::KILL_TIMER|abi::SCREEN|abi::WIN_EVENT){
        return Err(())
    }
    let ui=world.job_ui(slot);
    if op==abi::DISPLAY_CHANGE && ui&0x10!=0
        || op==abi::CLIPBOARD_READ && ui&2!=0
        || op==abi::CLIPBOARD_WRITE && ui&4!=0 {return Err(())}
    // Most USER operations already require process ownership. Restrict
    // the session-wide query and activation paths to this job as well.
    if ui&1!=0 && matches!(op,abi::WINDOW_INFO|abi::WINDOW_GEOMETRY|abi::WINDOW_RECT|
        abi::CLIENT_RECT|abi::IS_VISIBLE|abi::WINDOW_REGION|abi::SET_FOREGROUND_WINDOW|
        abi::CHILD_AT_POINT|abi::GET_DC)
        && !world.job_window_allowed(slot,frame.arg(1) as u32){return Err(())}
    if !world.interactive_station(slot)
        && matches!(op, abi::CLIPBOARD_CONTROL | abi::CLIPBOARD_WRITE | abi::CLIPBOARD_READ)
    {
        return Err(());
    }
    let a = frame.arg(1);
    let b = frame.arg(2);
    world.scanout_barrier(owner, op, a, b);
    let c = frame.arg(3);
    if matches!(
        op,
        abi::ENABLE_WINDOW
            | abi::SET_FOCUS
            | abi::SET_CAPTURE
            | abi::WINDOW_RECT
            | abi::BACKGROUND_COLOR
            | abi::STRETCH_MODE
            | abi::BACKGROUND_MODE
            | abi::SET_TITLE
            | abi::FOCUS_RECT
            | abi::WINDOW_PROPERTY
            | abi::READ_PIXEL
            | abi::WRITE_PIXEL
            | abi::DRAW_ICON
            | abi::SOLID_BRUSH_COLOR
            | abi::WINDOW_REGION
            | abi::TEXT_CLIPPED
            | abi::IS_VISIBLE
            | abi::SHOW
            | abi::DESTROY
            | abi::BEGIN_PAINT
            | abi::END_PAINT
            | abi::GET_DC
            | abi::RELEASE_DC
            | abi::CURRENT_OBJECT
            | abi::CLIENT_RECT
            | abi::FILL
            | abi::TEXT
            | abi::TEXT_EXTENT
            | abi::TEXT_DECORATION
            | abi::BLIT
            | abi::READ_BLIT
            | abi::SELECT_FONT
            | abi::DELETE_OBJECT
            | abi::TEXT_COLOR
            | abi::INVALIDATE
            | abi::TIMER
            | abi::KILL_TIMER
            | abi::MOVE_WINDOW
            | abi::TRACK_POPUP
            | abi::CLOSE_ENABLED
            | abi::WINDOW_INFO
            | abi::WINDOW_GEOMETRY
            | abi::CHILD_AT_POINT
            | abi::SET_MENU_BAR
            | abi::MENU_DC
            | abi::REGISTER_HOTKEY
            | abi::UNREGISTER_HOTKEY
            | abi::RAISE_CHILD
            | abi::SET_FOREGROUND_WINDOW
            | abi::CAPTION_ACTIVE
            | abi::CAPTION_ICON
            | abi::CLOSE
    ) && a > u64::from(u32::MAX)
        || op == abi::SELECT_FONT && b > u64::from(u32::MAX)
        || matches!(op, abi::END_PAINT | abi::RELEASE_DC) && b > u64::from(u32::MAX)
    {
        return Err(());
    }
    let current = world.scheduler.current().unwrap();
    let route = world.queue_route(slot, current);
    // A worker can render into another thread's client area. Acquisition
    // and blitting still validate process ownership in the GUI session.
    if route != 0
        && (op == abi::GET_DC && b != 0 && world.gui.window_queue(owner, a as u32) != Some(route)
            || op == abi::RELEASE_DC
                && world.gui.window_from_dc(owner, b as u32) != Ok(Some(a as u32)))
    {
        return Err(());
    }
    if matches!(op, abi::DESTROY | abi::TIMER | abi::KILL_TIMER)
        && a != 0 && world.gui.window_queue(owner, a as u32) != Some(route)
    {
        return Err(());
    }
    if route != 0 && a == 0 && matches!(op, abi::TIMER | abi::KILL_TIMER) {
        return Err(());
    }
    let value = match op {
        abi::RAW_INPUT if matches!(c, 1 | 2) => {
            world.gui.buffered_keyboard(owner, route, c == 2).map_or(0, u64::from)
        }
        abi::RAW_INPUT => match u32::try_from(b) {
            Ok(window) => world
                .gui
                .register_raw_input(owner, a as u16, (a >> 16) as u16, (a >> 32) as u32, window)
                .err()
                .map_or(0, u64::from),
            Err(_) => 1400,
        },
        abi::REGISTER_HOTKEY => {
            if b > u64::from(u32::MAX) {
                return Err(());
            }
            world
                .gui
                .register_hotkey(owner, a as u32, b as u32, c as u32, (c >> 32) as u32)
                .err()
                .map_or(0, u64::from)
        }
        abi::UNREGISTER_HOTKEY => {
            if b > u64::from(u32::MAX) {
                return Err(());
            }
            world
                .gui
                .unregister_hotkey(owner, a as u32, b as u32)
                .err()
                .map_or(0, u64::from)
        }
        abi::CAPTION_ICON => {
            if c != 0 {
                return Err(());
            }
            let icon = if b == 0 {
                None
            } else {
                Some(world.read::<abi::CaptionIcon>(slot, b)?)
            };
            world
                .gui
                .set_caption_icon(owner, a as u32, icon)
                .map_err(|_| ())?;
            world.present_desktop();
            1
        }
        abi::SET_MENU_BAR => {
            if b > 1 {
                return Err(());
            }
            world
                .gui
                .set_menu_bar(owner, a as u32, b != 0)
                .map_err(|_| ())?;
            1
        }
        abi::MENU_DC => world.gui.acquire_menu_dc(owner, a as u32).map_err(|_| ())? as u64,
        abi::ENUM_WINDOWS => {
            if !world.job_window_allowed(slot,c as u32){return Err(())}
            let mut windows = if c == 0 {
                world.gui.enumerate_windows()
            } else {
                world
                    .gui
                    .enumerate_children(u32::try_from(c).map_err(|_| ())?)
                    .map_err(|_| ())?
            };
            if ui&1!=0 {
                let mut count=0;
                for i in 0..windows.len(){
                    let id=windows[i];
                    if id!=0 && world.job_window_allowed(slot,id){
                        windows[count]=id;
                        count+=1;
                    }
                }
                windows[count..].fill(0);
            }
            // Keep the original private provider buffer size valid for
            // callers that do not advertise the larger snapshot capacity.
            if b == 0 {
                let legacy: &[u32; 64] = windows[..64].try_into().unwrap();
                world.write(slot, a, legacy)?;
            } else if b == abi::WINDOW_CAPACITY as u64 {
                world.write(slot, a, &windows)?;
            } else {
                return Err(());
            }
            1
        }
        abi::WINDOW_GEOMETRY => {
            let geometry = world.gui.window_geometry(a as u32).map_err(|_| ())?;
            world.write(slot, b, &geometry)?;
            1
        }
        abi::CURSOR_MOVE => {
            world.warp_pointer(a as i32, b as i32)?;
            1
        }
        abi::CURSOR_SHAPE | abi::CURSOR_COUNT => {
            let result = if op == abi::CURSOR_SHAPE {
                let glyph = if a == 1 { Some(world.read(slot, b)?) } else { None };
                world.gui.select_cursor(owner, a, glyph).map_err(|_| ())?;
                1
            } else {
                u64::from(world.gui.show_cursor(owner, a != 0).map_err(|_| ())? as u32)
            };
            world.sync_cursor_shape().map_err(|_| ())?;
            result
        }
        abi::MOUSE_TRACKING => {
            let request: [u32; 3] = world.read(slot, a)?;
            let now = world.clock.milliseconds();
            let result = world.gui.track(owner, request, now).map_err(|_| ())?;
            if request[1] == 0x40000000 {
                world.write(slot, a, &result)?;
            }
            1
        }
        abi::FLASH_CAPTION => {
            let request: [u32; 4] = world.read(slot, a)?;
            let now = world.clock.milliseconds();
            let result = world.gui.flash(owner, request, now).map_err(|_| ())?;
            world.present_desktop();
            u64::from(result)
        }
        abi::CURSOR_POSITION => {
            world.write(slot, a, &world.gui.cursor_position())?;
            if b == 1 {
                // Return the same resource numbers accepted by CURSOR_SHAPE.
                // A custom glyph has no session-wide USER handle.
                use deados_kernel::win32k::user::Shape;
                match world.gui.cursor_shape() {
                    Shape::Hidden => 0,
                    Shape::Custom(_) => 1,
                    Shape::Arrow => 32512,
                    Shape::IBeam => 32513,
                    Shape::Cross => 32515,
                    Shape::SizeNwse => 32642,
                    Shape::SizeNesw => 32643,
                    Shape::SizeWe => 32644,
                    Shape::SizeNs => 32645,
                }
            } else {
                1
            }
        }
        abi::WINDOW_AT_POINT => u64::from(world.gui.window_at_point((a as i32, b as i32))),
        abi::CHILD_AT_POINT if c <= 7 => {
            let point = (b as i32, (b >> 32) as i32);
            u64::from(
                world
                    .gui
                    .child_at_point(a as u32, point, c as u32)
                    .map_err(|_| ())?,
            )
        }
        abi::WINDOW_INFO if c == abi::WINDOW_NORMAL_BOUNDS => {
            let (normal, minimized, maximized) = world.gui
                .normal_placement(u32::try_from(a).map_err(|_| ())?)
                .map_err(|_| ())?;
            world.write(slot, b, &normal)?;
            u64::from(minimized) * abi::WINDOW_STATE_MINIMIZED
                | u64::from(maximized) * abi::WINDOW_STATE_MAXIMIZED
        }
        abi::WINDOW_INFO if c == abi::WINDOW_CLASS => {
            let class = world.gui.window_class(u32::try_from(a).map_err(|_| ())?).map_err(|_| ())?;
            let mut name = [0u16; abi::CLASS_NAME_UNITS];
            let units = class.len();
            name[..units].copy_from_slice(class);
            world.write(slot, b, &name)?;
            units as u64
        }
        abi::WINDOW_INFO if c == abi::WINDOW_STYLES => {
            let (style, extended) = world.gui
                .window_styles(u32::try_from(a).map_err(|_| ())?)
                .map_err(|_| ())?;
            u64::from(style) | u64::from(extended) << 32
        }
        abi::WINDOW_INFO if c == abi::WINDOW_RESTYLE => {
            let window = u32::try_from(a).map_err(|_| ())?;
            world.gui.restyle(owner, window, u32::try_from(b).map_err(|_| ())?).map_err(|_| ())?;
            1
        }
        abi::WIN_EVENT => win_event(world, slot, current, a, b, c)?,
        abi::WINDOW_INFO => {
            let mut info = world.gui.window_information(a as u32).map_err(|_| ())?;
            info.tid = match world.gui.window_queue(info.pid, a as u32) {
                Some(tid) if tid != 0 => tid,
                _ => world.thread_of_pid(info.pid).ok_or(())?,
            };
            world.write(slot, b, &info)?;
            1
        }
        abi::FOREGROUND_WINDOW => {
            let id=world.gui.foreground_window();
            if world.job_window_allowed(slot,id){u64::from(id)}else{0}
        }
        abi::RAISE_CHILD => {
            world.gui.raise_child(owner, a as u32).map_err(|_| ())?;
            1
        }
        abi::SET_FOREGROUND_WINDOW => {
            let success = world
                .gui
                .set_foreground_window(owner, a as u32)
                .map_err(|_| ())?;
            if success {
                world.present_desktop();
            }
            u64::from(success)
        }
        abi::CAPTION_ACTIVE => {
            if b > 1 || c > 1 {
                return Err(());
            }
            world
                .gui
                .caption_activation(owner, a as u32, b != 0, c != 0)
                .map_err(|_| ())?;
            if c != 0 {
                world.present_desktop();
            }
            1
        }
        abi::CLOSE_ENABLED => {
            if b > 1 {
                return Err(());
            }
            world
                .gui
                .close_enabled(owner, a as u32, b != 0)
                .map_err(|_| ())?;
            world.present_desktop();
            1
        }
        abi::TRACK_POPUP => {
            if b > u64::from(u32::MAX) {
                return Err(());
            }
            world
                .gui
                .track_popup(owner, a as u32, b as u32)
                .map_err(|_| ())?;
            1
        }
        abi::CLASS_DOUBLE_CLICKS if (1..=abi::WINDOW_CAPACITY as u64).contains(&b) && c <= 1 => {
            let mut ids = [0u32; abi::WINDOW_CAPACITY];
            let ids = &mut ids[..b as usize];
            for (i, id) in ids.iter_mut().enumerate() {
                *id = world.read(slot, a.checked_add((i * 4) as u64).ok_or(())?)?;
            }
            world
                .gui
                .class_double_clicks(owner, ids, c != 0)
                .map_err(|_| ())?;
            1
        }
        abi::MOVE_WINDOWS if (1..=abi::MAX_MOVES as u64).contains(&b) => {
            let mut list = [abi::Placement::default(); abi::MAX_MOVES];
            let moves = &mut list[..b as usize];
            for (i, item) in moves.iter_mut().enumerate() {
                let offset = (i * size_of::<abi::Placement>()) as u64;
                *item = world.read(slot, a.checked_add(offset).ok_or(())?)?;
            }
            world.gui.move_windows(owner, moves).map_err(|_| ())?;
            world.present_desktop();
            1
        }
        abi::MOVE_WINDOW => {
            let packet: abi::MoveWindow = world.read(slot, b)?;
            world
                .gui
                .move_window(owner, a as u32, packet)
                .map_err(|_| ())?;
            world.present_desktop();
            if crate::init::trace_gui() {
                let rect = world.gui.window_rect(owner, a as u32).map_err(|_| ())?;
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: window geometry hwnd={a} rect={},{},{},{} moved=true",
                    rect.left,
                    rect.top,
                    rect.right,
                    rect.bottom
                );
            }
            1
        }
        abi::CLIPBOARD_CONTROL => {
            if matches!(a, abi::CLIP_SEQUENCE | abi::CLIP_HAS_TEXT | abi::CLIP_OWNER) {
                let clip = &world.gui.clipboard;
                return Ok(Some(if ui & 2 != 0 {
                    0
                } else if a == abi::CLIP_OWNER {
                    let window = clip.owner_window();
                    if world.job_window_allowed(slot, window) { u64::from(window) } else { 0 }
                } else if a == abi::CLIP_SEQUENCE {
                    u64::from(clip.sequence())
                } else {
                    u64::from(clip.text().is_some())
                }));
            }
            if ui&2!=0 && a==abi::CLIP_ACCESS ||
                ui&4!=0 && matches!(a,abi::CLIP_EMPTY|abi::CLIP_PUBLISH) ||
                a==abi::CLIP_OPEN && !world.job_window_allowed(slot,b as u32) {return Ok(Some(5))}
            let window = u32::try_from(b).map_err(|_| ())?;
            if world.scheduler.current().map(|tid| tid.raw()) != world.thread_of_pid(owner) {
                50
            } else if a == abi::CLIP_OPEN && window != 0
                && world.gui.window_information(window).is_err() {
                1400
            } else {
                u64::from(world.gui.clipboard.control(owner, a, window))
            }
        }
        abi::CLIPBOARD_WRITE => {
            if !world.gui.clipboard.permits(owner, c != 0, true) {
                return Err(());
            }
            use deados_kernel::win32k::user::clipboard::CAPACITY;
            if b >= CAPACITY as u64 || a & 1 != 0 {
                return Err(());
            }
            let mut captured = [0u16; CAPACITY];
            let bytes = unsafe {
                core::slice::from_raw_parts_mut(captured.as_mut_ptr().cast::<u8>(), b as usize * 2)
            };
            world.capture_user(slot, a, bytes).map_err(|_| ())?;
            world.gui.clipboard.replace(&captured[..b as usize])?;
            1
        }
        abi::CLIPBOARD_READ => {
            if !world.gui.clipboard.permits(owner, c != 0, false) {
                return Err(());
            }
            let Some(text) = world.gui.clipboard.text() else {
                return Ok(Some(0));
            };
            let required = text.len();
            if a != 0 && b >= required as u64 {
                if a & 1 != 0 {
                    return Err(());
                }
                world.prepare_user_write(slot, a, (required * 2) as u64)?;
                let text = world
                    .gui
                    .clipboard
                    .text()
                    .expect("retained clipboard contents");
                let bytes = unsafe {
                    core::slice::from_raw_parts(text.as_ptr().cast::<u8>(), required * 2)
                };
                physical::write_user(world.task(slot).space.as_ref().unwrap(), a, bytes)
                    .map_err(|_| ())?;
            }
            required as u64
        }
        abi::KILL_TIMER => u64::from(
            world
                .gui
                .kill_timer(owner, route, a as u32, b)
                .map_err(|_| ())?,
        ),
        abi::IS_VISIBLE => u64::from(world.gui.is_visible(owner, a as u32).map_err(|_| ())?),
        abi::TEXT_CLIPPED => {
            let packet: abi::ClippedText = world.read(slot, b)?;
            let text = world.text(slot, packet.text.text, packet.text.units as usize)?;
            world
                .gui
                .text_clipped(
                    owner,
                    a as u32,
                    packet.text.x,
                    packet.text.y,
                    &text[..packet.text.units as usize],
                    packet.clip,
                )
                .map_err(|_| ())?;
            1
        }
        abi::SET_TITLE => {
            let text = world.text(slot, b, c as usize)?;
            world
                .gui
                .set_title(owner, a as u32, &text[..c as usize])
                .map_err(|_| ())?;
            world.present_desktop();
            1
        }
        abi::WINDOW_PROPERTY => world.window_property(slot, a as u32, b, c)?,
        abi::READ_PIXEL | abi::WRITE_PIXEL => {
            let value = (op == abi::WRITE_PIXEL).then_some(c as u32);
            u64::from(
                world
                    .gui
                    .pixel(owner, a as u32, (b as i32, (b >> 32) as i32), value)
                    .map_err(|_| ())?,
            )
        }
        // Selection probes generic handles that may also denote a font.
        abi::SOLID_BRUSH_COLOR if b == 1 => world.gui.brush_color(owner, a as u32).map_or(u64::MAX, u64::from),
        abi::SOLID_BRUSH_COLOR => {
            u64::from(world.gui.brush_color(owner, a as u32).map_err(|_| ())?)
        }
        abi::WINDOW_REGION if c == 2 => {
            let pid = world.gui.window_information(a as u32).map_err(|_| ())?.pid;
            if let Some(rect) = world.gui.window_region(pid, a as u32).map_err(|_| ())? {
                world.write(slot, b, &rect)?;
                1
            } else {
                0
            }
        }
        abi::WINDOW_REGION if c <= 1 && route == 0 => {
            let rect = if b == 0 {
                None
            } else {
                Some(world.read::<abi::Rect>(slot, b)?)
            };
            world
                .gui
                .set_window_region(owner, a as u32, rect)
                .map_err(|_| ())?;
            if c != 0 {
                world.present_desktop();
            }
            1
        }
        abi::DRAW_ICON => {
            let icon = world.read::<abi::CaptionIcon>(slot, c)?;
            world
                .gui
                .draw_icon(owner, a as u32, (b as i32, (b >> 32) as i32), &icon)
                .map_err(|_| ())?;
            1
        }
        abi::FOCUS_RECT => {
            let rect: abi::Rect = world.read(slot, b)?;
            world
                .gui
                .focus_rect(owner, a as u32, rect)
                .map_err(|_| ())?;
            1
        }
        abi::GET_FOCUS => u64::from(world.gui.get_focus(owner)),
        abi::ADD_FONT_FILE => {
            let bytes = world.font_file(slot, a).ok_or(())?;
            u64::from(world.gui.add_font_file(owner, u32::try_from(b).map_err(|_| ())?, bytes))
        }
        abi::FONT_MASK => {
            let font = u32::try_from(a).map_err(|_| ())?;
            let packet: abi::Text = world.read(slot, b)?;
            let units = packet.units as usize;
            let text = world.text(slot, packet.text, units)?;
            let mut tile: abi::FontMask = [0; abi::MASK_WIDTH * abi::MASK_HEIGHT];
            world.gui.font_mask(owner, font, &text[..units], (packet.x, packet.y), &mut tile)
                .map_err(|_| ())?;
            world.copy_to_user(slot, c, &tile)?;
            1
        }
        abi::FONT_SOURCE => {
            let bytes = world.gui.outline_data(u32::try_from(a).map_err(|_| ())?).ok_or(())?;
            if b != 0 {
                if c < bytes.len() as u64 {
                    return Err(());
                }
                world.copy_to_user(slot, b, bytes)?;
            }
            bytes.len() as u64
        }
        abi::FONT_DETAILS => {
            let font = u32::try_from(a).map_err(|_| ())?;
            let entry = u32::try_from(b).map_err(|_| ())?;
            let info = world.gui.font_details(owner, font, entry).map_err(|_| ())?;
            world.write(slot, c, &info)?;
            1
        }
        abi::DC_BACKGROUND => u64::from(world.gui.dc_background(owner, u32::try_from(a).map_err(|_| ())?).map_err(|_| ())?),
        abi::FONT_EXTENT => {
            if a > u64::from(u32::MAX) {
                return Err(());
            }
            let packet: abi::Text = world.read(slot, b)?;
            let text = world.text(slot, packet.text, packet.units as usize)?;
            let size = world
                .gui
                .font_extent(owner, a as u32, &text[..packet.units as usize])
                .map_err(|_| ())?;
            world.write(slot, c, &size)?;
            1
        }
        abi::SET_FOCUS => u64::from(
            match b {
                0 => world.gui.set_focus(owner, a as u32),
                1 => world.gui.set_focus_inline(owner, a as u32),
                _ => return Err(()),
            }
            .map_err(|_| ())?,
        ),
        abi::GET_CAPTURE => u64::from(world.gui.get_capture(owner)),
        abi::SET_CAPTURE => u64::from(
            match b {
                0 => world.gui.set_capture(owner, a as u32),
                1 => world.gui.set_capture_inline(owner, a as u32),
                _ => return Err(()),
            }
            .map_err(|_| ())?,
        ),
        abi::RELEASE_CAPTURE => u64::from(
            match b {
                0 => world.gui.release_capture(owner),
                1 => world.gui.release_capture_inline(owner),
                _ => return Err(()),
            }
            .map_err(|_| ())?,
        ),
        abi::KEY_STATE => u64::from(world.gui.key_state(owner, a as u32) as u16),
        abi::KEYBOARD_STATE if b == 1 => {
            let keys = world.read::<[u8; 256]>(slot, a)?;
            world.gui.set_keyboard_state(owner, &keys);
            1
        }
        abi::KEYBOARD_STATE if b == 0 => {
            let keys = world.gui.keyboard_state(owner);
            u64::from(world.copy_to_user(slot, a, &keys).is_ok())
        }
        abi::ASYNC_KEY_STATE => u64::from(world.gui.async_key_state(a as u32) as u16),
        // Any process on the desktop can read the bounds of its windows.
        abi::WINDOW_RECT => {
            let rect = world.gui.window_geometry(a as u32).map_err(|_| ())?.bounds;
            world.write(slot, b, &rect)?;
            1
        }
        abi::BACKGROUND_COLOR => u64::from(
            world
                .gui
                .background_color(owner, a as u32, b as u32)
                .map_err(|_| ())?,
        ),
        abi::DC_ATTRIBUTES => {
            let id = u32::try_from(a).map_err(|_| ())?;
            match c {
                0 => {
                    let state = world.gui.dc_attributes(owner, id).map_err(|_| ())?;
                    world.write(slot, b, &state)?;
                }
                1 => {
                    let state = world.read(slot, b)?;
                    world.gui.restore_attributes(owner, id, state).map_err(|_| ())?;
                }
                _ => return Err(()),
            }
            1
        }
        abi::STRETCH_MODE => u64::from(world.gui.stretch_mode(owner, a as u32, b).map_err(|_| ())?),
        abi::BACKGROUND_MODE => u64::from(
            world
                .gui
                .background_mode(owner, a as u32, b as u32)
                .map_err(|_| ())?,
        ),
        abi::POINTER_CAPS => world.pointer_caps(),
        // USER32 can identify a fixed scanout separately from its active
        // desktop dimensions. A programmable adapter has no fixed target.
        abi::SCREEN if a == 2 && world.display.virgl() => 3,
        abi::SCREEN if a == 2 && world.display.virtio_gpu() => 2,
        abi::SCREEN if a == 2 => u64::from(world.display.intel_panel()),
        abi::SCREEN if a == abi::SCREEN_APPEARANCE => world.gui.appearance() as u64,
        abi::SCREEN if a == abi::SCREEN_DIAGNOSTICS => {
            if c != size_of::<abi::DisplayDiagnostics>() as u64 || b & 3 != 0 || b == 0 {
                return Ok(Some(0));
            }
            let snapshot = world.display.diagnostics();
            u64::from(world.write(slot, b, &snapshot).is_ok())
        }
        abi::SCREEN if a == 1 => {
            let (w,h) = world.display.fixed_target().unwrap_or_default();
            u64::from(w) | (u64::from(h) << 32)
        }
        abi::SCREEN => {
            let (w, h) = world.display.dimensions();
            u64::from(w) | (u64::from(h) << 32)
        }
        abi::DISPLAY_MODE => {
            let Some((w, h)) = usize::try_from(a)
                .ok()
                .and_then(|i| world.display.enum_mode(i))
            else {
                return Ok(Some(u64::MAX));
            };
            u64::from(w) | (u64::from(h) << 32)
        }
        abi::DISPLAY_CHANGE => {
            if a > u32::MAX as u64 || b > u32::MAX as u64 || c > 1 {
                return Err(());
            }
            let (w, h) = (a as u32, b as u32);
            if !world.display.supports(w, h) {
                return Ok(Some((-2i64) as u64));
            }
            if c == 1 || (world.display.online() && world.display.dimensions() == (w, h)) {
                return Ok(Some(0));
            }
            if !world.gui.can_change_display() {
                return Ok(Some(u64::MAX));
            }
            world.cursor.hide(&mut world.display).map_err(|_| ())?;
            world.invalidate_desktop();
            if !world.display.change_mode(w, h) {
                world.present_desktop();
                return Ok(Some(u64::MAX));
            }
            world
                .cursor
                .resize(w, h)
                .expect("admitted display geometry");
            world
                .gui
                .change_display(w, h)
                .expect("preflight display notifications");
            world.present_desktop();
            let _ = writeln!(
                Serial::emergency(),
                "deados: display mode changed {w}x{h}x32"
            );
            0
        }
        abi::IMAGE_BASE => world
            .processes
            .inspect(world.process_refs[slot].as_ref().unwrap())
            .unwrap()
            .image()
            .base(),
        abi::CREATE => {
            let packet: abi::Create = world.read(slot, a)?;
            if packet.parent as u32!=u32::MAX-2 && !world.job_window_allowed(slot,packet.parent as u32){
                return Err(())
            }
            let text = world.text(slot, packet.title, packet.title_units as usize)?;
            // A longer name is unavailable to other threads, but valid.
            let class_units = packet.class_units as usize;
            let class = if class_units <= abi::CLASS_NAME_UNITS {
                Some(world.text(slot, packet.class_name, class_units)?)
            } else {
                None
            };
            let id = world
                .gui
                .create_for_thread(owner, route, current.raw(), packet, &text[..packet.title_units as usize])
                .map_err(|error| {
                    if crate::init::trace_loader() {
                        let _ = writeln!(
                            Serial::emergency(),
                            "deados: create refused pid={owner} {error:?} at={},{} size={}x{} style={:#x} parent={:#x}",
                            packet.x, packet.y, packet.width, packet.height, packet.style, packet.parent
                        );
                    }
                })?;
            if let Some(class) = class {
                world.gui.name_class(owner, id, &class[..class_units]).map_err(|_| ())?;
            }
            if route == 0 {
                world.task_mut(slot).gui_thread = Some(current);
            } else {
                world.scheduler.current_context_mut().unwrap().auxiliary_queue = true;
            }
            let _ = writeln!(
                Serial::emergency(),
                "deados: window created role={} pid={owner} hwnd={id}",
                world.roles[slot]
            );
            let rect = world.gui.window_rect(owner, id).map_err(|_| ())?;
            let _ = writeln!(
                Serial::emergency(),
                "deados: window geometry hwnd={id} rect={},{},{},{} parent={} style={:x}",
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                packet.parent,
                packet.style
            );
            id as u64
        }
        abi::ENABLE_WINDOW => {
            if b > 1 {
                return Err(());
            }
            u64::from(world.gui.enable(owner, a as u32, b != 0).map_err(|_| ())?)
        }
        abi::SHOW => {
            let previous = match c {
                0 => world.gui.show_from(owner, a as u32, b as u32),
                1 if matches!(b, 1 | 3 | 4 | 9) => world.gui.show_inline(owner, a as u32, b as u32),
                2 if b == 4 => {
                    let changed = world.gui.raise_visible(owner, a as u32).map_err(|_| ())?;
                    if changed {
                        world.present_desktop();
                    }
                    return Ok(Some(u64::from(changed)));
                }
                _ => return Err(()),
            }.map_err(|_| ())?;
            world.present_desktop();
            let _ = writeln!(
                Serial::emergency(),
                "deados: window show role={} hwnd={a} mode={b}",
                world.roles[slot]
            );
            u64::from(previous)
        }
        abi::DESTROY if b <= 1 => {
            let private = world.gui.private_dc(owner, a as u32);
            world.gui.destroy_tree(owner, a as u32, b == 0).map_err(|_| ())?;
            world.retire_properties();
            world.present_desktop();
            let _ = writeln!(
                Serial::emergency(),
                "deados: window destroyed role={} pid={owner} hwnd={a}",
                world.roles[slot]
            );
            // The provider owns any style data indexed by the retired DC.
            1 | (u64::from(private.unwrap_or(0)) << 32)
        }
        abi::GUI_RESOURCES if a <= 1 => u64::from(world.gui.resources(owner, a == 1)),
        abi::LAST_INPUT_TIME => u64::from(world.gui.last_input_time()),
        abi::QUEUE_STATUS => u64::from(
            world.gui.thread_status(owner, route, a as u32) | world.gui.event_status(current.raw(), a as u32),
        ),
        abi::LAST_MESSAGE => world.scheduler.context(current).map_err(|_| ())?.last_message,
        abi::GUI_THREAD => u64::from(world.thread_of_pid(owner).ok_or(())?),
        abi::RECEIVE | abi::PEEK_MESSAGE => {
            let filter: abi::MessageFilter = if c == 0 {
                abi::MessageFilter::default()
            } else {
                world.read(slot, c)?
            };
            let peek = op == abi::PEEK_MESSAGE;
            let space = world.task(slot).space.as_ref().unwrap();
            let public_size = if frame.is_compat() { 28 } else { 48 };
            if !space.permits(a, size_of::<abi::Message>() as u64, Access::Write)
                || !space.permits(b, public_size, Access::Write) {
                return Err(());
            }
            if route == 0 {
                world.task_mut(slot).gui_thread = Some(current);
            } else {
                world.scheduler.current_context_mut().unwrap().auxiliary_queue = true;
            }
            #[cfg(feature = "virgl-profile")]
            if route == 0 && !peek && let Some(gpu) = world.display.gpu.as_mut() {
                gpu.cadence().receive(owner, crate::drivers::clock::stamp);
            }
            let remove = !peek || filter.flags & 1 != 0;
            if let Some(message) = world.gui.next_message(owner, route, current.raw(), filter, remove) {
                world.write(slot, a, &message)?;
                #[cfg(feature = "virgl-profile")]
                if remove {
                    world.paint_message(owner, &message);
                }
                world.scheduler.current_context_mut().unwrap().record_message(&message);
                u64::from(peek || !crate::process::desktop::quits(&message))
            } else if peek {
                0
            } else {
                world.scheduler.current_context_mut().unwrap().pending =
                    Some(crate::process::desktop::Pending::Message(a, filter));
                let tid = world.scheduler.current().unwrap();
                world.scheduler.wait_current(u64::from(tid.raw())).unwrap();
                return Ok(None);
            }
        }
        abi::POST => {
            let message: abi::Message = world.read(slot, a)?;
            if message.padding != 0 && (message.padding != abi::ASYNC_SHOW
                || message.window == 0 || message.message != 0 || message.wparam > 9) {
                return Err(());
            }
            if world.private_desktop(slot) && message.window!=0{return Err(())}
            if !world.job_window_allowed(slot,message.window as u32){return Err(())}
            world.gui.post_from(owner, route, message).map_err(|_| ())?;
            if route == 0 {
                world.task_mut(slot).gui_thread = Some(current);
            } else {
                world.scheduler.current_context_mut().unwrap().auxiliary_queue = true;
            }
            1
        }
        abi::BEGIN_PAINT => {
            #[cfg(feature = "virgl-profile")]
            world.paint_mark(owner, a as u32, Mark::Begin);
            let dc = world.gui.acquire_paint_dc(owner, a as u32).map_err(|_| ())?;
            #[cfg(feature = "virgl-profile")]
            world.paint_mark(owner, a as u32, Mark::Acquired);
            u64::from(dc)
        }
        abi::END_PAINT | abi::RELEASE_DC => {
            let painting = op == abi::END_PAINT;
            let dc = b as u32;
            let (publish, retained) = if painting {
                let result = world.end_scanout(owner, dc);
                world.gui.finish_scanout(owner, dc, result)
            } else {
                world.gui.finish_dc(owner, dc, false)
            }.map_err(|_| ())?;
            if publish {
                world.present_desktop();
            }
            #[cfg(feature = "virgl-profile")]
            if painting {
                world.paint_mark(owner, a as u32, Mark::Finished);
            }
            if painting && crate::init::trace_gui() {
                let _ = writeln!(
                    Serial::emergency(),
                    "deados: paint role={} hwnd={a}",
                    world.roles[slot]
                );
            }
            1 + u64::from(retained)
        }
        abi::SCREEN_DC if a <= 1 => world.gui.screen_dc(owner, a == 1).map_err(|_| ())? as u64,
        abi::SCREEN_DC if a == 2 => {
            world.gui.release_screen_dc(owner, u32::try_from(b).map_err(|_| ())?).map_err(|_| ())?;
            1
        }
        abi::SCREEN_DC if a == 3 => {
            let window = world.gui
                .window_from_dc(owner, u32::try_from(b).map_err(|_| ())?)
                .map_err(|_| ())?.ok_or(())?;
            #[cfg(feature = "virgl-profile")]
            world.paint_mark(owner, window, Mark::DcLookup);
            u64::from(window)
        }
        abi::DELETE_DISPLAY_DC => {
            world.gui.delete_display_dc(owner, u32::try_from(a).map_err(|_| ())?).map_err(|_| ())?;
            1
        }
        abi::GET_DC if b == 2 => world.gui.acquire_cached_dc(owner, a as u32).map_err(|_| ())? as u64,
        abi::GET_DC if b == 1 => world.gui.acquire_window_dc(owner, a as u32).map_err(|_| ())? as u64,
        abi::GET_DC if b == 0 => match world.gui.acquire_dc(owner, a as u32) {
            Ok(id) => u64::from(id),
            Err(deados_kernel::win32k::session::Error::Owner) => {
                u64::from(parent_client_dc(world, slot, a as u32)?)
            }
            Err(_) => return Err(()),
        },
        abi::STOCK_OBJECT => {
            let index = u32::try_from(a).map_err(|_| ())?;
            world.gui.stock_object(index).map_err(|_| ())? as u64
        }
        abi::CURRENT_OBJECT => {
            let kind = u32::try_from(b).map_err(|_| ())?;
            world
                .gui
                .current_object(owner, a as u32, kind)
                .map_err(|_| ())? as u64
        }
        abi::CLIENT_RECT => {
            let area = world.gui.window_geometry(a as u32).map_err(|_| ())?.client;
            let rect = abi::Rect { left: 0, top: 0, right: area.right - area.left, bottom: area.bottom - area.top };
            world.write(slot, b, &rect)?;
            1
        }
        abi::FILL => {
            let fill: abi::Fill = world.read(slot, b)?;
            if fill.brush > u64::from(u32::MAX) {
                return Err(());
            }
            world
                .gui
                .fill(owner, a as u32, fill.rect, fill.brush as u32)
                .map_err(|_| ())?;
            1
        }
        abi::TEXT => {
            let packet: abi::Text = world.read(slot, b)?;
            let text = world.text(slot, packet.text, packet.units as usize)?;
            world
                .gui
                .text(
                    owner,
                    a as u32,
                    packet.x,
                    packet.y,
                    &text[..packet.units as usize],
                )
                .map_err(|_| ())?;
            1
        }
        abi::TEXT_DECORATION => {
            let value = world.gui.text_decoration(owner, a as u32).map_err(|_| ())?;
            world.write(slot, b, &value)?;
            1
        }
        abi::TEXT_EXTENT => {
            let packet: abi::Text = world.read(slot, b)?;
            let text = world.text(slot, packet.text, packet.units as usize)?;
            let size = world
                .gui
                .text_extent(owner, a as u32, &text[..packet.units as usize])
                .map_err(|_| ())?;
            world.write(slot, c, &size)?;
            1
        }
        abi::READ_BLIT => {
            let packet: abi::Blit = world.read(slot, b)?;
            if !(1..=8192).contains(&packet.width)
                || !(1..=8192).contains(&packet.height)
                || packet.stride != packet.width * 4
                || packet.bottom_up != 0
                || packet.y < 0
            {
                return Err(());
            }
            let bytes = u64::from(packet.stride) * u64::from(packet.height);
            if bytes > 4 * 1024 * 1024 {
                return Err(());
            }
            let last = packet.y.checked_add(packet.height as i32 - 1).ok_or(())?;
            world.gui.read_dc_row(owner, a as u32, packet.x, last, packet.width).map_err(|_| ())?;
            world.prepare_user_write(slot, packet.pixels, bytes)?;
            let space = world.task(slot).space.as_ref().unwrap();
            for row in 0..packet.height {
                let data = world.gui.read_dc_row(
                    owner, a as u32, packet.x, packet.y + row as i32, packet.width,
                ).map_err(|_| ())?;
                let dest = packet.pixels + u64::from(row) * u64::from(packet.stride);
                physical::write_user(space, dest, data).map_err(|_| ())?;
            }
            1
        }
        abi::BLIT => {
            let packet: abi::Blit = world.read(slot, b)?;
            world
                .gui
                .current_object(owner, a as u32, 6)
                .map_err(|_| ())?;
            if packet.width == 0
                || packet.width > 8192
                || packet.height == 0
                || packet.height > 8192
                || packet.stride != packet.width * 4
                || packet.bottom_up > 1
                || packet.x.unsigned_abs() > 8192
                || packet.y.unsigned_abs() > 8192
                || packet.x + packet.width as i32 > 8192
                || packet.y + packet.height as i32 > 8192
            {
                return Err(());
            }
            let bytes = u64::from(packet.stride) * u64::from(packet.height);
            if bytes > 4 * 1024 * 1024
                || !world.task(slot).space.as_ref().unwrap().permits(
                    packet.pixels,
                    bytes,
                    Access::Read,
                )
            {
                return Err(());
            }
            let mut pixels = [0u32; 256];
            for row in 0..packet.height {
                let source_row = if packet.bottom_up == 0 {
                    row
                } else {
                    packet.height - 1 - row
                };
                for x in (0..packet.width).step_by(256) {
                    let count = (packet.width - x).min(256) as usize;
                    let buffer = unsafe {
                        core::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), count * 4)
                    };
                    world
                        .capture_user(
                            slot,
                            packet.pixels
                                + u64::from(source_row) * u64::from(packet.stride)
                                + u64::from(x) * 4,
                            buffer,
                        )
                        .map_err(|_| ())?;
                    world
                        .gui
                        .blit_row(
                            owner,
                            a as u32,
                            packet.x + x as i32,
                            packet.y + row as i32,
                            &pixels[..count],
                        )
                        .map_err(|_| ())?;
                }
            }
            if world.gui.publish_blit(owner, a as u32).map_err(|_| ())? {
                world.present_desktop();
            }
            u64::from(packet.height)
        }
        abi::CREATE_FONT => {
            let logical: abi::LogicalFont = world.read(slot, a)?;
            let handle = world.gui.create_font(owner, &logical).map_err(|_| ())?;
            let _ = writeln!(
                Serial::emergency(),
                "deados: logical font pid={owner} weight={} handle={handle}",
                logical.weight
            );
            u64::from(handle)
        }
        abi::CREATE_BRUSH => world.gui.create_gdi(owner, 2, a as u32).map_err(|_| ())? as u64,
        abi::SELECT_FONT => world
            .gui
            .select_font(owner, a as u32, b as u32)
            .map_err(|_| ())? as u64,
        abi::DELETE_OBJECT => {
            world.gui.delete_gdi(owner, a as u32).map_err(|_| ())?;
            1
        }
        abi::TEXT_COLOR => world
            .gui
            .text_color(owner, a as u32, b as u32)
            .map_err(|_| ())? as u64,
        abi::PAINT_STATE => {
            let window = u32::try_from(a).map_err(|_| ())?;
            let full = world.gui.paint_state(owner, window, b).map_err(|_| ())?;
            #[cfg(feature = "virgl-profile")]
            match b {
                1 => world.paint_mark(owner, window, Mark::Invalidate),
                2 => world.paint_mark(owner, window, Mark::Validated),
                _ => {}
            }
            u64::from(full)
        }
        abi::REPARENT => {
            let previous = world
                .gui
                .reparent(
                    owner,
                    u32::try_from(a).map_err(|_| ())?,
                    u32::try_from(b).map_err(|_| ())?,
                )
                .map_err(|_| ())?;
            world.present_desktop();
            u64::from(previous)
        }
        abi::INPUT_LINK if c == 2 => u64::from(
            world
                .gui
                .shares_input(owner, u32::try_from(a).map_err(|_| ())?),
        ),
        abi::INPUT_LINK => {
            let pid = |tid| {
                world
                    .pids
                    .iter()
                    .copied()
                    .find(|&p| p != 0 && world.thread_of_pid(p).map(u64::from) == Some(tid))
            };
            match (pid(a), pid(b)) {
                (Some(x), Some(y)) if (x == owner || y == owner) && c <= 1 => {
                    match world.gui.link_input(x, y, c != 0) {
                        Ok(()) => 0,
                        Err(deados_kernel::win32k::session::Error::Capacity) => 50,
                        Err(_) => 87,
                    }
                }
                _ => 87,
            }
        }
        abi::SHELL_HOST => match a {
            0 => u64::from(
                world
                    .gui
                    .register_shell(
                        owner,
                        u32::try_from(b).map_err(|_| ())?,
                        u32::try_from(c).map_err(|_| ())?,
                    )
                    .is_ok(),
            ),
            1 => world.gui.shell_count(owner).unwrap_or(0) as u64,
            2 => {
                let pixels = world.gui.shell_icon(owner, b as usize).map_err(|_| ())?;
                world.write(slot, c, &pixels)?;
                1
            }
            3 => u64::from(
                world
                    .gui
                    .shell_click(owner, b as usize, u32::try_from(c).map_err(|_| ())?)
                    .is_ok(),
            ),
            4 => {
                let path = world.gui.shell_selection(owner).map_err(|_| ())?;
                world.write(slot, b, &path)?;
                world.gui.finish_selection(owner).map_err(|_| ())?;
                1
            }
            abi::SHELL_DESKTOP if c == 0 && b == 0 => {
                let id = world.gui.shell_desktop();
                if world.job_window_allowed(slot, id) { u64::from(id) } else { 0 }
            }
            abi::SHELL_DESKTOP if c == 0 => u64::from(
                world.gui.register_shell_desktop(owner, u32::try_from(b).map_err(|_| ())?).is_ok(),
            ),
            abi::SHELL_APPEARANCE if c == 0 => {
                if let Some(appearance) = abi::Appearance::from_id(b)
                    && world.gui.set_appearance(owner, appearance).is_ok()
                {
                    world.present_desktop();
                    1
                } else {
                    0
                }
            }
            abi::SHELL_POS => {
                let rect = world.gui.taskbar().map_err(|_| ())?;
                world.write(slot, b, &rect)?;
                1
            }
            abi::SHELL_SELECT => {
                let path = world.read(slot, b)?;
                u64::from(world.gui.shell_select(path).is_ok())
            }
            abi::SHELL_REFRESH => u64::from(world.gui.shell_refresh().is_ok()),
            abi::SHELL_TASK_ICON => {
                let id = u32::try_from(b).map_err(|_| ())?;
                if let Some(pixels) = world.gui.task_icon(owner, id).map_err(|_| ())? {
                    world.write(slot, c, &pixels)?;
                    1
                } else {
                    0
                }
            }
            abi::SHELL_INSTALL if world.roles[slot] == 0 => {
                world.gui.shell_count(owner).map_err(|_| ())?;
                match b {
                    0 => u64::from(world.devices.partitions.live()),
                    1 => {
                        let query: abi::InstallTarget = world.read(slot, c)?;
                        if let Some(target) = world.devices.partitions.target(query.slot) {
                            world.write(slot, c, &target)?;
                            1
                        } else {
                            0
                        }
                    }
                    2 | 3 => {
                        let target = world.read(slot, c)?;
                        // Zero means failure. 1..=101 encodes percent + 1.
                        world.install(target, b == 2)
                            .map_or(0, |percent| u64::from(percent) + 1)
                    }
                    _ => return Err(()),
                }
            }
            abi::SHELL_USB_DRIVES if b == 0 && c == 0 => {
                world.gui.shell_count(owner).map_err(|_| ())?;
                world.storage.as_ref().map_or(0, |storage| {
                    u64::from(world.devices.mounted_usb_drives(storage))
                })
            }
            abi::SHELL_BLUETOOTH => {
                world.gui.shell_count(owner).map_err(|_| ())?;
                if b == 7 {
                    u64::from(world.stereo.as_mut().is_some_and(|s| s.volume(3, 0).is_some()))
                } else if b == 3 && c >> 48 == 3 && world.devices.audio.as_ref().is_some_and(|(_, a)| a.claimed()) {
                    0
                } else {
                    world.radio.panel(b, c, world.clock.milliseconds())
                }
            }
            abi::SHELL_CAMERA => world.camera(slot, b, c)?,
            abi::SHELL_SLEEP if c == 0 => {
                world.gui.shell_count(owner).map_err(|_| ())?;
                match b {
                    0 => u64::from(world.sleep_available()),
                    1 => u64::from(world.sleep_request(slot)),
                    _ => return Err(()),
                }
            }
            // Any holder of the privilege may ask, as with NtShutdownSystem.
            abi::SHELL_SHUTDOWN if c <= 1 => {
                world.stop_users();
                u64::from(world.shutdown(slot, b, c == 1).unsaved)
            }
            abi::SHELL_PROJECT if c == 0 => {
                world.gui.shell_count(owner).map_err(|_| ())?;
                let enable = match b {
                    0 => None,
                    1 => Some(false),
                    2 => Some(true),
                    _ => return Err(()),
                };
                world.display.mirror(enable) as u64
            }
            abi::SHELL_BRIGHTNESS if c == 0 => {
                world.gui.shell_count(owner).map_err(|_| ())?;
                let brighter = match b {
                    0 => None,
                    1 => Some(false),
                    2 => Some(true),
                    _ => return Err(()),
                };
                world.display.brightness(brighter).map_or(0, |n| u64::from(n) + 1)
            }
            abi::SHELL_AUDIO => {
                // Only the registered taskbar can change the master level.
                world.gui.shell_count(owner).map_err(|_| ())?;
                if let Some(s) = world.stereo.as_mut().filter(|s| s.connected()) {
                    let recording = world.devices.audio.as_ref().is_some_and(|(_, a)| a.recording());
                    s.volume(b, c).ok_or(())? | u64::from(recording) << 11
                } else {
                    match world.devices.audio.as_mut() {
                        Some((_, audio)) => audio.output_level(b, c).ok_or(())?,
                        None => 0,
                    }
                }
            }
            abi::SHELL_NOTIFY => {
                let icon = world.read(slot, c)?;
                u64::from(world.gui.notify_icon(owner, b, icon).is_ok())
            }
            _ => return Err(()),
        },
        abi::COMPOSITOR => return world.compositor_call(slot, a, b, c),
        abi::GRAPHICS => return Ok(world.graphics_call(slot, a, b, c)),
        abi::AUDIO_RENDER => {
            let input = a & abi::AUDIO_INPUT != 0;
            let action = a & !abi::AUDIO_INPUT;
            if action == abi::AUDIO_EVENT {
                return Ok(Some(u64::from(world.set_audio_event(slot, b, c, input).is_ok())));
            }
            if input && action == abi::AUDIO_POSITION {
                let Some(position) = world.devices.audio.as_ref()
                    .and_then(|(_, audio)| audio.input_position(owner)) else { return Ok(Some(0)) };
                let counter = u128::from(world.clock.performance_count());
                let stamp = (counter * 10_000_000 / u128::from(world.clock.frequency())) as u64;
                let copied = world.write(slot, b, &[position, stamp]).is_ok();
                return Ok(Some(u64::from(copied)));
            }
            // Do not open the speaker route while a headphone connection is pending.
            if !input && action == abi::AUDIO_OPEN && world.radio.pairing_audio() {
                return Ok(Some(0));
            }
            // Detach the single BSP-owned device while capturing caller memory.
            let result = if !input && world.stereo.as_ref().is_some_and(|s| s.route()) {
                let audio = world.stereo.take().unwrap();
                let result = audio.render(owner, action, c, |buffer| {
                    world.capture_user(slot, b, buffer).map_err(|_| "PCM capture")
                });
                world.stereo = Some(audio);
                result
            } else {
                let Some((id, mut audio)) = world.devices.audio.take() else {
                    return Ok(Some(0));
                };
                let result = if input {
                    audio.capture(owner, action, c, world.clock.milliseconds(), |packet| {
                        world.write(slot, b, packet).map_err(|_| "capture copy-out")
                    })
                } else {
                    audio.render(owner, action, c, |buffer| {
                        world.capture_user(slot, b, buffer).map_err(|_| "PCM capture")
                    })
                };
                world.devices.audio = Some((id, audio));
                result
            };
            if action == abi::AUDIO_CLOSE {
                world.clear_audio_event(owner, input);
            }
            // A clock query needs the render cursor and performance counter
            // from the same observation, without a trip back to user mode.
            if a == abi::AUDIO_PADDING && b != 0 && result.is_ok() {
                let counter = u128::from(world.clock.performance_count());
                let frequency = u128::from(world.clock.frequency());
                let stamp = (counter * 10_000_000 / frequency) as u64;
                if world.write(slot, b, &stamp).is_err() {
                    return Ok(Some(0));
                }
            }
            result.map_or(0, |padding| 1 + u64::from(padding))
        }
        abi::ALERT_TONE => {
            let (hz, ms) = match (a, b) {
                (0, 0) => (880, 100),
                (37..=32767, 0..=0xffff_ffff) => (a as u32, b as u32),
                _ => return Err(()),
            };
            if let Some((_, audio)) = &mut world.devices.audio {
                if audio.claimed() {
                    world.clock.tone(hz, ms);
                    return Ok(Some(1));
                }
                if hz < 24_000 {
                    world.clock.silence();
                    audio.tone(hz, ms).map_err(|_| ())?;
                    return Ok(Some(1));
                }
                audio.halt().map_err(|_| ())?;
            }
            world.clock.tone(hz, ms);
            1
        }
        abi::INVALIDATE => {
            world.gui.invalidate(owner, a as u32).map_err(|_| ())?;
            1
        }
        abi::TIMER => world
            .gui
            .timer(owner, route, a as u32, b, c, world.clock.milliseconds())
            .map_err(|_| ())?,
        abi::CLOCK => {
            world.write(slot, a, &world.clock.local_time())?;
            1
        }
        abi::ADJUST_PRIVILEGE => {
            if a != 19
                || b > 1
                || !world
                    .task(slot)
                    .space
                    .as_ref()
                    .unwrap()
                    .permits(c, 1, Access::Write)
            {
                return Err(());
            }
            let previous = world.adjust_shutdown(slot,b!=0)?;
            world.write(slot, c, &u8::from(previous))?;
            0
        }
        abi::CLOSE => {
            if a > u32::MAX as u64 {
                return Err(());
            }
            world
                .close(slot, Handle::from_raw(a as u32), false)
                .map_err(|_| ())?;
            1
        }
        abi::SPAWN => crate::syscall::process::spawn(world, slot, a, b),
        _ => return Err(()),
    };
    Ok(Some(value))
}
