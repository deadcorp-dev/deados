#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;

use core::ptr::read_volatile;
use core::ptr::{null, null_mut};
use deados_winmine::{Board, Phase, art};
use win32::{gui, runtime::wide, *};

const CELL: i32 = art::CELL as i32;
const TOP: i32 = 41;
const MARGIN: i32 = 6;
const NEW: usize = 100;
const PRESETS: [(usize, usize, usize); 3] = [(9, 9, 10), (16, 16, 40), (30, 16, 99)];
struct State {
    board: Board,
    preset: usize,
    cursor: usize,
    started: u64,
    elapsed: u64,
    serial: u64,
    restart: Handle,
    timer_label: Handle,
    mine_label: Handle,
    pressed: Option<usize>,
    keyboard: bool,
}
static mut STATE: Option<State> = None;
static PROCEDURE: WindowProc = procedure;
static COUNTER_PROCEDURE: WindowProc = counter_proc;
const COUNTER_CLASS: &str = "DeadOS_MineCounter";

fn dimensions(preset: usize) -> (i32, i32) {
    let (w, h, _) = PRESETS[preset];
    (
        (w as i32 * CELL + 2 * MARGIN).max(160),
        h as i32 * CELL + TOP + MARGIN,
    )
}
unsafe fn state() -> &'static mut State {
    unsafe { (*(&raw mut STATE)).as_mut().unwrap() }
}
fn board_left(s: &State) -> i32 {
    (dimensions(s.preset).0 - s.board.width as i32 * CELL) / 2
}
unsafe fn restart(window: Handle, preset: usize) {
    unsafe {
        let s = state();
        s.serial = s.serial.wrapping_add(1);
        let (w, h, m) = PRESETS[preset];
        s.board = Board::new(
            w,
            h,
            m,
            GetTickCount64() ^ s.serial.wrapping_mul(0x9e3779b97f4a7c15),
        );
        s.preset = preset;
        s.cursor = 0;
        s.pressed = None;
        s.keyboard = false;
        s.started = 0;
        s.elapsed = 0;
        let (button, timer_label, mine_label) = (s.restart, s.timer_label, s.mine_label);
        let (w, h) = dimensions(preset);
        let mut r = gui::rect(0, 0, w, h);
        AdjustWindowRectEx(
            &mut r,
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN,
            1,
            WS_EX_CONTROLPARENT,
        );
        let mut position = Rect::default();
        GetWindowRect(window, &mut position);
        MoveWindow(
            window,
            position
                .left
                .min((GetSystemMetrics(0) - (r.right - r.left)).max(0)),
            position
                .top
                .min((GetSystemMetrics(1) - 28 - (r.bottom - r.top)).max(0)),
            r.right - r.left,
            r.bottom - r.top,
            1,
        );
        gui::resize(button, gui::rect(w / 2 - 12, 4, 24, 25));
        gui::resize(mine_label, readout_rect(w, false));
        gui::resize(timer_label, readout_rect(w, true));
        counter_update();
        for i in 0..3 {
            CheckMenuItem(
                GetMenu(window),
                110 + i,
                if i as usize == preset { 8 } else { 0 },
            );
        }
        InvalidateRect(button, null(), 0);
        SetFocus(window);
        InvalidateRect(window, null(), 1);
    }
}
fn readout_rect(w: i32, timer: bool) -> Rect {
    let width = art::READOUT_W as i32;
    gui::rect(
        if timer { w - MARGIN - width } else { MARGIN },
        3,
        width,
        art::READOUT_H as i32,
    )
}

unsafe fn blit(dc: Handle, x: i32, y: i32, w: usize, h: usize, pixels: &[u32]) {
    if pixels.len() != w * h {
        return;
    }
    let info = BitmapInfoHeader::top_down_32(w as i32, h as i32);
    unsafe {
        SetDIBitsToDevice(
            dc,
            x,
            y,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            pixels.as_ptr().cast(),
            (&raw const info).cast(),
            0,
        );
    }
}

unsafe fn label(dc: Handle, text: &str, mut area: Rect) {
    let units = wide(text);
    unsafe {
        SetTextColor(dc, GetSysColor(18));
        DrawTextW(
            dc,
            units.as_ptr(),
            -1,
            &mut area,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | 1,
        );
    }
}

unsafe fn counter_update() {
    unsafe {
        let (ml, tl) = {
            let s = state();
            (s.mine_label, s.timer_label)
        };
        InvalidateRect(ml, null(), 0);
        InvalidateRect(tl, null(), 0);
    }
}
unsafe extern "system" fn counter_proc(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PaintStruct::new();
                let dc = BeginPaint(window, &mut ps);
                if !dc.is_null() {
                    let timer = GetDlgCtrlID(window) == 101;
                    let s = state();
                    let value = if timer {
                        s.elapsed.min(999) as i32
                    } else {
                        s.board.mines as i32 - s.board.flags as i32
                    };
                    let pixels = art::counter(value);
                    blit(dc, 0, 0, art::READOUT_W, art::READOUT_H, &pixels);
                    EndPaint(window, &ps);
                }
                0
            }
            WM_ERASEBKGND => 1,
            0x84 => -1, // Decorative child; the parent owns game interaction.
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}

