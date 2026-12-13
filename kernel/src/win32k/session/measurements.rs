//! Repeatable host workload. Timings include RAM output but exclude VM and physical refresh.
extern crate std;
use super::*;
use std::{hint::black_box, time::Instant, vec, vec::Vec};

struct Screen {
    data: Vec<u32>,
    published: usize,
}

impl Pixels for Screen {
    fn retains_frame(&self) -> bool {
        true
    }
    fn dimensions(&self) -> (u32, u32) {
        (1024, 768)
    }
    fn read(&self, x: u32, y: u32) -> Option<u32> {
        self.data.get((y * 1024 + x) as usize).copied()
    }
    fn write(&mut self, x: u32, y: u32, pixel: u32) {
        self.write_row(x, y, &[pixel]);
    }
    fn write_row(&mut self, x: u32, y: u32, pixels: &[u32]) {
        let start = (y * 1024 + x) as usize;
        self.data[start..start + pixels.len()].copy_from_slice(pixels);
        self.published += pixels.len();
    }
}

fn usage(gui: &Session<'_>) -> (usize, usize, usize) {
    let count = gui.windows.iter().flatten().count();
    let bytes = gui
        .windows
        .iter()
        .flatten()
        .map(|w| w.bytes + w.paint_snapshot.map_or(0, |p| p.bytes))
        .sum();
    (count, bytes, gui.contexts.iter().flatten().count())
}

#[test]
#[ignore = "release-mode measurement, run alone with --nocapture"]
fn desktop_workload() {
    let mut arena = vec![0; 24 * 1024 * 1024];
    let mut scratch = [0; 8192];
    let font = Font::from_files(crate::win32k::gdi::font::files(), &mut scratch).unwrap();
    let mut gui = Session::new(&mut arena, font, 1024, 768);
    let mut display = Screen {
        data: vec![0; 1024 * 768],
        published: 0,
    };
    let mut cursor = Cursor::new(1024, 768).unwrap();
    let background = gui
        .create(
            1,
            Create {
                width: 1024,
                height: 768,
                ..Default::default()
            },
            &[],
        )
        .unwrap();
    gui.show(1, background, 5).unwrap();
    let app = Create {
        x: 100,
        y: 100,
        width: 400,
        height: 280,
        style: 0x00c00000,
        background: 0xaabbcc,
        ..Default::default()
    };
    let window = gui.create(2, app, &[65]).unwrap();
    gui.show(2, window, 5).unwrap();
    gui.present(&mut display, &mut cursor);
    for scenario in ["full", "partial", "move", "unchanged"] {
        let mut frames = [0u64; 101];
        let mut latency = frames;
        display.published = 0;
        for i in 0..frames.len() {
            let start = Instant::now();
            if scenario == "move" {
                gui.move_window(
                    2,
                    window,
                    deados_abi::MoveWindow {
                        x: 100 + i as i32,
                        y: 100,
                        width: 400,
                        height: 280,
                        repaint: 0,
                    },
                )
                .unwrap();
            } else if scenario != "unchanged" {
                let (owner, id, right, bottom) = if scenario == "full" {
                    (1, background, 1024, 768)
                } else {
                    (2, window, 32, 24)
                };
                let dc = gui.acquire_dc(owner, id).unwrap();
                gui.fill(
                    owner,
                    dc,
                    Rect {
                        left: 0,
                        top: 0,
                        right,
                        bottom,
                    },
                    if i % 2 == 0 { 0x80000005 } else { 0x8000000f },
                )
                .unwrap();
                assert!(gui.release_dc(owner, dc).unwrap());
            }
            let render = Instant::now();
            gui.present(&mut display, &mut cursor);
            black_box(&display.data);
            frames[i] = render.elapsed().as_nanos() as u64;
            latency[i] = start.elapsed().as_nanos() as u64;
        }
        frames.sort_unstable();
        latency.sort_unstable();
        std::println!(
            "{scenario} present_ns_p50={} p95={} edit_to_ram_ns_p50={} p95={} pixels_per_frame={}",
            frames[50],
            frames[95],
            latency[50],
            latency[95],
            display.published / frames.len()
        );
    }
    let before = usage(&gui);
    for _ in 0..50 {
        let temp = gui.create(2, app, &[66]).unwrap();
        gui.show(2, temp, 5).unwrap();
        gui.destroy(2, temp).unwrap();
        for (width, height) in [(800, 600), (1024, 768)] {
            gui.change_display(width, height).unwrap();
            for owner in [1, 2] {
                while gui.receive(owner).is_some() {}
            }
        }
        assert_eq!(usage(&gui), before);
    }
    std::println!(
        "windows, retained bytes, DCs before={before:?} after={:?} session_bytes={}",
        usage(&gui),
        core::mem::size_of_val(&gui)
    );
}

