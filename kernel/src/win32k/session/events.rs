//! Out-of-context WinEvents. The session owns every hook and undelivered
//! event, so an observer sees windows of all processes on its desktop.
use super::*;
use deados_abi::{WIN_EVENT_HANDLES, WIN_EVENT_PACKET, WinEventHook};

const HOOKS: usize = 128;
const EVENTS: usize = 512;
/// One stalled observer must not consume every slot.
const THREAD_EVENTS: usize = 128;
const SENT: u32 = 0x40;
const SKIP_OWN_THREAD: u32 = 1;
const SKIP_OWN_PROCESS: u32 = 2;

pub(super) const FOREGROUND: u32 = 3;
pub(super) const MOVE_SIZE_START: u32 = 0xa;
pub(super) const MOVE_SIZE_END: u32 = 0xb;
pub(super) const MINIMIZE_START: u32 = 0x16;
pub(super) const MINIMIZE_END: u32 = 0x17;
pub(super) const CREATED: u32 = 0x8000;
pub(super) const DESTROYED: u32 = 0x8001;
pub(super) const SHOWN: u32 = 0x8002;
pub(super) const HIDDEN: u32 = 0x8003;
pub(super) const STATE_CHANGED: u32 = 0x800a;
pub(super) const LOCATION_CHANGED: u32 = 0x800b;