unsafe fn register_counter() -> bool {
    let name = wide(COUNTER_CLASS);
    unsafe {
        RegisterClassExW(&WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: 0,
            procedure: Some(read_volatile(&COUNTER_PROCEDURE)),
            class_extra: 0,
            window_extra: 0,
            instance: GetModuleHandleW(null()),
            icon: null_mut(),
            cursor: null_mut(),
            background: GetSysColorBrush(15),
            menu_name: null(),
            class_name: name.as_ptr(),
            small_icon: null_mut(),
        }) != 0
    }
}

unsafe fn restart_face(item: &DrawItem) {
    let r = gui::button_face(item);
    let c = unsafe { GetSysColor(15) };
    let face = ((c & 0xff) << 16) | (c & 0xff00) | ((c >> 16) & 0xff);
    let (phase, pressed) = {
        let s = unsafe { state() };
        (s.board.phase, s.pressed.is_some())
    };
    let pixels = art::reset_badge(phase, pressed, face);
    unsafe {
        blit(
            item.dc,
            (r.left + r.right - 16) / 2,
            (r.top + r.bottom - 16) / 2,
            16,
            16,
            &pixels,
        );
    }
}

unsafe fn paint(window: Handle) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc.is_null() {
            return;
        }
        FillRect(dc, &gui::client(window), GetSysColorBrush(15));
        SelectObject(dc, GetStockObject(gui::DEFAULT_GUI_FONT));
        SetBkMode(dc, 1);
        let s = state();
        let (w, _) = dimensions(s.preset);
        for (timer, name) in [(false, "Mines"), (true, "Time")] {
            let r = readout_rect(w, timer);
            label(
                dc,
                name,
                gui::rect(r.left, 3 + art::READOUT_H as i32, r.right - r.left, 10),
            );
        }
        let (width, height, pixels) = art::board_image(
            &s.board,
            s.pressed,
            (s.keyboard && GetFocus() == window).then_some(s.cursor),
        );
        blit(
            dc,
            board_left(s) - art::BORDER as i32,
            TOP - art::BORDER as i32,
            width,
            height,
            &pixels,
        );
        EndPaint(window, &ps);
    }
}

