//! One GUI-session owner for windows, input routing, GDI records and surfaces.
use crate::{
    drivers::input::Event,
    win32k::{
        gdi::{Clipped, Font, Pixels, Rect as DrawRect, Surface, fill_rect},
        user::{Cursor, frame},
    },
};
use deados_abi::{Appearance, Create, Message, Rect};
mod drawing;
mod events;
pub use events::{Notification, Source};
#[cfg(test)]
mod measurements;
mod hierarchy;
pub use hierarchy::{Fragment, Frame, Scene};
mod placement;
mod presentation;
pub use presentation::{DirectClient, SwapBlock};
mod queue;
mod raw_input;
mod pointer;
mod shell;
use drawing::DeviceContext;
const WINDOWS: usize = deados_abi::WINDOW_CAPACITY;
const GDI_OBJECTS: usize = 512;

/// The packed, last published client pixels retained during BeginPaint.
/// Stored in the same checked surface arena as the writable window surface.
#[derive(Clone, Copy)]
struct PaintSnapshot {
    unpainted: bool,
    offset: usize,
    bytes: usize,
    width: u32,
    height: u32,
}

#[derive(Clone, Copy)]
struct Window {
    id: u32,
    owner: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    caption: bool,
    caption_active: bool,
    icon: Option<u8>,
    menu_bar: bool,
    minimized: bool,
    maximized: bool,
    restore: Option<Rect>,
    size_buttons: u32,
    resizable: bool,
    border: usize,
    client_edge: bool,
    system_menu: bool,
    close_enabled: bool,
    full_paint: bool,
    double_clicks: bool,
    own_dc: bool,
    message_only: bool,
    queue_thread: u32,
    creator_thread: u32,
    child: bool,
    popup: bool,
    transparent: bool,
    unpainted: bool,
    region: Option<Rect>,
    no_activate: bool,
    topmost: bool,
    last_focus: u32,
    visible: bool,
    enabled: bool,
    parent: u32,
    z: u64,
    offset: usize,
    bytes: usize,
    paint_snapshot: Option<PaintSnapshot>,
    title: [u16; 64],
    title_len: usize,
    surface_color: u32,
    system_background: Option<u8>,
    style: u32,
    exstyle: u32,
}
#[derive(Clone, Copy)]
struct Timer {
    owner: u32,
    window: u32,
    /// The queue thread of a timer without a window.
    thread: u32,
    id: u64,
    milliseconds: u64,
    due: u64,
}
impl Timer {
    fn is(&self, owner: u32, window: u32, thread: u32, id: u64) -> bool {
        self.owner == owner && self.window == window && self.thread == thread && self.id == id
    }
}
#[derive(Clone, Copy)]
struct Hotkey {
    owner: u32,
    window: u32,
    id: u32,
    modifiers: u32,
    key: u32,
}
#[derive(Clone, Copy, Default)]
struct KeySnapshot {
    down: [u64; 4],
    toggled: [u64; 4],
}
impl KeySnapshot {
    fn byte(&self, key: usize) -> u8 {
        let down = self.down[key / 64] & (1u64 << (key % 64)) != 0;
        (u8::from(down) << 7) | u8::from(self.toggled[key / 64] & (1u64 << (key % 64)) != 0)
    }
}

