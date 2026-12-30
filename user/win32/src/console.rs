//! Per-process console host with attached clients. Console APIs own the cooked
//! input, screen buffer, history and window; cmd.exe only parses commands.
//! Handles are local to the attached console, not kernel file descriptions.
use crate::*;
use alloc::vec::Vec;
use core::{ffi::c_void, ptr};
use deados_bindings::{ConsoleScreenBufferInfo, Coord, SmallRect};
use deados_nls::codepage::OEM_437;
#[path = "console_codepage.rs"]
mod codepage;
mod legacy;
mod input;
mod attachment;
pub(crate) fn inherit() {
    attachment::inherit();
}
pub use input::*;
const GLYPHS: &[u8; 4096] = include_bytes!("console_font.bin");
const COLS: usize = 80;
const ROWS: usize = 300;
const CELL_W: i32 = 8;
const CELL_H: i32 = 16;
const SCROLL: i32 = 16;
// Private console pseudo handles: positive, never kernel handle values.
#[cfg(target_pointer_width = "64")]
const INPUT: Handle = 0x7fff_ffff_ffff_f101;
#[cfg(target_pointer_width = "64")]
const OUTPUT: Handle = 0x7fff_ffff_ffff_f102;
#[cfg(target_pointer_width = "32")]
const INPUT: Handle = 0x7fff_f101;
#[cfg(target_pointer_width = "32")]
const OUTPUT: Handle = 0x7fff_f102;
const CLASS: [u16; 19] = wide("ConsoleWindowClass\0");
const COLORS: [u32; 16] = [
    0x000000, 0x000080, 0x008000, 0x008080, 0x800000, 0x800080, 0x808000, 0xc0c0c0, 0x808080,
    0x0000ff, 0x00ff00, 0x00ffff, 0xff0000, 0xff00ff, 0xffff00, 0xffffff,
];
#[derive(Clone, Copy)]
struct Cell {
    ch: u16,
    attr: u16,
}
struct Edit {
    line: Vec<u16>,
    caret: usize,
    start: usize,
    drawn: usize,
    history_at: Option<usize>,
}
struct Console {
    window: Handle,
    cells: Vec<Cell>,
    cursor: usize,
    top: usize,
    attr: u16,
    input_mode: u32,
    records: alloc::collections::VecDeque<deados_bindings::InputRecord>,
    output_mode: u32,
    edit: Option<Edit>,
    ready: Vec<u16>,
    history: Vec<Vec<u16>>,
    pixels: Vec<u32>,
    scroll: Option<(i32, usize)>,
}
static mut CONSOLE: Option<Console> = None;
pub(crate) fn owns_handle(handle: Handle) -> bool {
    matches!(handle, INPUT | OUTPUT) && unsafe { GetConsoleWindow() } != 0
}
unsafe fn console() -> Option<&'static mut Console> {
    let c = unsafe { (&mut *(&raw mut CONSOLE)).as_mut()? };
    if c.window != 0 {
        attachment::drain(c);
    }
    Some(c)
}
fn fail(error: u32) -> i32 {
    unsafe { SetLastError(error) };
    0
}
fn blank(attr: u16) -> Cell {
    Cell { ch: 32, attr }
}
fn glyph(unit: u16) -> usize {
    if (32..128).contains(&unit) {
        unit as usize
    } else {
        codepage::CP437
            .iter()
            .position(|&c| c == unit)
            .unwrap_or(b'?' as usize)
    }
}
fn window_rows(window: Handle) -> usize {
    let mut rect = Rect::default();
    unsafe { GetClientRect(window, &mut rect) };
    (rect.bottom / CELL_H).clamp(1, ROWS as i32) as usize
}
impl Console {
    fn scroll_rows(&mut self, n: usize) {
        let shift = n.min(ROWS) * COLS;
        self.cells.copy_within(shift.., 0);
        self.cells[ROWS * COLS - shift..].fill(blank(self.attr));
        self.cursor = self.cursor.saturating_sub(shift);
        self.top = self.top.saturating_sub(n);
        if let Some(edit) = self.edit.as_mut() {
            edit.start = edit.start.saturating_sub(shift);
        }
    }
    fn ensure(&mut self, index: usize) {
        if index >= ROWS * COLS {
            self.scroll_rows(index / COLS - ROWS + 1);
        }
    }
    fn put(&mut self, ch: u16) {
        let next = match ch {
            13 => self.cursor / COLS * COLS,
            10 => (self.cursor / COLS + 1) * COLS,
            7 => return, // BEL occupies no screen cell.
            8 => self.cursor.saturating_sub(1),
            9 => {
                let spaces = 8 - self.cursor % 8;
                for _ in 0..spaces {
                    self.put(32);
                }
                return;
            }
            _ => {
                let ch = match ch {
                    0 => 32,
                    1..=31 | 127 => OEM_437.decode_glyph(ch as u8),
                    _ => ch,
                };
                self.cells[self.cursor] = Cell {
                    ch,
                    attr: self.attr,
                };
                self.cursor + 1
            }
        };
        let shift = if next >= ROWS * COLS {
            next / COLS - ROWS + 1
        } else {
            0
        };
        if shift != 0 {
            self.scroll_rows(shift);
        }
        self.cursor = next - shift * COLS;
    }
    fn follow(&mut self) {
        let rows = window_rows(self.window);
        let line = self.cursor / COLS;
        if line < self.top {
            self.top = line;
        }
        if line >= self.top + rows {
            self.top = line + 1 - rows;
        }
        self.top = self.top.min(ROWS - rows);
    }
    fn repaint(&self) {
        unsafe {
            InvalidateRect(self.window, ptr::null(), 0);
        }
    }
    fn draw_edit(&mut self) {
        let Some(edit) = self.edit.as_ref() else {
            return;
        };
        let end = edit.start + edit.drawn.max(edit.line.len());
        self.ensure(end);
        let edit = self.edit.as_mut().unwrap();
        self.cells[edit.start..edit.start + edit.drawn].fill(blank(self.attr));
        for (i, &ch) in edit.line.iter().enumerate() {
            self.cells[edit.start + i] = Cell {
                ch,
                attr: self.attr,
            };
        }
        edit.drawn = edit.line.len();
        self.cursor = edit.start + edit.caret;
        self.follow();
        self.repaint();
    }
    fn finish_line(&mut self) {
        let Some(edit) = self.edit.take() else { return };
        self.cursor = edit.start + edit.line.len();
        self.put(13);
        self.put(10);
        if !edit.line.is_empty() && self.history.last() != Some(&edit.line) {
            if self.history.len() == 32 {
                self.history.remove(0);
            }
            self.history.push(edit.line.clone());
        }
        self.ready = edit.line;
        self.ready.extend_from_slice(&[13, 10]);
        self.follow();
        self.repaint();
    }
}
unsafe fn paint(window: Handle) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc == 0 {
            return;
        }
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        FillRect(dc, &client, GetSysColorBrush(8));
        if let Some(c) = console() {
            let visible = window_rows(window);
            c.top = c.top.min(ROWS - visible);
            let width = (client.right - SCROLL).min(COLS as i32 * CELL_W).max(0) as usize;
            let height = (visible as i32 * CELL_H).min(client.bottom).max(0) as usize;
            if width != 0 && height != 0 {
                c.pixels.resize(width * height, 0);
                for y in 0..height {
                    let row = c.top + y / 16;
                    let gy = y % 16;
                    for col in 0..width.div_ceil(8) {
                        let cell = c.cells[row * COLS + col];
                        let bits = GLYPHS[glyph(cell.ch) * 16 + gy];
                        let fg = COLORS[(cell.attr & 15) as usize];
                        let bg = COLORS[((cell.attr >> 4) & 15) as usize];
                        let cursor = row * COLS + col == c.cursor && gy >= 14;
                        for x in 0..8.min(width - col * 8) {
                            c.pixels[y * width + col * 8 + x] = if cursor || bits & (0x80 >> x) != 0
                            {
                                fg
                            } else {
                                bg
                            };
                        }
                    }
                }
                let mut info = [0u32; 10];
                info[0] = 40;
                info[1] = width as u32;
                info[2] = (-(height as i32)) as u32;
                info[3] = 1 | (32 << 16);
                SetDIBitsToDevice(
                    dc,
                    0,
                    0,
                    width as u32,
                    height as u32,
                    0,
                    0,
                    0,
                    height as u32,
                    c.pixels.as_ptr().cast(),
                    info.as_ptr().cast(),
                    0,
                );
            }
            listview::scrollbar(
                dc,
                Rect {
                    left: (client.right - SCROLL).max(0),
                    top: 0,
                    ..client
                },
                true,
                ROWS as i32,
                visible as i32,
                c.top as i32,
            );
        }
        EndPaint(window, &ps);
    }
}
unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            0x14 => 1,
            WM_PAINT => {
                paint(window);
                0
            }
            WM_DESTROY => {
                attachment::detach();
                if let Some(c) = console() {
                    c.window = 0;
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(window);
                0
            }
            5 => {
                if let Some(c) = console() {
                    if c.window != 0 {
                        c.follow();
                        c.repaint();
                    }
                }
                0
            }
            0x24 if lp != 0 => {
                let limits = &mut *(lp as *mut deados_bindings::MinMaxInfo);
                let width = (COLS as i32 * CELL_W + SCROLL + abi::FRAME_BORDER * 2)
                    .min(GetSystemMetrics(0));
                limits.minimum_track_size = deados_bindings::Point { x: width, y: 120 };
                limits.maximum_track_size.x = GetSystemMetrics(0);
                0
            }
            WM_CHAR => {
                if wp == 3 && input::control(0) {
                    return 0;
                }
                let Some(c) = console() else { return 0 };
                let Some(edit) = c.edit.as_mut() else {
                    return 0;
                };
                match wp as u16 {
                    13 => {
                        c.finish_line();
                        return 0;
                    }
                    8 => {
                        if edit.caret != 0 {
                            edit.caret -= 1;
                            edit.line.remove(edit.caret);
                        }
                    }
                    3 => {
                        edit.line.clear();
                        edit.caret = 0;
                        c.draw_edit();
                        c.finish_line();
                        return 0;
                    }
                    ch if ch >= 32 && edit.line.len() < 512 => {
                        edit.line.insert(edit.caret, ch);
                        edit.caret += 1;
                    }
                    _ => return 0,
                }
                c.draw_edit();
                0
            }
            WM_KEYDOWN | 0x101 if console().is_some_and(|c| c.edit.is_none()) => {
                input::keyboard(window, msg, wp, lp);
                0
            }
            WM_KEYDOWN => {
                let Some(c) = console() else { return 0 };
                let Some(e) = c.edit.as_mut() else { return 0 };
                match wp {
                    37 => e.caret = e.caret.saturating_sub(1),
                    39 => e.caret = (e.caret + 1).min(e.line.len()),
                    36 => e.caret = 0,
                    35 => e.caret = e.line.len(),
                    46 => {
                        if e.caret < e.line.len() {
                            e.line.remove(e.caret);
                        }
                    }
                    27 => {
                        e.line.clear();
                        e.caret = 0;
                        e.history_at = None;
                    }
                    38 => {
                        if !c.history.is_empty() {
                            let index = e
                                .history_at
                                .map_or(c.history.len() - 1, |i| i.saturating_sub(1));
                            e.history_at = Some(index);
                            e.line = c.history[index].clone();
                            e.caret = e.line.len();
                        }
                    }
                    40 => {
                        if let Some(index) = e.history_at {
                            if index + 1 < c.history.len() {
                                e.history_at = Some(index + 1);
                                e.line = c.history[index + 1].clone();
                            } else {
                                e.history_at = None;
                                e.line.clear();
                            }
                            e.caret = e.line.len();
                        }
                    }
                    33 | 34 => {
                        let rows = window_rows(window);
                        c.top = (c.top as i32
                            + if wp == 33 {
                                -(rows as i32)
                            } else {
                                rows as i32
                            })
                        .clamp(0, (ROWS - rows) as i32) as usize;
                        c.repaint();
                        return 0;
                    }
                    _ => return 0,
                }
                c.draw_edit();
                0
            }
            0x201 => {
                let Some(c) = console() else { return 0 };
                let mut r = Rect::default();
                GetClientRect(window, &mut r);
                let x = lp as i16 as i32;
                let y = (lp >> 16) as i16 as i32;
                if x >= r.right - SCROLL {
                    let rows = window_rows(window);
                    let (a, b) =
                        listview::thumb(ROWS as i32, rows as i32, c.top as i32, 0, r.bottom);
                    if (a..b).contains(&y) {
                        c.scroll = Some((y, c.top));
                        SetCapture(window);
                    } else {
                        let delta = if y < SCROLL {
                            -1
                        } else if y >= r.bottom - SCROLL {
                            1
                        } else if y < a {
                            -(rows as i32)
                        } else {
                            rows as i32
                        };
                        c.top = (c.top as i32 + delta).clamp(0, (ROWS - rows) as i32) as usize;
                        c.repaint();
                    }
                }
                0
            }
            0x200 => {
                if let Some(c) = console() {
                    if let Some((y, origin)) = c.scroll {
                        let mut r = Rect::default();
                        GetClientRect(window, &mut r);
                        let rows = window_rows(window);
                        let (a, b) =
                            listview::thumb(ROWS as i32, rows as i32, origin as i32, 0, r.bottom);
                        let travel = (r.bottom - 2 * SCROLL - (b - a)).max(1);
                        let max = (ROWS - rows) as i32;
                        c.top = (origin as i32 + ((lp >> 16) as i16 as i32 - y) * max / travel)
                            .clamp(0, max) as usize;
                        c.repaint();
                    }
                }
                0
            }
            0x202 | 0x215 | 0x1f => {
                if let Some(c) = console() {
                    c.scroll = None;
                }
                if msg != 0x215 && GetCapture() == window {
                    ReleaseCapture();
                }
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AllocConsole() -> i32 {
    unsafe {
        if console().is_some() || attachment::window() != 0 {
            return fail(5);
        }
        let mut registered = false;
        for i in 0..crate::CLASS_CAPACITY {
            let c = (&raw const CLASSES).cast::<Class>().add(i).read();
            if c.procedure.is_some() && equal(c.name.as_ptr(), CLASS.as_ptr()) {
                registered = true;
                break;
            }
        }
        let inst = GetModuleHandleW(ptr::null());
        if !registered
            && RegisterClassExW(&WindowClass {
                size: size_of::<WindowClass>() as u32,
                style: 8,
                procedure: Some(procedure),
                class_extra: 0,
                window_extra: 0,
                instance: inst,
                icon: 0,
                cursor: 0,
                background: GetSysColorBrush(8),
                menu_name: ptr::null(),
                class_name: CLASS.as_ptr(),
                small_icon: 0,
            }) == 0
        {
            return 0;
        }
        let mut cells = Vec::new();
        if cells.try_reserve_exact(COLS * ROWS).is_err() {
            return fail(8);
        }
        cells.resize(COLS * ROWS, blank(7));
        CONSOLE = Some(Console {
            window: 0,
            cells,
            cursor: 0,
            top: 0,
            attr: 7,
            input_mode: 7,
            records: Default::default(),
            output_mode: 3,
            edit: None,
            ready: Vec::new(),
            history: Vec::new(),
            pixels: Vec::new(),
            scroll: None,
        });
        let width =
            (COLS as i32 * CELL_W + SCROLL + 2 * abi::FRAME_BORDER).min(GetSystemMetrics(0));
        let work = crate::geometry::work_height(GetSystemMetrics(1));
        let height = (25 * CELL_H + abi::CAPTION_HEIGHT + 2 * abi::FRAME_BORDER).min(work);
        let title = wide::<15>("Command Prompt\0");
        let window = CreateWindowExW(
            0,
            CLASS.as_ptr(),
            title.as_ptr(),
            0x00cf0000,
            (GetSystemMetrics(0) - width) / 2,
            (work - height).max(0) / 2,
            width,
            height,
            0,
            0,
            inst,
            ptr::null(),
        );
        if window == 0 {
            CONSOLE = None;
            return 0;
        }
        if let Err(e) = attachment::host(window) {
            DestroyWindow(window);
            CONSOLE = None;
            return fail(e);
        }
        console().unwrap().window = window;
        icon::builtin(window, &deados_branding::program::CONSOLE);
        input::reset();
        SetStdHandle(-10i32 as u32, INPUT);
        SetStdHandle(-11i32 as u32, OUTPUT);
        SetStdHandle(-12i32 as u32, OUTPUT);
        ShowWindow(window, 5);
        SetFocus(window);
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeConsole() -> i32 {
    attachment::detach();
    unsafe {
        if let Some(c) = (&mut *(&raw mut CONSOLE)).take() {
            if c.window != 0 {
                DestroyWindow(c.window);
            }
        }
        input::reset();
        for (id, h) in [(-10, INPUT), (-11, OUTPUT), (-12, OUTPUT)] {
            if GetStdHandle(id as u32) == h {
                SetStdHandle(id as u32, 0);
            }
        }
        1
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetConsoleWindow() -> Handle {
    unsafe { console().map_or_else(attachment::window, |c| c.window) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetConsoleMode(handle: Handle, mode: *mut u32) -> i32 {
    if mode.is_null() {
        return fail(87);
    }
    if attachment::window() != 0 {
        let value = match handle {
            INPUT => attachment::mode(),
            OUTPUT => 3,
            _ => return fail(6),
        };
        unsafe { mode.write(value) };
        return 1;
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    let value = match handle {
        INPUT => c.input_mode,
        OUTPUT => c.output_mode,
        _ => return fail(6),
    };
    unsafe { mode.write(value) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleMode(handle: Handle, mode: u32) -> i32 {
    if attachment::window() != 0 {
        return match handle {
            INPUT => attachment::set_mode(mode),
            OUTPUT if mode == 3 => 1,
            OUTPUT => fail(50),
            _ => fail(6),
        };
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    match handle {
        INPUT if mode == 7 => c.input_mode = mode,
        OUTPUT if mode == 3 => c.output_mode = mode,
        INPUT | OUTPUT => return fail(50),
        _ => return fail(6),
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleTitleW(title: *const u16) -> i32 {
    let w = unsafe { GetConsoleWindow() };
    if w == 0 {
        return fail(6);
    }
    unsafe { SetWindowTextW(w, title) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetConsoleCP() -> u32 {
    // Both sides use the console's fixed OEM code page.
    unsafe { GetConsoleOutputCP() }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetConsoleOutputCP() -> u32 {
    if unsafe { GetConsoleWindow() } != 0 {
        437
    } else {
        fail(6) as u32
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WriteConsoleA(
    handle: Handle,
    data: *const u8,
    count: u32,
    written: *mut u32,
    _reserved: *mut c_void,
) -> i32 {
    unsafe { write_output(handle, data, count, written, |byte| OEM_437.decode(byte)) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn WriteConsoleW(
    handle: Handle,
    data: *const u16,
    count: u32,
    written: *mut u32,
    _reserved: *const c_void,
) -> i32 {
    unsafe { write_output(handle, data, count, written, |unit| unit) }
}

/// The installed OEM code page consumes exactly one byte per character.
/// Decode directly into the same processed output path as WriteConsoleW.
unsafe fn write_output<T: Copy>(
    handle: Handle,
    data: *const T,
    count: u32,
    written: *mut u32,
    decode: impl Fn(T) -> u16,
) -> i32 {
    if handle == OUTPUT && attachment::window() != 0 {
        return unsafe { attachment::write(data, count, written, decode) };
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    if handle != OUTPUT || c.window == 0 {
        return fail(6);
    }
    if count > 65536 {
        return fail(87);
    }
    if data.is_null() && count != 0 {
        return fail(998);
    }
    if count != 0 {
        // The caller supplies count input units. Unaligned buffers are
        // permitted, and the optional count may overlap the input.
        for i in 0..count as usize {
            c.put(decode(unsafe { data.add(i).read_unaligned() }));
        }
        c.follow();
        c.repaint();
    }
    if !written.is_null() {
        unsafe { written.write_unaligned(count) }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadConsoleOutputCharacterW(
    handle: Handle,
    data: *mut u16,
    count: u32,
    position: Coord,
    read: *mut u32,
) -> i32 {
    if read.is_null() {
        let details = [1usize, 0];
        unsafe { RaiseException(0xc0000005, 0, 2, details.as_ptr()) };
        return 0;
    }
    unsafe { read.write_unaligned(0) };
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    if handle != OUTPUT || c.window == 0 {
        return fail(6);
    }
    if count > 65536 {
        return fail(87);
    }
    if data.is_null() && count != 0 {
        return fail(998);
    }
    let start = if (0..COLS as i16).contains(&position.x) && (0..ROWS as i16).contains(&position.y)
    {
        position.y as usize * COLS + position.x as usize
    } else {
        c.cells.len()
    };
    let cells = &c.cells[start..];
    let actual = cells.len().min(count as usize);
    // The caller supplies count WCHARs. A clipped read on build 26100
    // clears the unused part of the request, even for an invalid position.
    for i in 0..count as usize {
        let ch = cells.get(i).map_or(0, |cell| cell.ch);
        unsafe { data.add(i).write_unaligned(ch) };
    }
    unsafe { read.write_unaligned(actual as u32) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadConsoleA(
    handle: Handle,
    data: *mut u8,
    count: u32,
    read: *mut u32,
    control: *const c_void,
) -> i32 {
    // The local console is single-byte CP437. Only consume characters we
    // can return, leaving the rest of the cooked line for the next call.
    let mut units = [0u16; 512];
    let limit = count.min(units.len() as u32);
    let dst = if data.is_null() { ptr::null_mut() } else { units.as_mut_ptr() };
    unsafe {
        if ReadConsoleW(handle, dst, limit, read, control) == 0 {
            return 0;
        }
        for (i, &unit) in units[..*read as usize].iter().enumerate() {
            data.add(i).write(OEM_437.encode_exact(unit).unwrap_or(b'?'));
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ReadConsoleW(
    handle: Handle,
    data: *mut u16,
    count: u32,
    read: *mut u32,
    control: *const c_void,
) -> i32 {
    if !read.is_null() {
        unsafe { read.write(0) }
    }
    if handle != INPUT {
        return fail(6);
    }
    if !control.is_null() {
        return fail(50);
    }
    if data.is_null() && count != 0 || read.is_null() {
        return fail(87);
    }
    if count == 0 {
        return 1;
    }
    if attachment::window() != 0 {
        return unsafe { attachment::read(data, count, read) };
    }
    unsafe {
        loop {
            let Some(c) = console() else { return fail(6) };
            if c.window == 0 {
                return fail(995);
            }
            if !c.ready.is_empty() {
                let n = c.ready.len().min(count as usize);
                ptr::copy_nonoverlapping(c.ready.as_ptr(), data, n);
                c.ready.drain(..n);
                read.write(n as u32);
                return 1;
            }
            if c.edit.is_none() {
                c.edit = Some(Edit {
                    line: Vec::new(),
                    caret: 0,
                    start: c.cursor,
                    drawn: 0,
                    history_at: None,
                });
            }
            if let Some(record) = c.records.pop_front() {
                let window = c.window;
                if record.kind == 1 && record.event.key.down != 0 {
                    let key = record.event.key;
                    procedure(window, WM_KEYDOWN, key.virtual_key as usize, 0);
                    if key.character != 0 {
                        procedure(window, WM_CHAR, key.character as usize, 0);
                    }
                }
                continue;
            }
            // Do not retain a state reference across application/window callbacks.
            let mut message = Message::default();
            if GetMessageW(&mut message, 0, 0, 0) <= 0 {
                return fail(995);
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetConsoleScreenBufferInfo(
    handle: Handle,
    info: *mut ConsoleScreenBufferInfo,
) -> i32 {
    if handle != OUTPUT {
        return fail(6);
    }
    if info.is_null() {
        return fail(87);
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    let visible = window_rows(c.window);
    unsafe {
        info.write(ConsoleScreenBufferInfo {
            size: Coord {
                x: COLS as i16,
                y: ROWS as i16,
            },
            cursor: Coord {
                x: (c.cursor % COLS) as i16,
                y: (c.cursor / COLS) as i16,
            },
            attributes: c.attr,
            window: SmallRect {
                left: 0,
                top: c.top as i16,
                right: COLS as i16 - 1,
                bottom: (c.top + visible - 1) as i16,
            },
            maximum_window_size: Coord {
                x: COLS as i16,
                y: ((crate::geometry::work_height(GetSystemMetrics(1)) - 20) / CELL_H)
                    .max(1)
                    .min(ROWS as i32) as i16,
            },
        })
    };
    1
}
fn index(position: u32) -> Option<usize> {
    let x = position as u16 as i16;
    let y = (position >> 16) as u16 as i16;
    (x >= 0 && y >= 0 && (x as usize) < COLS && (y as usize) < ROWS)
        .then(|| y as usize * COLS + x as usize)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleCursorPosition(handle: Handle, pos: u32) -> i32 {
    if handle != OUTPUT {
        return fail(6);
    }
    let Some(i) = index(pos) else { return fail(87) };
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    c.cursor = i;
    c.follow();
    c.repaint();
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleTextAttribute(handle: Handle, attr: u16) -> i32 {
    if handle != OUTPUT {
        return fail(6);
    }
    if attr & !0xff != 0 {
        return fail(50);
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    c.attr = attr;
    1
}
unsafe fn fill_output(
    handle: Handle,
    value: u16,
    count: u32,
    pos: u32,
    written: *mut u32,
    attribute: bool,
) -> i32 {
    if written.is_null() {
        return fail(87);
    }
    unsafe { written.write(0) };
    if handle != OUTPUT {
        return fail(6);
    }
    let Some(i) = index(pos) else { return fail(87) };
    if attribute && value & !0xff != 0 {
        return fail(50);
    }
    let Some(c) = (unsafe { console() }) else {
        return fail(6);
    };
    let n = (count as usize).min(ROWS * COLS - i);
    for cell in &mut c.cells[i..i + n] {
        if attribute {
            cell.attr = value
        } else {
            cell.ch = value
        }
    }
    c.repaint();
    unsafe { written.write(n as u32) };
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FillConsoleOutputCharacterW(
    handle: Handle,
    value: u16,
    count: u32,
    pos: u32,
    written: *mut u32,
) -> i32 {
    unsafe { fill_output(handle, value, count, pos, written, false) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FillConsoleOutputAttribute(
    handle: Handle,
    value: u16,
    count: u32,
    pos: u32,
    written: *mut u32,
) -> i32 {
    unsafe { fill_output(handle, value, count, pos, written, true) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetConsoleTitleW(buf: *mut u16, count: u32) -> u32 {
    let window = unsafe { GetConsoleWindow() };
    if window == 0 {
        return fail(6) as u32;
    }
    if buf.is_null() || count == 0 || count > i32::MAX as u32 {
        return fail(87) as u32;
    }
    unsafe {
        SetLastError(0);
        GetWindowTextW(window, buf, count as i32) as u32
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleCP(cp: u32) -> i32 {
    unsafe { SetConsoleOutputCP(cp) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleOutputCP(cp: u32) -> i32 {
    if unsafe { GetConsoleWindow() } == 0 {
        return fail(6);
    }
    if cp != 437 {
        return fail(50);
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetConsoleCursorInfo(handle: Handle, _: *mut u32) -> i32 {
    unsupported_buffer(handle)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetConsoleCursorInfo(handle: Handle, _: *const u32) -> i32 {
    unsupported_buffer(handle)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ScrollConsoleScreenBufferW(
    handle: Handle,
    _: *const i16,
    _: *const i16,
    _: u32,
    _: *const u32,
) -> i32 {
    unsupported_buffer(handle)
}
fn unsupported_buffer(handle: Handle) -> i32 {
    let mut mode = 0;
    if unsafe { GetConsoleMode(handle, &mut mode) } == 0 {
        return 0;
    }
    fail(50)
}