#[test]
fn incremental_scanout_matches_a_full_frame_and_preserves_cursor_underlay() {
    let mut arena = vec![0; 8 * 1024 * 1024];
    let mut scratch = [0; 8192];
    let font = Font::from_files(crate::win32k::gdi::font::files(), &mut scratch).unwrap();
    let mut gui = Session::new(&mut arena, font, 1024, 768);
    let mut display = Screen {
        data: vec![0; 1024 * 768],
        published: 0,
    };
    let mut cursor = Cursor::new(1024, 768).unwrap();
    let mut reference = Screen {
        data: vec![0; 1024 * 768],
        published: 0,
    };
    let mut second = Cursor::new(1024, 768).unwrap();
    let bottom = gui
        .create(
            1,
            Create {
                width: 1024,
                height: 768,
                background: 0x102030,
                ..Default::default()
            },
            &[],
        )
        .unwrap();
    gui.show(1, bottom, 5).unwrap();
    let top = gui
        .create(
            2,
            Create {
                x: 502,
                y: 364,
                width: 120,
                height: 100,
                background: 0x123456,
                ..Default::default()
            },
            &[],
        )
        .unwrap();
    gui.show(2, top, 5).unwrap();
    let mut check = |gui: &mut Session<'_>, dx| {
        display.published = 0;
        gui.present(&mut display, &mut cursor);
        let saved = core::mem::take(&mut gui.publication);
        gui.present(&mut reference, &mut second);
        gui.publication = saved;
        assert!(display.data == reference.data);
        cursor.move_relative(&mut display, dx, 0).unwrap();
        second.move_relative(&mut reference, dx, 0).unwrap();
        assert!(display.data == reference.data);
        display.published
    };
    check(&mut gui, 0);
    // A one-pixel repaint under the cursor must not discard the rest of
    // its saved background. Compare again after moving the cursor away.
    let dc = gui.acquire_dc(2, top).unwrap();
    gui.pixel(2, dc, (10, 20), Some(0xff)).unwrap();
    gui.release_dc(2, dc).unwrap();
    assert!(check(&mut gui, 40) < 1024);
    let dc = gui.acquire_paint_dc(2, top).unwrap();
    gui.fill(
        2,
        dc,
        Rect {
            left: 0,
            top: 0,
            right: 120,
            bottom: 100,
        },
        0x80000005,
    )
    .unwrap();
    check(&mut gui, 0);
    gui.release_dc(2, dc).unwrap();
    check(&mut gui, 0);
    for x in [-12, 27, 640, 1020, 1025, 505] {
        gui.move_window(
            2,
            top,
            deados_abi::MoveWindow {
                x,
                y: 360,
                width: 120,
                height: 100,
                repaint: 0,
            },
        )
        .unwrap();
        check(&mut gui, 0);
    }
    gui.show(2, top, 0).unwrap();
    check(&mut gui, 0);
    gui.show(2, top, 5).unwrap();
    check(&mut gui, 0);
    gui.destroy(2, top).unwrap();
    check(&mut gui, 0);
}
