//! Raw input registrations and keyboard WM_INPUT delivery. Each process
//! registers top-level collections with RIDEV flags; a key posts one packet
//! per registered process before the legacy key message.
use super::*;
use deados_abi::raw_input::Keyboard;

const REMOVE: u32 = 0x1;
const EXCLUDE: u32 = 0x10;
const PAGE_ONLY: u32 = 0x20;
const NO_LEGACY: u32 = 0x30;
const MODE: u32 = 0xf0;
const INPUT_SINK: u32 = 0x100;
const NO_HOTKEYS: u32 = 0x200;
const APP_KEYS: u32 = 0x400;
const EX_INPUT_SINK: u32 = 0x1000;
const DEVICE_NOTIFY: u32 = 0x2000;
const FLAGS: u32 =
    REMOVE | MODE | INPUT_SINK | NO_HOTKEYS | APP_KEYS | EX_INPUT_SINK | DEVICE_NOTIFY;

#[derive(Clone, Copy)]
pub(super) struct Registration {
    owner: u32,
    page: u16,
    usage: u16,
    flags: u32,
    window: u32,
}

impl Session<'_> {
    /// Add, replace or remove one collection for `owner`. Errors are Win32
    /// codes. Mouse packets are not produced, so mouse collections fail.
    pub fn register_raw_input(
        &mut self,
        owner: u32,
        page: u16,
        usage: u16,
        flags: u32,
        window: u32,
    ) -> Result<(), u32> {
        let mode = flags & MODE;
        let keyboard = (page, usage) == (1, 6);
        if flags & !FLAGS != 0
            || mode > NO_LEGACY
            || flags & REMOVE != 0 && window != 0
            || flags & (INPUT_SINK | EX_INPUT_SINK) != 0 && window == 0
            || (mode == PAGE_ONLY) != (usage == 0)
            || mode == NO_LEGACY && !(keyboard || (page, usage) == (1, 2))
            || flags & (NO_HOTKEYS | APP_KEYS) != 0 && !keyboard
        {
            return Err(87);
        }
        if flags & REMOVE == 0 && page == 1 && (usage == 2 || mode == PAGE_ONLY) {
            return Err(50);
        }
        if window != 0 && self.index(owner, window).is_err() {
            return Err(1400);
        }
        let existing = self
            .raw_inputs
            .iter()
            .position(|r| r.is_some_and(|r| (r.owner, r.page, r.usage) == (owner, page, usage)));
        if flags & REMOVE != 0 {
            if let Some(index) = existing {
                self.raw_inputs[index] = None;
            }
            return Ok(());
        }
        let index = existing
            .or_else(|| self.raw_inputs.iter().position(Option::is_none))
            .ok_or(8u32)?;
        self.raw_inputs[index] = Some(Registration {
            owner,
            page,
            usage,
            flags,
            window,
        });
        Ok(())
    }

    fn raw_keyboard_flags(&self, owner: u32) -> Option<u32> {
        self.raw_inputs
            .iter()
            .flatten()
            .find(|r| r.owner == owner && (r.page, r.usage) == (1, 6))
            .map(|r| r.flags)
            .filter(|flags| flags & MODE != EXCLUDE)
    }

    /// RIDEV_NOLEGACY on the focus process withholds WM_KEYDOWN and friends.
    pub(super) fn legacy_keys(&self, owner: u32) -> bool {
        self.raw_keyboard_flags(owner)
            .is_none_or(|flags| flags & MODE != NO_LEGACY)
    }

    /// RIDEV_NOHOTKEYS on the focus process ignores RegisterHotKey chords.
    pub(super) fn application_hotkeys(&self, owner: u32) -> bool {
        self.raw_keyboard_flags(owner)
            .is_none_or(|flags| flags & NO_HOTKEYS == 0)
    }

    /// Post WM_INPUT for one key to each process with a keyboard registration.
    /// The focus process gets RIM_INPUT; others need RIDEV_INPUTSINK, or
    /// RIDEV_EXINPUTSINK while the focus process registers no keyboard.
    pub(super) fn raw_keyboard(
        &mut self,
        packet: Keyboard,
        focus: Option<Window>,
    ) -> Result<(), Error> {
        let foreground = focus.map(|w| w.owner);
        let foreground_raw = foreground.is_some_and(|o| self.raw_keyboard_flags(o).is_some());
        for index in 0..self.raw_inputs.len() {
            let Some(r) = self.raw_inputs[index] else {
                continue;
            };
            if (r.page, r.usage) != (1, 6) || r.flags & MODE == EXCLUDE {
                continue;
            }
            let active = foreground == Some(r.owner);
            let target = if r.window == 0 {
                focus.filter(|_| active)
            } else if active
                || r.flags & INPUT_SINK != 0
                || r.flags & EX_INPUT_SINK != 0 && !foreground_raw
            {
                self.windows
                    .iter()
                    .flatten()
                    .find(|w| w.id == r.window && w.owner == r.owner)
                    .copied()
            } else {
                None
            };
            if let Some(target) = target {
                let packet = Keyboard {
                    sink: !active,
                    ..packet
                };
                self.send(
                    target,
                    0xff,
                    u64::from(!active),
                    i64::from(packet.handle()),
                    0,
                )?;
            }
        }
        Ok(())
    }

    /// Buffered reads consume only raw packets on this thread. A filtered
    /// PeekMessage would also dispatch asynchronous requests or WM_QUIT.
    pub fn buffered_keyboard(&mut self, owner: u32, thread: u32, remove: bool) -> Option<u32> {
        let (index, handle) = self.queue[..self.queued].iter().enumerate().find_map(|(i, item)| {
            let q = item.as_ref()?;
            if q.owner != owner || q.thread != thread || q.category != 0x400 || q.message.message != 0xff {
                return None;
            }
            let key = Keyboard::from_handle(q.message.lparam as u64)?;
            Some((i, key.handle()))
        })?;
        if remove {
            self.remove_message(index);
        }
        Some(handle)
    }

    pub(super) fn retire_raw_input(&mut self, owner: u32, window: Option<u32>) {
        for slot in &mut self.raw_inputs {
            if slot.is_some_and(|r| r.owner == owner && window.is_none_or(|w| r.window == w)) {
                *slot = None;
            }
        }
    }

    #[cfg(test)]
    pub(super) fn raw_input_count(&self, owner: u32) -> usize {
        self.raw_inputs
            .iter()
            .flatten()
            .filter(|r| r.owner == owner)
            .count()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::drivers::input::{KeyEvent, Modifiers};
    use crate::win32k::session::tests::{session, window};
    use std::vec::Vec;

    fn key(virtual_key: u16, scan: u8, extended: bool, pressed: bool) -> Event {
        Event::Key(KeyEvent {
            scan,
            extended,
            pressed,
            virtual_key,
            character: None,
            modifiers: Modifiers::default(),
        })
    }
    /// Messages for the owner's primary queue, then its thread 7 queue.
    fn drain(gui: &mut Session<'_>, owner: u32) -> Vec<Message> {
        let mut all: Vec<_> = core::iter::from_fn(|| gui.receive(owner)).collect();
        let filter = deados_abi::MessageFilter::default();
        all.extend(core::iter::from_fn(|| {
            gui.read_thread_message(owner, 7, filter, true)
        }));
        all
    }

    #[test]
    fn buffered_keyboard_only_consumes_the_calling_queues_raw_packets() {
        session(|gui| {
            let app = window(gui, 1, 10);
            gui.show(1, app, 5).unwrap();
            gui.register_raw_input(1, 1, 6, 0, app).unwrap();
            drain(gui, 1);
            gui.input(key(65, 30, false, true)).unwrap();
            gui.input(key(65, 30, false, false)).unwrap();
            assert_eq!(gui.buffered_keyboard(2, 0, true), None);
            assert_eq!(gui.buffered_keyboard(1, 7, true), None);
            let first = gui.buffered_keyboard(1, 0, false).unwrap();
            assert_eq!(gui.buffered_keyboard(1, 0, true), Some(first));
            let second = gui.buffered_keyboard(1, 0, true).unwrap();
            assert_eq!(Keyboard::from_handle(first.into()).unwrap().message(), 0x100);
            assert_eq!(Keyboard::from_handle(second.into()).unwrap().message(), 0x101);
            assert_eq!(gui.buffered_keyboard(1, 0, true), None);
            let messages = drain(gui, 1);
            assert!(messages.iter().any(|m| m.message == 0x100));
            assert!(messages.iter().any(|m| m.message == 0x101));
            assert!(!messages.iter().any(|m| m.message == 0xff));
        })
    }

    #[test]
    fn keyboard_registration_posts_packets_and_withholds_legacy_keys() {
        session(|gui| {
            let app = window(gui, 1, 10);
            let other = window(gui, 2, 110);
            let sink = gui
                .create_on_queue(
                    1,
                    7,
                    Create {
                        width: 80,
                        height: 64,
                        parent: u64::MAX - 2,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.show(1, app, 5).unwrap();
            assert_eq!(gui.register_raw_input(1, 1, 2, 0, 0), Err(50));
            assert_eq!(gui.register_raw_input(1, 1, 6, 0x100, 0), Err(87));
            assert_eq!(gui.register_raw_input(1, 1, 6, 0x1, sink), Err(87));
            assert_eq!(gui.register_raw_input(1, 1, 6, 0x30, other), Err(1400));
            assert_eq!(gui.register_raw_input(1, 1, 4, 0x30, sink), Err(87));
            gui.register_raw_input(1, 1, 4, 0x2100, sink).unwrap();
            gui.register_raw_input(1, 1, 6, 0x100, sink).unwrap();
            drain(gui, 1);

            gui.input(key(65, 30, false, true)).unwrap();
            let messages = drain(gui, 1);
            let input: Vec<_> = messages.iter().filter(|m| m.message == 0xff).collect();
            assert_eq!(input.len(), 1);
            assert_eq!((input[0].window, input[0].wparam), (u64::from(sink), 0));
            let packet = Keyboard::from_handle(input[0].lparam as u64).unwrap();
            assert_eq!((packet.scan, packet.flags, packet.virtual_key), (30, 0, 65));
            assert_eq!((packet.message(), packet.sink), (0x100, false));
            assert!(
                messages
                    .iter()
                    .any(|m| m.message == 0x100 && m.window == u64::from(app))
            );

            gui.register_raw_input(1, 1, 6, 0x130, sink).unwrap();
            gui.input(key(38, 72, true, false)).unwrap();
            let messages = drain(gui, 1);
            assert!(!messages.iter().any(|m| m.message == 0x101));
            let input: Vec<_> = messages.iter().filter(|m| m.message == 0xff).collect();
            let packet = Keyboard::from_handle(input[0].lparam as u64).unwrap();
            assert_eq!((packet.flags, packet.message()), (3, 0x101));

            gui.show(2, other, 5).unwrap();
            drain(gui, 1);
            gui.input(key(65, 30, false, true)).unwrap();
            let input: Vec<_> = drain(gui, 1)
                .into_iter()
                .filter(|m| m.message == 0xff)
                .collect();
            assert_eq!(input.len(), 1);
            assert_eq!(input[0].wparam, 1);
            assert!(Keyboard::from_handle(input[0].lparam as u64).unwrap().sink);
            assert!(drain(gui, 2).iter().any(|m| m.message == 0x100));

            gui.register_raw_input(1, 1, 6, 0x1, 0).unwrap();
            assert_eq!(gui.raw_input_count(1), 1);
            gui.destroy(1, sink).unwrap();
            assert_eq!(gui.raw_input_count(1), 0);
        });
    }
}