/// A process and thread, both of which are zero for no filter.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Source {
    pub process: u32,
    pub thread: u32,
}
/// The origin of an event and the window it describes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Notification {
    pub code: u32,
    pub window: u32,
    pub object: i32,
    pub child: i32,
}
#[derive(Clone, Copy)]
struct Hook {
    id: u32,
    observer: Source,
    filter: Source,
    first: u32,
    last: u32,
    flags: u32,
    /// The observer may only learn about its own process.
    confined: bool,
    callback: u64,
}
#[derive(Clone, Copy)]
struct Pending {
    hook: u32,
    observer: u32,
    notification: Notification,
    thread: u32,
    time: u32,
    seen: bool,
}
pub(super) struct Events {
    hooks: [Option<Hook>; HOOKS],
    installed: usize,
    pending: [Option<Pending>; EVENTS],
    queued: usize,
    next: u32,
    foreground: u32,
    dragging: u32,
}
impl Events {
    pub(super) const fn new() -> Self {
        Self {
            hooks: [None; HOOKS],
            installed: 0,
            pending: [None; EVENTS],
            queued: 0,
            next: WIN_EVENT_HANDLES,
            foreground: 0,
            dragging: 0,
        }
    }
    fn retain(&mut self, keep: impl Fn(&Pending) -> bool) {
        let mut write = 0;
        for read in 0..self.queued {
            if self.pending[read].as_ref().is_some_and(&keep) {
                self.pending[write] = self.pending[read];
                write += 1;
            }
        }
        self.pending[write..self.queued].fill(None);
        self.queued = write;
    }
    fn remove(&mut self, index: usize) -> Option<Pending> {
        let event = self.pending[index].take();
        self.pending[index..self.queued].rotate_left(1);
        self.queued -= 1;
        event
    }
    fn retire(&mut self, matches: impl Fn(&Hook) -> bool) -> bool {
        let before = self.installed;
        for index in 0..HOOKS {
            if let Some(hook) = self.hooks[index].filter(&matches) {
                self.hooks[index] = None;
                self.installed -= 1;
                self.retain(|event| event.hook != hook.id);
            }
        }
        self.installed != before
    }
    fn notify(&mut self, source: Source, notification: Notification, time: u32) {
        if self.installed == 0 {
            return;
        }
        for index in 0..HOOKS {
            let Some(hook) = self.hooks[index] else { continue };
            if !hook.accepts(source, notification.code) {
                continue;
            }
            let observer = hook.observer.thread;
            let same = |event: &Pending| event.hook == hook.id && event.notification == notification;
            let held = self.pending[..self.queued].iter().flatten()
                .filter(|event| event.observer == observer).count();
            if held >= THREAD_EVENTS || self.queued == EVENTS {
                // Keep the latest state of a window by replacing its oldest
                // identical event. Otherwise the new event is lost.
                let Some(index) = self.pending[..self.queued].iter()
                    .position(|event| event.as_ref().is_some_and(same))
                else {
                    continue;
                };
                self.remove(index);
            }
            self.pending[self.queued] = Some(Pending {
                hook: hook.id,
                observer,
                notification,
                thread: source.thread,
                time,
                seen: false,
            });
            self.queued += 1;
        }
    }
}
impl Hook {
    fn accepts(&self, source: Source, code: u32) -> bool {
        let own_process = self.observer.process == source.process;
        (self.first..=self.last).contains(&code)
            && (self.filter.process == 0 || self.filter.process == source.process)
            && (self.filter.thread == 0 || self.filter.thread == source.thread)
            && (self.flags & SKIP_OWN_THREAD == 0 || self.observer.thread != source.thread)
            && (self.flags & SKIP_OWN_PROCESS == 0 || !own_process)
            && (!self.confined || own_process)
    }
}
impl Session<'_> {
    /// Register a hook delivered to the observer's queue. A confined observer
    /// cannot see other processes, so the caller must refuse wider filters.
    pub fn hook_events(
        &mut self,
        observer: Source,
        request: WinEventHook,
        confined: bool,
    ) -> Result<u32, Error> {
        if request.first > request.last
            || request.callback == 0
            || request.flags & !(SKIP_OWN_THREAD | SKIP_OWN_PROCESS) != 0
            || request.reserved != 0
        {
            return Err(Error::Geometry);
        }
        let slot = self.events.hooks.iter().position(Option::is_none).ok_or(Error::Capacity)?;
        let id = self.events.next;
        self.events.next = id
            .checked_add(1)
            .filter(|next| *next < WIN_EVENT_HANDLES + 0x0100_0000)
            .ok_or(Error::Capacity)?;
        self.events.hooks[slot] = Some(Hook {
            id,
            observer,
            filter: Source { process: request.process, thread: request.thread },
            first: request.first,
            last: request.last,
            flags: request.flags,
            confined,
            callback: request.callback,
        });
        self.events.installed += 1;
        Ok(id)
    }
    /// Only the thread that created a hook can remove it. Its undelivered
    /// events are discarded.
    pub fn unhook_events(&mut self, thread: u32, id: u32) -> bool {
        self.events.retire(|hook| hook.id == id && hook.observer.thread == thread)
    }
    pub fn event_hooked(&self, code: u32) -> bool {
        self.events.hooks.iter().flatten().any(|hook| (hook.first..=hook.last).contains(&code))
    }
    pub fn retire_events(&mut self, thread: u32) {
        self.events.retire(|hook| hook.observer.thread == thread);
    }
    pub(super) fn retire_process_events(&mut self, process: u32) {
        self.events.retire(|hook| hook.observer.process == process);
    }
    /// NT 10.0.26300 attributes an event to the thread that owns the window,
    /// even if another thread calls NotifyWinEvent. The desktop window has no
    /// owner here, so process and thread filters never match its events.
    pub fn notify_event(&mut self, notification: Notification) {
        let source = self.windows.iter().flatten().find(|w| w.id == notification.window)
            .map_or_else(Source::default, |w| Source { process: w.owner, thread: w.creator_thread });
        self.events.notify(source, notification, self.input_time);
    }
    /// Report an operating-system change of a window itself.
    pub(super) fn window_event(&mut self, code: u32, window: &Window) {
        self.events.notify(
            Source { process: window.owner, thread: window.creator_thread },
            Notification { code, window: window.id, ..Notification::default() },
            self.input_time,
        );
    }
    /// Report a completed foreground change. Transitions that briefly leave
    /// no foreground window only update the retained identity.
    pub(super) fn foreground_event(&mut self) {
        let foreground = self.foreground_window();
        if self.events.foreground == foreground {
            return;
        }
        self.events.foreground = foreground;
        if let Some(window) = self.windows.iter().flatten().find(|w| w.id == foreground).copied() {
            self.window_event(FOREGROUND, &window);
        }
    }
    /// The first motion starts a caption drag. A click without motion is
    /// not a move operation.
    pub(super) fn drag_event(&mut self, window: &Window) {
        if self.events.dragging != window.id {
            self.events.dragging = window.id;
            self.window_event(MOVE_SIZE_START, window);
        }
    }
    /// Stop a caption drag and complete its start event, if any.
    pub(super) fn end_drag(&mut self) {
        self.drag = None;
        let id = core::mem::take(&mut self.events.dragging);
        if let Some(window) = self.windows.iter().flatten().find(|w| w.id == id).copied() {
            self.window_event(MOVE_SIZE_END, &window);
        }
    }

    /// Retrieve the thread's next callback packet or message. NT 10.0.26300
    /// returns a matching posted message first and then runs every callback,
    /// before synthesizing paint and timer messages. PM_NOREMOVE and message
    /// ranges do not defer callbacks.
    pub fn next_message(
        &mut self,
        owner: u32,
        route: u32,
        thread: u32,
        filter: deados_abi::MessageFilter,
        remove: bool,
    ) -> Option<Message> {
        if !self.posted_available(owner, route, filter)
            && let Some(packet) = self.next_event(thread)
        {
            return Some(packet);
        }
        self.read_thread_message(owner, route, filter, remove)
    }
    fn next_event(&mut self, thread: u32) -> Option<Message> {
        let index = self.events.pending[..self.events.queued].iter()
            .position(|event| event.is_some_and(|event| event.observer == thread))?;
        let event = self.events.remove(index)?;
        let hook = self.events.hooks.iter().flatten().find(|hook| hook.id == event.hook)
            .expect("a pending event's hook");
        let Notification { code, window, object, child } = event.notification;
        Some(Message {
            window: u64::from(window),
            message: code,
            padding: WIN_EVENT_PACKET,
            wparam: hook.callback,
            lparam: i64::from(object as u32) | (i64::from(child) << 32),
            time: event.time,
            point: deados_abi::Point { x: hook.id as i32, y: event.thread as i32 },
            private: 0,
        })
    }
    /// Undelivered events have the QS_SENDMESSAGE status. As for messages, a
    /// status query marks them as seen for later waits.
    pub fn event_status(&mut self, thread: u32, mask: u32) -> u32 {
        let mut status = 0;
        if mask & SENT != 0 {
            for event in self.events.pending[..self.events.queued].iter_mut().flatten() {
                if event.observer == thread {
                    status |= SENT << 16 | if event.seen { 0 } else { SENT };
                    event.seen = true;
                }
            }
        }
        status
    }
    pub fn event_available(&self, thread: u32, mask: u32, include_seen: bool) -> bool {
        mask & SENT != 0
            && self.events.pending[..self.events.queued].iter().flatten()
                .any(|event| event.observer == thread && (include_seen || !event.seen))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{super::tests::*, *};
    use crate::drivers::input::{Event, PointerEvent};
    use deados_abi::{MessageFilter, MoveWindow};
    use std::vec::Vec;

    const WORKER: Source = Source { process: 9, thread: 90 };
    const ALL: WinEventHook =
        WinEventHook { first: 1, last: 0x7fff_ffff, process: 0, thread: 0, callback: 0x1234, flags: 0, reserved: 0 };

    fn codes(gui: &mut Session<'_>) -> Vec<(u32, u32)> {
        core::iter::from_fn(|| gui.next_event(WORKER.thread))
            .map(|m| (m.message, m.window as u32))
            .collect()
    }
    fn place(gui: &mut Session<'_>, owner: u32, id: u32, x: i32, repaint: u32) {
        gui.move_window(owner, id, MoveWindow { x, y: 20, width: 80, height: 64, repaint }).unwrap();
    }
    fn press(gui: &mut Session<'_>, buttons: u8, x: i32, y: i32) {
        gui.input(Event::Pointer(PointerEvent {
            dx: (x - gui.pointer.0) as i16,
            dy: (gui.pointer.1 - y) as i16,
            buttons,
            wheel: 0,
            x_overflow: false,
            y_overflow: false,
        }))
        .unwrap();
        assert_eq!(gui.pointer, (x, y));
    }

    #[test]
    fn a_worker_observes_every_window_state_change() {
        session(|gui| {
            gui.hook_events(WORKER, ALL, false).unwrap();
            let id = window(gui, 1, 10);
            assert_eq!(codes(gui), [(CREATED, id)]);
            gui.show(1, id, 1).unwrap();
            assert_eq!(codes(gui), [(SHOWN, id), (FOREGROUND, id)]);
            gui.show(1, id, 1).unwrap();
            place(gui, 1, id, 10, 1);
            assert_eq!(codes(gui), []);
            place(gui, 1, id, 30, 1);
            place(gui, 1, id, 40, 0);
            assert_eq!(codes(gui), [(LOCATION_CHANGED, id); 2]);
            gui.show(1, id, 6).unwrap();
            assert_eq!(codes(gui), [(LOCATION_CHANGED, id), (MINIMIZE_START, id)]);
            gui.show(1, id, 6).unwrap();
            assert_eq!(codes(gui), []);
            gui.show(1, id, 9).unwrap();
            assert_eq!(codes(gui), [(LOCATION_CHANGED, id), (MINIMIZE_END, id), (FOREGROUND, id)]);
            gui.enable(1, id, false).unwrap();
            gui.enable(1, id, false).unwrap();
            assert_eq!(codes(gui), [(STATE_CHANGED, id)]);
            gui.show(1, id, 0).unwrap();
            gui.show(1, id, 0).unwrap();
            assert_eq!(codes(gui), [(HIDDEN, id)]);
            gui.destroy(1, id).unwrap();
            assert_eq!(codes(gui), [(DESTROYED, id)]);
        });
    }

    #[test]
    fn showing_without_activation_restores_only_when_requested() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 7).unwrap();
            gui.hook_events(WORKER, ALL, false).unwrap();
            // SW_SHOWNA keeps the minimized state and SW_SHOWNOACTIVATE does not.
            gui.show(1, id, 8).unwrap();
            assert_eq!((codes(gui), gui.window_information(id).unwrap().minimized), (Vec::new(), 1));
            gui.show(1, id, 4).unwrap();
            assert_eq!(codes(gui), [(LOCATION_CHANGED, id), (MINIMIZE_END, id)]);
            gui.show(1, id, 0).unwrap();
            gui.show(1, id, 8).unwrap();
            assert_eq!(codes(gui), [(HIDDEN, id), (SHOWN, id)]);
            assert_eq!((gui.active, gui.foreground_window()), (0, 0));
        });
        // A maximized surface needs a larger arena.
        let (mut arena, mut scratch) = (std::vec![0; 1 << 20], [0; 8192]);
        let font = Font::from_files(crate::win32k::gdi::font::files(), &mut scratch).unwrap();
        let mut gui = Session::new(&mut arena, font, 320, 240);
        let id = window(&mut gui, 1, 10);
        gui.show(1, id, 3).unwrap();
        gui.show(1, id, 8).unwrap();
        assert!(gui.normal_placement(id).unwrap().2);
        gui.show(1, id, 4).unwrap();
        assert!(!gui.normal_placement(id).unwrap().2);
        assert_eq!(gui.window_rect(1, id).unwrap().left, 10);
    }

    #[test]
    fn a_destroyed_tree_reports_roots_and_owned_windows_but_not_children() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 4).unwrap();
            let create = |gui: &mut Session<'_>, style| {
                let create = Create { parent: id.into(), width: 20, height: 20, style, ..Create::default() };
                let id = gui.create(1, create, &[]).unwrap();
                gui.show(1, id, 4).unwrap();
                id
            };
            create(gui, 0x40000000);
            let owned = create(gui, 0x80000000);
            gui.hook_events(WORKER, ALL, false).unwrap();
            gui.destroy(1, id).unwrap();
            assert_eq!(codes(gui), [(HIDDEN, id), (HIDDEN, owned), (DESTROYED, owned), (DESTROYED, id)]);
            // The provider retires a tree from its leaves, one call each.
            let id = window(gui, 1, 10);
            gui.show(1, id, 4).unwrap();
            let create = |gui: &mut Session<'_>, style| {
                let create = Create { parent: id.into(), width: 20, height: 20, style, ..Create::default() };
                gui.create(1, create, &[]).unwrap()
            };
            let (child, owned) = (create(gui, 0x40000000), create(gui, 0x80000000));
            gui.show(1, child, 4).unwrap();
            codes(gui);
            gui.destroy_tree(1, child, false).unwrap();
            gui.destroy_tree(1, owned, false).unwrap();
            gui.destroy_tree(1, id, true).unwrap();
            assert_eq!(codes(gui), [(DESTROYED, owned), (HIDDEN, id), (DESTROYED, id)]);
            // A terminated process raises the same events, but not a removed
            // observer's own.
            let id = window(gui, 1, 10);
            gui.show(1, id, 4).unwrap();
            let own = window(gui, WORKER.process, 10);
            codes(gui);
            gui.remove_owner(1);
            assert_eq!(codes(gui), [(HIDDEN, id), (DESTROYED, id)]);
            gui.remove_owner(WORKER.process);
            assert_eq!((codes(gui), gui.events.installed), (Vec::new(), 0));
            assert!(gui.window_information(own).is_err());
        });
    }

    #[test]
    fn filters_select_processes_threads_ranges_and_confined_observers() {
        session(|gui| {
            let note = Notification { code: 0x101, window: 7, object: -4, child: 5 };
            let other = Source { process: 1, thread: 10 };
            let peer = Source { process: WORKER.process, thread: 91 };
            for (hook, confined, expected) in [
                (ALL, false, [true, true, true]),
                (WinEventHook { flags: 1, ..ALL }, false, [true, true, false]),
                (WinEventHook { flags: 2, ..ALL }, false, [true, false, false]),
                (WinEventHook { process: 1, ..ALL }, false, [true, false, false]),
                (WinEventHook { thread: 91, ..ALL }, false, [false, true, false]),
                (WinEventHook { process: 1, thread: 91, ..ALL }, false, [false; 3]),
                (WinEventHook { first: 0x102, ..ALL }, false, [false; 3]),
                (WinEventHook { last: 0x100, ..ALL }, false, [false; 3]),
                (ALL, true, [false, true, true]),
            ] {
                let id = gui.hook_events(WORKER, hook, confined).unwrap();
                for (source, visible) in [other, peer, WORKER].into_iter().zip(expected) {
                    gui.events.notify(source, note, 0);
                    let packet = gui.next_event(WORKER.thread);
                    assert_eq!(packet.is_some(), visible);
                    if let Some(packet) = packet {
                        assert_eq!((packet.message, packet.window), (0x101, 7));
                        assert_eq!((packet.wparam, packet.lparam), (0x1234, 5 << 32 | 0xffff_fffc));
                        assert_eq!((packet.point.x, packet.point.y), (id as i32, source.thread as i32));
                    }
                }
                assert!(!gui.unhook_events(peer.thread, id));
                assert!(gui.unhook_events(WORKER.thread, id) && !gui.unhook_events(WORKER.thread, id));
            }
            // An explicit notification belongs to the window's owner.
            let id = gui.create_for_thread(1, 0, 10, Create { width: 80, height: 64, ..Create::default() }, &[]).unwrap();
            gui.hook_events(WORKER, WinEventHook { process: 1, thread: 10, ..ALL }, false).unwrap();
            gui.notify_event(Notification { window: id, ..note });
            gui.notify_event(note);
            assert_eq!(codes(gui), [(0x101, id)]);
            assert!(gui.hook_events(WORKER, WinEventHook { first: 2, last: 1, ..ALL }, false).is_err());
            assert!(gui.hook_events(WORKER, WinEventHook { flags: 4, ..ALL }, false).is_err());
        });
    }

    #[test]
    fn delivery_follows_posts_and_precedes_other_messages() {
        session(|gui| {
            let id = gui.hook_events(WORKER, ALL, false).unwrap();
            let raise = |gui: &mut Session<'_>| {
                gui.notify_event(Notification { code: 0x101, window: 7, ..Default::default() })
            };
            let next = |gui: &mut Session<'_>, filter, remove| {
                gui.next_message(WORKER.process, WORKER.thread, WORKER.thread, filter, remove)
                    .map(|m| (m.padding, m.message))
            };
            let post = Message { message: 0x8001, ..Message::default() };
            let (any, event) = (MessageFilter::default(), Some((WIN_EVENT_PACKET, 0x101)));
            raise(gui);
            gui.post_from(WORKER.process, WORKER.thread, post).unwrap();
            assert_eq!(next(gui, any, false), Some((0, 0x8001)));
            // A range that excludes the post does not defer the callback.
            assert_eq!(next(gui, MessageFilter { first: 0x9000, last: 0x9001, ..any }, false), event);
            raise(gui);
            assert_eq!(next(gui, any, true), Some((0, 0x8001)));
            assert_eq!(next(gui, any, false), event);
            assert_eq!(next(gui, any, true), None);

            raise(gui);
            assert!(!gui.event_available(WORKER.thread, 0x4bf, false));
            assert!(gui.event_available(WORKER.thread, 0x4ff, false));
            assert_eq!(gui.event_status(WORKER.thread, 0x4bf), 0);
            assert_eq!(gui.event_status(WORKER.thread, 0x4ff), 0x0040_0040);
            assert_eq!(gui.event_status(WORKER.thread, 0x4ff), 0x0040_0000);
            assert!(!gui.event_available(WORKER.thread, 0x4ff, false));
            assert!(gui.event_available(WORKER.thread, 0x4ff, true));
            assert!(!gui.event_available(WORKER.thread + 1, 0x4ff, true));
            gui.unhook_events(WORKER.thread, id);
            assert_eq!(next(gui, any, true), None);
        });
    }

    #[test]
    fn a_stalled_observer_keeps_final_states_without_starving_others() {
        session(|gui| {
            gui.hook_events(WORKER, ALL, false).unwrap();
            let raise = |gui: &mut Session<'_>, code, window| {
                gui.notify_event(Notification { code, window, ..Default::default() })
            };
            for window in 0..THREAD_EVENTS as u32 + 5 {
                raise(gui, 0x101, window);
            }
            raise(gui, 0x101, 3);
            let held = codes(gui);
            assert_eq!(held.len(), THREAD_EVENTS);
            assert_eq!((held[3], held[THREAD_EVENTS - 1]), ((0x101, 4), (0x101, 3)));
            // Fill the shared ring from several stalled threads.
            for thread in 1..=EVENTS as u32 / THREAD_EVENTS as u32 + 1 {
                gui.hook_events(Source { process: 8, thread }, ALL, false).unwrap();
            }
            for window in 0..2 * EVENTS as u32 {
                raise(gui, 0x101, window);
            }
            assert_eq!(gui.events.queued, EVENTS);
            gui.remove_owner(8);
            assert!(gui.events.queued <= THREAD_EVENTS);
            gui.retire_events(WORKER.thread);
            assert_eq!((gui.events.queued, gui.events.installed), (0, 0));
        });
    }

    #[test]
    fn caption_drags_have_paired_events_only_after_motion() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 1).unwrap();
            gui.hook_events(WORKER, ALL, false).unwrap();
            press(gui, 1, 30, 30);
            press(gui, 0, 30, 30);
            assert_eq!(codes(gui), []);
            press(gui, 1, 30, 30);
            press(gui, 1, 45, 30);
            press(gui, 1, 60, 30);
            press(gui, 0, 60, 30);
            let moved = (LOCATION_CHANGED, id);
            assert_eq!(codes(gui), [(MOVE_SIZE_START, id), moved, moved, (MOVE_SIZE_END, id)]);
            press(gui, 1, 60, 30);
            press(gui, 1, 65, 30);
            gui.destroy(1, id).unwrap();
            assert_eq!(codes(gui), [(MOVE_SIZE_START, id), moved, (HIDDEN, id), (MOVE_SIZE_END, id), (DESTROYED, id)]);
        });
    }
}
