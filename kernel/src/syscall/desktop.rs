//! Capture the selected GUI/provider ABI, validate process-owned user buffers,
//! and dispatch to the USER/GDI, process, object and security owners.
use crate::{
    arch::{physical, user::Context},
    drivers::serial::Serial,
    process::desktop::World,
};
use core::fmt::Write;
use deados_abi as abi;
use deados_kernel::{memory::Access, objects::Handle, security::Privilege};
pub(crate) fn call(world: &mut World, slot: usize, frame: &Context) -> Result<Option<u64>, ()> {
    let owner = world.pids[slot];
    let op = frame.r10;
    let a = frame.rdx;
    let b = frame.r8;
    let c = frame.r9;
    if matches!(
        op,
        abi::ENABLE_WINDOW
            | abi::SET_FOCUS
            | abi::SET_CAPTURE
            | abi::WINDOW_RECT
            | abi::BACKGROUND_COLOR
            | abi::BACKGROUND_MODE
            | abi::SET_TITLE
            | abi::FOCUS_RECT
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
            | abi::SET_MENU_BAR
            | abi::MENU_DC
            | abi::REGISTER_HOTKEY
            | abi::UNREGISTER_HOTKEY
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
    let value = match op {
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
            world.gui.present(&mut world.display, &mut world.cursor);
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
            let windows = world.gui.enumerate_windows();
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
        abi::WINDOW_INFO => {
            let mut info = world.gui.window_information(a as u32).map_err(|_| ())?;
            info.tid = world.thread_of_pid(info.pid).ok_or(())?;
            world.write(slot, b, &info)?;
            1
        }
        abi::FOREGROUND_WINDOW => u64::from(world.gui.foreground_window()),
        abi::SET_FOREGROUND_WINDOW => {
            let success = world
                .gui
                .set_foreground_window(owner, a as u32)
                .map_err(|_| ())?;
            if success {
                world.gui.present(&mut world.display, &mut world.cursor);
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
                world.gui.present(&mut world.display, &mut world.cursor);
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
            world.gui.present(&mut world.display, &mut world.cursor);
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
        abi::MOVE_WINDOW => {
            let packet: abi::MoveWindow = world.read(slot, b)?;
            world
                .gui
                .move_window(owner, a as u32, packet)
                .map_err(|_| ())?;
            world.gui.present(&mut world.display, &mut world.cursor);
            let rect = world.gui.window_rect(owner, a as u32).map_err(|_| ())?;
            let _ = writeln!(
                Serial::emergency(),
                "deados: window geometry hwnd={a} rect={},{},{},{} moved=true",
                rect.left,
                rect.top,
                rect.right,
                rect.bottom
            );
            1
        }
        abi::CLIPBOARD_WRITE => {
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
        abi::KILL_TIMER => u64::from(world.gui.kill_timer(owner, a as u32, b).map_err(|_| ())?),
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
            world.gui.present(&mut world.display, &mut world.cursor);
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
        abi::WINDOW_RECT => {
            let rect = world.gui.window_rect(owner, a as u32).map_err(|_| ())?;
            world.write(slot, b, &rect)?;
            1
        }
        abi::BACKGROUND_COLOR => u64::from(
            world
                .gui
                .background_color(owner, a as u32, b as u32)
                .map_err(|_| ())?,
        ),
        abi::BACKGROUND_MODE => u64::from(
            world
                .gui
                .background_mode(owner, a as u32, b as u32)
                .map_err(|_| ())?,
        ),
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
            if c == 1 || world.display.dimensions() == (w, h) {
                return Ok(Some(0));
            }
            if !world.gui.can_change_display() {
                return Ok(Some(u64::MAX));
            }
            world.cursor.hide(&mut world.display).map_err(|_| ())?;
            if !world.display.change_mode(w, h) {
                world.gui.present(&mut world.display, &mut world.cursor);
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
            world.gui.present(&mut world.display, &mut world.cursor);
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
            let text = world.text(slot, packet.title, packet.title_units as usize)?;
            let id = world
                .gui
                .create(owner, packet, &text[..packet.title_units as usize])
                .map_err(|_| ())?;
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
            let previous = world
                .gui
                .show_from(owner, a as u32, b as u32)
                .map_err(|_| ())?;
            world.gui.present(&mut world.display, &mut world.cursor);
            let _ = writeln!(
                Serial::emergency(),
                "deados: window show role={} hwnd={a} mode={b}",
                world.roles[slot]
            );
            u64::from(previous)
        }
        abi::DESTROY => {
            world.gui.destroy(owner, a as u32).map_err(|_| ())?;
            world.gui.present(&mut world.display, &mut world.cursor);
            let _ = writeln!(
                Serial::emergency(),
                "deados: window destroyed role={} pid={owner} hwnd={a}",
                world.roles[slot]
            );
            1
        }
        abi::RECEIVE => {
            if !world.task(slot).space.as_ref().unwrap().permits(
                a,
                core::mem::size_of::<abi::Message>() as u64,
                Access::Write,
            ) {
                return Err(());
            }
            if let Some(message) = world.gui.receive(owner) {
                world.write(slot, a, &message)?;
                if message.message == 0x12 { 0 } else { 1 }
            } else {
                world.scheduler.current_context_mut().unwrap().pending =
                    Some(crate::process::desktop::Pending::Message(a));
                let tid = world.scheduler.current().unwrap();
                world.scheduler.wait_current(u64::from(tid.raw())).unwrap();
                return Ok(None);
            }
        }
        abi::POST => {
            let message: abi::Message = world.read(slot, a)?;
            world.gui.post(owner, message).map_err(|_| ())?;
            1
        }
        abi::BEGIN_PAINT => world
            .gui
            .acquire_paint_dc(owner, a as u32)
            .map_err(|_| ())? as u64,
        abi::END_PAINT => {
            if world.gui.release_dc(owner, b as u32).map_err(|_| ())? {
                world.gui.present(&mut world.display, &mut world.cursor);
            }
            let _ = writeln!(
                Serial::emergency(),
                "deados: paint role={} hwnd={a}",
                world.roles[slot]
            );
            1
        }
        abi::GET_DC => world.gui.acquire_dc(owner, a as u32).map_err(|_| ())? as u64,
        abi::RELEASE_DC => {
            if world.gui.release_dc(owner, b as u32).map_err(|_| ())? {
                world.gui.present(&mut world.display, &mut world.cursor);
            }
            1
        }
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
            let rect = world.gui.client_rect(owner, a as u32).map_err(|_| ())?;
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
        abi::INVALIDATE => {
            world.gui.invalidate(owner, a as u32).map_err(|_| ())?;
            1
        }
        abi::TIMER => world
            .gui
            .timer(owner, a as u32, b, c, world.clock.milliseconds())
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
            let previous = world
                .processes
                .inspect_mut(world.process_refs[slot].as_ref().unwrap())
                .unwrap()
                .adjust_privilege(Privilege::Shutdown, b != 0)
                .map_err(|_| ())?;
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
        abi::SPAWN => crate::syscall::process::spawn(world, slot, a),
        _ => return Err(()),
    };
    Ok(Some(value))
}