#[derive(Clone, Copy)]
struct Queued {
    owner: u32,
    thread: u32,
    message: Message,
    keys: Option<KeySnapshot>,
    seen: u32,
    category: u32,
}
#[derive(Clone, Copy)]
struct GdiObject {
    id: u32,
    owner: u32,
    kind: u8,
    value: u32,
    delete_pending: bool,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Handle,
    Owner,
    Geometry,
    Capacity,
    Queue,
    Font,
}
pub struct Session<'a> {
    pub clipboard: crate::win32k::user::clipboard::Clipboard,
    arena: &'a mut [u8],
    publication: hierarchy::Publication,
    font: Font<'a>,
    windows: [Option<Window>; WINDOWS],
    /// Class name lengths and text, indexed like `windows`.
    classes: [(u16, [u16; deados_abi::CLASS_NAME_UNITS]); WINDOWS],
    events: events::Events,
    caption_icons: [Option<deados_abi::CaptionIcon>; 16],
    timers: [Option<Timer>; 128],
    /// Next ID for a timer without a window, counting down like Wine.
    next_timer: u64,
    hotkeys: [Option<Hotkey>; 32],
    raw_inputs: [Option<raw_input::Registration>; 32],
    objects: [Option<GdiObject>; GDI_OBJECTS],
    contexts: [Option<DeviceContext>; 64],
    queue: [Option<Queued>; 128],
    queued: usize,
    next: u32,
    z: u64,
    focus: u32,
    active: u32,
    // Permission to present an active caption belongs to the foreground input
    // owner. A cold, programmatic SetFocus can establish focus without it.
    foreground_owner: u32,
    active_focus: u32,
    startup_grants: [Option<u32>; 32],
    last_input_owner: u32,
    capture: u32,
    buttons: u8,
    pointer: (i32, i32),
    pointers: pointer::Pointers,
    shell: shell::Host,
    appearance: Appearance,
    hot_caption: Option<(u32, u32)>,
    keys: [bool; 256],
    caps_lock: bool,
    pressed_keys: [u64; 4],
    delivered_keys: [(u32, KeySnapshot); 64],
    input_pairs: [(u32, u32); 32],
    width: u32,
    height: u32,
    drag: Option<(u32, i32, i32)>,
    resize_press: Option<(u32, u32)>,
    close_press: Option<(u32, bool)>,
    size_press: Option<(u32, u32, bool)>,
    popup: Option<(u32, u32)>,
    input_time: u32,
    last_input: u32,
    last_click: Option<(u32, i32, i32, u32)>,
}
#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::drivers::input::{KeyEvent, Modifiers, PointerEvent};
    pub(super) fn session(test: impl FnOnce(&mut Session<'_>)) {
        let mut arena = [0; 65536];
        let mut scratch = [0; 8192];
        let font = Font::from_files(crate::win32k::gdi::font::files(), &mut scratch).unwrap();
        let mut session = Session::new(&mut arena, font, 320, 240);
        test(&mut session);
    }
    pub(super) fn window(gui: &mut Session<'_>, owner: u32, x: i32) -> u32 {
        gui.create(
            owner,
            Create {
                x,
                y: 20,
                width: 80,
                height: 64,
                style: 0x00c00000,
                background: 0x123456,
                ..Create::default()
            },
            &[65],
        )
        .unwrap()
    }

    #[test]
    fn input_timestamp_survives_ticks_and_queue_status_observes_only_selected_bits() {
        session(|gui| {
            gui.input_at(pointer(1, 0, 0), (1u64 << 32) + 77).unwrap();
            gui.tick(99);
            assert_eq!(gui.last_input_time(), 77);
            gui.post(1, Message { message: 0x8002, ..Default::default() }).unwrap();
            assert_eq!(gui.queue_status(2, 0x108), 0);
            assert_eq!(gui.queue_status(1, 8), 0x80008);
            assert_eq!(gui.queue_status(1, 0x108), 0x1080100);
            assert_eq!(gui.queue_status(1, 0x108), 0x1080000);
            assert!(gui.receive(1).is_some());
            assert_eq!(gui.queue_status(1, 0x108), 0);
        });
    }
    #[test]
    fn worker_queue_separates_wait_masks_posts_and_teardown() {
        session(|gui| {
            let main = window(gui, 1, 0);
            let mut create = Create { style: 0x80000000, ..Default::default() };
            let visible = Create { style: 0x90000000, ..create };
            assert_eq!(gui.create_on_queue(1, 44, visible, &[]), Err(Error::Owner));
            let hidden = gui.create_on_queue(1, 44, Create { class_style: 0x20, ..create }, &[]).unwrap();
            assert!(gui.enumerate_windows().contains(&hidden));
            assert_eq!(gui.show(1, hidden, 1), Err(Error::Owner));
            let dc = gui.acquire_dc(1, hidden).unwrap();
            assert_eq!(gui.release_dc(1, dc), Ok(false));
            assert_eq!(gui.acquire_dc(1, hidden), Ok(dc));
            create.parent = u64::MAX - 2;
            let worker = gui.create_on_queue(1, 44, create, &[]).unwrap();
            assert_eq!(gui.window_queue(1, worker), Some(44));
            assert_eq!(gui.window_queue(2, worker), None);
            gui.post(1, Message { window: worker.into(), message: 0x8041, ..Default::default() }).unwrap();
            assert!(!gui.input_available(1, 8, true));
            assert!(gui.thread_input_available(1, 44, 8, false));
            gui.observe_thread_input(1, 44, 8);
            assert!(!gui.thread_input_available(1, 44, 8, false));
            assert_eq!(gui.thread_status(1, 44, 8), 0x80000);
            gui.post_from(1, 44, Message { window: main.into(), message: 0x8042, ..Default::default() }).unwrap();
            gui.post_from(1, 44, Message { message: 0x12, ..Default::default() }).unwrap();
            assert_eq!(gui.receive(1).unwrap().message, 0x8042);
            assert!(gui.receive(1).is_none());
            assert_eq!(gui.read_thread_message(1, 44, Default::default(), true).unwrap().message, 0x8041);
            gui.retire_queue(1, 44);
            assert!(gui.window_queue(1, worker).is_none());
            assert!(gui.window_queue(1, hidden).is_none());
            assert_eq!(gui.window_from_dc(1, dc), Err(Error::Handle));
            assert_eq!(gui.window_queue(1, main), Some(0));
            assert!(gui.read_thread_message(1, 44, Default::default(), true).is_none());
        });
    }

    #[test]
    fn posted_characters_precede_pending_key_releases_without_advancing_input_state() {
        session(|gui| {
            let w = window(gui, 1, 0);
            let target = gui.windows[gui.index(1, w).unwrap()].unwrap();
            gui.keys[0x41] = true;
            gui.send(target, 0x100, 0x41, 1, 0).unwrap();
            gui.keys[0x41] = false;
            gui.send(target, 0x101, 0x41, 1, 0).unwrap();
            assert_eq!(gui.receive(1).unwrap().message, 0x100);
            for ch in [97, 98] {
                gui.post(1, Message {
                    window: u64::from(w),
                    message: 0x102,
                    wparam: ch,
                    ..Default::default()
                }).unwrap();
            }
            let release = deados_abi::MessageFilter {
                first: 0x101,
                last: 0x101,
                ..Default::default()
            };
            assert_eq!(gui.read_message(1, release, false).unwrap().message, 0x101);
            assert_eq!(gui.read_message(1, Default::default(), false).unwrap().wparam, 97);
            assert_eq!(gui.receive(1).unwrap().wparam, 97);
            assert_eq!(gui.receive(1).unwrap().wparam, 98);
            assert!(gui.key_state(1, 0x41) < 0);
            assert_eq!(gui.receive(1).unwrap().message, 0x101);
            assert_eq!(gui.key_state(1, 0x41), 0);
            assert!(gui.receive(1).is_none());
        });
    }

    #[test]
    fn peeking_filters_owners_and_keeps_observed_input_available_until_removed() {
        session(|gui| {
            let w = window(gui, 1, 0);
            let thread = deados_abi::MessageFilter {
                window: u32::MAX,
                first: 0x8002,
                last: 0x8002,
                ..Default::default()
            };
            for (owner, hwnd) in [(2, 0), (1, w), (1, 0)] {
                gui.post(owner, Message {
                    window: u64::from(hwnd),
                    message: 0x8002,
                    ..Default::default()
                }).unwrap();
            }
            assert_eq!(gui.read_message(1, thread, false).unwrap().window, 0);
            assert!(gui.input_available(1, 8, false));
            gui.observe_input(1, 8);
            assert!(!gui.input_available(1, 8, false));
            assert!(gui.input_available(1, 8, true));
            assert!(gui.input_available(2, 8, false));
            assert_eq!(gui.read_message(1, thread, true).unwrap().window, 0);
            assert!(gui.read_message(1, thread, true).is_none());
            assert_eq!(gui.receive(1).unwrap().window, u64::from(w));
            assert!(gui.receive(1).is_none());
            assert!(gui.receive(2).is_some());
        });
    }

    #[test]
    fn display_dialog_can_coexist_with_accessory_windows() {
        session(|gui| {
            // Model the HWND counts of Explorer, Notepad, Calculator,
            // Minefield, About and Task Manager. Use small surfaces to
            // isolate window record pressure from surface memory pressure.
            let root = Create {
                width: 32,
                height: 32,
                ..Create::default()
            };
            let mut shell = 0;
            for (owner, count) in [(1, 10), (2, 3), (3, 30), (4, 4), (5, 6), (6, 8)] {
                let parent = gui.create(owner, root, &[]).unwrap();
                if owner == 1 {
                    shell = parent;
                }
                for _ in 1..count {
                    gui.create(
                        owner,
                        Create {
                            parent: u64::from(parent),
                            width: 4,
                            height: 4,
                            style: 0x40000000,
                            ..Create::default()
                        },
                        &[],
                    )
                    .unwrap();
                }
            }
            let baseline = gui.windows.iter().flatten().count();
            for _ in 0..3 {
                let dialog = gui
                    .create(
                        1,
                        Create {
                            parent: u64::from(shell),
                            ..root
                        },
                        &[],
                    )
                    .unwrap();
                for _ in 0..25 {
                    gui.create(
                        1,
                        Create {
                            parent: u64::from(dialog),
                            width: 4,
                            height: 4,
                            style: 0x40000000,
                            ..Create::default()
                        },
                        &[],
                    )
                    .unwrap();
                }
                assert_eq!(gui.windows.iter().flatten().count(), baseline + 26);
                assert!(gui.enumerate_windows().contains(&dialog));
                gui.destroy(1, dialog).unwrap();
                assert_eq!(gui.windows.iter().flatten().count(), baseline);
                assert!(!gui.enumerate_windows().contains(&dialog));
            }
        });
    }

    #[test]
    fn window_enumeration_includes_roots_beyond_old_session_limit() {
        session(|gui| {
            let create = Create {
                width: 32,
                height: 1,
                ..Create::default()
            };
            let mut ids = std::vec::Vec::new();
            for _ in 0..WINDOWS {
                ids.push(gui.create(1, create, &[]).unwrap());
            }
            assert_eq!(gui.create(1, create, &[]), Err(Error::Capacity));
            let snapshot = gui.enumerate_windows();
            assert_eq!(
                snapshot
                    .into_iter()
                    .take_while(|id| *id != 0)
                    .collect::<std::vec::Vec<_>>(),
                ids.iter().rev().copied().collect::<std::vec::Vec<_>>()
            );
            let first = ids[0];
            gui.destroy(1, first).unwrap();
            assert!(!gui.enumerate_windows().contains(&first));
            let replacement = gui.create(1, create, &[]).unwrap();
            assert_eq!(gui.enumerate_windows()[0], replacement);
            gui.remove_owner(1);
            assert!(gui.enumerate_windows().iter().all(|id| *id == 0));
        });
    }
    struct RecordingScanout {
        pixels: std::vec::Vec<u32>,
        writes: std::vec::Vec<u8>,
    }
    impl RecordingScanout {
        fn new() -> Self {
            Self {
                pixels: std::vec![0;320*240],
                writes: std::vec![0;320*240],
            }
        }
    }
    impl Pixels for RecordingScanout {
        fn dimensions(&self) -> (u32, u32) {
            (320, 240)
        }
        fn read(&self, x: u32, y: u32) -> Option<u32> {
            if x < 320 && y < 240 {
                Some(self.pixels[(y * 320 + x) as usize])
            } else {
                None
            }
        }
        fn write(&mut self, x: u32, y: u32, pixel: u32) {
            if x < 320 && y < 240 {
                let index = (y * 320 + x) as usize;
                self.pixels[index] = pixel;
                self.writes[index] += 1;
            }
        }
    }

    #[test]
    fn compositor_publication_is_clipped_immutable_and_retired_as_a_unit() {
        use crate::graphics::compositor::Channel;
        session(|gui| {
            let w = window(gui, 1, -8);
            gui.show(1, w, 5).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            let old = display.read(12, 50).unwrap();
            assert_ne!(old, 0xffffff);
            let dc = gui.acquire_paint_dc(1, w).unwrap();
            gui.fill(1, dc, Rect { left: 0, top: 0, right: 74, bottom: 39 }, 0x80000005)
                .unwrap();
            let mut channel = Channel::default();
            channel.bind(9, 0);
            let mut scene = Scene::default();
            gui.prepare_scene(&display, &cursor, &mut scene);
            let words = scene.input_words();
            let fence = channel.begin().unwrap();
            let mut data = std::vec::Vec::new();
            let frame = gui.export_scene(&mut scene, fence, |part| {
                match part {
                    Fragment::Words(words) => data.extend_from_slice(words),
                    Fragment::Pixels(bytes) => data.extend(bytes.chunks_exact(4)
                        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))),
                }
                Ok(())
            }).unwrap();
            assert_eq!(data.len(), words);
            assert_eq!(&data[..13], &[1, 0, 1, 0, 0, 320, 240, 1, 0, 20, 72, 64, w]);
            assert_eq!(data[13 + 30 * 72 + 12], old);
            assert_eq!(frame.output_words(), 320 * 240);
            channel.publish(1, frame);
            assert!(channel.request(2));
            assert_eq!(channel.begin(), None);
            assert!(channel.lookup(fence + 1).is_none());
            assert!(gui.frame_live(channel.lookup(fence).unwrap()));
            gui.release_dc(1, dc).unwrap();
            gui.destroy(1, w).unwrap();
            assert!(!gui.frame_live(channel.lookup(fence).unwrap()));
            assert_eq!(data[13 + 30 * 72 + 12], old);
            channel.retire(false);
            assert!(channel.lookup(fence).is_none());
            assert_eq!(channel.counts(), (0, 1));
            assert_eq!(channel.begin(), Some(2));
            gui.invalidate_frame();
            gui.prepare_scene(&display, &cursor, &mut scene);
            assert!(gui.export_scene(&mut scene, 2, |_| Err(())).is_err());
            let frame = gui.export_scene(&mut scene, 2, |_| Ok(())).unwrap();
            channel.publish(3, frame);
            gui.present_frame(channel.lookup(2).unwrap(), &mut display, &mut cursor, |row| {
                row.fill(0x998877);
                Ok(())
            }).unwrap();
            channel.retire(true);
            assert_eq!(channel.counts(), (1, 1));
            assert!(channel.lookup(2).is_none());
            cursor.move_relative(&mut display, 50, 0).unwrap();
            assert_eq!(display.read(160, 120), Some(0x998877));
        });
    }

    #[test]
    fn screen_dc_has_no_window_surface_and_separate_deletion() {
        session(|gui| {
            let created = gui.screen_dc(1, true).unwrap();
            let borrowed = gui.screen_dc(1, false).unwrap();
            assert_eq!(gui.window_from_dc(1, borrowed), Ok(Some(0)));
            assert_eq!(gui.window_from_dc(1, created), Ok(None));
            assert_eq!(gui.window_from_dc(2, borrowed), Err(Error::Owner));
            assert!(gui.dc_window(1, borrowed).is_err());
            assert!(gui.text_extent(1, borrowed, &[65]).is_ok());
            assert_eq!(gui.delete_display_dc(2, created), Err(Error::Owner));
            assert_eq!(gui.release_screen_dc(1, created), Err(Error::Handle));
            assert_eq!(gui.delete_display_dc(1, borrowed), Err(Error::Handle));
            assert_eq!(gui.resources(1, false), 2);
            gui.delete_display_dc(1, created).unwrap();
            gui.release_screen_dc(1, borrowed).unwrap();
            assert_eq!(gui.window_from_dc(1, borrowed), Err(Error::Handle));
            assert_eq!(gui.resources(1, false), 0);
            let leaked = gui.screen_dc(1, true).unwrap();
            gui.remove_owner(1);
            assert_eq!(gui.current_object(1, leaked, 6), Err(Error::Handle));
        });
    }

    #[test]
    fn gui_resources_follow_owner_and_destruction() {
        session(|gui| {
            let hwnd = window(gui, 1, 20);
            let other = window(gui, 2, 45);
            let dc = gui.acquire_dc(1, hwnd).unwrap();
            let brush = gui.create_gdi(1, 2, 0xabcdef).unwrap();
            assert_eq!(gui.resources(1, true), 1);
            assert_eq!(gui.resources(1, false), 2);
            assert_eq!(gui.resources(2, false), 0);
            gui.delete_gdi(1, brush).unwrap();
            assert_eq!(gui.resources(1, false), 1);
            gui.release_dc(1, dc).unwrap();
            gui.destroy(1, hwnd).unwrap();
            assert_eq!(gui.resources(1, false), 0);
            assert_eq!(gui.resources(1, true), 0);
            assert_eq!(gui.resources(2, true), 1);
            gui.destroy(2, other).unwrap();
        });
    }

    #[test]
    fn composed_scanout_never_publishes_lower_layers_over_foreground_pixels() {
        session(|gui| {
            let back = window(gui, 1, 20);
            let front = window(gui, 2, 45);
            gui.show(1, back, 5).unwrap();
            gui.show(2, front, 5).unwrap();
            let dc = gui.acquire_dc(2, front).unwrap();
            gui.fill(
                2,
                dc,
                Rect {
                    left: 0,
                    top: 0,
                    right: 74,
                    bottom: 39,
                },
                0x80000005,
            )
            .unwrap();
            assert_eq!(gui.release_dc(2, dc), Ok(true));
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            // The old bottom-to-top physical painter wrote the background,
            // back window and front window at (55,55) in one present.
            assert!(display.writes.iter().all(|&n| n == 1));
            assert_eq!(display.read(55, 55), Some(0xffffff));
            display.writes.fill(0);
            gui.present(&mut display, &mut cursor);
            assert!(display.writes.iter().all(|&n| n == 1));
            // Overlay rebuilt the underlay; moving the cursor restores the
            // latest composed pixel rather than stale scanout.
            cursor.move_relative(&mut display, 10, 0).unwrap();
            assert_eq!(display.read(160, 120), Some(0x3a6ea5));
        });
    }

    #[test]
    fn swap_requires_an_owned_uncovered_client_outside_paint() {
        session(|gui| {
            let w = window(gui, 1, 20);
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            assert_eq!(gui.swap_client(1, w, &cursor).err(), Some(SwapBlock::Window));
            gui.show(1, w, 5).unwrap();
            assert_eq!(gui.swap_client(1, w, &cursor).err(), Some(SwapBlock::Invalidated));
            gui.present(&mut display, &mut cursor);
            assert_eq!(gui.swap_client(2, w, &cursor).err(), Some(SwapBlock::Window));
            let client = gui.swap_client(1, w, &cursor).unwrap();
            let n = (client.region.width * client.region.height * 4) as usize;
            let paint = gui.acquire_paint_dc(1, w).unwrap();
            assert_eq!(gui.swap_client(1, w, &cursor).err(), Some(SwapBlock::Paint));
            gui.restore_client(client, &std::vec![0x37; n], true).unwrap();
            gui.invalidate_frame();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(30, 50), Some(0x373737));
            gui.release_dc(1, paint).unwrap();
            let other = window(gui, 2, 45);
            gui.show(2, other, 5).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(gui.swap_client(1, w, &cursor).err(), Some(SwapBlock::Covered));
            gui.destroy(2, other).unwrap();
            gui.present(&mut display, &mut cursor);
            assert!(gui.swap_client(1, w, &cursor).is_ok());
        });
    }

    #[test]
    fn swap_preserves_unrelated_damage_until_desktop_publication() {
        session(|gui| {
            let w = window(gui, 1, 20);
            let other = window(gui, 2, 155);
            gui.show(1, w, 5).unwrap();
            gui.show(2, other, 5).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            let client = gui.swap_client(1, w, &cursor).unwrap();

            let dc = gui.acquire_dc(2, other).unwrap();
            let rect = Rect { left: 0, top: 0, right: 12, bottom: 12 };
            gui.fill(2, dc, rect, 0x80000005).unwrap();
            assert!(!gui.clean_frame());
            assert!(gui.swap_client(1, w, &cursor) == Ok(client));
            assert_eq!(gui.swap_client(2, other, &cursor).err(), Some(SwapBlock::ClientDamage));
            assert!(!gui.clean_frame());

            let n = (client.region.width * client.region.height * 4) as usize;
            gui.restore_client(client, &std::vec![0x37; n], true).unwrap();
            assert_eq!(gui.release_dc(2, dc), Ok(true));
            gui.present(&mut display, &mut cursor);
            assert!(gui.clean_frame());
            assert_eq!(display.read(30, 50), Some(0x373737));
            assert_eq!(display.read(165, 50), Some(0xffffff));
        });
    }

    #[test]
    fn swap_checks_both_stacks_when_damage_misses_the_client() {
        session(|gui| {
            let w = window(gui, 1, 20);
            let other = window(gui, 2, 45);
            gui.show(1, w, 5).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            let client = gui.swap_client(1, w, &cursor).unwrap();
            let slot = gui.index(1, w).unwrap();
            let window = gui.windows[slot].unwrap();
            let r = gui.client_bounds(window);
            let edge = r.right - window.x;
            let y = r.top - window.y;
            // Damage touching the exclusive right edge can be retained.
            let pixel = Rect { left: edge, top: y, right: edge + 1, bottom: y + 1 };
            gui.damage_plane(window, 0, 0, pixel);
            assert!(gui.swap_client(1, w, &cursor) == Ok(client));
            let paint = gui.acquire_paint_dc(1, w).unwrap();
            assert!(gui.direct_client(1, paint, &cursor).is_none());
            gui.release_dc(1, paint).unwrap();
            gui.present(&mut display, &mut cursor);

            gui.show(2, other, 5).unwrap();
            gui.damage_plane(window, 0, 0, pixel);
            assert_eq!(gui.swap_client(1, w, &cursor).err(), Some(SwapBlock::Covered));
            gui.present(&mut display, &mut cursor);
            gui.show(2, other, 0).unwrap();
            gui.damage_plane(window, 0, 0, pixel);
            assert_eq!(gui.swap_client(1, w, &cursor).err(), Some(SwapBlock::PreviousScene));
            gui.present(&mut display, &mut cursor);
            assert!(gui.swap_client(1, w, &cursor) == Ok(client));
        });
    }

    #[test]
    fn direct_client_requires_exclusive_paint_and_restores_both_generations() {
        session(|gui| {
            let w = window(gui, 1, 20);
            gui.show(1, w, 5).unwrap();
            let dc = gui.acquire_dc(1, w).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            assert!(gui.direct_client(1, dc, &cursor).is_none());
            let paint = gui.acquire_paint_dc(1, w).unwrap();
            assert!(gui.direct_client(2, dc, &cursor).is_none());
            let client = gui.direct_client(1, dc, &cursor).unwrap();
            assert_eq!(client.paint, paint);
            let n = (client.region.width * client.region.height * 4) as usize;
            assert!(gui.restore_client(client, &[0; 1], true).is_none());
            gui.restore_client(client, &std::vec![0x11; n], true).unwrap();
            gui.restore_client(client, &std::vec![0x22; n], false).unwrap();
            gui.invalidate_frame();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(30, 50), Some(0x111111));
            assert!(gui.release_dc(1, paint).unwrap());
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(30, 50), Some(0x222222));
            let other = window(gui, 2, 45);
            gui.show(2, other, 5).unwrap();
            gui.present(&mut display, &mut cursor);
            gui.acquire_paint_dc(1, w).unwrap();
            assert!(gui.direct_client(1, dc, &cursor).is_none());
        });
    }

    #[test]
    fn composed_gpu_paint_preserves_the_snapshot_cursor_and_covering_window() {
        session(|gui| {
            let w = window(gui, 1, 20);
            gui.show(1, w, 5).unwrap();
            let dc = gui.acquire_dc(1, w).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            let before = display.read(30, 50);
            cursor.move_relative(&mut display, -130, -70).unwrap();
            assert!(gui.paint_client(1, dc).is_none());
            let paint = gui.acquire_paint_dc(1, w).unwrap();
            assert!(gui.paint_client(2, dc).is_none());
            let client = gui.paint_client(1, dc).unwrap();
            assert!(gui.direct_client(1, dc, &cursor) == Some(client));
            let r = client.region;
            assert!(cursor.mask(r.x, r.y, r.width, r.height).is_some());
            assert_eq!(client.paint, paint);
            let nested = gui.acquire_paint_dc(1, w).unwrap();
            assert!(gui.paint_client(1, dc).is_none());
            assert!(!gui.release_dc(1, nested).unwrap());

            let other = window(gui, 2, 45);
            gui.show(2, other, 5).unwrap();
            assert!(gui.paint_client(1, dc) == Some(client));
            let bytes = (client.region.width * client.region.height * 4) as usize;
            let pixels = std::vec![0x6a; bytes];
            assert!(gui.restore_client(client, &pixels[1..], false).is_none());
            gui.restore_client(client, &pixels, false).unwrap();
            gui.present(&mut display, &mut cursor);
            let covered = display.read(55, 50);
            cursor.move_relative(&mut display, 130, 70).unwrap();
            assert_eq!(display.read(30, 50), before);
            assert!(gui.direct_client(1, dc, &cursor).is_none());
            cursor.move_relative(&mut display, -130, -70).unwrap();
            assert!(gui.finish_scanout(1, paint, Ok(false)).unwrap().0);
            assert!(gui.paint_client(1, dc).is_none());
            assert!(gui.restore_client(client, &pixels, false).is_none());
            gui.present(&mut display, &mut cursor);
            cursor.move_relative(&mut display, 130, 70).unwrap();
            assert_eq!(display.read(30, 50), Some(0x6a6a6a));
            assert_ne!(covered, Some(0x6a6a6a));
            assert_eq!(display.read(55, 50), covered);
            gui.destroy(2, other).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(55, 50), Some(0x6a6a6a));
        });
    }

    #[test]
    fn failed_gpu_paint_retires_the_snapshot_and_reports_dc_lifetime() {
        for private in [false, true] {
            session(|gui| {
                let w = window(gui, 1, 20);
                let slot = gui.index(1, w).unwrap();
                gui.windows[slot].as_mut().unwrap().own_dc = private;
                gui.show(1, w, 5).unwrap();
                let mut display = RecordingScanout::new();
                let mut cursor = Cursor::new(320, 240).unwrap();
                gui.present(&mut display, &mut cursor);
                assert!(gui.clean_frame());
                let dc = gui.acquire_paint_dc(1, w).unwrap();
                let lost = Err(crate::graphics::device::Error::Lost);
                assert_eq!(gui.finish_scanout(1, dc, lost), Ok((false, private)));
                assert!(!gui.clean_frame());
                assert!(gui.windows[slot].unwrap().paint_snapshot.is_none());
                assert_eq!(gui.window_from_dc(1, dc).is_ok(), private);
                let next = gui.acquire_paint_dc(1, w).unwrap();
                assert_eq!(next == dc, private);
                assert_eq!(gui.finish_dc(1, next, true), Ok((true, private)));
            });
        }
    }

    #[test]
    fn overlapping_cursor_motion_requires_a_clean_published_client() {
        session(|gui| {
            let w = window(gui, 1, 20);
            gui.show(1, w, 5).unwrap();
            let dc = gui.acquire_dc(1, w).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            let paint = gui.acquire_paint_dc(1, w).unwrap();
            let client = gui.direct_client(1, dc, &cursor).unwrap();
            assert!(!gui.finish_scanout(1, paint, Ok(true)).unwrap().0);
            let clear = |gui: &Session<'_>, cursor: &Cursor, event| {
                gui.retain_direct_input(None, Some(client), cursor, event)
            };
            assert!(clear(gui, &cursor, key()));
            assert!(clear(gui, &cursor, pointer(i16::MAX, i16::MIN, 0)));
            assert!(!clear(gui, &cursor, pointer(1, 1, 1)));
            assert!(!clear(gui, &cursor, Event::Lost(crate::drivers::input::Channel::Mouse)));
            let Event::Pointer(mut p) = pointer(0, 0, 0) else { unreachable!() };
            p.y_overflow = true;
            assert!(!clear(gui, &cursor, Event::Pointer(p)));
            let (x, y) = cursor.position();
            let r = client.region;
            let right = (r.x + r.width) as i16 - x as i16;
            let dy = y as i16 - r.y as i16;
            assert!(clear(gui, &cursor, pointer(right + 21, dy, 0)));
            assert!(!clear(gui, &cursor, pointer(right + 20, dy, 0)));
            assert!(!clear(gui, &cursor, pointer(right - 1, dy, 0)));

            assert!(gui.retain_direct_input(
                Some(client),
                None,
                &cursor,
                pointer(right - 1, dy, 0)
            ));
            assert!(!gui.retain_direct_input(
                Some(client),
                None,
                &cursor,
                pointer(right - 1, dy, 1)
            ));

            // A staged paint cannot supply the old cursor underlay.
            let (dx, dy) = (i32::from(right - 1), -i32::from(dy));
            cursor.move_relative(&mut display, dx, dy).unwrap();
            assert!(!clear(gui, &cursor, pointer(i16::MAX, 0, 0)));
            assert!(gui.retain_direct_input(Some(client), None, &cursor, pointer(i16::MAX, 0, 0)));
            assert!(clear(gui, &cursor, key()));
            assert_eq!(cursor.move_relative(&mut display, -dx, -dy).unwrap(), (x, y));

            gui.capture = w;
            assert!(!clear(gui, &cursor, pointer(0, 0, 0)));
            gui.capture = 0;
            gui.buttons = 1;
            assert!(!clear(gui, &cursor, pointer(0, 0, 0)));
            gui.buttons = 0;
            gui.drag = Some((w, 0, 0));
            assert!(!clear(gui, &cursor, pointer(1, 1, 0)));
            gui.drag = None;
            gui.invalidate_frame();
            assert!(!clear(gui, &cursor, key()));
        });
    }

    #[test]
    fn staged_paint_keeps_the_published_cursor_underlay_until_end_paint() {
        session(|gui| {
            let w = window(gui, 1, 20);
            gui.show(1, w, 5).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            let first = gui.acquire_paint_dc(1, w).unwrap();
            let front = gui.direct_client(1, first, &cursor).unwrap();
            assert!(!gui.finish_scanout(1, first, Ok(true)).unwrap().0);

            let next = gui.acquire_paint_dc(1, w).unwrap();
            let paint = gui.paint_client(1, next).unwrap();
            let (x, y) = cursor.position();
            let dx = paint.region.x as i16 - x as i16;
            let dy = y as i16 - paint.region.y as i16;
            let enter = pointer(dx, dy, 0);
            let keep = |front, staged, cursor: &Cursor, event| {
                gui.retain_direct_input(front, staged, cursor, event)
            };
            assert!(!keep(None, None, &cursor, enter));
            assert!(!keep(None, Some(paint), &cursor, enter));
            assert!(keep(Some(front), Some(paint), &cursor, enter));
            assert!(!keep(Some(front), Some(paint), &cursor, pointer(dx, dy, 1)));
            let mut other = paint;
            other.region.x += 1;
            assert!(!keep(Some(front), Some(other), &cursor, enter));
            other = paint;
            other.window += 1;
            assert!(!keep(Some(front), Some(other), &cursor, enter));
            other = paint;
            other.owner += 1;
            assert!(!keep(Some(front), Some(other), &cursor, enter));

            let masks = cursor
                .move_direct(&mut display, front.region, i32::from(dx), -i32::from(dy))
                .unwrap();
            assert!(masks.0.is_none() && masks.1.is_some());
            let leave = pointer(-dx, -dy, 0);
            assert!(keep(Some(front), Some(paint), &cursor, leave));
            assert!(!keep(None, Some(paint), &cursor, leave));
            assert!(gui.paint_client(1, next) == Some(paint));
            assert!(!gui.finish_scanout(1, next, Ok(true)).unwrap().0);
        });
    }

    #[test]
    fn retained_dc_publishes_each_upload_but_respects_paint_snapshots() {
        session(|gui| {
            let w = window(gui, 1, 20);
            gui.show(1, w, 5).unwrap();
            let dc = gui.acquire_dc(1, w).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(gui.publish_blit(1, dc), Ok(false));
            for color in [0x112233, 0xabcdef] {
                gui.blit_row(1, dc, 7, 8, &[color]).unwrap();
                assert!(gui.publish_blit(2, dc).is_err());
                assert_eq!(gui.publish_blit(1, dc), Ok(true));
                gui.present(&mut display, &mut cursor);
                assert_eq!(display.read(30, 50), Some(color));
                assert_eq!(gui.publish_blit(1, dc), Ok(false));
            }
            let paint = gui.acquire_paint_dc(1, w).unwrap();
            gui.blit_row(1, dc, 7, 8, &[0x123456]).unwrap();
            assert_eq!(gui.publish_blit(1, dc), Ok(false));
            assert_eq!(gui.release_dc(1, dc), Ok(false));
            gui.blit_row(1, paint, 7, 8, &[0x778899]).unwrap();
            assert_eq!(gui.publish_blit(1, paint), Ok(false));
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(30, 50), Some(0xabcdef));
            assert_eq!(gui.release_dc(1, paint), Ok(true));
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(30, 50), Some(0x778899));
        });
    }

    #[test]
    fn releasing_a_borrowed_private_dc_preserves_the_active_paint() {
        session(|gui| {
            let w = window(gui, 1, 20);
            let slot = gui.index(1, w).unwrap();
            gui.windows[slot].as_mut().unwrap().own_dc = true;
            let paint = gui.acquire_paint_dc(1, w).unwrap();
            assert_eq!(gui.acquire_dc(1, w), Ok(paint));
            assert_eq!(gui.finish_dc(1, paint, false), Ok((false, true)));
            assert_eq!(gui.acquire_paint_dc(1, w), Err(Error::Capacity));
            assert!(gui.windows[slot].unwrap().paint_snapshot.is_some());
            assert_eq!(gui.finish_dc(1, paint, true), Ok((true, true)));
            assert!(gui.windows[slot].unwrap().paint_snapshot.is_none());
            assert_eq!(gui.acquire_dc(1, w), Ok(paint));
        });
    }

    #[test]
    fn unrelated_refresh_does_not_publish_an_unfinished_client_paint() {
        session(|gui| {
            let a = window(gui, 1, 20);
            let b = window(gui, 2, 130);
            gui.show(1, a, 5).unwrap();
            gui.show(2, b, 5).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            let old = display.read(30, 50).unwrap();
            let p = gui.acquire_paint_dc(1, a).unwrap();
            let nested = gui.acquire_paint_dc(1, a).unwrap();
            gui.fill(
                1,
                p,
                Rect {
                    left: 0,
                    top: 0,
                    right: 74,
                    bottom: 39,
                },
                0x80000005,
            )
            .unwrap();
            let dc = gui.acquire_dc(2, b).unwrap();
            gui.text_extent(2, dc, &[65]).unwrap();
            assert_eq!(gui.release_dc(2, dc), Ok(false));
            let dc = gui.acquire_dc(2, b).unwrap();
            gui.fill(
                2,
                dc,
                Rect {
                    left: 0,
                    top: 0,
                    right: 74,
                    bottom: 39,
                },
                0x80000005,
            )
            .unwrap();
            assert_eq!(gui.release_dc(2, dc), Ok(true));
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(30, 50), Some(old));
            assert_eq!(display.read(140, 50), Some(0xffffff));
            assert_eq!(gui.release_dc(1, nested), Ok(false));
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(30, 50), Some(old));
            assert_eq!(gui.release_dc(1, p), Ok(true));
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(30, 50), Some(0xffffff));
            assert!(
                gui.windows[gui.index(1, a).unwrap()]
                    .unwrap()
                    .paint_snapshot
                    .is_none()
            );
        });
    }

    #[test]
    fn retained_paint_survives_resize_and_is_freed_on_destroy() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 5).unwrap();
            let dc = gui.acquire_paint_dc(1, id).unwrap();
            let before = gui.windows[gui.index(1, id).unwrap()].unwrap();
            let snapshot = before.paint_snapshot.unwrap();
            let retained = gui.arena[snapshot.offset..snapshot.offset + snapshot.bytes].to_vec();
            gui.fill(
                1,
                dc,
                Rect {
                    left: 0,
                    top: 0,
                    right: 74,
                    bottom: 39,
                },
                0x80000005,
            )
            .unwrap();
            gui.move_window(
                1,
                id,
                deados_abi::MoveWindow {
                    x: 30,
                    y: 30,
                    width: 90,
                    height: 70,
                    repaint: 1,
                },
            )
            .unwrap();
            let resized = gui.windows[gui.index(1, id).unwrap()].unwrap();
            assert!(
                resized.offset + resized.bytes <= snapshot.offset
                    || snapshot.offset + snapshot.bytes <= resized.offset
            );
            assert_eq!(
                &gui.arena[snapshot.offset..snapshot.offset + snapshot.bytes],
                &retained
            );
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(40, 60), Some(before.surface_color));
            gui.destroy(1, id).unwrap();
            assert_eq!(gui.release_dc(1, dc), Err(Error::Handle));
            assert_eq!(gui.surface_space(gui.arena.len(), None), Ok(0));
        });
    }
    #[test]
    fn failed_paint_snapshot_rolls_back_context_ownership() {
        let mut arena = [0u8; 25000];
        let mut scratch = [0; 8192];
        let font = Font::from_files(crate::win32k::gdi::font::files(), &mut scratch).unwrap();
        let mut gui = Session::new(&mut arena, font, 320, 240);
        let id = window(&mut gui, 1, 20);
        assert_eq!(gui.acquire_paint_dc(1, id), Err(Error::Capacity));
        assert!(gui.contexts.iter().all(Option::is_none));
        assert!(
            gui.windows[gui.index(1, id).unwrap()]
                .unwrap()
                .paint_snapshot
                .is_none()
        );
        let dc = gui.acquire_dc(1, id).unwrap();
        assert_eq!(gui.release_dc(1, dc), Ok(false));
    }
    #[test]
    fn caption_icons_are_owned_and_slots_reused_after_destroy() {
        session(|gui| {
            let id = window(gui, 1, 20);
            let mut icon = [0x80000000; 256];
            icon[0] = 0x00ff0000;
            assert_eq!(gui.set_caption_icon(2, id, Some(icon)), Err(Error::Owner));
            assert!(gui.set_caption_icon(1, id, Some(icon)).is_ok());
            let index = gui.index(1, id).unwrap();
            let slot = gui.windows[index].unwrap().icon.unwrap() as usize;
            assert_eq!(gui.caption_icons[slot], Some(icon));
            gui.set_caption_icon(1, id, None).unwrap();
            assert!(gui.caption_icons[slot].is_none());
            gui.set_caption_icon(1, id, Some(icon)).unwrap();
            gui.destroy(1, id).unwrap();
            assert!(gui.caption_icons[slot].is_none());
        });
    }
    #[test]
    fn device_change_reaches_each_top_level_window() {
        session(|gui| {
            let first = window(gui, 1, 10);
            let second = window(gui, 2, 100);
            assert!(gui.device_nodes_changed());
            for (owner, id) in [(1, first), (2, second)] {
                let mut messages = core::iter::from_fn(|| gui.receive(owner))
                    .filter(|m| m.message == 0x219);
                let m = messages.next().unwrap();
                assert_eq!((m.window, m.wparam, m.lparam), (u64::from(id), 7, 0));
                assert!(messages.next().is_none());
            }
        });
    }
    #[test]
    fn display_change_clamps_geometry_and_broadcasts_actual_dimensions() {
        session(|gui| {
            let w = window(gui, 1, 230);
            gui.pointer = (319, 239);
            assert!(gui.can_change_display());
            assert_eq!(gui.change_display(0, 100), Err(Error::Geometry));
            assert_eq!((gui.width, gui.height), (320, 240));
            gui.change_display(160, 120).unwrap();
            assert_eq!((gui.width, gui.height), (160, 120));
            assert_eq!(gui.pointer, (159, 119));
            let rect = gui.window_rect(1, w).unwrap();
            assert_eq!(
                (rect.left, rect.top, rect.right, rect.bottom),
                (80, 20, 160, 84)
            );
            let mut found = false;
            while let Some(msg) = gui.receive(1) {
                if msg.message == 0x7e {
                    assert_eq!(msg.wparam, 32);
                    assert_eq!(msg.lparam, 160 | (120 << 16));
                    found = true;
                }
            }
            assert!(found);
        });
    }
    #[test]
    fn display_change_keeps_maximized_restore_placement_reachable() {
        for (x, y, width, height, minimized, expected) in [
            (230, 140, 80, 64, false, (80, 28, 160, 92)),
            (230, 140, 80, 64, true, (80, 28, 160, 92)),
            (30, 40, 200, 128, false, (0, 0, 200, 128)),
            (10, 20, 80, 64, false, (10, 20, 90, 84)),
        ] {
            let mut arena = std::vec![0; 1024 * 1024];
            let mut scratch = [0; 8192];
            let font = Font::from_files(crate::win32k::gdi::font::files(), &mut scratch).unwrap();
            let mut gui = Session::new(&mut arena, font, 320, 240);
            let id = gui
                .create(
                    1,
                    Create {
                        x,
                        y,
                        width,
                        height,
                        style: 0x00cf0000,
                        ..Create::default()
                    },
                    &[65],
                )
                .unwrap();
            gui.show(1, id, 3).unwrap();
            if minimized {
                gui.show(1, id, 6).unwrap();
            }
            gui.change_display(160, 120).unwrap();
            gui.show(1, id, 9).unwrap();
            let rect = gui.window_rect(1, id).unwrap();
            assert_eq!((rect.left, rect.top, rect.right, rect.bottom), expected);
            let state = gui.window_information(id).unwrap();
            assert_eq!((state.visible, state.minimized, state.maximized), (1, 0, 0));
        }
    }
    fn pointer(x: i16, y: i16, buttons: u8) -> Event {
        Event::Pointer(PointerEvent {
            dx: x,
            dy: y,
            buttons,
            wheel: 0,
            x_overflow: false,
            y_overflow: false,
        })
    }
    fn key() -> Event {
        Event::Key(KeyEvent {
            scan: 30,
            extended: false,
            pressed: true,
            virtual_key: 65,
            character: Some(97),
            modifiers: Modifiers::default(),
        })
    }
    fn caption_pixel(gui: &Session<'_>, owner: u32, id: u32) -> u32 {
        let window = gui.windows[gui.index(owner, id).unwrap()].unwrap();
        let offset =
            window.offset + (4 * window.width as usize + deados_abi::FRAME_BORDER as usize) * 4;
        u32::from_le_bytes(gui.arena[offset..offset + 4].try_into().unwrap())
    }
    #[test]
    fn dc_readback_checks_bounds_ownership_and_lifetime() {
        session(|gui| {
            let id = window(gui, 1, 0);
            let dc = gui.acquire_dc(1, id).unwrap();
            gui.pixel(1, dc, (2, 1), Some(0x123456)).unwrap();
            gui.pixel(1, dc, (3, 1), Some(0x789abc)).unwrap();
            assert_eq!(gui.read_dc_row(1, dc, 2, 1, 2).unwrap(), &[0x12, 0x34, 0x56, 0, 0x78, 0x9a, 0xbc, 0]);
            assert!(gui.read_dc_row(2, dc, 2, 1, 2).is_err());
            for (x, y, width) in [(-1, 0, 1), (0, -1, 1), (0, 0, 0), (0, 0, u32::MAX), (0, i32::MAX, 1)] {
                assert_eq!(gui.read_dc_row(1, dc, x, y, width), Err(Error::Geometry));
            }
            gui.release_dc(1, dc).unwrap();
            assert!(gui.read_dc_row(1, dc, 2, 1, 2).is_err());
        });
    }
    #[test]
    fn dc_snapshots_validate_ownership_and_all_fields_before_restore() {
        session(|gui| {
            let id = window(gui, 1, 0);
            let dc = gui.acquire_dc(1, id).unwrap();
            let original = gui.dc_attributes(1, dc).unwrap();
            gui.text_color(1, dc, 0x123456).unwrap();
            let changed = gui.dc_attributes(1, dc).unwrap();
            assert!(gui.dc_attributes(2, dc).is_err());
            assert!(gui.restore_attributes(2, dc, original).is_err());
            let mut invalid = original;
            invalid.background_mode = 0;
            assert_eq!(gui.restore_attributes(1, dc, invalid), Err(Error::Geometry));
            invalid = original;
            invalid.font = 0;
            assert_eq!(gui.restore_attributes(1, dc, invalid), Err(Error::Handle));
            assert_eq!(gui.dc_attributes(1, dc), Ok(changed));
            gui.restore_attributes(1, dc, original).unwrap();
            assert_eq!(gui.dc_attributes(1, dc), Ok(original));
            gui.release_dc(1, dc).unwrap();
            assert!(gui.restore_attributes(1, dc, changed).is_err());
        });
    }
    #[test]
    fn selected_font_has_a_restorable_default_and_survives_deferred_deletion() {
        session(|gui| {
            let id = window(gui, 1, 0);
            let font = gui
                .create_font(
                    1,
                    &deados_abi::LogicalFont {
                        height: -16,
                        weight: 400,
                        charset: 1,
                        ..deados_abi::LogicalFont::default()
                    },
                )
                .unwrap();
            let dc = gui.acquire_dc(1, id).unwrap();
            let previous = gui.select_font(1, dc, font).unwrap();
            assert_ne!(previous, 0, "SelectObject must return a real default font");
            assert_eq!(gui.select_font(1, dc, 0), Err(Error::Handle));
            assert_eq!(gui.delete_gdi(1, font), Ok(()));
            assert_eq!(gui.delete_gdi(1, font), Ok(()));
            assert!(gui.text_extent(1, dc, &[65]).is_ok());
            assert_eq!(gui.select_font(1, dc, previous), Ok(font));
            assert_eq!(gui.delete_gdi(1, font), Err(Error::Handle));
            gui.release_dc(1, dc).unwrap();
        });
    }
    #[test]
    fn common_contexts_isolate_attributes_reset_on_release_and_reject_stale_or_foreign_use() {
        session(|gui| {
            let first = window(gui, 1, 0);
            let dc = gui.acquire_dc(1, first).unwrap();
            let other = gui.acquire_dc(1, first).unwrap();
            assert_ne!(dc, first);
            assert_eq!(gui.current_object(1, dc, 6), gui.stock_object(13));
            assert_eq!(gui.text_color(1, dc, 0x123456), Ok(0));
            assert_eq!(gui.background_color(1, dc, 0x654321), Ok(0xffffff));
            assert_eq!(gui.background_mode(1, dc, 1), Ok(2));
            assert_eq!(gui.text_color(1, other, 0), Ok(0));
            assert_eq!(gui.background_color(1, other, 0xffffff), Ok(0xffffff));
            assert_eq!(gui.background_mode(1, other, 2), Ok(2));
            assert_eq!(gui.current_object(2, dc, 6), Err(Error::Owner));
            gui.release_dc(1, dc).unwrap();
            assert!(matches!(gui.text_extent(1, dc, &[65]), Err(Error::Handle)));
            for _ in 0..100 {
                let fresh = gui.acquire_dc(1, first).unwrap();
                assert_ne!(fresh, dc);
                assert_eq!(gui.text_color(1, fresh, 0), Ok(0));
                assert_eq!(gui.background_color(1, fresh, 0xffffff), Ok(0xffffff));
                assert_eq!(gui.background_mode(1, fresh, 2), Ok(2));
                gui.release_dc(1, fresh).unwrap();
            }
            gui.destroy(1, first).unwrap();
            assert_eq!(gui.current_object(1, other, 6), Err(Error::Handle));
        });
    }
    #[test]
    fn client_dc_keeps_caller_selections_and_retires_with_either_process() {
        session(|gui| {
            let root = window(gui, 1, 0);
            let slot = gui.index(1, root).unwrap();
            gui.windows[slot].as_mut().unwrap().own_dc = true;
            let child = gui
                .create(
                    1,
                    Create {
                        width: 20,
                        height: 10,
                        style: 0x40000000,
                        parent: root as u64,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            assert_eq!(gui.acquire_dc(2, child + 100), Err(Error::Handle));
            gui.show(1, root, 5).unwrap();
            gui.present(
                &mut RecordingScanout::new(),
                &mut Cursor::new(320, 240).unwrap(),
            );
            // Another process neither borrows nor replaces a private DC.
            let private = gui.acquire_dc(1, root).unwrap();
            let common = gui.acquire_dc(2, root).unwrap();
            assert_ne!(gui.acquire_dc(2, root), Ok(common));
            assert_eq!(gui.acquire_dc(1, root), Ok(private));
            assert_eq!(gui.pixel(2, common, (1, 1), Some(0x112233)), Ok(0x112233));
            assert_eq!(gui.pixel(1, private, (1, 1), None), Ok(0x112233));
            // Only the window's own process can publish its paint directly.
            assert_eq!(gui.acquire_paint_dc(1, root), Ok(private));
            assert!(gui.paint_client(1, private).is_some());
            assert!(gui.paint_client(2, common).is_none());
            assert_eq!(gui.finish_dc(1, private, true), Ok((true, true)));
            assert_eq!(gui.release_dc(2, common), Ok(true));
            assert_eq!(gui.acquire_dc(1, root), Ok(private));
            let own = gui.acquire_dc(1, child).unwrap();
            let dc = gui.acquire_dc(2, child).unwrap();
            assert_eq!(gui.window_from_dc(2, dc), Ok(Some(child)));
            assert_eq!(gui.release_dc(1, dc), Err(Error::Owner));
            assert_eq!(gui.text_color(2, dc, 0x123456), Ok(0));
            assert_eq!(gui.text_color(1, own, 0), Ok(0));
            assert_eq!(gui.blit_row(2, dc, 0, 0, &[0x112233]), Ok(()));
            assert_eq!(gui.publish_blit(2, dc), Ok(true));
            assert_eq!(gui.pixel(1, own, (0, 0), None), Ok(0x332211));
            assert_eq!(gui.pixel(2, dc, (20, 0), Some(0)), Err(Error::Geometry));
            let corner = Rect {
                left: 2,
                top: 2,
                right: 6,
                bottom: 6,
            };
            assert_eq!(gui.focus_rect(2, dc, corner), Ok(()));
            gui.remove_owner(2);
            assert_eq!(gui.window_from_dc(2, dc), Err(Error::Handle));
            assert_eq!(gui.window_from_dc(1, own), Ok(Some(child)));
            let other = gui.acquire_dc(3, child).unwrap();
            gui.destroy(1, root).unwrap();
            assert_eq!(gui.release_dc(3, other), Err(Error::Handle));
            assert!(gui.contexts.iter().all(Option::is_none));
        });
    }

    #[test]
    fn font_selected_in_two_contexts_retires_only_after_the_last_reference() {
        session(|gui| {
            let id = window(gui, 1, 0);
            let a = gui.acquire_dc(1, id).unwrap();
            let b = gui.acquire_dc(1, id).unwrap();
            let font = gui
                .create_font(
                    1,
                    &deados_abi::LogicalFont {
                        height: -16,
                        weight: 400,
                        charset: 1,
                        ..deados_abi::LogicalFont::default()
                    },
                )
                .unwrap();
            let stock = gui.select_font(1, a, font).unwrap();
            assert_eq!(gui.select_font(1, b, font), Ok(stock));
            gui.delete_gdi(1, font).unwrap();
            assert_eq!(gui.select_font(1, a, font), Err(Error::Handle));
            gui.release_dc(1, a).unwrap();
            assert!(gui.text_extent(1, b, &[65]).is_ok());
            gui.destroy(1, id).unwrap();
            assert!(gui.object(1, font, 1).is_err());
            assert_eq!(gui.current_object(1, b, 6), Err(Error::Handle));
            let id = window(gui, 1, 0);
            let dc = gui.acquire_dc(1, id).unwrap();
            gui.remove_owner(1);
            assert_eq!(gui.current_object(1, dc, 6), Err(Error::Handle));
            assert_eq!(gui.delete_gdi(2, stock), Ok(()));
        });
    }
    #[test]
    fn focus_pattern_matches_native_gray_brush_and_second_xor_restores() {
        session(|gui| {
            let id = gui
                .create(
                    1,
                    Create {
                        width: 32,
                        height: 32,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            let full = Rect {
                left: 0,
                top: 0,
                right: 32,
                bottom: 32,
            };
            let dc = gui.acquire_dc(1, id).unwrap();
            let brush = gui.create_gdi(1, 2, 0xf0f0f0).unwrap();
            gui.fill(1, dc, full, brush).unwrap();
            gui.delete_gdi(1, brush).unwrap();
            gui.background_color(1, dc, 0xf0f0f0).unwrap();
            gui.text_color(1, dc, 0).unwrap();
            let window = gui.windows[gui.index(1, id).unwrap()].unwrap();
            let before = gui.arena[window.offset..window.offset + window.bytes].to_vec();
            let pixel = |gui: &Session<'_>, x: usize, y: usize| {
                let offset = window.offset + (y * window.width as usize + x) * 4;
                u32::from_le_bytes(gui.arena[offset..offset + 4].try_into().unwrap()) & 0xffffff
            };
            let rect = Rect {
                left: 2,
                top: 2,
                right: 18,
                bottom: 18,
            };
            gui.focus_rect(1, dc, rect).unwrap();
            // Captured from native DrawFocusRect on an owned 32bpp memory DIB,
            // with brush origin (0,0), black text and an F0F0F0 background.
            assert_eq!(
                (2..18)
                    .map(|x| pixel(gui, x, 2))
                    .collect::<std::vec::Vec<_>>(),
                [
                    0xf0f0f0, 0, 0xf0f0f0, 0, 0xf0f0f0, 0, 0xf0f0f0, 0, 0xf0f0f0, 0, 0xf0f0f0, 0,
                    0xf0f0f0, 0, 0xf0f0f0, 0
                ]
            );
            assert_eq!(pixel(gui, 3, 3), 0xf0f0f0, "interior remains untouched");
            gui.focus_rect(1, dc, rect).unwrap();
            assert_eq!(
                &gui.arena[window.offset..window.offset + window.bytes],
                &before
            );
            gui.focus_rect(1, dc, Rect { left: 3, ..rect }).unwrap();
            assert_eq!(
                (pixel(gui, 3, 2), pixel(gui, 4, 2)),
                (0, 0xf0f0f0),
                "moving the rectangle does not reset the device brush phase"
            );
        });
    }
    fn dispatch_caption_defaults(gui: &mut Session<'_>, owner: u32) -> std::vec::Vec<Message> {
        let mut messages = std::vec::Vec::new();
        while let Some(message) = gui.receive(owner) {
            if message.message == 0x86 {
                gui.caption_activation(owner, message.window as u32, message.wparam != 0, true)
                    .unwrap();
            }
            messages.push(message);
        }
        messages
    }
    #[test]
    fn topmost_nonactivating_taskbar_routes_right_click_and_restores_foreign_focus() {
        session(|gui| {
            let app = window(gui, 1, 10);
            let control = gui
                .create(
                    1,
                    Create {
                        x: 5,
                        y: 3,
                        width: 25,
                        height: 13,
                        style: 0x40000000,
                        parent: app as u64,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.show(1, app, 5).unwrap();
            gui.show(1, control, 5).unwrap();
            gui.set_focus_inline(1, control).unwrap();
            let bar = gui
                .create(
                    2,
                    Create {
                        x: 0,
                        y: 60,
                        width: 160,
                        height: 20,
                        style: 0x80000000,
                        exstyle: 0x08000008,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.show(2, bar, 4).unwrap();
            // Raising a normal window cannot cover the taskbar at an overlap.
            gui.set_focus_inline(1, control).unwrap();
            while gui.receive(1).is_some() {}
            while gui.receive(2).is_some() {}
            gui.input(pointer(
                (20 - gui.pointer.0) as i16,
                (gui.pointer.1 - 65) as i16,
                2,
            ))
            .unwrap();
            gui.input(pointer(0, 0, 0)).unwrap();
            let events: std::vec::Vec<_> = core::iter::from_fn(|| gui.receive(2)).collect();
            assert!(
                events
                    .iter()
                    .any(|m| m.window == bar as u64 && m.message == 0x204 && m.wparam & 2 != 0)
            );
            assert!(
                events
                    .iter()
                    .any(|m| m.window == bar as u64 && m.message == 0x205 && m.wparam & 2 == 0)
            );
            assert_eq!(
                (
                    gui.foreground_owner,
                    gui.last_input_owner,
                    gui.active,
                    gui.focus
                ),
                (1, 2, app, control)
            );
            let popup = gui
                .create(
                    2,
                    Create {
                        x: 3,
                        y: 28,
                        width: 65,
                        height: 31,
                        parent: bar as u64,
                        style: 0x80000000,
                        exstyle: 0x08000000,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.show(2, popup, 4).unwrap();
            gui.set_focus_inline(2, popup).unwrap();
            assert_eq!((gui.active, gui.focus), (app, popup));
            assert!(
                gui.stack_key(gui.windows[gui.index(2, popup).unwrap()].unwrap())
                    .0
            );
            gui.set_focus_inline(2, 0).unwrap();
            gui.show(2, popup, 0).unwrap();
            assert_eq!((gui.active, gui.focus), (app, control));
            assert!(gui.set_foreground_window(2, app).unwrap());
            assert_eq!(gui.focus, control);
            gui.show_from(2, app, 6).unwrap();
            assert!(gui.set_foreground_window(2, app).unwrap());
            assert_eq!(gui.focus, control);
        });
    }
    #[test]
    fn raising_a_visible_window_preserves_focus_and_reports_only_changes() {
        session(|gui| {
            let app = window(gui, 1, 10);
            let popup = window(gui, 2, 110);
            gui.show(1, app, 5).unwrap();
            assert!(gui.raise_visible(2, popup).is_err());
            gui.show(2, popup, 4).unwrap();
            assert!(!gui.raise_visible(2, popup).unwrap());
            assert!(gui.raise_visible(1, app).unwrap());
            assert!(gui.raise_visible(2, popup).unwrap());
            assert_eq!(gui.enumerate_windows()[0], popup);
            assert!(!gui.raise_visible(2, popup).unwrap());
            assert!(gui.raise_visible(1, popup).is_err());
            assert_eq!((gui.active, gui.focus), (app, app));
            gui.destroy(2, popup).unwrap();
            assert!(gui.raise_visible(2, popup).is_err());
        });
    }
    #[test]
    fn hotkeys_own_registration_route_chords_and_retire_on_window_destruction() {
        session(|gui| {
            let app = window(gui, 1, 10);
            let shell = window(gui, 2, 110);
            gui.show(1, app, 5).unwrap();
            gui.show(2, shell, 4).unwrap();
            gui.register_hotkey(2, shell, 20, 0x4002, 27).unwrap();
            assert_eq!(gui.register_hotkey(1, app, 21, 2, 27), Err(1409));
            assert_eq!(gui.unregister_hotkey(1, shell, 20), Err(1400));
            while gui.receive(1).is_some() {}
            while gui.receive(2).is_some() {}
            let event = |vk, pressed| {
                Event::Key(KeyEvent {
                    scan: 1,
                    extended: false,
                    pressed,
                    virtual_key: vk,
                    character: None,
                    modifiers: Modifiers::default(),
                })
            };
            gui.input(event(17, true)).unwrap();
            gui.input(event(27, true)).unwrap();
            gui.input(event(27, true)).unwrap();
            let messages: std::vec::Vec<_> = core::iter::from_fn(|| gui.receive(2)).collect();
            let notices: std::vec::Vec<_> =
                messages.iter().filter(|m| m.message == 0x312).collect();
            assert_eq!(notices.len(), 1);
            assert_eq!((notices[0].wparam, notices[0].lparam), (20, 2 | (27 << 16)));
            assert_eq!(gui.last_input_owner, 2);
            gui.input(event(27, false)).unwrap();
            gui.input(event(17, false)).unwrap();
            gui.destroy(2, shell).unwrap();
            gui.register_hotkey(1, app, 21, 2, 27).unwrap();
            gui.unregister_hotkey(1, app, 21).unwrap();
            assert_eq!(gui.unregister_hotkey(1, app, 21), Err(1419));
        });
    }

    #[test]
    fn menu_band_changes_client_and_child_origins_without_exposing_caption_pixels() {
        session(|gui| {
            let root = window(gui, 1, 10);
            let child = gui
                .create(
                    1,
                    Create {
                        x: 2,
                        y: 3,
                        width: 20,
                        height: 10,
                        style: 0x40000000,
                        parent: root as u64,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            let before = gui.client_rect(1, root).unwrap();
            let position = gui.window_rect(1, child).unwrap();
            let dc = gui.acquire_dc(1, root).unwrap();
            assert!(gui.set_menu_bar(1, root, true).is_err());
            gui.release_dc(1, dc).unwrap();
            assert!(gui.set_menu_bar(2, root, true).is_err());
            gui.set_menu_bar(1, root, true).unwrap();
            assert_eq!(
                gui.client_rect(1, root).unwrap().bottom,
                before.bottom - deados_abi::MENU_BAR_HEIGHT
            );
            assert_eq!(
                gui.window_rect(1, child).unwrap().top,
                position.top + deados_abi::MENU_BAR_HEIGHT
            );
            let title = caption_pixel(gui, 1, root);
            let dc = gui.acquire_menu_dc(1, root).unwrap();
            gui.fill(
                1,
                dc,
                Rect {
                    left: -100,
                    top: -100,
                    right: 500,
                    bottom: 500,
                },
                0x80000005,
            )
            .unwrap();
            assert_eq!(caption_pixel(gui, 1, root), title);
            assert!(gui.set_menu_bar(1, root, false).is_err());
            gui.release_dc(1, dc).unwrap();
            gui.show(1, root, 5).unwrap();
            while gui.receive(1).is_some() {}
            let y = 20 + deados_abi::FRAME_BORDER + deados_abi::CAPTION_HEIGHT + 2;
            gui.input(pointer(
                (20 - gui.pointer.0) as i16,
                (gui.pointer.1 - y) as i16,
                1,
            ))
            .unwrap();
            gui.input(pointer(0, 0, 0)).unwrap();
            let messages: std::vec::Vec<_> = core::iter::from_fn(|| gui.receive(1)).collect();
            assert!(messages.iter().any(|m| m.message == 0xa1 && m.wparam == 5));
            assert!(messages.iter().any(|m| m.message == 0xa2 && m.wparam == 5));
            gui.set_menu_bar(1, root, false).unwrap();
            assert_eq!(gui.client_rect(1, root).unwrap().bottom, before.bottom);
            assert_eq!(gui.window_rect(1, child).unwrap().top, position.top);
            assert!(gui.acquire_menu_dc(1, root).is_err());
        });
    }

    #[test]
    fn menu_focus_keeps_owner_active_and_foreign_task_actions_are_limited() {
        session(|gui| {
            let root = window(gui, 1, 10);
            let other = window(gui, 2, 120);
            gui.show(1, root, 5).unwrap();
            gui.show(2, other, 4).unwrap();
            dispatch_caption_defaults(gui, 1);
            let popup = gui
                .create(
                    1,
                    Create {
                        x: 11,
                        y: 51,
                        width: 60,
                        height: 32,
                        parent: root as u64,
                        style: 0x80000000,
                        exstyle: 0x08000000,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.show(1, popup, 4).unwrap();
            gui.set_focus_inline(1, popup).unwrap();
            assert_eq!((gui.active, gui.focus), (root, popup));
            assert!(
                dispatch_caption_defaults(gui, 1)
                    .iter()
                    .all(|m| m.message != 0x86 || m.wparam != 0)
            );
            gui.set_focus_inline(1, root).unwrap();
            gui.show(1, popup, 0).unwrap();
            assert!(gui.show_from(99, other, 6).is_err());
            assert!(gui.show_from(1, other, 0).is_err());
            gui.show_from(1, other, 6).unwrap();
            assert_eq!(gui.window_information(other).unwrap().minimized, 1);
            gui.show_from(1, other, 9).unwrap();
            assert_eq!(gui.window_information(other).unwrap().minimized, 0);
            gui.set_foreground_window(2, root).unwrap();
            let message = Message {
                window: other as u64,
                message: 0x10,
                ..Message::default()
            };
            assert!(gui.post(99, message).is_err());
            assert!(
                gui.post(
                    1,
                    Message {
                        message: 0x0c,
                        ..message
                    }
                )
                .is_err()
            );
            gui.post(1, message).unwrap();
            assert!(
                core::iter::from_fn(|| gui.receive(2))
                    .any(|m| m.window == other as u64 && m.message == 0x10)
            );
        });
    }

    #[test]
    fn application_activation_reports_peer_threads_only_on_owner_changes() {
        session(|gui| {
            let first = window(gui, 1, 10);
            let second = window(gui, 2, 110);
            for w in gui.windows.iter_mut().flatten() {
                w.creator_thread = w.owner + 40;
            }
            gui.show(1, first, 5).unwrap();
            while gui.receive(1).is_some() {}
            gui.show(2, second, 5).unwrap();
            gui.show(2, second, 1).unwrap();
            for (owner, id, active, peer) in [(1, first, 0, 42), (2, second, 1, 41)] {
                let mut messages = core::iter::from_fn(|| gui.receive(owner))
                    .filter(|m| m.message == 0x1c);
                let m = messages.next().unwrap();
                assert_eq!((m.window, m.wparam, m.lparam), (u64::from(id), active, peer));
                assert!(messages.next().is_none());
            }
        });
    }
    #[test]
    fn startup_foreground_handoff_is_one_shot_and_revoked_by_new_input() {
        session(|gui| {
            let parent = window(gui, 1, 10);
            gui.show(1, parent, 5).unwrap();
            gui.allow_startup_foreground(1, 2);
            let child = window(gui, 2, 110);
            let edit = gui
                .create(
                    2,
                    Create {
                        x: 3,
                        y: 3,
                        width: 25,
                        height: 13,
                        style: 0x40000000,
                        parent: child as u64,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.show(2, edit, 5).unwrap();
            gui.set_focus_inline(2, edit).unwrap();
            gui.show(2, child, 5).unwrap();
            assert_eq!(
                (gui.active, gui.foreground_owner, gui.focus),
                (child, 2, edit)
            );
            assert!(!gui.startup_grants.contains(&Some(2)));
            gui.allow_startup_foreground(2, 3);
            gui.input(key()).unwrap();
            assert!(!gui.startup_grants.contains(&Some(3)));
            gui.allow_startup_foreground(99, 4);
            assert!(!gui.startup_grants.contains(&Some(4)));
        });
    }
    #[test]
    fn cold_dialog_focus_and_show_preserve_inactive_caption_until_pointer_activation() {
        session(|gui| {
            let root = window(gui, 1, 10);
            let child = gui
                .create(
                    1,
                    Create {
                        x: 5,
                        y: 5,
                        width: 20,
                        height: 12,
                        style: 0x40000000,
                        parent: root as u64,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.show(1, child, 5).unwrap();
            gui.set_focus_inline(1, child).unwrap();
            let messages = dispatch_caption_defaults(gui, 1);
            assert!(messages.iter().any(|m| m.message == 0x86 && m.wparam == 0));
            assert!(!messages.iter().any(|m| matches!(m.message, 7 | 8)));
            assert_eq!(
                (gui.active, gui.foreground_owner, gui.focus),
                (root, 0, child)
            );
            gui.show(1, root, 5).unwrap();
            assert!(
                !dispatch_caption_defaults(gui, 1)
                    .iter()
                    .any(|m| m.message == 0x86)
            );
            assert_eq!(
                caption_pixel(gui, 1, root),
                deados_abi::SYSTEM_COLORS_RGB[3]
            );
            gui.input(pointer(-140, 65, 1)).unwrap();
            assert_eq!(
                (gui.active, gui.foreground_owner, gui.focus),
                (root, 1, child)
            );
            let messages = dispatch_caption_defaults(gui, 1);
            assert!(messages.iter().any(|m| m.message == 0x86 && m.wparam == 1));
            assert!(!messages.iter().any(|m| matches!(m.message, 7 | 8)));
            assert_eq!(
                caption_pixel(gui, 1, root),
                deados_abi::SYSTEM_COLORS_RGB[2]
            );
        });
    }
    #[test]
    fn keyboard_input_grants_cold_focus_foreground_before_delivering_the_key() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.set_focus(1, id).unwrap();
            gui.show(1, id, 5).unwrap();
            dispatch_caption_defaults(gui, 1);
            assert_eq!(gui.foreground_owner, 0);
            assert!(gui.input(key()).unwrap());
            assert_eq!(gui.foreground_owner, 1);
            let messages = dispatch_caption_defaults(gui, 1);
            assert_eq!((messages[0].message, messages[0].wparam), (0x1c, 1));
            assert_eq!((messages[1].message, messages[1].wparam), (0x86, 1));
            assert_eq!(messages[2].message, 0x100);
            assert_eq!(gui.focus, id);
            assert_eq!(caption_pixel(gui, 1, id), deados_abi::SYSTEM_COLORS_RGB[2]);
        });
    }
    #[test]
    fn default_caption_state_is_independent_and_no_redraw_survives_later_frame_paint() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 5).unwrap();
            // Activation sends WM_NCACTIVATE; default processing owns its state.
            assert_eq!(caption_pixel(gui, 1, id), deados_abi::SYSTEM_COLORS_RGB[3]);
            dispatch_caption_defaults(gui, 1);
            assert_eq!(caption_pixel(gui, 1, id), deados_abi::SYSTEM_COLORS_RGB[2]);
            assert_eq!(
                gui.caption_activation(2, id, false, true),
                Err(Error::Owner)
            );
            gui.caption_activation(1, id, false, false).unwrap();
            assert_eq!((gui.active, gui.foreground_owner, gui.focus), (id, 1, id));
            assert_eq!(caption_pixel(gui, 1, id), deados_abi::SYSTEM_COLORS_RGB[2]);
            gui.set_title(1, id, &[66]).unwrap();
            assert_eq!(caption_pixel(gui, 1, id), deados_abi::SYSTEM_COLORS_RGB[3]);
            gui.caption_activation(1, id, true, true).unwrap();
            assert_eq!(caption_pixel(gui, 1, id), deados_abi::SYSTEM_COLORS_RGB[2]);
            gui.set_focus(1, 0).unwrap();
            gui.show(1, id, 0).unwrap();
            dispatch_caption_defaults(gui, 1);
            assert_eq!((gui.active, gui.foreground_owner, gui.focus), (0, 0, 0));
            assert!(
                !gui.windows[gui.index(1, id).unwrap()]
                    .unwrap()
                    .caption_active
            );
            gui.show(1, id, 5).unwrap();
            dispatch_caption_defaults(gui, 1);
            assert_eq!((gui.active, gui.foreground_owner, gui.focus), (id, 1, id));
            assert_eq!(caption_pixel(gui, 1, id), deados_abi::SYSTEM_COLORS_RGB[2]);
        });
    }
    #[test]
    fn programmatic_foreign_focus_does_not_transfer_foreground_and_exit_retires_caption_state() {
        session(|gui| {
            let first = window(gui, 1, 10);
            let second = window(gui, 2, 110);
            gui.show(1, first, 5).unwrap();
            dispatch_caption_defaults(gui, 1);
            gui.set_focus_inline(2, second).unwrap();
            gui.show(2, second, 5).unwrap();
            dispatch_caption_defaults(gui, 1);
            let messages = dispatch_caption_defaults(gui, 2);
            assert!(messages.iter().any(|m| m.message == 0x86 && m.wparam == 0));
            assert_eq!(
                (gui.active, gui.foreground_owner, gui.focus),
                (second, 1, second)
            );
            assert_eq!(
                caption_pixel(gui, 1, first),
                deados_abi::SYSTEM_COLORS_RGB[3]
            );
            assert_eq!(
                caption_pixel(gui, 2, second),
                deados_abi::SYSTEM_COLORS_RGB[3]
            );
            gui.input(pointer(-40, 65, 1)).unwrap();
            dispatch_caption_defaults(gui, 2);
            assert_eq!(gui.foreground_owner, 2);
            assert_eq!(
                caption_pixel(gui, 2, second),
                deados_abi::SYSTEM_COLORS_RGB[2]
            );
            gui.remove_owner(2);
            assert!(gui.receive(2).is_none());
            assert_eq!(
                gui.caption_activation(2, second, true, true),
                Err(Error::Handle)
            );
            dispatch_caption_defaults(gui, 1);
            assert_eq!(
                (gui.active, gui.foreground_owner, gui.focus),
                (first, 1, first)
            );
            assert_eq!(
                caption_pixel(gui, 1, first),
                deados_abi::SYSTEM_COLORS_RGB[2]
            );
            gui.destroy(1, first).unwrap();
            assert_eq!((gui.active, gui.foreground_owner, gui.focus), (0, 0, 0));
            let next = window(gui, 2, 10);
            assert_ne!(next, second);
            assert!(
                !gui.windows[gui.index(2, next).unwrap()]
                    .unwrap()
                    .caption_active
            );
        });
    }
    #[test]
    fn enlarged_client_does_not_inherit_the_old_frame() {
        session(|gui| {
            let id = gui
                .create(
                    1,
                    Create {
                        style: 0x00ca0000,
                        width: 120,
                        height: 80,
                        background: 0xf0f0f0,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.move_window(
                1,
                id,
                deados_abi::MoveWindow {
                    x: 0,
                    y: 0,
                    width: 150,
                    height: 100,
                    repaint: 1,
                },
            )
            .unwrap();
            let window = gui.windows[gui.index(1, id).unwrap()].unwrap();
            for (x, y) in [(119, 40), (60, 79)] {
                let at = window.offset + (y * 150 + x) * 4;
                let pixel = u32::from_le_bytes(gui.arena[at..at + 4].try_into().unwrap());
                assert_eq!(pixel, window.surface_color);
            }
        });
    }

    #[test]
    fn resize_preserves_pixels_across_pitch_changes_and_relocation_and_rolls_back_capacity_failure()
    {
        session(|gui| {
            let make = |gui: &mut Session<'_>, width, height| {
                gui.create(
                    1,
                    Create {
                        width,
                        height,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap()
            };
            let front = make(gui, 32, 10);
            let target = make(gui, 40, 10);
            let back = make(gui, 32, 10);
            let old = gui.windows[gui.index(1, target).unwrap()].unwrap();
            for y in 0..10 {
                for x in 0..40 {
                    let at = old.offset + (y * 40 + x) * 4;
                    gui.arena[at..at + 4].copy_from_slice(&((y * 100 + x) as u32).to_le_bytes());
                }
            }
            gui.move_window(
                1,
                target,
                deados_abi::MoveWindow {
                    x: 8,
                    y: 9,
                    width: 50,
                    height: 8,
                    repaint: 0,
                },
            )
            .unwrap();
            gui.move_window(
                1,
                target,
                deados_abi::MoveWindow {
                    x: 12,
                    y: 15,
                    width: 36,
                    height: 12,
                    repaint: 0,
                },
            )
            .unwrap();
            let resized = gui.windows[gui.index(1, target).unwrap()].unwrap();
            assert_ne!(resized.offset, old.offset);
            for y in 0..8 {
                for x in 0..36 {
                    let at = resized.offset + (y * 36 + x) * 4;
                    assert_eq!(
                        u32::from_le_bytes(gui.arena[at..at + 4].try_into().unwrap()),
                        (y * 100 + x) as u32
                    );
                }
            }
            assert!(
                gui.move_window(
                    1,
                    target,
                    deados_abi::MoveWindow {
                        x: 1,
                        y: 1,
                        width: 8192,
                        height: 8192,
                        repaint: 0
                    }
                )
                .is_err()
            );
            let unchanged = gui.windows[gui.index(1, target).unwrap()].unwrap();
            assert_eq!(
                (
                    unchanged.x,
                    unchanged.y,
                    unchanged.width,
                    unchanged.height,
                    unchanged.offset
                ),
                (12, 15, 36, 12, resized.offset)
            );
            for id in [front, back] {
                let w = gui.windows[gui.index(1, id).unwrap()].unwrap();
                assert!(
                    gui.arena[w.offset..w.offset + w.bytes]
                        .iter()
                        .all(|b| *b == 0)
                );
            }
        });
    }
    #[test]
    fn tracked_popup_dismisses_on_outside_press_without_swallowing_the_real_target() {
        session(|gui| {
            let anchor = window(gui, 1, 10);
            gui.show(1, anchor, 5).unwrap();
            let other = window(gui, 1, 150);
            gui.show(1, other, 5).unwrap();
            let popup = gui
                .create(
                    1,
                    Create {
                        x: 10,
                        y: 100,
                        width: 80,
                        height: 40,
                        parent: anchor as u64,
                        exstyle: 0x08000000,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.show(1, popup, 4).unwrap();
            gui.track_popup(1, popup, anchor).unwrap();
            while gui.receive(1).is_some() {}
            gui.input(pointer(
                (160 - gui.pointer.0) as i16,
                (gui.pointer.1 - 50) as i16,
                1,
            ))
            .unwrap();
            let messages: [Option<Message>; 8] = core::array::from_fn(|_| gui.receive(1));
            assert!(
                messages
                    .iter()
                    .flatten()
                    .any(|m| m.window == popup as u64 && m.message == 0x1f)
            );
            assert!(
                messages
                    .iter()
                    .flatten()
                    .any(|m| m.window == other as u64 && m.message == 0x201)
            );
            assert!(gui.popup.is_none());
        });
    }
    #[test]
    fn input_pairs_share_focus_and_delivered_keys_until_detach_or_exit() {
        session(|gui| {
            let a = window(gui, 1, 10);
            let b = window(gui, 2, 20);
            gui.show(1, a, 5).unwrap();
            while gui.receive(1).is_some() {}
            assert!(gui.link_input(1, 1, true).is_err());
            assert!(gui.link_input(1, 3, true).is_err());
            gui.link_input(1, 2, true).unwrap();
            assert_eq!(gui.get_focus(2), a);
            gui.input(key()).unwrap();
            assert_eq!(gui.receive(1).unwrap().wparam, 65);
            assert!(gui.key_state(2, 65) < 0);
            assert!(gui.destroy(1, b).is_err());
            gui.link_input(2, 1, false).unwrap();
            assert_eq!((gui.get_focus(2), gui.key_state(1, 65)), (0, 0));
            gui.link_input(2, 1, true).unwrap();
            gui.remove_owner(2);
            assert!(!gui.shares_input(1, 2));
        });
    }

    #[test]
    fn validating_a_full_paint_preserves_ordinary_posted_messages() {
        session(|gui| {
            let a = window(gui, 1, 10);
            gui.show(1, a, 4).unwrap();
            assert!(gui.paint_state(1, a, 0).unwrap());
            assert!(gui.paint_state(2, a, 2).is_err());
            gui.paint_state(1, a, 2).unwrap();
            assert!(!gui.paint_state(1, a, 0).unwrap());
            gui.post(
                1,
                Message {
                    window: a.into(),
                    message: 15,
                    ..Message::default()
                },
            )
            .unwrap();
            gui.paint_state(1, a, 2).unwrap();
            assert_eq!(gui.receive(1).unwrap().message, 15);
            assert!(gui.receive(1).is_none());
        });
    }

    #[test]
    fn retrieved_input_keeps_its_modifier_state_after_physical_key_release() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 5).unwrap();
            while gui.receive(1).is_some() {}
            let ctrl = |pressed| {
                Event::Key(KeyEvent {
                    scan: 29,
                    extended: false,
                    pressed,
                    virtual_key: 17,
                    character: None,
                    modifiers: Modifiers::default(),
                })
            };
            gui.input(ctrl(true)).unwrap();
            gui.input(key()).unwrap();
            gui.input(ctrl(false)).unwrap();
            assert_eq!(gui.key_state(1, 17), 0);
            assert_eq!(gui.receive(1).unwrap().wparam, 17);
            assert!(gui.key_state(1, 17) < 0);
            assert_eq!(gui.receive(1).unwrap().wparam, 65);
            assert!(gui.key_state(1, 17) < 0);
            assert_eq!(gui.key_state(2, 17), 0);
            assert_eq!(gui.receive(1).unwrap().wparam, 17);
            assert_eq!(gui.key_state(1, 17), 0);
        });
    }
    #[test]
    fn key_table_tracks_delivery_while_async_reads_consume_edges() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 5).unwrap();
            while gui.receive(1).is_some() {}
            let shift = |scan, pressed| {
                Event::Key(KeyEvent {
                    scan,
                    extended: false,
                    pressed,
                    virtual_key: 16,
                    character: None,
                    modifiers: Modifiers::default(),
                })
            };
            gui.input(shift(0x2a, true)).unwrap();
            gui.input(shift(0x36, true)).unwrap();
            gui.input(shift(0x2a, false)).unwrap();
            assert_eq!(gui.async_key_state(0xa0), 1);
            assert_eq!(gui.async_key_state(0xa0), 0);
            assert_eq!(gui.async_key_state(16), i16::MIN | 1);
            assert_eq!(gui.async_key_state(16), i16::MIN);
            assert_eq!(gui.keyboard_state(1)[16], 0);
            gui.receive(1).unwrap();
            let state = gui.keyboard_state(1);
            assert_eq!((state[16], state[0xa0], state[0xa1]), (128, 128, 0));
            gui.receive(1).unwrap();
            gui.receive(1).unwrap();
            let state = gui.keyboard_state(1);
            assert_eq!((state[16], state[0xa0], state[0xa1]), (128, 0, 128));
            assert_eq!(gui.keyboard_state(2), [0; 256]);
            gui.remove_owner(1);
            assert_eq!(gui.keyboard_state(1), [0; 256]);
            assert_eq!(gui.async_key_state(256), 0);
            let mut keys = [0; 256];
            keys[65] = 0xff;
            gui.set_keyboard_state(1, &keys);
            assert_eq!(gui.keyboard_state(1)[65], 0x81);
            assert_eq!(gui.key_state(1, 65), -127);
            assert_eq!(gui.key_state(2, 65), 0);
            assert_eq!(gui.async_key_state(65), 0);
        });
    }

    #[test]
    fn captioned_popup_can_start_with_an_empty_client_and_resize() {
        session(|gui| {
            let popup = gui.create(1, Create {
                style: 0x82ca0000, width: 64, height: 24, ..Create::default()
            }, &[]).unwrap();
            assert_eq!(gui.client_rect(1, popup).unwrap().bottom, 0);
            for (width, height) in [(0, 0), (1, 1), (64, 24), (160, 96)] {
                gui.move_window(1, popup, deados_abi::MoveWindow {
                    x: 1, y: 1, width, height, repaint: 1,
                }).unwrap();
                let client = gui.client_rect(1, popup).unwrap();
                let edges = deados_abi::FRAME_BORDER * 2;
                assert_eq!(client.right, (width - edges).max(0));
                assert_eq!(client.bottom, (height - edges - deados_abi::CAPTION_HEIGHT).max(0));
            }
            gui.destroy(1, popup).unwrap();
        });
    }

    #[test]
    fn empty_bordered_child_recovers_its_insets_after_layout() {
        session(|gui| {
            let parent = gui
                .create(
                    1,
                    Create {
                        width: 100,
                        height: 100,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            let child = gui
                .create(
                    1,
                    Create {
                        parent: parent as u64,
                        style: 0x50800000,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            for (width, height) in [(0, 0), (90, 20), (0, 10), (40, 0), (60, 12)] {
                gui.move_window(
                    1,
                    child,
                    deados_abi::MoveWindow {
                        x: 1,
                        y: 1,
                        width,
                        height,
                        repaint: 1,
                    },
                )
                .unwrap();
                let rect = gui.client_rect(1, child).unwrap();
                assert_eq!(rect.right, (width - 2).max(0));
                assert_eq!(rect.bottom, (height - 2).max(0));
            }
            gui.destroy(1, child).unwrap();
            gui.destroy(1, parent).unwrap();
        });
    }

    #[test]
    fn border_and_client_edge_insets_own_nonclient_pixels_and_child_origins() {
        fn coordinates(rect: Rect) -> (i32, i32, i32, i32) {
            (rect.left, rect.top, rect.right, rect.bottom)
        }
        session(|gui| {
            let parent = gui
                .create(
                    1,
                    Create {
                        x: 10,
                        y: 20,
                        width: 80,
                        height: 30,
                        style: 0x800000,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            assert_eq!(
                coordinates(gui.client_rect(1, parent).unwrap()),
                (0, 0, 78, 28)
            );
            let child = gui
                .create(
                    1,
                    Create {
                        x: 2,
                        y: 2,
                        width: 30,
                        height: 10,
                        parent: parent as u64,
                        style: 0x40000000,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            assert_eq!(
                coordinates(gui.window_rect(1, child).unwrap()),
                (13, 23, 43, 33)
            );
            let window = gui.windows[gui.index(1, parent).unwrap()].unwrap();
            let before: [u8; 4] = gui.arena[window.offset..window.offset + 4]
                .try_into()
                .unwrap();
            let dc = gui.acquire_dc(1, parent).unwrap();
            gui.fill(
                1,
                dc,
                Rect {
                    left: -100,
                    top: -100,
                    right: 500,
                    bottom: 500,
                },
                0x80000005,
            )
            .unwrap();
            assert_eq!(&gui.arena[window.offset..window.offset + 4], &before);
            let edge = gui
                .create(
                    1,
                    Create {
                        x: 100,
                        y: 20,
                        width: 80,
                        height: 30,
                        exstyle: 0x200,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            assert_eq!(
                coordinates(gui.client_rect(1, edge).unwrap()),
                (0, 0, 76, 26)
            );
            assert_eq!(
                gui.create(
                    1,
                    Create {
                        width: 32,
                        height: 4,
                        exstyle: 0x200,
                        ..Create::default()
                    },
                    &[]
                ),
                Err(Error::Geometry)
            );
        });
    }
    fn registered_bar(gui: &mut Session<'_>) -> u32 {
        let bar = gui
            .create(
                1,
                Create {
                    x: 0,
                    y: 212,
                    width: 320,
                    height: 28,
                    style: 0x80000000,
                    exstyle: 0x08000008,
                    ..Default::default()
                },
                &[],
            )
            .unwrap();
        gui.register_shell(1, bar, 0x8100).unwrap();
        bar
    }

    #[test]
    fn appearance_is_host_only_and_failed_resize_preserves_the_original_scene() {
        session(|gui| {
            let client = window(gui, 2, 20);
            let bar = registered_bar(gui);
            assert_eq!(gui.set_appearance(2, Appearance::Light), Err(Error::Owner));
            // The original bar fits alongside the client, the taller one cannot.
            assert_eq!(gui.set_appearance(1, Appearance::Light), Err(Error::Capacity));
            assert!(!gui.appearance().modern());
            assert_eq!(gui.taskbar().unwrap().top, 212);
            assert_eq!(gui.window_rect(2, client).unwrap().bottom, 84);
            gui.destroy(2, client).unwrap();
            gui.set_appearance(1, Appearance::Light).unwrap();
            assert_eq!(gui.taskbar().unwrap().top, 192);
            gui.destroy(1, bar).unwrap();
            assert_eq!(gui.set_appearance(1, Appearance::Classic), Err(Error::Handle));
            assert_eq!(gui.surface_space(gui.arena.len(), None), Ok(0));
        });
    }

    #[test]
    fn appearance_refreshes_existing_panels_children_and_stock_brushes() {
        let mut arena = std::vec![0; 160000];
        let mut scratch = [0; 8192];
        let font = Font::from_files(crate::win32k::gdi::font::files(), &mut scratch).unwrap();
        let mut gui = Session::new(&mut arena, font, 320, 240);
        registered_bar(&mut gui);
        let panel = window(&mut gui, 2, 20);
        let child = gui
            .create(
                2,
                Create {
                    parent: panel.into(),
                    style: 0x40000000,
                    width: 30,
                    height: 20,
                    background: 0x8000000f,
                    ..Default::default()
                },
                &[],
            )
            .unwrap();
        for id in [panel, child] {
            gui.show(2, id, 5).unwrap();
            gui.paint_state(2, id, 2).unwrap();
        }
        // Leave room for only the bar and parent. A child repaint must
        // also fit before any colors, placements or pending paints change.
        while gui.queued + 2 < gui.queue.len() {
            gui.post(2, Message { message: 0x8002, ..Message::default() }).unwrap();
        }
        assert_eq!(gui.set_appearance(1, Appearance::Light), Err(Error::Queue));
        assert!(!gui.appearance().modern());
        assert_eq!(gui.taskbar().unwrap().top, 212);
        assert!(!gui.paint_state(2, panel, 0).unwrap());
        while gui.receive(2).is_some() {}

        let dc = gui.acquire_dc(2, child).unwrap();
        let area = gui.client_rect(2, child).unwrap();
        for (style, face, paper) in [
            (Appearance::Light, 0xf3f3f3, 0xffffff),
            (Appearance::Dark, 0x202020, 0x191919),
            (Appearance::Classic, 0xc8d0d4, 0xffffff),
        ] {
            gui.set_appearance(1, style).unwrap();
            for id in [panel, child] {
                assert!(gui.paint_state(2, id, 2).unwrap());
            }
            let background = |id| gui.windows[gui.index(2, id).unwrap()].unwrap().surface_color;
            assert_eq!(background(child), color(face));
            assert_eq!(background(panel), color(0x123456));
            gui.fill(2, dc, area, 0x8000000f).unwrap();
            assert_eq!(gui.pixel(2, dc, (0, 0), None).unwrap(), face);
            gui.fill(2, dc, area, 0x80000005).unwrap();
            assert_eq!(gui.pixel(2, dc, (0, 0), None).unwrap(), paper);
        }
        gui.release_dc(2, dc).unwrap();
    }

    #[test]
    fn appearance_reflows_maximized_windows_and_switches_live_caption_targets() {
        let mut arena = std::vec![0; 500000];
        let mut scratch = [0; 8192];
        let font = Font::from_files(crate::win32k::gdi::font::files(), &mut scratch).unwrap();
        let mut gui = Session::new(&mut arena, font, 320, 240);
        registered_bar(&mut gui);
        let id = gui
            .create(
                2,
                Create {
                    x: 20,
                    y: 30,
                    width: 210,
                    height: 80,
                    style: 0x00cb0000,
                    ..Default::default()
                },
                &[65],
            )
            .unwrap();
        gui.show(2, id, 3).unwrap();
        assert_eq!(gui.window_rect(2, id).unwrap().bottom, 212);
        gui.set_appearance(1, Appearance::Light).unwrap();
        assert_eq!(gui.window_rect(2, id).unwrap().bottom, 192);
        assert_eq!(gui.window_at_point((0, 0)), id);
        // Default processing of WM_NCACTIVATE owns the caption state.
        dispatch_caption_defaults(&mut gui, 2);
        assert_eq!(caption_pixel(&gui, 2, id), 0xf3f3f3);
        gui.set_appearance(1, Appearance::Dark).unwrap();
        assert_eq!(caption_pixel(&gui, 2, id), 0x202020);
        gui.caption_activation(2, id, false, true).unwrap();
        assert_eq!(caption_pixel(&gui, 2, id), 0x282828);
        gui.caption_activation(2, id, true, true).unwrap();
        assert_eq!(gui.window_rect(2, id).unwrap().bottom, 192);
        assert!(!core::iter::from_fn(|| gui.receive(2)).any(|m| m.message == 5));
        gui.show(2, id, 9).unwrap();
        assert_eq!(gui.window_rect(2, id).unwrap().bottom, 110);
        assert_eq!(gui.window_at_point((20, 30)), 0);
        let client = gui.client_rect(2, id).unwrap();
        while gui.receive(2).is_some() {}
        // Inside modern Maximize, but well to the left of the classic buttons.
        gui.input(pointer(-1, 79, 0)).unwrap();
        assert_eq!(gui.hot_caption, Some((id, frame::MAXIMIZE)));
        gui.input(pointer(0, 0, 1)).unwrap();
        gui.input(pointer(0, 0, 0)).unwrap();
        assert!(
            core::iter::from_fn(|| gui.receive(2))
                .any(|m| m.message == 0x112 && m.wparam == 0xf030)
        );
        gui.input(pointer(50, 0, 1)).unwrap();
        assert_eq!(gui.close_press, Some((id, true)));
        gui.set_appearance(1, Appearance::Classic).unwrap();
        gui.input(pointer(0, 0, 0)).unwrap();
        assert!(gui.hot_caption.is_none() && gui.close_press.is_none());
        assert!(!core::iter::from_fn(|| gui.receive(2)).any(|m| m.message == 0x10));
        assert_eq!(gui.window_at_point((20, 30)), id);
        assert_eq!(gui.client_rect(2, id).unwrap().bottom, client.bottom);
        assert_eq!(gui.taskbar().unwrap().top, 212);
        assert_eq!(gui.foreground_window(), id);
    }

    #[test]
    fn classic_size_buttons_cancel_restore_and_keep_minimized_windows_enumerable() {
        let mut arena = std::vec![0; 400000];
        let mut scratch = [0; 8192];
        let font = Font::from_files(crate::win32k::gdi::font::files(), &mut scratch).unwrap();
        let mut gui = Session::new(&mut arena, font, 320, 240);
        let id = gui
            .create(
                1,
                Create {
                    x: 10,
                    y: 20,
                    width: 100,
                    height: 100,
                    style: 0x00cb0000,
                    ..Create::default()
                },
                &[65],
            )
            .unwrap();
        let other = gui
            .create(
                2,
                Create {
                    x: 180,
                    y: 30,
                    width: 80,
                    height: 64,
                    style: 0x00c80000,
                    ..Create::default()
                },
                &[66],
            )
            .unwrap();
        gui.show(2, other, 5).unwrap();
        gui.show(1, id, 5).unwrap();
        while gui.receive(1).is_some() {}
        let r = crate::win32k::user::frame::size_rect(100, true);
        let (x, y) = (10 + (r.left + r.right) / 2, 20 + (r.top + r.bottom) / 2);
        fn move_to(gui: &mut Session<'_>, x: i32, y: i32, buttons: u8) {
            gui.input(pointer(
                (x - gui.pointer.0) as i16,
                (gui.pointer.1 - y) as i16,
                buttons,
            ))
            .unwrap();
        }
        move_to(&mut gui, x, y, 1);
        assert_eq!(gui.size_press, Some((id, 0x10000, true)));
        move_to(&mut gui, 0, 0, 0);
        assert!(!core::iter::from_fn(|| gui.receive(1)).any(|m| m.message == 0x112));
        move_to(&mut gui, x, y, 1);
        move_to(&mut gui, x, y, 0);
        assert!(
            core::iter::from_fn(|| gui.receive(1))
                .any(|m| m.message == 0x112 && m.wparam == 0xf030)
        );
        let original = gui.window_rect(1, id).unwrap();
        assert!(gui.show(1, id, 3).unwrap());
        assert_eq!(gui.window_rect(1, id).unwrap().right, 320);
        assert_eq!(gui.window_information(id).unwrap().maximized, 1);
        let (normal, minimized, maximized) = gui.normal_placement(id).unwrap();
        assert!(!minimized && maximized);
        assert_eq!(
            (normal.left, normal.top, normal.right, normal.bottom),
            (original.left, original.top, original.right, original.bottom)
        );
        assert!(gui.show(1, id, 9).unwrap());
        let restored = gui.window_rect(1, id).unwrap();
        assert_eq!(
            (restored.left, restored.top, restored.right, restored.bottom),
            (original.left, original.top, original.right, original.bottom)
        );
        assert!(gui.show(1, id, 6).unwrap());
        assert_eq!(gui.window_information(id).unwrap().minimized, 1);
        let (normal, minimized, maximized) = gui.normal_placement(id).unwrap();
        assert!(minimized && !maximized);
        assert_eq!(normal.right, original.right);
        assert_eq!(gui.window_information(id).unwrap().visible, 1);
        assert!(gui.enumerate_windows().contains(&id));
        assert!(!gui.set_foreground_window(99, id).unwrap());
        move_to(&mut gui, 200, 50, 1);
        move_to(&mut gui, 200, 50, 0);
        assert!(gui.set_foreground_window(2, id).unwrap());
        assert_eq!(gui.window_information(id).unwrap().minimized, 0);
        assert_eq!(gui.foreground_window(), id);
        gui.destroy(1, id).unwrap();
        assert!(!gui.enumerate_windows().contains(&id));
        assert!(gui.window_information(id).is_err());
    }
    #[test]
    fn caption_close_uses_painted_bounds_and_requires_an_uncancelled_press() {
        session(|gui| {
            let id = gui
                .create(
                    1,
                    Create {
                        x: 10,
                        y: 20,
                        width: 100,
                        height: 80,
                        style: 0x00c80000,
                        ..Create::default()
                    },
                    &[65],
                )
                .unwrap();
            gui.show(1, id, 5).unwrap();
            fn move_to(gui: &mut Session<'_>, x: i32, y: i32, buttons: u8) {
                gui.input(pointer(
                    (x - gui.pointer.0) as i16,
                    (gui.pointer.1 - y) as i16,
                    buttons,
                ))
                .unwrap();
            }
            let r = crate::win32k::user::frame::close_rect(100);
            let (x, y) = (10 + (r.left + r.right) / 2, 20 + (r.top + r.bottom) / 2);
            while gui.receive(1).is_some() {}
            move_to(gui, 0, 0, 1);
            move_to(gui, x, y, 0);
            assert!(gui.close_press.is_none());
            assert!(!core::iter::from_fn(|| gui.receive(1)).any(|m| m.message == 0x10));
            move_to(gui, x, y, 1);
            assert_eq!(gui.close_press, Some((id, true)));
            move_to(gui, 0, 0, 1);
            assert_eq!(gui.close_press, Some((id, false)));
            move_to(gui, 0, 0, 0);
            assert!(!core::iter::from_fn(|| gui.receive(1)).any(|m| m.message == 0x10));
            move_to(gui, x, y, 1);
            let Event::Key(mut escape) = key() else {
                unreachable!()
            };
            escape.virtual_key = 27;
            escape.character = None;
            gui.input(Event::Key(escape)).unwrap();
            assert!(gui.close_press.is_none());
            move_to(gui, x, y, 0);
            assert!(!core::iter::from_fn(|| gui.receive(1)).any(|m| m.message == 0x10));
            move_to(gui, x, y, 1);
            gui.enable(1, id, false).unwrap();
            assert!(gui.close_press.is_none());
            move_to(gui, x, y, 0);
            assert!(!core::iter::from_fn(|| gui.receive(1)).any(|m| m.message == 0x10));
            gui.enable(1, id, true).unwrap();
            move_to(gui, x, y, 1);
            move_to(gui, x, y, 0);
            assert_eq!(
                core::iter::from_fn(|| gui.receive(1))
                    .filter(|m| m.message == 0x10)
                    .count(),
                1
            );
            gui.close_enabled(1, id, false).unwrap();
            move_to(gui, x, y, 1);
            assert!(gui.close_press.is_none() && gui.drag.is_none());
            move_to(gui, x, y, 0);
            assert!(!core::iter::from_fn(|| gui.receive(1)).any(|m| m.message == 0x10));
            gui.close_enabled(1, id, true).unwrap();
            let index = gui.index(1, id).unwrap();
            gui.windows[index].as_mut().unwrap().system_menu = false;
            move_to(gui, x, y, 1);
            move_to(gui, x, y, 0);
            assert!(!core::iter::from_fn(|| gui.receive(1)).any(|m| m.message == 0x10));
        });
    }
    #[test]
    fn short_timers_coalesce_and_killing_retains_an_already_queued_message() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 5).unwrap();
            while gui.receive(1).is_some() {}
            gui.timer(1, 0, id, 7, 50, 100).unwrap();
            gui.tick(149);
            assert!(gui.receive(1).is_none());
            gui.tick(150);
            gui.tick(200);
            assert!(gui.kill_timer(1, 0, id, 7).unwrap());
            gui.tick(250);
            let message = gui.receive(1).unwrap();
            assert_eq!(
                (message.message, message.wparam, message.time),
                (0x113, 7, 150)
            );
            assert!(gui.receive(1).is_none());
        });
    }
    #[test]
    fn thread_timers_take_new_ids_post_without_a_window_and_end_with_their_queue() {
        session(|gui| {
            let first = gui.timer(1, 0, 0, 0, 20, 0).unwrap();
            let second = gui.timer(1, 0, 0, 0, 30, 0).unwrap();
            assert!(first != second && first >= 0x100 && second >= 0x100);
            assert_eq!(gui.timer(1, 0, 0, first, 40, 0).unwrap(), first);
            gui.tick(30);
            let message = gui.receive(1).unwrap();
            assert_eq!(
                (message.window, message.message, message.wparam),
                (0, 0x113, second)
            );
            assert!(gui.receive(1).is_none());
            assert!(gui.kill_timer(1, 0, 0, second).unwrap());
            assert!(!gui.kill_timer(1, 5, 0, first).unwrap());
            gui.timer(1, 5, 0, 0, 20, 0).unwrap();
            gui.retire_queue(1, 5);
            assert_eq!(gui.timers.iter().flatten().count(), 1);
            assert!(gui.kill_timer(1, 0, 0, first).unwrap());
            assert!(gui.timers.iter().all(Option::is_none));
        });
    }
    #[test]
    fn hidden_disabled_windows_keep_independent_timers_replace_by_id_and_destroy_cleans_up() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.enable(1, id, false).unwrap();
            while gui.receive(1).is_some() {}
            gui.timer(1, 0, id, 1, 20, 0).unwrap();
            gui.timer(1, 0, id, 2, 30, 0).unwrap();
            gui.timer(1, 0, id, 1, 40, 0).unwrap();
            gui.tick(20);
            assert!(gui.receive(1).is_none());
            gui.tick(30);
            let message = gui.receive(1).unwrap();
            assert_eq!((message.message, message.wparam), (0x113, 2));
            assert!(gui.kill_timer(1, 0, id, 2).unwrap());
            gui.tick(40);
            let message = gui.receive(1).unwrap();
            assert_eq!((message.message, message.wparam), (0x113, 1));
            gui.destroy(1, id).unwrap();
            gui.tick(100);
            assert!(gui.receive(1).is_none() && gui.timers.iter().all(Option::is_none));
        });
    }
    #[test]
    fn pending_physical_moves_collapse_without_crossing_input_edges() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 5).unwrap();
            gui.warp(30, 55, 10).unwrap();
            while gui.receive(1).is_some() {}
            for n in 1..=16 {
                gui.input_at(pointer(1, 0, 0), n).unwrap();
            }
            let m = gui.read_message(1, Default::default(), false).unwrap();
            assert_eq!((m.message, m.point.x, m.time), (0x200, 46, 16));
            gui.input_at(pointer(1, 0, 0), 17).unwrap();
            gui.input_at(pointer(0, 0, 1), 18).unwrap();
            gui.input_at(pointer(1, 0, 1), 19).unwrap();
            gui.input_at(pointer(1, 0, 1), 20).unwrap();
            gui.input_at(pointer(0, 0, 0), 21).unwrap();
            let events = core::iter::from_fn(|| gui.receive(1))
                .filter(|m| matches!(m.message, 0x200..=0x202))
                .map(|m| (m.message, m.time, m.point.x))
                .collect::<std::vec::Vec<_>>();
            assert_eq!(
                events,
                [
                    (0x200, 16, 46),
                    (0x200, 17, 47),
                    (0x201, 18, 47),
                    (0x200, 20, 49),
                    (0x202, 21, 49),
                ]
            );
        });
    }

    #[test]
    fn wheel_uses_focus_screen_coordinates_and_signed_detents() {
        session(|gui| {
            let first = window(gui, 1, 10);
            let second = window(gui, 1, 110);
            gui.show(1, first, 5).unwrap();
            gui.show(1, second, 5).unwrap();
            gui.set_focus(1, first).unwrap();
            gui.warp(140, 55, 10).unwrap();
            gui.keys[16] = true;
            gui.keys[17] = true;
            while gui.receive(1).is_some() {}
            for (wheel, delta) in [(1, 120i16), (-2, -240), (-128, -15360)] {
                let Event::Pointer(mut p) = pointer(0, 0, 0) else { unreachable!() };
                p.wheel = wheel;
                gui.input_at(Event::Pointer(p), 44).unwrap();
                let m = gui.receive(1).unwrap();
                assert_eq!((m.window, m.message, m.time), (u64::from(first), 0x20a, 44));
                assert_eq!(m.wparam, (u64::from(delta as u16) << 16) | 12);
                assert_eq!(m.lparam, (55 << 16) | 140);
                assert!(gui.receive(1).is_none());
            }
            gui.input(pointer(0, 0, 0)).unwrap();
            assert!(gui.receive(1).is_none());
        });
    }

    #[test]
    fn double_clicks_require_class_style_time_rectangle_and_real_capture_target() {
        session(|gui| {
            let first = gui
                .create(
                    1,
                    Create {
                        x: 10,
                        y: 20,
                        width: 80,
                        height: 64,
                        style: 0x00c00000,
                        class_style: 8,
                        ..Create::default()
                    },
                    &[65],
                )
                .unwrap();
            let second = window(gui, 1, 110);
            gui.show(1, first, 5).unwrap();
            gui.show(1, second, 5).unwrap();
            fn input(gui: &mut Session<'_>, x: i32, y: i32, buttons: u8, time: u64) {
                let event = pointer(
                    (x - gui.pointer.0) as i16,
                    (gui.pointer.1 - y) as i16,
                    buttons,
                );
                gui.input_at(event, time).unwrap();
            }
            fn clicks(gui: &mut Session<'_>) -> std::vec::Vec<(u64, u32, u64, u32)> {
                core::iter::from_fn(|| gui.receive(1))
                    .filter(|m| matches!(m.message, 0x201..=0x203))
                    .map(|m| (m.window, m.message, m.wparam, m.time))
                    .collect()
            }
            input(gui, 30, 55, 1, 100);
            input(gui, 30, 55, 0, 120);
            input(gui, 31, 55, 1, 200);
            input(gui, 31, 55, 0, 220);
            assert_eq!(
                clicks(gui),
                [
                    (u64::from(first), 0x201, 1, 100),
                    (u64::from(first), 0x202, 0, 120),
                    (u64::from(first), 0x203, 1, 200),
                    (u64::from(first), 0x202, 0, 220)
                ]
            );
            input(gui, 130, 55, 1, 300);
            input(gui, 130, 55, 0, 320);
            input(gui, 130, 55, 1, 350);
            input(gui, 130, 55, 0, 370);
            assert_eq!(
                clicks(gui)
                    .iter()
                    .map(|m| m.1)
                    .collect::<std::vec::Vec<_>>(),
                [0x201, 0x202, 0x201, 0x202]
            );
            input(gui, 30, 55, 1, 500);
            input(gui, 30, 55, 0, 520);
            input(gui, 30, 55, 1, 1100);
            input(gui, 30, 55, 0, 1120);
            input(gui, 32, 55, 1, 1200);
            input(gui, 32, 55, 0, 1220);
            assert!(clicks(gui).iter().all(|m| m.1 != 0x203));
            gui.set_capture(1, first).unwrap();
            gui.keys[16] = true;
            gui.keys[17] = true;
            input(gui, 140, 55, 5, 1300);
            input(gui, 140, 55, 4, 1320);
            input(gui, 140, 55, 5, 1350);
            input(gui, 140, 55, 4, 1370);
            let captured = clicks(gui);
            assert!(captured.iter().all(|m| m.0 == u64::from(first)));
            assert_eq!(captured[2], (u64::from(first), 0x203, 1 | 4 | 8 | 16, 1350));
            gui.release_capture(1).unwrap();
            gui.last_click = None;
            input(gui, 30, 55, 1, u64::from(u32::MAX) - 200);
            input(gui, 30, 55, 0, u64::from(u32::MAX) - 180);
            input(gui, 30, 55, 1, u64::from(u32::MAX) + 100);
            input(gui, 30, 55, 0, u64::from(u32::MAX) + 120);
            assert_eq!(clicks(gui)[2].1, 0x203);
            assert!(gui.windows[gui.index(1, second).unwrap()].is_some());
        });
    }
    #[test]
    fn inline_focus_and_capture_leave_same_owner_callback_delivery_to_user() {
        session(|gui| {
            let first = window(gui, 1, 10);
            let second = window(gui, 1, 110);
            let foreign = window(gui, 2, 210);
            gui.show(1, first, 5).unwrap();
            while gui.receive(1).is_some() {}
            gui.set_focus_inline(1, second).unwrap();
            assert_eq!(gui.get_focus(1), second);
            assert!(!core::iter::from_fn(|| gui.receive(1)).any(|m| matches!(m.message, 7 | 8)));
            gui.set_capture_inline(1, first).unwrap();
            gui.set_capture_inline(1, second).unwrap();
            gui.release_capture_inline(1).unwrap();
            assert!(gui.receive(1).is_none());
            gui.show(2, foreign, 5).unwrap();
            while gui.receive(1).is_some() {}
            while gui.receive(2).is_some() {}
            gui.set_focus_inline(1, first).unwrap();
            assert!(
                core::iter::from_fn(|| gui.receive(2))
                    .any(|m| m.message == 8 && m.wparam == u64::from(first))
            );
            assert!(!core::iter::from_fn(|| gui.receive(1)).any(|m| matches!(m.message, 7 | 8)));
            gui.set_capture(2, foreign).unwrap();
            gui.set_capture_inline(1, first).unwrap();
            assert_eq!(gui.receive(2).unwrap().message, 0x215);
        });
    }
    #[test]
    fn alt_chords_deliver_system_keys_context_and_translated_characters() {
        session(|gui| {
            let id = window(gui, 1, 10);
            gui.show(1, id, 5).unwrap();
            while gui.receive(1).is_some() {}
            let mut decoder = crate::drivers::input::Decoder::default();
            for byte in [0x38, 0x30, 0xb0, 0xb8] {
                gui.input(decoder.feed(1, byte).unwrap()).unwrap();
            }
            let alt = gui.receive(1).unwrap();
            assert_eq!((alt.message, alt.wparam), (0x104, 18));
            assert_ne!(alt.lparam & (1 << 29), 0);
            assert!(gui.key_state(1, 18) < 0);
            let letter = gui.receive(1).unwrap();
            assert_eq!(
                (letter.message, letter.wparam, letter.private),
                (0x104, 66, 0x80000062)
            );
            assert_ne!(letter.lparam & (1 << 29), 0);
            let released = gui.receive(1).unwrap();
            assert_eq!((released.message, released.wparam), (0x105, 66));
            assert_ne!(released.lparam & (1 << 31), 0);
            let alt_up = gui.receive(1).unwrap();
            assert_eq!((alt_up.message, alt_up.wparam), (0x105, 18));
            assert_eq!(gui.key_state(1, 18), 0);
            for byte in [0x30, 0xb0] {
                gui.input(decoder.feed(1, byte).unwrap()).unwrap();
            }
            let normal = gui.receive(1).unwrap();
            assert_eq!(normal.message, 0x100);
            assert_eq!(normal.lparam & (1 << 29), 0);
            assert_eq!(gui.receive(1).unwrap().message, 0x101);
        });
    }
    #[test]
    fn sizing_collapses_unread_motion_but_keeps_peeks_posts_and_release() {
        session(|gui| {
            let id = gui
                .create(
                    1,
                    Create {
                        x: 80,
                        y: 40,
                        width: 120,
                        height: 100,
                        style: 0x00c40000,
                        ..Create::default()
                    },
                    &[65],
                )
                .unwrap();
            gui.show(1, id, 5).unwrap();
            gui.warp(81, 41, 0).unwrap();
            while gui.receive(1).is_some() {}
            gui.input_at(pointer(0, 0, 1), 1).unwrap();
            assert_eq!(gui.receive(1).unwrap().message, 0xa1);
            for t in 2..=41 {
                gui.input_at(pointer(1, 0, 1), t).unwrap();
            }
            let seen = gui.read_message(1, Default::default(), false).unwrap();
            assert_eq!((seen.message, seen.point.x, seen.time), (0xa0, 121, 41));
            gui.input_at(pointer(1, 0, 1), 42).unwrap();
            gui.post(
                1,
                Message {
                    window: u64::from(id),
                    message: 0xa0,
                    wparam: 13,
                    lparam: 123,
                    ..Message::default()
                },
            )
            .unwrap();
            for t in 43..=82 {
                gui.input_at(pointer(1, 0, 1), t).unwrap();
            }
            gui.input_at(pointer(1, 0, 0), 83).unwrap();
            let events = core::iter::from_fn(|| gui.receive(1))
                .map(|m| (m.message, m.lparam, m.time))
                .collect::<std::vec::Vec<_>>();
            assert_eq!(
                events,
                [
                    (0xa0, 41 << 16 | 121, 41),
                    (0xa0, 41 << 16 | 122, 42),
                    (0xa0, 123, 0),
                    (0xa0, 41 << 16 | 162, 82),
                    (0xa2, 41 << 16 | 163, 83),
                ]
            );
        });
    }

    #[test]
    fn sizing_border_routes_nonclient_drag_and_clears_tracking_on_cancel() {
        use crate::win32k::user::Shape;
        session(|gui| {
            let id = gui
                .create(
                    1,
                    Create {
                        x: 80,
                        y: 40,
                        width: 80,
                        height: 64,
                        style: 0x00c40000,
                        ..Create::default()
                    },
                    &[65],
                )
                .unwrap();
            gui.show(1, id, 5).unwrap();
            while gui.receive(1).is_some() {}
            gui.input(pointer(-79, 79, 0)).unwrap();
            assert_eq!(gui.cursor_shape(), Shape::SizeNwse);
            gui.input(pointer(0, 0, 1)).unwrap();
            assert_eq!(gui.resize_press, Some((id, 13)));
            gui.input(pointer(-30, 20, 1)).unwrap();
            assert_eq!(gui.cursor_shape(), Shape::SizeNwse);
            gui.input(pointer(0, 0, 0)).unwrap();
            assert_eq!(gui.resize_press, None);
            assert_eq!(gui.cursor_shape(), Shape::Arrow);
            let gestures: std::vec::Vec<_> = core::iter::from_fn(|| gui.receive(1))
                .filter(|m| matches!(m.message, 0xa0..=0xa2))
                .map(|m| (m.message, m.wparam, m.lparam))
                .collect();
            assert_eq!(
                gestures,
                [
                    (0xa1, 13, 41 << 16 | 81),
                    (0xa0, 13, 21 << 16 | 51),
                    (0xa2, 13, 21 << 16 | 51)
                ]
            );
            gui.input(pointer(30, -20, 1)).unwrap();
            let Event::Key(mut escape) = key() else {
                unreachable!()
            };
            escape.virtual_key = 27;
            escape.character = None;
            gui.input(Event::Key(escape)).unwrap();
            assert!(gui.resize_press.is_none());
            assert!(core::iter::from_fn(|| gui.receive(1)).any(|m| m.message == 0x1f));
            gui.input(pointer(0, 0, 0)).unwrap();
            gui.enable(1, id, false).unwrap();
            assert_eq!(gui.cursor_shape(), Shape::Arrow);
        });
    }
    #[test]
    fn focus_returns_to_visible_owner_and_caption_drag_retains_the_grab_offset() {
        session(|gui| {
            let first = window(gui, 1, 10);
            let second = window(gui, 2, 110);
            gui.show(1, first, 5).unwrap();
            gui.show(2, second, 5).unwrap();
            assert_eq!(gui.focus, second);
            gui.show(2, second, 0).unwrap();
            assert_eq!(gui.focus, first);
            while gui.receive(1).is_some() {}
            while gui.receive(2).is_some() {}
            gui.input(key()).unwrap();
            assert_eq!(gui.receive(1).unwrap().message, 0x100);
            assert!(gui.receive(2).is_none());
            gui.input(pointer(-140, 90, 0)).unwrap();
            gui.input(pointer(0, 0, 1)).unwrap();
            assert!(gui.input(pointer(25, -15, 1)).unwrap());
            gui.input(pointer(0, 0, 0)).unwrap();
            let w = gui.windows[gui.index(1, first).unwrap()].unwrap();
            assert_eq!((w.x, w.y), (35, 35));
            assert!(gui.drag.is_none());
            gui.show(1, first, 0).unwrap();
            assert_eq!(gui.focus, 0);
            while gui.receive(1).is_some() {}
            gui.input(key()).unwrap();
            assert!(gui.receive(1).is_none());
        });
    }
    #[test]
    fn foreign_operations_refuse_and_exit_removes_windowless_messages_and_gdi_objects() {
        session(|gui| {
            let first = window(gui, 1, 10);
            let second = window(gui, 2, 110);
            assert_eq!(gui.destroy(2, first), Err(Error::Owner));
            assert!(gui.client_rect(1, first).is_ok());
            let brush = gui.create_gdi(1, 2, 0xffffff).unwrap();
            let dc = gui.acquire_dc(2, second).unwrap();
            assert_eq!(
                gui.fill(
                    2,
                    dc,
                    Rect {
                        left: 0,
                        top: 0,
                        right: 10,
                        bottom: 10
                    },
                    brush
                ),
                Err(Error::Handle)
            );
            gui.post(
                1,
                Message {
                    message: 0x12,
                    ..Message::default()
                },
            )
            .unwrap();
            gui.post(
                2,
                Message {
                    window: second as u64,
                    message: 0x123,
                    ..Message::default()
                },
            )
            .unwrap();
            gui.remove_owner(1);
            assert!(gui.receive(1).is_none());
            assert_eq!(gui.receive(2).unwrap().message, 0x123);
            assert!(gui.object(1, brush, 2).is_err());
            assert!(gui.client_rect(1, first).is_err());
            let replacement = window(gui, 3, 10);
            assert_ne!(replacement, first);
        });
    }
    #[test]
    fn showing_or_focusing_a_child_preserves_explicit_sibling_order() {
        session(|gui| {
            let parent = window(gui, 1, 10);
            let mut child = || gui.create(1, Create {
                x: 0,
                y: 0,
                width: 40,
                height: 20,
                style: 0x40000000,
                parent: u64::from(parent),
                ..Create::default()
            }, &[]).unwrap();
            let back = child();
            let front = child();
            assert_eq!(gui.child_at_point(parent, (5, 5), 0), Ok(back));
            gui.show(1, parent, 5).unwrap();
            gui.show(1, front, 5).unwrap();
            gui.raise_child(1, front).unwrap();
            gui.show(1, back, 4).unwrap();
            assert_eq!(gui.child_at_point(parent, (5, 5), 1), Ok(front));
            gui.set_focus(1, back).unwrap();
            assert_eq!(gui.get_focus(1), back);
            assert_eq!(gui.child_at_point(parent, (5, 5), 1), Ok(front));
            gui.raise_child(1, back).unwrap();
            assert_eq!(gui.child_at_point(parent, (5, 5), 1), Ok(back));
        });
    }
    #[test]
    fn child_geometry_capture_and_parent_visibility_follow_real_hwnd_relationships() {
        session(|gui| {
            let parent = window(gui, 1, 10);
            let child = gui
                .create(
                    1,
                    Create {
                        x: 5,
                        y: 5,
                        width: 40,
                        height: 20,
                        style: 0x40000000,
                        parent: u64::from(parent),
                        ..Create::default()
                    },
                    &[66],
                )
                .unwrap();
            gui.show(1, parent, 5).unwrap();
            gui.show(1, child, 5).unwrap();
            let rect = gui.window_rect(1, child).unwrap();
            assert_eq!(
                (rect.left, rect.top, rect.right, rect.bottom),
                (18, 47, 58, 67)
            );
            gui.set_focus(1, child).unwrap();
            assert_eq!(gui.get_focus(1), child);
            assert_eq!(gui.set_capture(2, child), Err(Error::Owner));
            gui.set_capture(1, child).unwrap();
            while gui.receive(1).is_some() {}
            gui.input(pointer(40, 20, 1)).unwrap();
            gui.input(pointer(0, 0, 0)).unwrap();
            let mut up = None;
            while let Some(message) = gui.receive(1) {
                if message.message == 0x202 {
                    up = Some(message);
                }
            }
            let up = up.unwrap();
            assert_eq!(up.window, u64::from(child));
            assert_eq!((up.lparam as i16, (up.lparam >> 16) as i16), (182, 53));
            gui.show(1, parent, 0).unwrap();
            assert_eq!(gui.get_focus(1), 0);
            assert_eq!(gui.get_capture(1), 0);
            while gui.receive(1).is_some() {}
            gui.input(key()).unwrap();
            assert!(gui.receive(1).is_none());
            gui.destroy(1, parent).unwrap();
            assert!(gui.client_rect(1, child).is_err());
        });
    }
    #[test]
    fn transparent_child_without_drawing_preserves_the_parent() {
        session(|gui| {
            let parent = window(gui, 1, 10);
            let child = gui.create(1, Create {
                x: 2,
                y: 3,
                width: 40,
                height: 24,
                style: 0x46000000,
                exstyle: 0x20,
                parent: u64::from(parent),
                ..Create::default()
            }, &[]).unwrap();
            gui.show(1, parent, 5).unwrap();
            gui.show(1, child, 5).unwrap();
            let mut display = RecordingScanout::new();
            let mut cursor = Cursor::new(320, 240).unwrap();
            let paint = gui.acquire_paint_dc(1, child).unwrap();
            gui.release_dc(1, paint).unwrap();
            let dc = gui.acquire_dc(1, parent).unwrap();
            gui.blit_row(1, dc, 7, 8, &[0x112233]).unwrap();
            gui.release_dc(1, dc).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(20, 50), Some(0x112233));

            let paint = gui.acquire_paint_dc(1, child).unwrap();
            gui.blit_row(1, paint, 5, 5, &[0xabcdef]).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(20, 50), Some(0x112233));
            gui.release_dc(1, paint).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(20, 50), Some(0xabcdef));
        });
    }

    #[test]
    fn children_clip_to_the_parent_client_and_stack_with_their_window_group() {
        session(|gui| {
            let parent = window(gui, 1, 10);
            let child = gui
                .create(
                    1,
                    Create {
                        x: 60,
                        y: 5,
                        width: 40,
                        height: 35,
                        style: 0x40000000,
                        parent: u64::from(parent),
                        background: 0x00ff00,
                        ..Create::default()
                    },
                    &[],
                )
                .unwrap();
            gui.show(1, parent, 5).unwrap();
            gui.show(1, child, 5).unwrap();
            let mut bytes = [0u8; 320 * 240 * 4];
            let mut display = Surface::new(&mut bytes, 320, 240, 320 * 4).unwrap();
            let mut cursor = Cursor::new(320, 240).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(80, 76), Some(0x00ff00));
            assert_eq!(display.read(95, 76), Some(0x3a6ea5));
            let other = window(gui, 2, 75);
            gui.show(2, other, 5).unwrap();
            gui.set_focus(1, parent).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(80, 76), Some(0x00ff00));
            gui.show(1, parent, 0).unwrap();
            gui.present(&mut display, &mut cursor);
            assert_eq!(display.read(80, 76), Some(0x563412));
        });
    }
    #[test]
    fn deferred_moves_release_reservations_before_returning_a_late_failure() {
        session(|gui| {
            let a = window(gui, 1, 10);
            let b = window(gui, 1, 120);
            let placement = |window, x, width| deados_abi::Placement {
                window,
                position: deados_abi::MoveWindow {
                    x,
                    y: 30,
                    width,
                    height: 64,
                    repaint: 1,
                },
            };
            let first = placement(a, 20, 84);
            let before = gui.windows[gui.index(1, a).unwrap()].unwrap();
            let pixels = gui.arena.to_vec();
            assert_eq!(
                gui.move_windows(1, &[first, placement(b, 140, 400)]),
                Err(Error::Capacity)
            );
            let after = gui.windows[gui.index(1, a).unwrap()].unwrap();
            assert_eq!(
                (after.offset, after.bytes, after.x),
                (before.offset, before.bytes, before.x)
            );
            assert_eq!(gui.arena, pixels.as_slice());
            assert_eq!(gui.move_windows(1, &[first, first]), Err(Error::Geometry));
            gui.move_windows(1, &[first, placement(b, 140, 80)])
                .unwrap();
            assert_eq!(gui.window_geometry(a).unwrap().bounds.right, 104);
            assert_eq!(gui.window_geometry(b).unwrap().bounds.left, 140);
        });
    }

    #[test]
    fn disabled_owners_reject_input_and_owned_popups_retire_with_the_parent() {
        session(|gui| {
            let parent = window(gui, 1, 10);
            gui.show(1, parent, 5).unwrap();
            assert_eq!(gui.enable(2, parent, false), Err(Error::Owner));
            assert_eq!(gui.destroy(1, 0), Err(Error::Handle));
            assert!(gui.client_rect(1, parent).is_ok());
            assert_eq!(gui.enable(1, parent, false), Ok(false));
            assert_eq!(gui.focus, 0);
            while gui.receive(1).is_some() {}
            gui.input(key()).unwrap();
            assert!(gui.receive(1).is_none());
            let child = gui
                .create(
                    1,
                    Create {
                        x: 110,
                        y: 20,
                        width: 80,
                        height: 64,
                        style: 0x00c00000,
                        parent: parent as u64,
                        ..Create::default()
                    },
                    &[66],
                )
                .unwrap();
            gui.show(1, child, 5).unwrap();
            assert_eq!(gui.focus, child);
            gui.show(1, child, 0).unwrap();
            assert_eq!(gui.focus, 0);
            assert_eq!(gui.enable(1, parent, true), Ok(true));
            gui.show(1, parent, 5).unwrap();
            assert_eq!(gui.focus, parent);
            gui.destroy(1, parent).unwrap();
            assert!(gui.client_rect(1, parent).is_err());
            assert!(gui.client_rect(1, child).is_err());
        });
    }
}
fn color(value: u32) -> u32 {
    ((value & 255) << 16) | (value & 0xff00) | ((value >> 16) & 255)
}
fn brush_rgb(index: u8, appearance: Appearance) -> u32 {
    deados_abi::system_colors_rgb(appearance)
        .get(index as usize)
        .copied()
        .unwrap_or(0)
}
impl<'a> Session<'a> {
    pub fn new(arena: &'a mut [u8], font: Font<'a>, width: u32, height: u32) -> Self {
        Self {
            clipboard: crate::win32k::user::clipboard::Clipboard::new(),
            arena,
            publication: hierarchy::Publication::default(),
            font,
            windows: [None; WINDOWS],
            classes: [(0, [0; deados_abi::CLASS_NAME_UNITS]); WINDOWS],
            events: events::Events::new(),
            caption_icons: [None; 16],
            timers: [None; 128],
            next_timer: 0x7fff,
            hotkeys: [None; 32],
            raw_inputs: [None; 32],
            objects: [None; GDI_OBJECTS],
            contexts: [None; 64],
            queue: [None; 128],
            queued: 0,
            next: 1,
            z: 0,
            focus: 0,
            active: 0,
            foreground_owner: 0,
            active_focus: 0,
            startup_grants: [None; 32],
            last_input_owner: 0,
            capture: 0,
            buttons: 0,
            pointer: ((width / 2) as i32, (height / 2) as i32),
            keys: [false; 256],
            caps_lock: false,
            pressed_keys: [0; 4],
            delivered_keys: [(0, KeySnapshot::default()); 64],
            input_pairs: [(0, 0); 32],
            width,
            height,
            drag: None,
            resize_press: None,
            close_press: None,
            size_press: None,
            popup: None,
            input_time: 0,
            last_input: 0,
            pointers: pointer::Pointers::new(),
            shell: shell::Host::default(),
            appearance: Appearance::Classic,
            hot_caption: None,
            last_click: None,
        }
    }
    fn id(&mut self) -> Result<u32, Error> {
        let id = self.next;
        self.next = self
            .next
            .checked_add(1)
            .filter(|next| *next < 0x40000000)
            .ok_or(Error::Capacity)?;
        Ok(id)
    }
    pub fn resources(&self, owner: u32, user: bool) -> u32 {
        if user {
            self.windows.iter().flatten().filter(|w| w.owner == owner).count() as u32
        } else {
            let objects = self.objects.iter().flatten().filter(|o| o.owner == owner);
            let dcs = self.contexts.iter().flatten().filter(|dc| dc.owner == owner);
            (objects.count() + dcs.count()) as u32
        }
    }