fn hit(s: &State, lp: isize) -> Option<usize> {
    let (x, y) = gui::coordinates(lp);
    let (x, y) = (x - board_left(s), y - TOP);
    if x >= 0 && y >= 0 && x < s.board.width as i32 * CELL && y < s.board.height as i32 * CELL {
        Some((y / CELL) as usize * s.board.width + (x / CELL) as usize)
    } else {
        None
    }
}
unsafe fn play(window: Handle, index: usize, flag: bool) {
    unsafe {
        let s = state();
        s.cursor = index;
        if flag {
            s.board.toggle_flag(index);
        } else {
            let before = s.board.phase;
            s.board.reveal(index);
            if before == Phase::Ready && s.board.phase != Phase::Ready {
                s.started = GetTickCount64();
            }
            if s.started != 0 && matches!(s.board.phase, Phase::Won | Phase::Lost) {
                s.elapsed = (GetTickCount64() - s.started) / 1000;
            }
        }
        counter_update();
        InvalidateRect(state().restart, null(), 0);
        InvalidateRect(window, null(), 0);
    }
}
unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_PAINT if (*(&raw const STATE)).is_some() => {
                paint(window);
                0
            }
            WM_COMMAND => {
                match wp as u16 as usize {
                    NEW => restart(window, state().preset),
                    110..=112 => restart(window, wp as u16 as usize - 110),
                    120 => {
                        DestroyWindow(window);
                    }
                    130 => {
                        gui::alert(
                            window,
                            "About Minefield",
                            "DeadOS Minefield\nReveal safe squares, flag suspected mines.\nArrow keys move; Enter reveals; F marks.",
                            0,
                        );
                    }
                    _ => {}
                }
                0
            }
            WM_TIMER if wp == 1 => {
                let s = state();
                if s.board.phase == Phase::Playing {
                    let elapsed = (GetTickCount64() - s.started) / 1000;
                    if elapsed != s.elapsed {
                        s.elapsed = elapsed;
                        let label = s.timer_label;
                        InvalidateRect(label, null(), 0);
                    }
                }
                0
            }
            0x201 | 0x203 => {
                let s = state();
                if let Some(index) = hit(s, lp) {
                    if matches!(s.board.phase, Phase::Ready | Phase::Playing) {
                        s.keyboard = false;
                        s.pressed = Some(index);
                        SetFocus(window);
                        SetCapture(window);
                        InvalidateRect(state().restart, null(), 0);
                        InvalidateRect(window, null(), 0);
                    }
                }
                0
            }
            0x200 if GetCapture() == window => {
                let s = state();
                let next = hit(s, lp);
                if next != s.pressed {
                    s.pressed = next;
                    InvalidateRect(s.restart, null(), 0);
                    InvalidateRect(window, null(), 0);
                }
                0
            }
            WM_LBUTTONUP => {
                let captured = GetCapture() == window;
                let target = hit(state(), lp);
                state().pressed = None;
                InvalidateRect(state().restart, null(), 0);
                if captured {
                    ReleaseCapture();
                    if let Some(index) = target {
                        state().keyboard = false;
                        play(window, index, false);
                    } else {
                        InvalidateRect(window, null(), 0);
                    }
                }
                0
            }
            WM_RBUTTONUP => {
                if let Some(index) = hit(state(), lp) {
                    state().keyboard = false;
                    SetFocus(window);
                    play(window, index, true);
                }
                0
            }
            0x1f | 0x215 => {
                if state().pressed.take().is_some() {
                    InvalidateRect(state().restart, null(), 0);
                    InvalidateRect(window, null(), 0);
                }
                if msg == 0x1f && GetCapture() == window {
                    ReleaseCapture();
                }
                0
            }
            7 | 8 => {
                InvalidateRect(window, null(), 0);
                DefWindowProcW(window, msg, wp, lp)
            }
            WM_KEYDOWN => {
                let s = state();
                let (x, y) = (s.cursor % s.board.width, s.cursor / s.board.width);
                if matches!(wp, 37 | 38 | 39 | 40 | 13 | 32 | 70) {
                    s.keyboard = true;
                }
                match wp {
                    37 => s.cursor = y * s.board.width + x.saturating_sub(1),
                    39 => s.cursor = y * s.board.width + (x + 1).min(s.board.width - 1),
                    38 => s.cursor = y.saturating_sub(1) * s.board.width + x,
                    40 => s.cursor = (y + 1).min(s.board.height - 1) * s.board.width + x,
                    13 | 32 => play(window, s.cursor, false),
                    70 => play(window, s.cursor, true),
                    113 => restart(window, s.preset),
                    _ => return DefWindowProcW(window, msg, wp, lp),
                }
                InvalidateRect(window, null(), 0);
                0
            }
            0x2b if lp != 0 => {
                let item = &*(lp as *const DrawItem);
                if item.control_type == 4 && item.control_id == NEW as u32 {
                    restart_face(item);
                    1
                } else {
                    0
                }
            }
            WM_DESTROY => {
                gui::release_caption_icon(window);
                KillTimer(window, 1);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        STATE = Some(State {
            board: Board::new(9, 9, 10, GetTickCount64()),
            preset: 0,
            cursor: 0,
            started: 0,
            elapsed: 0,
            serial: 0,
            restart: null_mut(),
            timer_label: null_mut(),
            mine_label: null_mut(),
            pressed: None,
            keyboard: false,
        });
        if !register_counter() {
            ExitProcess(1);
        }
        let (w, h) = dimensions(0);
        let window = gui::Window {
            class: "DeadOS_Minefield",
            title: "Minefield",
            procedure: &PROCEDURE,
            width: w,
            height: h + 20,
            style: WS_MINIMIZEBOX,
            background: 15,
        }
        .create();
        gui::caption_icon(
            window,
            &[
                "................",
                ".....ddd........",
                ".....dyd........",
                "......d.........",
                ".....ddd........",
                "....ddddd.......",
                "...dddhddd......",
                "..dddhhhddd.....",
                ".dddhhhddddd....",
                "..ddddddddd.....",
                "...ddddddd......",
                "....ddddd.......",
                ".....ddd........",
                "................",
                "................",
                "................",
            ],
            &[(b'd', 0x30343a), (b'h', 0x9ba4ac), (b'y', 0xf0c25b)],
        );
        if !gui::menu_bar(
            window,
            &[
                (
                    "&Game",
                    &[
                        (NEW, "&New board\tF2"),
                        (0, ""),
                        (110, "&Small (9 x 9)"),
                        (111, "&Medium (16 x 16)"),
                        (112, "&Large (30 x 16)"),
                        (0, ""),
                        (120, "E&xit"),
                    ],
                ),
                ("&Help", &[(130, "&About Minefield")]),
            ],
        ) {
            ExitProcess(3);
        }
        state().restart = gui::control(
            window,
            "Button",
            "Reset",
            NEW as u16,
            gui::rect(w / 2 - 12, 4, 24, 25),
            0xb,
            0,
        );
        state().timer_label =
            gui::control(window, COUNTER_CLASS, "", 101, readout_rect(w, true), 0, 0);
        state().mine_label =
            gui::control(window, COUNTER_CLASS, "", 102, readout_rect(w, false), 0, 0);
        if state().restart.is_null()
            || state().timer_label.is_null()
            || state().mine_label.is_null()
        {
            ExitProcess(4);
        }
        restart(window, 0);
        SetTimer(window, 1, 250, None);
        gui::run_loop(window, |_| false, false)
    }
}