    fn index(&self, owner: u32, id: u32) -> Result<usize, Error> {
        let index = self
            .windows
            .iter()
            .position(|w| w.is_some_and(|w| w.id == id))
            .ok_or(Error::Handle)?;
        if self.windows[index].unwrap().owner != owner {
            return Err(Error::Owner);
        }
        Ok(index)
    }
    fn paint_queued(&self, owner: u32, window: u64) -> bool {
        self.queue[..self.queued].iter().flatten().any(|q| {
            q.owner == owner && q.message.window == window && q.message.message == 15
        })
    }
    fn enqueue(&mut self, owner: u32, message: Message) -> Result<(), Error> {
        if message.message == 15 && self.paint_queued(owner, message.window) {
            return Ok(());
        }
        if self.queued == self.queue.len() {
            return Err(Error::Queue);
        }
        let thread = self.window_queue(owner, message.window as u32).unwrap_or(0);
        self.queue[self.queued] = Some(Queued {
            owner,
            thread,
            message,
            keys: None,
            seen: 0,
            category: queue::category(message.message),
        });
        self.queued += 1;
        Ok(())
    }
    fn send(
        &mut self,
        window: Window,
        message: u32,
        wparam: u64,
        lparam: i64,
        private: u32,
    ) -> Result<(), Error> {
        // Replace only consecutive, unread physical moves. A button or
        // wheel edge, a different target, or an application post is a barrier.
        // Nonclient sizing uses absolute screen coordinates, so replaying
        // intermediate positions would just delay the latest live layout.
        if matches!(message, 0x200 | 0xa0)
            && let Some(Some(last)) = self.queue[..self.queued].last()
            && last.owner == window.owner
            && last.message.window == u64::from(window.id)
            && last.message.message == message
            && last.message.wparam == wparam
            && last.keys.is_some()
            && last.seen == 0
        {
            // enqueue below overwrites this entry and refreshes the key snapshot.
            self.queued -= 1;
        }
        self.enqueue(
            window.owner,
            Message {
                window: window.id as u64,
                message,
                wparam,
                lparam,
                private,
                time: self.input_time,
                point: deados_abi::Point {
                    x: self.pointer.0,
                    y: self.pointer.1,
                },
                ..Message::default()
            },
        )?;
        if matches!(message, 0xa0..=0xa2 | 0x100..=0x106 | 0x200..=0x20a) {
            let mut keys = [0; 4];
            for (index, down) in self.keys.iter().enumerate() {
                if *down {
                    keys[index / 64] |= 1u64 << (index % 64);
                }
            }
            self.queue[self.queued - 1].as_mut().unwrap().keys = Some(KeySnapshot {
                down: keys,
                toggled: [u64::from(self.caps_lock) << 0x14, 0, 0, 0],
            });
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn receive(&mut self, owner: u32) -> Option<Message> {
        self.read_message(owner, deados_abi::MessageFilter::default(), true)
    }
    pub fn set_keyboard_state(&mut self, owner: u32, bytes: &[u8; 256]) {
        let mut keys = KeySnapshot::default();
        for (i, &byte) in bytes.iter().enumerate() {
            keys.down[i / 64] |= u64::from(byte >> 7) << (i % 64);
            keys.toggled[i / 64] |= u64::from(byte & 1) << (i % 64);
        }
        self.deliver_keys(owner, keys);
    }
    fn deliver_keys(&mut self, owner: u32, keys: KeySnapshot) {
        let index = self
            .delivered_keys
            .iter()
            .position(|(id, _)| *id == owner)
            .or_else(|| self.delivered_keys.iter().position(|(id, _)| *id == 0))
            .expect("keyboard owners bounded by process slots");
        self.delivered_keys[index] = (owner, keys);
        if let Some(peer) = self.input_peer(owner) {
            let slot = self.delivered_keys.iter().position(|v| v.0 == peer)
                .or_else(|| self.delivered_keys.iter().position(|v| v.0 == 0))
                .expect("keyboard owners bounded by process slots");
            self.delivered_keys[slot] = (peer, keys);
        }
    }
    fn remove_message(&mut self, index: usize) -> Option<Message> {
        let queued = self.queue[index].take().unwrap();
        let owner = queued.owner;
        if let Some(keys) = queued.keys {
            self.deliver_keys(owner, keys);
        }
        let result = queued.message;
        self.queue.copy_within(index + 1..self.queued, index);
        self.queued -= 1;
        self.queue[self.queued] = None;
        Some(result)
    }
    pub fn register_hotkey(
        &mut self,
        owner: u32,
        window: u32,
        id: u32,
        modifiers: u32,
        key: u32,
    ) -> Result<(), u32> {
        if self.index(owner, window).is_err() {
            return Err(1400);
        }
        if modifiers & !0x400f != 0 || id > 0xbfff || !(1..=255).contains(&key) || key == 0x7b {
            return Err(87);
        }
        if self.hotkeys.iter().flatten().any(|h| {
            (h.modifiers & 15, h.key) == (modifiers & 15, key)
                || (h.owner, h.window, h.id) == (owner, window, id)
        }) {
            return Err(1409);
        }
        let slot = self.hotkeys.iter_mut().find(|h| h.is_none()).ok_or(8u32)?;
        *slot = Some(Hotkey {
            owner,
            window,
            id,
            modifiers,
            key,
        });
        Ok(())
    }
    pub fn unregister_hotkey(&mut self, owner: u32, window: u32, id: u32) -> Result<(), u32> {
        if self.index(owner, window).is_err() {
            return Err(1400);
        }
        let slot = self
            .hotkeys
            .iter_mut()
            .find(|h| h.is_some_and(|h| (h.owner, h.window, h.id) == (owner, window, id)))
            .ok_or(1419u32)?;
        *slot = None;
        Ok(())
    }
    pub(super) fn hotkey(&mut self, key: u16, previous: bool) -> Result<bool, Error> {
        let mods = u32::from(self.keys[18])
            | u32::from(self.keys[17]) * 2
            | u32::from(self.keys[16]) * 4
            | u32::from(self.keys[91] || self.keys[92]) * 8;
        let Some(h) = self
            .hotkeys
            .iter()
            .flatten()
            .find(|h| h.key == u32::from(key) && h.modifiers & 15 == mods)
            .copied()
        else {
            return Ok(false);
        };
        if previous && h.modifiers & 0x4000 != 0 {
            return Ok(true);
        }
        let target = self.windows[self.index(h.owner, h.window)?].unwrap();
        self.last_input_owner = h.owner;
        self.send(
            target,
            0x312,
            u64::from(h.id),
            i64::from(mods | (h.key << 16)),
            0,
        )?;
        Ok(true)
    }
    /// WM_DEVICECHANGE / DBT_DEVNODES_CHANGED carries no borrowed data.
    /// Retry the whole broadcast later if the queue cannot fit every root.
    pub fn device_nodes_changed(&mut self) -> bool {
        let roots = self.windows.iter().flatten().filter(|w| !w.child).count();
        if self.queued + roots > self.queue.len() {
            return false;
        }
        for i in 0..WINDOWS {
            if let Some(window) = self.windows[i].filter(|w| !w.child) {
                self.send(window, 0x219, 7, 0, 0)
                    .expect("reserved notification");
            }
        }
        true
    }
    pub fn post(&mut self, owner: u32, message: Message) -> Result<(), Error> {
        self.post_from(owner, 0, message)
    }
    pub fn post_from(&mut self, owner: u32, thread: u32, message: Message) -> Result<(), Error> {
        if message.window > u64::from(u32::MAX) {
            return Err(Error::Handle);
        }
        if message.window != 0 {
            let id = message.window as u32;
            if let Err(error) = self.index(owner, id) {
                // The interactive foreground thread can request a normal
                // close of another top-level window. No cross-process pointers
                // or arbitrary posted messages are admitted.
                if message.message != 0x10
                    || message.wparam != 0
                    || message.lparam != 0
                    || (owner != self.foreground_owner && owner != self.last_input_owner)
                {
                    return Err(error);
                }
                let target = self
                    .windows
                    .iter()
                    .flatten()
                    .find(|w| w.id == id && !w.child && !w.no_activate)
                    .copied()
                    .ok_or(Error::Handle)?;
                return self.send(target, 0x10, 0, 0, 0);
            }
        }
        let before = self.queued;
        self.enqueue(owner, message)?;
        if self.queued > before {
            let item = self.queue[before].as_mut().unwrap();
            item.category = queue::POSTED;
            if message.window == 0 {
                item.thread = thread;
            }
        }
        Ok(())
    }
    fn surface_space(&self, bytes: usize, replace: Option<u32>) -> Result<usize, Error> {
        let mut offset = 0usize;
        loop {
            let end = offset
                .checked_add(bytes)
                .filter(|n| *n <= self.arena.len())
                .ok_or(Error::Capacity)?;
            let mut next = None;
            for w in self.windows.iter().flatten() {
                if replace != Some(w.id) && offset < w.offset + w.bytes && w.offset < end {
                    next =
                        Some(next.map_or(w.offset + w.bytes, |n: usize| n.max(w.offset + w.bytes)));
                }
                if let Some(p) = w.paint_snapshot {
                    if offset < p.offset + p.bytes && p.offset < end {
                        next = Some(
                            next.map_or(p.offset + p.bytes, |n: usize| n.max(p.offset + p.bytes)),
                        );
                    }
                }
            }
            if let Some(n) = next {
                offset = n;
            } else {
                return Ok(offset);
            }
        }
    }
    pub fn window_queue(&self, owner: u32, id: u32) -> Option<u32> {
        let index = self.index(owner, id).ok()?;
        Some(self.windows[index]?.queue_thread)
    }
    pub fn create(&mut self, owner: u32, create: Create, title: &[u16]) -> Result<u32, Error> {
        self.create_on_queue(owner, 0, create, title)
    }
    /// Route zero owns desktop input. Auxiliary queues can host message
    /// windows and hidden, unowned top-level windows with their own DCs.
    pub fn create_on_queue(&mut self, owner: u32, queue_thread: u32, create: Create, title: &[u16]) -> Result<u32, Error> {
        self.create_for_thread(owner, queue_thread, queue_thread, create, title)
    }
    pub fn create_for_thread(
        &mut self,
        owner: u32,
        queue_thread: u32,
        creator_thread: u32,
        create: Create,
        title: &[u16],
    ) -> Result<u32, Error> {
        if create.class_style & !0x28 != 0 || create.class_units > 255 {
            return Err(Error::Geometry);
        }
        // HWND_MESSAGE is a special parent in either caller width. Keep
        // the hidden tree out of desktop Z order and public enumeration.
        let root = create.parent == u64::MAX - 2 || create.parent == u64::from(u32::MAX - 2);
        if queue_thread != 0 && !root
            && (create.parent != 0 || create.style & 0x50000000 != 0)
        {
            return Err(Error::Owner);
        }
        let message_only = if root || create.parent == 0 {
            root
        } else {
            let parent = u32::try_from(create.parent).map_err(|_| Error::Handle)?;
            let parent = self.windows[self.index(owner, parent)?].unwrap();
            if parent.queue_thread != queue_thread {
                return Err(Error::Owner);
            }
            parent.message_only
        };
        let caption = create.style & 0x00c00000 == 0x00c00000;
        let client_edge = create.exstyle & 0x200 != 0;
        let border = if caption {
            deados_abi::FRAME_BORDER as usize
        } else {
            usize::from(create.style & 0x800000 != 0)
        } + if client_edge { 2 } else { 0 };
        let child = !root && create.style & 0x40000000 != 0;
        if child && create.parent == 0 {
            return Err(Error::Handle);
        }
        let popup = create.style & 0x80000000 != 0;
        if create.width < if child || popup { 0 } else { 32 }
            || create.height < if caption && !popup { 48 } else { 0 }
            || create.width > 8192
            || create.height > 8192
            || create.x.unsigned_abs() > 8192
            || create.y.unsigned_abs() > 8192
            || title.len() > 64
            || !popup && !(child && border == 0)
                && !(child && !caption && (create.width == 0 || create.height == 0))
                && (create.width as usize <= border * 2
                    || create.height as usize
                        <= border * 2
                            + if caption {
                                deados_abi::CAPTION_HEIGHT as usize
                            } else {
                                0
                            })
        {
            return Err(Error::Geometry);
        }
        let index = self
            .windows
            .iter()
            .position(|v| v.is_none())
            .ok_or(Error::Capacity)?;
        let bytes = (create.width as usize)
            .checked_mul(create.height as usize)
            .and_then(|v| v.checked_mul(4))
            .ok_or(Error::Geometry)?;
        let offset = self.surface_space(bytes, None)?;
        let id = self.id()?;
        self.z += 1;
        // CreateWindowEx places a new child below existing siblings. Keep
        // positive ranks for the bottom-up compositor walk. Each existing
        // rank was at most the previous high-water mark.
        if child {
            for sibling in self.windows.iter_mut().flatten() {
                if sibling.child && sibling.parent == create.parent as u32 {
                    sibling.z += 1;
                }
            }
        }
        let mut name = [0; 64];
        name[..title.len()].copy_from_slice(title);
        let system_background =
            (create.background & 0x80000000 != 0).then_some(create.background as u8);
        let window = Window {
            id,
            owner,
            x: create.x,
            y: create.y,
            width: create.width as u32,
            height: create.height as u32,
            caption,
            caption_active: false,
            icon: None,
            menu_bar: false,
            minimized: false,
            maximized: false,
            restore: None,
            size_buttons: if child { 0 } else { create.style & 0x00030000 },
            resizable: !child && caption && create.style & 0x00040000 != 0,
            border,
            client_edge,
            system_menu: create.style & 0x00080000 != 0,
            close_enabled: true,
            full_paint: false,
            double_clicks: create.class_style & 8 != 0,
            own_dc: create.class_style & 0x20 != 0,
            message_only,
            queue_thread,
            creator_thread,
            child,
            popup,
            transparent: create.exstyle & 0x20 != 0,
            unpainted: child && create.exstyle & 0x20 != 0 && border == 0 && !client_edge && !caption,
            region: None,
            no_activate: message_only || create.exstyle & 0x08000000 != 0,
            topmost: !child && create.exstyle & 8 != 0,
            last_focus: 0,
            visible: false,
            enabled: create.style & 0x08000000 == 0,
            parent: if root { 0 } else { create.parent as u32 },
            z: if child { 1 } else { self.z },
            offset,
            bytes,
            paint_snapshot: None,
            title: name,
            title_len: title.len(),
            system_background,
            surface_color: system_background
                .map_or_else(|| color(create.background), |index| brush_rgb(index, self.appearance)),
            style: create.style,
            exstyle: create.exstyle,
        };
        self.classes[index] = (create.class_units as u16, [0; deados_abi::CLASS_NAME_UNITS]);
        // An empty child or popup has geometry and an HWND but needs no pixels
        // until its first nonempty placement.
        if bytes == 0 {
            self.windows[index] = Some(window);
            self.window_event(events::CREATED, &window);
            return Ok(id);
        }
        self.arena[offset..offset + bytes].fill(0);
        let mut surface = Surface::new(
            &mut self.arena[offset..offset + bytes],
            window.width,
            window.height,
            window.width as usize * 4,
        )
        .map_err(|_| Error::Geometry)?;
        fill_rect(
            &mut surface,
            DrawRect {
                left: 0,
                top: 0,
                right: create.width,
                bottom: create.height,
            },
            window.surface_color,
        );
        if caption {
            crate::win32k::user::frame::paint(
                &mut surface,
                &mut self.font,
                &window.title[..window.title_len],
                None,
                false,
                window.system_menu,
                window.close_enabled,
                false,
                window.size_buttons,
                window.maximized,
                0,
                self.appearance,
                window.rounded(self.appearance.modern()),
                0,
            );
        }
        frame::additional_edges(&mut surface, caption, border, client_edge, self.appearance);
        self.windows[index] = Some(window);
        self.window_event(events::CREATED, &window);
        Ok(id)
    }
    /// Public interactive top-level minimize/maximize/restore, including an
    /// application owned by another visible desktop process. Other visibility
    /// operations remain exclusively owned by the creating process.
    pub fn show_from(&mut self, caller: u32, id: u32, show: u32) -> Result<bool, Error> {
        if self.index(caller, id).is_ok() {
            return self.show(caller, id, show);
        }
        if !matches!(show, 3 | 6 | 9)
            || (caller != self.foreground_owner && caller != self.last_input_owner)
        {
            return Err(Error::Owner);
        }
        let window = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.id == id && !w.child && !w.no_activate && w.visible)
            .copied()
            .ok_or(Error::Handle)?;
        self.show(window.owner, id, show)
    }
    pub fn show(&mut self, owner: u32, id: u32, show: u32) -> Result<bool, Error> {
        self.show_impl(owner, id, show, false)
    }
    /// The local provider delivers WM_WINDOWPOSCHANGED synchronously.
    /// DefWindowProc then generates WM_SIZE unless the application handles it.
    pub fn show_inline(&mut self, owner: u32, id: u32, show: u32) -> Result<bool, Error> {
        self.show_impl(owner, id, show, true)
    }
    fn show_impl(&mut self, owner: u32, id: u32, show: u32, inline: bool) -> Result<bool, Error> {
        let index = self.index(owner, id)?;
        if matches!(show, 0 | 2 | 3 | 6 | 7)
            && self.resize_press.is_some_and(|(pressed, _)| pressed == id)
        {
            self.cancel_resize()?;
        }
        let mut window = self.windows[index].unwrap();
        if window.message_only {
            return Ok(false);
        }
        if window.queue_thread != 0 && show != 0 {
            return Err(Error::Owner);
        }
        let previous = window.visible;
        let was_minimized = window.minimized;
        let size_changed = match show {
            2 | 6 | 7 if !window.child => {
                window.minimized = true;
                Some(1)
            }
            3 if !window.child && window.caption => {
                if !window.maximized {
                    let restore = Rect {
                        left: window.x,
                        top: window.y,
                        right: window.x + window.width as i32,
                        bottom: window.y + window.height as i32,
                    };
                    self.move_window(
                        owner,
                        id,
                        deados_abi::MoveWindow {
                            x: 0,
                            y: 0,
                            width: self.width as i32,
                            height: (self.height as i32 - deados_abi::taskbar_height(self.appearance.modern()))
                                .max(48),
                            repaint: 1,
                        },
                    )?;
                    window = self.windows[index].unwrap();
                    window.restore = Some(restore);
                    window.maximized = true;
                }
                window.minimized = false;
                Some(2)
            }
            1 | 4 | 9 if !window.child => {
                if let Some(restore) = window.restore {
                    self.move_window(
                        owner,
                        id,
                        deados_abi::MoveWindow {
                            x: restore.left,
                            y: restore.top,
                            width: restore.right - restore.left,
                            height: restore.bottom - restore.top,
                            repaint: 1,
                        },
                    )?;
                    window = self.windows[index].unwrap();
                    window.restore = None;
                    window.maximized = false;
                }
                let changed = window.minimized || show == 9;
                window.minimized = false;
                changed.then_some(0)
            }
            _ => None,
        };
        window.visible = show != 0;
        // Showing a child preserves sibling order. SetWindowPos can
        // explicitly raise it independently of visibility and focus.
        if window.visible && !window.minimized && !window.child {
            self.z += 1;
            window.z = self.z;
        }
        self.windows[index] = Some(window);
        if window.visible != previous {
            self.window_event(if previous { events::HIDDEN } else { events::SHOWN }, &window);
        }
        if window.minimized != was_minimized {
            self.window_event(events::LOCATION_CHANGED, &window);
            let code = if was_minimized { events::MINIMIZE_END } else { events::MINIMIZE_START };
            self.window_event(code, &window);
        }
        if let Some(kind) = size_changed {
            let rect = self.client_rect(owner, id)?;
            let dimensions = if kind == 1 {
                0
            } else {
                (rect.right as u32 & 65535) | ((rect.bottom as u32 & 65535) << 16)
            };
            if !inline {
                self.send(window, 5, kind, i64::from(dimensions), 0)?;
            }
            self.repaint_frame(window)?;
        }
        if window.visible && !window.minimized {
            self.send(window, 15, 0, 0, 0)?;
            self.windows[index].as_mut().unwrap().full_paint = true;
            for index in 0..WINDOWS {
                if let Some(child) = self.windows[index] {
                    if child.id != id && self.belongs_to(child, id) && self.visible(child) {
                        self.send(child, 15, 0, 0, 0)?;
                        self.windows[index].as_mut().unwrap().full_paint = true;
                    }
                }
            }
            if !matches!(show, 4 | 8) && !window.no_activate && window.enabled && !window.child {
                let startup = self.take_startup_grant(owner);
                if startup || self.active != window.id {
                    self.activate(window)?;
                }
            }
        } else {
            if self.close_press.is_some_and(|(pressed, _)| pressed == id)
                || self.size_press.is_some_and(|(pressed, _, _)| pressed == id)
            {
                self.cancel_close()?;
            }
            if let Some(captured) = self
                .windows
                .iter()
                .flatten()
                .find(|w| w.id == self.capture)
                .copied()
            {
                if self.belongs_to(captured, id) {
                    self.release_capture(owner)?;
                }
            }
            let hides_focus = self
                .windows
                .iter()
                .flatten()
                .any(|w| w.id == self.focus && self.belongs_to(*w, id));
            let hides_active = self.active == id;
            if !hides_focus && !hides_active {
                return Ok(previous);
            }
            if let Some(next) = self
                .windows
                .iter()
                .flatten()
                .filter(|w| self.visible(**w) && self.input_enabled(**w) && !w.no_activate)
                .max_by_key(|w| (self.stack_key(self.root_window(**w)), w.z))
                .copied()
            {
                self.activate(next)?;
            } else {
                if let Some(focused) = self
                    .windows
                    .iter()
                    .flatten()
                    .find(|w| w.id == self.focus)
                    .copied()
                {
                    self.send(focused, 8, 0, 0, 0)?;
                }
                self.focus = 0;
                if hides_active {
                    self.send(window, 0x86, 0, 0, 0)?;
                    self.send(window, 6, 0, 0, 0)?;
                    self.active = 0;
                    self.foreground_owner = 0;
                    self.foreground_event();
                }
            }
        }
        Ok(previous)
    }
    /// A process launched by an interactive caller may activate its first
    /// eligible top-level window. A later hardware input revokes unused
    /// handoffs so slow startup cannot steal focus from another task.
    pub fn allow_startup_foreground(&mut self, parent: u32, child: u32) {
        if parent != 0 && (parent == self.foreground_owner || parent == self.last_input_owner) {
            if let Some(slot) = self.startup_grants.iter_mut().find(|s| s.is_none()) {
                *slot = Some(child);
            }
        }
    }
    fn take_startup_grant(&mut self, owner: u32) -> bool {
        if let Some(slot) = self.startup_grants.iter_mut().find(|s| **s == Some(owner)) {
            *slot = None;
            true
        } else {
            false
        }
    }
    fn activate(&mut self, window: Window) -> Result<(), Error> {
        let root = self.root_window(window);
        self.grant_foreground(root)?;
        // Activation of a top-level HWND (taskbar switch, caption click or
        // startup foreground handoff) must not discard the focused edit/tab.
        // Retain an identity, not a borrowed control or an unvalidated HWND.
        let target = if !window.child && !root.no_activate {
            self.windows
                .iter()
                .flatten()
                .copied()
                .find(|w| {
                    w.id == root.last_focus
                        && self.root_window(*w).id == root.id
                        && self.visible(*w)
                        && self.input_enabled(*w)
                })
                .unwrap_or(window)
        } else {
            window
        };
        self.activate_delivery(target, None)
    }
    fn grant_foreground(&mut self, root: Window) -> Result<bool, Error> {
        if root.no_activate || self.foreground_owner == root.owner {
            return Ok(false);
        }
        // The primary queue uses route zero, but WM_ACTIVATEAPP carries
        // the actual thread ID of the other application's window.
        let previous = self.foreground_owner;
        let recipient = |w: &Window| {
            !w.child && !w.message_only && w.queue_thread == 0
                && (w.owner == root.owner || (previous != 0 && w.owner == previous))
        };
        let old_thread = self.windows.iter().flatten()
            .find(|w| w.owner == previous && recipient(w))
            .map_or(0, |w| w.creator_thread);
        let count = self.windows.iter().flatten().filter(|w| recipient(w)).count();
        if self.queued + count + usize::from(self.active == root.id) > self.queue.len() {
            return Err(Error::Queue);
        }
        for index in 0..WINDOWS {
            if let Some(target) = self.windows[index].filter(recipient) {
                let entering = target.owner == root.owner;
                let other = if entering { old_thread } else { root.creator_thread };
                self.send(target, 0x1c, u64::from(entering), i64::from(other), 0)?;
            }
        }
        // When focus already established the active root, input still has to
        // deliver the nonclient transition. It must not move control focus.
        if self.active == root.id {
            self.send(root, 0x86, 1, 0, 0)?;
        }
        self.foreground_owner = root.owner;
        Ok(true)
    }
    /// DefWindowProc's WM_NCACTIVATE state is independent of focus/activation.
    /// lParam == -1 suppresses painting, while retaining the new caption state.
    pub fn caption_activation(
        &mut self,
        owner: u32,
        id: u32,
        active: bool,
        redraw: bool,
    ) -> Result<(), Error> {
        let index = self.index(owner, id)?;
        self.windows[index].as_mut().unwrap().caption_active = active;
        let window = self.windows[index].unwrap();
        if redraw && self.visible(window) {
            self.repaint_frame(window)?;
        }
        Ok(())
    }
    fn activate_delivery(
        &mut self,
        window: Window,
        inline_owner: Option<u32>,
    ) -> Result<(), Error> {
        if !self.input_enabled(window) {
            return Err(Error::Handle);
        }
        let root = self.root_window(window);
        // A nonactivating popup may temporarily receive input without
        // replacing another program's active caption. Keep the last focus
        // inside that active root for restoration when the popup closes.
        let keep_active = root.no_activate;
        if !keep_active && self.active != root.id {
            self.cancel_close()?;
            let previous_active = self.active;
            if let Some(old) = self
                .windows
                .iter()
                .flatten()
                .find(|w| w.id == self.active)
                .copied()
            {
                self.active = 0;
                self.send(old, 0x86, 0, 0, 0)?;
                self.send(old, 6, 0, i64::from(root.id), 0)?;
            }
            let old = previous_active;
            self.active = root.id;
            self.send(
                root,
                0x86,
                u64::from(self.foreground_owner == root.owner),
                0,
                0,
            )?;
            self.send(root, 6, 1, i64::from(old), 0)?;
        }
        let root_index = self.index(root.owner, root.id)?;
        self.z += 1;
        self.windows[root_index].as_mut().unwrap().z = self.z;
        self.foreground_event();
        if self.focus == window.id {
            return Ok(());
        }
        if let Some(old) = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.id == self.focus)
            .copied()
        {
            if inline_owner != Some(old.owner) {
                self.send(old, 8, window.id as u64, 0, 0)?;
            }
        }
        let old = self.focus;
        self.focus = window.id;
        if !root.no_activate && self.active == root.id {
            self.active_focus = window.id;
            self.windows[root_index].as_mut().unwrap().last_focus = window.id;
        }
        if inline_owner != Some(window.owner) {
            self.send(window, 7, old as u64, 0, 0)?;
        }
        Ok(())
    }
    pub fn destroy(&mut self, owner: u32, id: u32) -> Result<(), Error> {
        self.destroy_tree(owner, id, true)
    }
    /// Destroying a tree reports its root and any owned windows, but not
    /// their children.
    pub fn destroy_tree(&mut self, owner: u32, id: u32, root: bool) -> Result<(), Error> {
        if self
            .popup
            .is_some_and(|(popup, anchor)| popup == id || anchor == id)
        {
            self.popup = None;
        }
        let window = self.windows[self.index(owner, id)?].unwrap();
        let reported = root || !window.child;
        if reported && window.visible {
            self.window_event(events::HIDDEN, &window);
        }
        self.pointers.destroy(id);
        self.remove_shell_window(id);
        if self.hot_caption.is_some_and(|(target, _)| target == id) {
            self.hot_caption = None;
        }
        if self.close_press.is_some_and(|(pressed, _)| pressed == id)
            || self.size_press.is_some_and(|(pressed, _, _)| pressed == id)
        {
            self.cancel_close()?;
        }
        if self.capture == id {
            self.release_capture(owner)?;
        }
        while let Some(child) = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.parent == id && w.owner == owner)
            .map(|w| w.id)
        {
            self.destroy_tree(owner, child, false)?;
        }
        if self.drag.is_some_and(|(drag, _, _)| drag == id) {
            self.end_drag();
        }
        let index = self.index(owner, id)?;
        for context in &mut self.contexts {
            if context.is_some_and(|dc| dc.window_owner == owner && dc.window == id) {
                *context = None;
            }
        }
        self.reap_deleted_fonts();
        if let Some(icon) = self.windows[index].unwrap().icon {
            self.caption_icons[icon as usize] = None;
        }
        self.windows[index] = None;
        if reported {
            self.window_event(events::DESTROYED, &window);
        }
        self.clipboard.remove_window(id);
        for hotkey in &mut self.hotkeys {
            if hotkey.is_some_and(|h| h.window == id && h.owner == owner) {
                *hotkey = None;
            }
        }
        self.retire_raw_input(owner, Some(id));
        for timer in &mut self.timers {
            if timer.is_some_and(|t| t.owner == owner && t.window == id) {
                *timer = None;
            }
        }
        let was_active = self.active == id;
        if was_active {
            self.active = 0;
        }
        if self.resize_press.is_some_and(|(pressed, _)| pressed == id) {
            self.resize_press = None;
        }
        let mut write = 0;
        for read in 0..self.queued {
            if self.queue[read].is_some_and(|q| q.message.window != id as u64) {
                self.queue[write] = self.queue[read];
                write += 1;
            }
        }
        self.queue[write..self.queued].fill(None);
        self.queued = write;
        if self.focus == id || was_active {
            if self.focus == id {
                self.focus = 0;
            }
            if let Some(next) = self
                .windows
                .iter()
                .flatten()
                .filter(|w| self.visible(**w) && self.input_enabled(**w) && !w.no_activate)
                .max_by_key(|w| (self.stack_key(self.root_window(**w)), w.z))
                .copied()
            {
                self.activate(next)?;
            } else if was_active {
                self.foreground_owner = 0;
                self.foreground_event();
            }
        }
        Ok(())
    }
    pub fn retire_queue(&mut self, owner: u32, thread: u32) {
        for timer in &mut self.timers {
            if timer.is_some_and(|t| t.owner == owner && t.window == 0 && t.thread == thread) {
                *timer = None;
            }
        }
        while let Some(id) = self.windows.iter().flatten()
            .find(|w| w.owner == owner && w.queue_thread == thread).map(|w| w.id)
        {
            if self.destroy_tree(owner, id, false).is_err() {
                break;
            }
        }
        let mut write = 0;
        for read in 0..self.queued {
            if self.queue[read].is_some_and(|q| q.owner != owner || q.thread != thread) {
                self.queue[write] = self.queue[read];
                write += 1;
            }
        }
        self.queue[write..self.queued].fill(None);
        self.queued = write;
    }
    pub fn remove_owner(&mut self, owner: u32) {
        for timer in &mut self.timers {
            if timer.is_some_and(|t| t.owner == owner) {
                *timer = None;
            }
        }
        self.retire_process_events(owner);
        self.font.release_files(owner);
        self.clipboard.remove_owner(owner);
        self.retire_raw_input(owner, None);
        self.pointers.remove_owner(owner);
        if let Some(peer) = self.input_peer(owner) {
            let _ = self.link_input(owner, peer, false);
        }
        for grant in &mut self.startup_grants {
            if *grant == Some(owner) {
                *grant = None;
            }
        }
        for item in &mut self.delivered_keys {
            if item.0 == owner {
                *item = (0, KeySnapshot::default());
            }
        }
        while let Some(id) = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.owner == owner)
            .map(|w| w.id)
        {
            let _ = self.destroy_tree(owner, id, false);
        }
        if self.foreground_owner == owner {
            self.foreground_owner = 0;
        }
        if self.last_input_owner == owner {
            self.last_input_owner = 0;
        }
        for dc in &mut self.contexts {
            if dc.is_some_and(|dc| dc.owner == owner) {
                *dc = None;
            }
        }
        for object in &mut self.objects {
            if object.is_some_and(|o| o.owner == owner) {
                *object = None;
            }
        }
        let mut write = 0;
        for read in 0..self.queued {
            if self.queue[read].is_some_and(|q| q.owner != owner) {
                self.queue[write] = self.queue[read];
                write += 1;
            }
        }
        self.queue[write..self.queued].fill(None);
        self.queued = write;
    }
    /// Snapshot the actual top-level HWND identities in current Z order.
    pub fn enumerate_windows(&self) -> [u32; WINDOWS] {
        let mut ids = [0u32; WINDOWS];
        let mut count = 0;
        for window in self.windows.iter().flatten().filter(|w| !w.child && !w.message_only) {
            ids[count] = window.id;
            count += 1;
        }
        ids[..count].sort_unstable_by_key(|id| {
            core::cmp::Reverse(
                self.stack_key(*self.windows.iter().flatten().find(|w| w.id == *id).unwrap()),
            )
        });
        ids
    }
    pub fn window_information(&self, id: u32) -> Result<deados_abi::WindowInfo, Error> {
        let window = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.id == id)
            .ok_or(Error::Handle)?;
        // Public cross-process text is limited to USER-owned top-level captions.
        // No messages are sent to a foreign control or procedure.
        let mut visible = window.visible;
        let mut current = *window;
        while current.child {
            current = self
                .windows
                .iter()
                .flatten()
                .find(|w| w.id == current.parent)
                .copied()
                .ok_or(Error::Handle)?;
            visible &= current.visible;
        }
        Ok(deados_abi::WindowInfo {
            pid: window.owner,
            tid: 0,
            visible: u32::from(visible),
            minimized: u32::from(window.minimized),
            maximized: u32::from(window.maximized),
            owner_window: if window.child { 0 } else { window.parent },
            title: window.title,
        })
    }
    pub fn foreground_window(&self) -> u32 {
        if self
            .windows
            .iter()
            .flatten()
            .any(|w| w.id == self.active && w.owner == self.foreground_owner)
        {
            self.active
        } else {
            0
        }
    }
    pub fn set_foreground_window(&mut self, caller: u32, id: u32) -> Result<bool, Error> {
        let window = self
            .windows
            .iter()
            .flatten()
            .find(|w| w.id == id)
            .copied()
            .ok_or(Error::Handle)?;
        if window.child
            || window.no_activate
            || !window.visible
            || !self.input_enabled(window)
            || (caller != self.foreground_owner
                && caller != self.last_input_owner
                && !(caller == window.owner && self.startup_grants.contains(&Some(caller))))
        {
            return Ok(false);
        }
        self.take_startup_grant(caller);
        if window.minimized {
            self.show(window.owner, id, if window.maximized { 3 } else { 9 })?;
        }
        self.activate(self.windows[self.index(window.owner, id)?].unwrap())?;
        Ok(true)
    }
    /// Attach a USER-owned single-row menu band without changing outer size.
    /// Client DCs and child origins are shifted together; menu DCs can draw
    /// only inside the band and never over captions or client contents.
    pub fn set_menu_bar(&mut self, owner: u32, id: u32, attached: bool) -> Result<(), Error> {
        let index = self.index(owner, id)?;
        let mut window = self.windows[index].unwrap();
        if window.child || !window.caption || window.client_edge {
            return Err(Error::Geometry);
        }
        if window.menu_bar == attached {
            return Ok(());
        }
        let (_, top, _, bottom) = window.insets();
        if attached && window.height as usize <= top + bottom + deados_abi::MENU_BAR_HEIGHT as usize
        {
            return Err(Error::Geometry);
        }
        // Outstanding client DC coordinates cannot silently change under a
        // drawing owner. Attach/detach before acquiring a new drawing context.
        if self.contexts.iter().flatten().any(|dc| dc.window == id) {
            return Err(Error::Geometry);
        }
        self.damage_window(window);
        window.menu_bar = attached;
        self.windows[index] = Some(window);
        let y = window.border + deados_abi::CAPTION_HEIGHT as usize;
        let mut surface = Surface::new(
            &mut self.arena[window.offset..window.offset + window.bytes],
            window.width,
            window.height,
            window.width as usize * 4,
        )
        .map_err(|_| Error::Geometry)?;
        fill_rect(
            &mut surface,
            DrawRect {
                left: window.border as i32,
                top: y as i32,
                right: window.width as i32 - window.border as i32,
                bottom: (y + deados_abi::MENU_BAR_HEIGHT as usize) as i32,
            },
            deados_abi::system_colors_rgb(self.appearance)[4],
        );
        Ok(())
    }
    pub fn client_rect(&self, owner: u32, id: u32) -> Result<Rect, Error> {
        let window = self.windows[self.index(owner, id)?].unwrap();
        let (left, top, right, bottom) = window.insets();
        Ok(Rect {
            left: 0,
            top: 0,
            right: window.width as i32 - (left + right) as i32,
            bottom: window.height as i32 - (top + bottom) as i32,
        })
    }
    pub fn is_visible(&self, owner: u32, id: u32) -> Result<bool, Error> {
        Ok(self.visible(self.windows[self.index(owner, id)?].unwrap()))
    }
    pub fn enable(&mut self, owner: u32, id: u32, enabled: bool) -> Result<bool, Error> {
        let index = self.index(owner, id)?;
        let mut window = self.windows[index].unwrap();
        let previous = !window.enabled;
        if window.enabled == enabled {
            return Ok(previous);
        }
        if self.queued + 4 > self.queue.len() {
            return Err(Error::Queue);
        }
        window.enabled = enabled;
        self.windows[index] = Some(window);
        self.window_event(events::STATE_CHANGED, &window);
        if !enabled
            && (self.close_press.is_some_and(|(pressed, _)| pressed == id)
                || self.size_press.is_some_and(|(pressed, _, _)| pressed == id))
        {
            self.cancel_close()?;
        }
        if self.drag.is_some_and(|(drag, _, _)| drag == id) {
            self.end_drag();
        }
        if !enabled && self.resize_press.is_some_and(|(pressed, _)| pressed == id) {
            self.cancel_resize()?;
        }
        self.send(window, 0xa, u64::from(enabled), 0, 0)?;
        if !enabled {
            if let Some(captured) = self
                .windows
                .iter()
                .flatten()
                .find(|w| w.id == self.capture)
                .copied()
            {
                if self.belongs_to(captured, id) {
                    self.release_capture(owner)?;
                }
            }
            if let Some(focused) = self
                .windows
                .iter()
                .flatten()
                .find(|w| w.id == self.focus)
                .copied()
            {
                if self.belongs_to(focused, id) {
                    self.send(focused, 8, 0, 0, 0)?;
                    self.focus = 0;
                }
            }
        }
        Ok(previous)
    }
    fn object(&self, owner: u32, id: u32, kind: u8) -> Result<GdiObject, Error> {
        if kind == 1 {
            if id == drawing::SYSTEM_FONT.id {
                return Ok(drawing::SYSTEM_FONT);
            }
            if id == drawing::GUI_FONT.id {
                return Ok(drawing::GUI_FONT);
            }
        }
        self.objects
            .iter()
            .flatten()
            .find(|o| o.id == id && o.owner == owner && o.kind == kind)
            .copied()
            .ok_or(Error::Handle)
    }
    pub fn brush_color(&self, owner: u32, id: u32) -> Result<u32, Error> {
        Ok(color(self.object(owner, id, 2)?.value))
    }
    pub fn create_gdi(&mut self, owner: u32, kind: u8, value: u32) -> Result<u32, Error> {
        if kind != 2 {
            return Err(Error::Handle);
        }
        self.add_gdi(owner, kind, color(value))
    }
    pub fn add_font_file(&mut self, owner: u32, flags: u32, data: &'a [u8]) -> bool {
        self.font.add_file(owner, flags, data)
    }
    pub fn create_font(
        &mut self,
        owner: u32,
        logical: &deados_abi::LogicalFont,
    ) -> Result<u32, Error> {
        let selection = self.font.resolve_for(owner, logical).map_err(|_| Error::Font)?;
        self.add_gdi(owner, 1, selection)
    }
    fn add_gdi(&mut self, owner: u32, kind: u8, value: u32) -> Result<u32, Error> {
        let index = self
            .objects
            .iter()
            .position(|v| v.is_none())
            .ok_or(Error::Capacity)?;
        let id = self.id()?;
        self.objects[index] = Some(GdiObject {
            id,
            owner,
            kind,
            value,
            delete_pending: false,
        });
        Ok(id)
    }
    pub fn delete_gdi(&mut self, owner: u32, id: u32) -> Result<(), Error> {
        if id == drawing::SYSTEM_FONT.id || id == drawing::GUI_FONT.id {
            return Ok(());
        }
        let index = self
            .objects
            .iter()
            .position(|o| o.is_some_and(|o| o.id == id && o.owner == owner))
            .ok_or(Error::Handle)?;
        if self.contexts.iter().flatten().any(|dc| dc.font == id) {
            self.objects[index].as_mut().unwrap().delete_pending = true;
        } else {
            self.objects[index] = None;
        }
        Ok(())
    }
    pub fn select_font(&mut self, owner: u32, id: u32, font: u32) -> Result<u32, Error> {
        if self.object(owner, font, 1)?.delete_pending {
            return Err(Error::Handle);
        }
        let index = self.dc_index(owner, id)?;
        let dc = self.contexts[index].as_mut().unwrap();
        let old = dc.font;
        dc.font = font;
        self.reap_deleted_fonts();
        Ok(old)
    }
    pub fn text_color(&mut self, owner: u32, id: u32, value: u32) -> Result<u32, Error> {
        let index = self.dc_index(owner, id)?;
        let old = self.contexts[index].unwrap().text_color;
        self.contexts[index].as_mut().unwrap().text_color = color(value);
        Ok(color(old))
    }
    pub fn background_color(&mut self, owner: u32, id: u32, value: u32) -> Result<u32, Error> {
        let index = self.dc_index(owner, id)?;
        let dc = self.contexts[index].as_mut().unwrap();
        let old = dc.background_color;
        dc.background_color = color(value);
        Ok(color(old))
    }
    pub fn background_mode(&mut self, owner: u32, id: u32, value: u32) -> Result<u32, Error> {
        if value != 1 && value != 2 {
            return Err(Error::Geometry);
        }
        let index = self.dc_index(owner, id)?;
        let dc = self.contexts[index].as_mut().unwrap();
        let old = dc.background_mode;
        dc.background_mode = value;
        Ok(old)
    }
    pub fn fill(&mut self, owner: u32, id: u32, rect: Rect, brush: u32) -> Result<(), Error> {
        let (dc, w) = self.dc_window(owner, id)?;
        let value = if brush & 0x80000000 != 0 {
            brush_rgb(brush as u8, self.appearance)
        } else {
            self.object(owner, brush, 2)?.value
        };
        let (left, top, client) = dc.geometry(w);
        let start = w.offset + top * w.width as usize * 4 + left * 4;
        let mut surface = Surface::new(
            &mut self.arena[start..w.offset + w.bytes],
            client.right as u32,
            client.bottom as u32,
            w.width as usize * 4,
        )
        .map_err(|_| Error::Geometry)?;
        let written = fill_rect(
            &mut surface,
            DrawRect {
                left: rect.left,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            },
            value,
        );
        if written != 0 {
            self.damage_dc(owner, id, rect)?;
        }
        Ok(())
    }
    pub fn text(&mut self, owner: u32, id: u32, x: i32, y: i32, text: &[u16]) -> Result<(), Error> {
        let (dc, w) = self.dc_window(owner, id)?;
        self.text_clipped(owner, id, x, y, text, dc.geometry(w).2)
    }
    pub fn text_clipped(
        &mut self,
        owner: u32,
        id: u32,
        x: i32,
        y: i32,
        text: &[u16],
        clip: Rect,
    ) -> Result<(), Error> {
        if x.unsigned_abs() > 8192 || y.unsigned_abs() > 8192 || text.len() > 512 {
            return Err(Error::Geometry);
        }
        let (dc, w) = self.dc_window(owner, id)?;
        let selection = self.object(owner, dc.font, 1)?.value;
        let (left, top, client) = dc.geometry(w);
        let start = w.offset + top * w.width as usize * 4 + left * 4;
        let mut underlying = Surface::new(
            &mut self.arena[start..w.offset + w.bytes],
            client.right as u32,
            client.bottom as u32,
            w.width as usize * 4,
        )
        .map_err(|_| Error::Geometry)?;
        let mut surface = Clipped {
            pixels: &mut underlying,
            rect: DrawRect {
                left: clip.left,
                top: clip.top,
                right: clip.right,
                bottom: clip.bottom,
            },
        };
        if dc.background_mode == 2 {
            let extent = self.font.extent(text, selection).ok_or(Error::Font)?;
            fill_rect(
                &mut surface,
                DrawRect {
                    left: x,
                    top: y,
                    right: x + extent.width,
                    bottom: y + extent.height,
                },
                dc.background_color,
            );
        }
        self.font
            .draw_selected(&mut surface, text, x, y, selection, dc.text_color);
        if !text.is_empty() {
            self.mark_dc_dirty(owner, id)?;
        }
        Ok(())
    }
    pub fn font_mask(
        &mut self,
        owner: u32,
        font: u32,
        text: &[u16],
        origin: (i32, i32),
        tile: &mut deados_abi::FontMask,
    ) -> Result<(), Error> {
        use deados_abi::{MASK_HEIGHT, MASK_WIDTH};
        struct Mask<'a>(&'a mut deados_abi::FontMask);
        impl Pixels for Mask<'_> {
            fn dimensions(&self) -> (u32, u32) {
                (MASK_WIDTH as u32, MASK_HEIGHT as u32)
            }
            fn read(&self, x: u32, y: u32) -> Option<u32> {
                if x as usize >= MASK_WIDTH || y as usize >= MASK_HEIGHT {
                    return None;
                }
                Some(u32::from(self.0[y as usize * MASK_WIDTH + x as usize]) * 0x010101)
            }
            fn write(&mut self, x: u32, y: u32, color: u32) {
                if (x as usize) < MASK_WIDTH && (y as usize) < MASK_HEIGHT {
                    self.0[y as usize * MASK_WIDTH + x as usize] = color as u8;
                }
            }
            fn blend(&mut self, x: u32, y: u32, color: u32, coverage: u8) {
                if (x as usize) >= MASK_WIDTH || (y as usize) >= MASK_HEIGHT {
                    return;
                }
                let index = y as usize * MASK_WIDTH + x as usize;
                let front = color & 0xff;
                if coverage == 255 {
                    self.0[index] = front as u8;
                    return;
                }
                let back = u32::from(self.0[index]);
                let c = u32::from(coverage);
                let t = front * c + back * (255 - c) + 127;
                self.0[index] = ((t + 1 + (t >> 8)) >> 8) as u8;
            }
        }
        let (x, y) = origin;
        if x.unsigned_abs() > 65536 || y.unsigned_abs() > 65536 || text.len() > 512 {
            return Err(Error::Geometry);
        }
        let selection = self.object(owner, font, 1)?.value;
        self.font.draw_selected(&mut Mask(tile), text, x, y, selection, 0xffffff);
        Ok(())
    }

    pub fn outline_data(&self, index: u32) -> Option<&'a [u8]> {
        self.font.outline_data(index)
    }
    pub fn font_details(&self, owner: u32, font: u32, entry: u32) -> Result<deados_abi::FontDetails, Error> {
        if entry > 8 {
            return self.font.enumerate_added(owner, entry - 9).ok_or(Error::Font);
        }
        if entry != 0 {
            return self.font.catalog_details(entry - 1).ok_or(Error::Font);
        }
        let selection = self.object(owner, font, 1)?.value;
        self.font.details(selection).ok_or(Error::Font)
    }
    pub fn dc_background(&self, owner: u32, dc: u32) -> Result<u32, Error> {
        Ok(color(self.dc_window(owner, dc)?.0.background_color))
    }
    pub fn font_extent(
        &self,
        owner: u32,
        font: u32,
        text: &[u16],
    ) -> Result<deados_abi::Size, Error> {
        let selection = if font == 0 {
            Font::system_selection()
        } else {
            self.object(owner, font, 1)?.value
        };
        self.font.extent(text, selection).ok_or(Error::Font)
    }
    fn repaint_frame(&mut self, window: Window) -> Result<(), Error> {
        if window.bytes == 0 || (!window.caption && window.border == 0) {
            return Ok(());
        }
        self.damage_window(window);
        let mut surface = Surface::new(
            &mut self.arena[window.offset..window.offset + window.bytes],
            window.width,
            window.height,
            window.width as usize * 4,
        )
        .map_err(|_| Error::Geometry)?;
        if window.caption {
            crate::win32k::user::frame::paint(
                &mut surface,
                &mut self.font,
                &window.title[..window.title_len],
                window
                    .icon
                    .and_then(|i| self.caption_icons[i as usize].as_ref()),
                window.caption_active,
                window.system_menu,
                window.close_enabled,
                self.close_press == Some((window.id, true)),
                window.size_buttons,
                window.maximized,
                self.size_press
                    .filter(|(id, _, inside)| *id == window.id && *inside)
                    .map_or(0, |(_, flag, _)| flag),
                self.appearance,
                window.rounded(self.appearance.modern()),
                self.hot_caption
                    .filter(|(id, _)| *id == window.id)
                    .map_or(0, |(_, button)| button),
            );
        }
        crate::win32k::user::frame::additional_edges(
            &mut surface,
            window.caption,
            window.border,
            window.client_edge,
            self.appearance,
        );
        Ok(())
    }
    fn cancel_close(&mut self) -> Result<bool, Error> {
        let pressed = self
            .close_press
            .take()
            .map(|(id, _)| id)
            .or_else(|| self.size_press.take().map(|(id, _, _)| id));
        if let Some(id) = pressed {
            if let Some(window) = self.windows.iter().flatten().find(|w| w.id == id).copied() {
                self.repaint_frame(window)?;
            }
            Ok(true)
        } else {
            Ok(false)
        }
    }
    pub fn set_caption_icon(
        &mut self,
        owner: u32,
        id: u32,
        image: Option<deados_abi::CaptionIcon>,
    ) -> Result<(), Error> {
        let index = self.index(owner, id)?;
        let mut window = self.windows[index].unwrap();
        if !window.caption || window.child {
            return Err(Error::Geometry);
        }
        if let Some(image) = image {
            let entry = match window.icon {
                Some(i) => i as usize,
                None => self
                    .caption_icons
                    .iter()
                    .position(|i| i.is_none())
                    .ok_or(Error::Capacity)?,
            };
            self.caption_icons[entry] = Some(image);
            window.icon = Some(entry as u8);
        } else if let Some(entry) = window.icon.take() {
            self.caption_icons[entry as usize] = None;
        }
        self.windows[index] = Some(window);
        self.repaint_frame(window)?;
        self.task_icon_changed();
        Ok(())
    }
    pub fn set_title(&mut self, owner: u32, id: u32, title: &[u16]) -> Result<(), Error> {
        if title.len() > 64 {
            return Err(Error::Capacity);
        }
        let index = self.index(owner, id)?;
        let window = self.windows[index].as_mut().unwrap();
        window.title.fill(0);
        window.title[..title.len()].copy_from_slice(title);
        window.title_len = title.len();
        let window = *window;
        self.repaint_frame(window)
    }
    /// Borrow only the requested pixels. Window borders and row padding
    /// outside the DC's coordinate space must never reach the caller.
    pub fn read_dc_row(
        &self,
        owner: u32,
        id: u32,
        x: i32,
        y: i32,
        width: u32,
    ) -> Result<&[u8], Error> {
        let (dc, window) = self.dc_window(owner, id)?;
        let (left, top, bounds) = dc.geometry(window);
        if !(0..bounds.right).contains(&x)
            || !(0..bounds.bottom).contains(&y)
            || width == 0
            || width > (bounds.right - x) as u32
        {
            return Err(Error::Geometry);
        }
        let row = (top + y as usize) * window.width as usize;
        let start = window.offset + (row + left + x as usize) * 4;
        Ok(&self.arena[start..start + width as usize * 4])
    }

    pub fn pixel(
        &mut self,
        owner: u32,
        id: u32,
        point: (i32, i32),
        value: Option<u32>,
    ) -> Result<u32, Error> {
        let (dc, w) = self.dc_window(owner, id)?;
        let (left, top, client) = dc.geometry(w);
        let (x, y) = point;
        if !(0..client.right).contains(&x) || !(0..client.bottom).contains(&y) {
            return Err(Error::Geometry);
        }
        let offset = w.offset + ((top + y as usize) * w.width as usize + left + x as usize) * 4;
        let bytes = &mut self.arena[offset..offset + 4];
        if let Some(rgb) = value {
            bytes.copy_from_slice(&color(rgb).to_le_bytes());
            self.damage_dc(
                owner,
                id,
                Rect {
                    left: x,
                    top: y,
                    right: x + 1,
                    bottom: y + 1,
                },
            )?;
            return Ok(rgb & 0x00ff_ffff);
        }
        Ok(color(u32::from_le_bytes(bytes.try_into().unwrap())))
    }

    pub fn draw_icon(
        &mut self,
        owner: u32,
        id: u32,
        point: (i32, i32),
        icon: &deados_abi::CaptionIcon,
    ) -> Result<(), Error> {
        let (dc, w) = self.dc_window(owner, id)?;
        let (left, top, client) = dc.geometry(w);
        let start = w.offset + (top * w.width as usize + left) * 4;
        let mut surface = Surface::new(
            &mut self.arena[start..w.offset + w.bytes],
            client.right as u32,
            client.bottom as u32,
            w.width as usize * 4,
        )
        .map_err(|_| Error::Geometry)?;
        let mut dirty = false;
        for (i, &pixel) in icon.iter().enumerate() {
            let x = point.0.saturating_add((i % 16) as i32) as u32;
            let y = point.1.saturating_add((i / 16) as i32) as u32;
            if let Some(previous) = surface.read(x, y) {
                let mask = if pixel & 0x80000000 != 0 { previous } else { 0 };
                surface.write(x, y, mask ^ (pixel & 0xffffff));
                dirty = true;
            }
        }
        if dirty {
            self.mark_dc_dirty(owner, id)?;
        }
        Ok(())
    }

    pub fn focus_rect(&mut self, owner: u32, id: u32, rect: Rect) -> Result<(), Error> {
        let (dc, w) = self.dc_window(owner, id)?;
        let (left, top, client) = dc.geometry(w);
        let start = w.offset + (top * w.width as usize + left) * 4;
        let mut surface = Surface::new(
            &mut self.arena[start..w.offset + w.bytes],
            client.right as u32,
            client.bottom as u32,
            w.width as usize * 4,
        )
        .map_err(|_| Error::Geometry)?;
        let mask = dc.background_color ^ dc.text_color;
        let left = rect.left.max(0);
        let right = rect.right.min(client.right);
        let top = rect.top.max(0);
        let bottom = rect.bottom.min(client.bottom);
        for y in top..bottom {
            for x in left..right {
                if (x == rect.left || x == rect.right - 1 || y == rect.top || y == rect.bottom - 1)
                    && (x + y) & 1 != 0
                {
                    if let Some(pixel) = surface.read(x as u32, y as u32) {
                        surface.write(x as u32, y as u32, pixel ^ mask);
                    }
                }
            }
        }
        if left < right && top < bottom {
            self.mark_dc_dirty(owner, id)?;
        }
        Ok(())
    }
    pub fn text_extent(
        &self,
        owner: u32,
        id: u32,
        text: &[u16],
    ) -> Result<deados_abi::Size, Error> {
        if text.len() > 512 {
            return Err(Error::Geometry);
        }
        let dc = self.contexts[self.dc_index(owner, id)?].unwrap();
        let selection = self.object(owner, dc.font, 1)?.value;
        self.font.extent(text, selection).ok_or(Error::Font)
    }
    pub fn text_decoration(
        &self,
        owner: u32,
        id: u32,
    ) -> Result<deados_abi::TextDecoration, Error> {
        let dc = self.contexts[self.dc_index(owner, id)?].unwrap();
        let selection = self.object(owner, dc.font, 1)?.value;
        let (underline, thickness) = self.font.underline(selection).ok_or(Error::Font)?;
        Ok(deados_abi::TextDecoration {
            underline,
            thickness,
            color: color(dc.text_color),
        })
    }
    pub fn blit_row(
        &mut self,
        owner: u32,
        id: u32,
        x: i32,
        y: i32,
        pixels: &[u32],
    ) -> Result<(), Error> {
        if x.unsigned_abs() > 8192 || y.unsigned_abs() > 8192 || pixels.len() > 8192 {
            return Err(Error::Geometry);
        }
        let (dc, w) = self.dc_window(owner, id)?;
        let (left, top, client) = dc.geometry(w);
        let pitch = w.width as usize * 4;
        let start = w.offset + top * pitch + left * 4;
        if client.right <= 0 || client.bottom <= 0 {
            return Err(Error::Geometry);
        }
        // Validate backing slice bounds identically to Surface::new.
        let required = (client.bottom as usize - 1) * pitch + client.right as usize * 4;
        if w.offset + w.bytes < start + required {
            return Err(Error::Geometry);
        }
        if pixels.is_empty() || y < 0 || y >= client.bottom {
            return Ok(());
        }
        let clip_left = x.max(0);
        let clip_right = x.saturating_add(pixels.len() as i32).min(client.right);
        if clip_left >= clip_right {
            return Ok(());
        }
        let src_start = (clip_left - x) as usize;
        let count = (clip_right - clip_left) as usize;
        let src = &pixels[src_start..src_start + count];
        let row_off = start + y as usize * pitch + clip_left as usize * 4;
        let dst = &mut self.arena[row_off..row_off + count * 4];
        const RGB: u32 = 0x00ff_ffff;
        let mut src_pairs = src.chunks_exact(2);
        let mut dst_pairs = dst.chunks_exact_mut(8);
        for (out, pair) in (&mut dst_pairs).zip(&mut src_pairs) {
            let word = u64::from(pair[0] & RGB) | (u64::from(pair[1] & RGB) << 32);
            out.copy_from_slice(&word.to_le_bytes());
        }
        if let (Some(out), Some(&p)) = (
            dst_pairs.into_remainder().get_mut(..4),
            src_pairs.remainder().first(),
        ) {
            out.copy_from_slice(&(p & RGB).to_le_bytes());
        }
        self.damage_dc(
            owner,
            id,
            Rect {
                left: x,
                top: y,
                right: x + pixels.len() as i32,
                bottom: y + 1,
            },
        )?;
        Ok(())
    }
    /// USER owns precise client bands. A show from another process can
    /// supersede them with a full repaint, even after dequeuing WM_PAINT.
    pub fn paint_state(&mut self, owner: u32, id: u32, action: u64) -> Result<bool, Error> {
        let index = self.index(owner, id)?;
        let full = self.windows[index].unwrap().full_paint;
        match action {
            0 => return Ok(full),
            1 => self.invalidate(owner, id)?,
            2 => {
                if let Some(i) = self.queue[..self.queued].iter().position(|q| {
                    q.is_some_and(|v| {
                        v.owner == owner && v.message.window == u64::from(id) && v.category == 0x20
                    })
                }) {
                    self.remove_message(i);
                }
            }
            _ => return Err(Error::Handle),
        }
        self.windows[index].as_mut().unwrap().full_paint = false;
        Ok(full)
    }

    pub fn invalidate(&mut self, owner: u32, id: u32) -> Result<(), Error> {
        let w = self.windows[self.index(owner, id)?].unwrap();
        self.send(w, 15, 0, 0, 0)
    }
    /// A timer without a window belongs to the calling thread's queue. It
    /// keeps a matching ID of that thread and otherwise gets a new one.
    pub fn timer(
        &mut self,
        owner: u32,
        thread: u32,
        id: u32,
        timer: u64,
        milliseconds: u64,
        now: u64,
    ) -> Result<u64, Error> {
        if !(10..=0x7fffffff).contains(&milliseconds) {
            return Err(Error::Geometry);
        }
        if id != 0 {
            self.index(owner, id)?;
        }
        let thread = if id == 0 { thread } else { 0 };
        let existing =
            (self.timers.iter()).position(|t| t.is_some_and(|t| t.is(owner, id, thread, timer)));
        let index = existing
            .or_else(|| self.timers.iter().position(Option::is_none))
            .ok_or(Error::Capacity)?;
        let timer = if id == 0 && existing.is_none() {
            self.fresh_timer(owner)
        } else {
            timer
        };
        self.timers[index] = Some(Timer {
            owner,
            window: id,
            thread,
            id: timer,
            milliseconds,
            due: now.saturating_add(milliseconds),
        });
        Ok(if id == 0 { timer } else { timer.max(1) })
    }
    fn fresh_timer(&mut self, owner: u32) -> u64 {
        loop {
            let id = self.next_timer;
            self.next_timer = if id <= 0x100 { 0x7fff } else { id - 1 };
            if !(self.timers.iter().flatten()).any(|t| t.is(owner, 0, t.thread, id)) {
                return id;
            }
        }
    }
    pub fn tick(&mut self, now: u64) -> bool {
        self.input_time = now as u32;
        for index in 0..self.timers.len() {
            if let Some(timer) = self.timers[index] {
                if now >= timer.due {
                    let pending = self.queue[..self.queued].iter().flatten().any(|q| {
                        q.owner == timer.owner
                            && q.message.window == u64::from(timer.window)
                            && (timer.window != 0 || q.thread == timer.thread)
                            && q.message.message == 0x113
                            && q.message.wparam == timer.id
                    });
                    let delivered = pending
                        || if timer.window == 0 {
                            self.post_thread_timer(timer).is_ok()
                        } else {
                            let window = self
                                .index(timer.owner, timer.window)
                                .ok()
                                .and_then(|i| self.windows[i]);
                            window.is_some_and(|w| self.send(w, 0x113, timer.id, 0, 0).is_ok())
                        };
                    if delivered {
                        self.timers[index].as_mut().unwrap().due =
                            now.saturating_add(timer.milliseconds);
                    }
                }
            }
        }
        self.track_pointer(now);
        self.flash_tick(now)
    }
    fn post_thread_timer(&mut self, timer: Timer) -> Result<(), Error> {
        let before = self.queued;
        self.enqueue(
            timer.owner,
            Message {
                message: 0x113,
                wparam: timer.id,
                time: self.input_time,
                point: deados_abi::Point {
                    x: self.pointer.0,
                    y: self.pointer.1,
                },
                ..Message::default()
            },
        )?;
        self.queue[before].as_mut().unwrap().thread = timer.thread;
        Ok(())
    }
    pub fn kill_timer(
        &mut self,
        owner: u32,
        thread: u32,
        id: u32,
        timer: u64,
    ) -> Result<bool, Error> {
        if id != 0 {
            self.index(owner, id)?;
        }
        let thread = if id == 0 { thread } else { 0 };
        match (self.timers.iter()).position(|t| t.is_some_and(|t| t.is(owner, id, thread, timer))) {
            Some(index) => {
                self.timers[index] = None;
                Ok(true)
            }
            None => Ok(false),
        }
    }
}
