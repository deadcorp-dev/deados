#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;

use alloc::{format, string::String, vec::Vec};
use core::ptr::null_mut;
use deados_notepad::{Document, Encoding, LineEnding, MAX_UNITS};
use win32::{
    comctl32::*,
    comdlg32, command, files, gui,
    runtime::{string, wide},
    *,
};

const EDIT: u16 = 100;
const NEW: usize = 201;
const OPEN: usize = 202;
const SAVE: usize = 203;
const SAVE_AS: usize = 204;
const EXIT: usize = 205;
const UNDO: usize = 211;
const CUT: usize = 212;
const COPY: usize = 213;
const PASTE: usize = 214;
const DELETE: usize = 215;
const SELECT_ALL: usize = 216;
const TIME: usize = 217;
const STATUS: usize = 220;
const WRAP: usize = 221;
const LARGER: usize = 222;
const NORMAL: usize = 223;
const ABOUT: usize = 230;
struct State {
    edit: Handle,
    status: Handle,
    show_status: bool,
    wrap: bool,
    font: Handle,
    status_cache: [String; 3],
    path: Option<Vec<u16>>,
    encoding: Encoding,
    ending: LineEnding,
    loading: bool,
}
static mut STATE: Option<State> = None;
static PROCEDURE: WindowProc = procedure;
unsafe fn state() -> &'static mut State {
    unsafe { (*(&raw mut STATE)).as_mut().unwrap() }
}
fn leaf(path: &[u16]) -> &[u16] {
    let i = path
        .iter()
        .rposition(|&u| matches!(u, 47 | 92 | 58))
        .map_or(0, |i| i + 1);
    &path[i..]
}
unsafe fn dirty() -> bool {
    unsafe { SendMessageW(state().edit, 0xb8, 0, 0) != 0 }
}
unsafe fn title(window: Handle) {
    unsafe {
        let modified = dirty();
        let name = state().path.as_ref().map_or_else(
            || alloc::string::String::from("Untitled"),
            |p| string(leaf(p)),
        );
        gui::set_text(
            window,
            &format!("{}{} - Notepad", if modified { "*" } else { "" }, name),
        );
    }
}
unsafe fn status() {
    unsafe {
        let s = state();
        if !s.show_status || s.edit.is_null() {
            return;
        }
        let (mut a, mut b) = (0u32, 0u32);
        SendMessageW(s.edit, 0xb0, (&raw mut a) as usize, (&raw mut b) as isize);
        let line = SendMessageW(s.edit, 0xc9, b as usize, 0).max(0);
        let start = SendMessageW(s.edit, 0xbb, line as usize, 0).max(0);
        let encoding = match s.encoding {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
        };
        let ending = match s.ending {
            LineEnding::CrLf => "Windows (CR + LF)",
            LineEnding::Lf => "Unix (LF)",
            LineEnding::Cr => "Macintosh (CR)",
        };
        let labels = [
            format!(
                "Line {}, column {}",
                line + 1,
                (b as isize - start + 1).max(1)
            ),
            String::from(ending),
            String::from(encoding),
        ];
        let bar = s.status;
        for (i, label) in labels.into_iter().enumerate() {
            if state().status_cache[i] != label {
                let text = wide(&label);
                if SendMessageW(bar, SB_SETTEXTW, i, text.as_ptr() as isize) != 0 {
                    state().status_cache[i] = label;
                }
            }
        }
    }
}
unsafe fn resize(window: Handle) {
    unsafe {
        let (edit, bar, show) = {
            let s = state();
            (s.edit, s.status, s.show_status)
        };
        if edit.is_null() || bar.is_null() {
            return;
        }
        let rect = gui::client(window);
        let h = if show {
            ShowWindow(bar, 5);
            SendMessageW(bar, WM_SIZE, 0, 0);
            let size = gui::client(bar);
            let w = size.right.max(1);
            let parts = [(w / 2).max(1), (w * 3 / 4).max(1), -1];
            SendMessageW(bar, SB_SETPARTS, 3, parts.as_ptr() as isize);
            size.bottom
        } else {
            ShowWindow(bar, 0);
            0
        };
        gui::resize(
            edit,
            gui::rect(0, 0, rect.right.max(5), (rect.bottom - h).max(5)),
        );
    }
}
fn create_editor(window: Handle, wrap: bool) -> Handle {
    gui::control(
        window,
        "Edit",
        "",
        EDIT,
        gui::rect(0, 0, 100, 100),
        WS_TABSTOP | WS_VSCROLL | 0x4 | 0x40 | 0x1000 | if wrap { 0 } else { WS_HSCROLL | 0x80 },
        WS_EX_CLIENTEDGE,
    )
}
unsafe fn toggle_wrap(window: Handle) {
    unsafe {
        let (old, wrap, font) = {
            let s = state();
            (s.edit, !s.wrap, s.font)
        };
        let mut text = gui::text_units(old);
        text.push(0);
        let (mut a, mut b) = (0u32, 0u32);
        SendMessageW(old, 0xb0, (&raw mut a) as usize, (&raw mut b) as isize);
        let dirty = SendMessageW(old, 0xb8, 0, 0) != 0;
        state().loading = true;
        let edit = create_editor(window, wrap);
        if edit.is_null() || SetWindowTextW(edit, text.as_ptr()) == 0 {
            if !edit.is_null() {
                DestroyWindow(edit);
            }
            state().loading = false;
            gui::alert(
                window,
                "Notepad",
                "The editor could not change the wrap setting.",
                MB_ICONERROR,
            );
            return;
        }
        SendMessageW(edit, 0xc5, MAX_UNITS, 0);
        if !font.is_null() {
            SendMessageW(edit, WM_SETFONT, font as usize, 1);
        }
        state().edit = edit;
        state().wrap = wrap;
        state().loading = false;
        DestroyWindow(old);
        resize(window);
        SendMessageW(edit, 0xb1, a as usize, b as isize);
        SendMessageW(edit, 0xb9, usize::from(dirty), 0);
        CheckMenuItem(GetMenu(window), WRAP as u32, if wrap { 8 } else { 0 });
        SetFocus(edit);
        status();
    }
}
unsafe fn font_size(window: Handle, large: bool) {
    unsafe {
        let new_font = if large {
            CreateFontIndirectW(&LogFont::new(-16, 400, "Tahoma"))
        } else {
            null_mut()
        };
        if large && new_font.is_null() {
            return;
        }
        let (edit, old) = {
            let s = state();
            let old = s.font;
            s.font = new_font;
            (s.edit, old)
        };
        SendMessageW(
            edit,
            WM_SETFONT,
            if new_font.is_null() {
                GetStockObject(17)
            } else {
                new_font
            } as usize,
            1,
        );
        if !old.is_null() {
            DeleteObject(old);
        }
        CheckMenuItem(GetMenu(window), LARGER as u32, if large { 8 } else { 0 });
        CheckMenuItem(GetMenu(window), NORMAL as u32, if large { 0 } else { 8 });
    }
}
unsafe fn install(window: Handle, doc: Document, path: Option<Vec<u16>>) -> bool {
    unsafe {
        let edit = state().edit;
        let mut text = doc.text;
        text.push(0);
        state().loading = true;
        let ok = SetWindowTextW(edit, text.as_ptr()) != 0;
        state().loading = false;
        if !ok {
            gui::alert(
                window,
                "Notepad",
                "The document could not be loaded into the editor.",
                MB_ICONERROR,
            );
            return false;
        }
        state().path = path;
        state().encoding = doc.encoding;
        state().ending = doc.ending;
        SendMessageW(edit, 0xb9, 0, 0);
        SendMessageW(edit, 0xcd, 0, 0);
        title(window);
        status();
        SetFocus(edit);
        true
    }
}
unsafe fn open_file(window: Handle, path: Vec<u16>) -> bool {
    let bytes = match files::contents(&path, MAX_UNITS * 4 + 4) {
        Ok(bytes) => bytes,
        Err(error) => {
            gui::alert(
                window,
                "Notepad",
                &format!("Could not open the file (error {}).", error),
                MB_ICONERROR,
            );
            return false;
        }
    };
    let doc = match Document::decode(&bytes) {
        Ok(doc) => doc,
        Err(_) => {
            gui::alert(
                window,
                "Notepad",
                "This file is too large, is not valid UTF-8 or BOM-marked UTF-16 text, or contains a NUL character.",
                MB_ICONERROR,
            );
            return false;
        }
    };
    unsafe { install(window, doc, Some(path)) }
}
unsafe fn save(window: Handle, force_pick: bool) -> bool {
    unsafe {
        let current = state().path.clone();
        let path = if force_pick || current.is_none() {
            let initial = current.as_deref().unwrap_or(&[]);
            let Some(path) = comdlg32::pick(
                window,
                "Save As",
                "Text documents (*.txt)\0*.txt\0All files (*.*)\0*.*\0",
                initial,
                true,
                "txt",
            ) else {
                return false;
            };
            path
        } else {
            current.unwrap()
        };
        let (edit, encoding, ending) = {
            let s = state();
            (s.edit, s.encoding, s.ending)
        };
        let units = gui::text_units(edit);
        let bytes = match Document::encode(&units, encoding, ending) {
            Ok(bytes) => bytes,
            Err(_) => {
                gui::alert(
                    window,
                    "Notepad",
                    "The text cannot be encoded without data loss.",
                    MB_ICONERROR,
                );
                return false;
            }
        };
        if let Err(error) = files::replace(&path, &bytes) {
            gui::alert(
                window,
                "Notepad",
                &format!(
                    "Could not save the file (error {}). Your document remains open.",
                    error
                ),
                MB_ICONERROR,
            );
            return false;
        }
        state().path = Some(path);
        SendMessageW(edit, 0xb9, 0, 0);
        title(window);
        status();
        true
    }
}
unsafe fn discard(window: Handle) -> bool {
    unsafe {
        if !dirty() {
            return true;
        }
        match gui::alert(
            window,
            "Notepad",
            "Save changes to this document?",
            MB_YESNOCANCEL | MB_ICONWARNING,
        ) {
            IDYES => save(window, false),
            7 => true,
            _ => false,
        }
    }
}
unsafe fn action(window: Handle, id: usize) {
    unsafe {
        match id {
            NEW => {
                if discard(window) {
                    install(
                        window,
                        Document {
                            text: Vec::new(),
                            encoding: Encoding::Utf8,
                            ending: LineEnding::CrLf,
                        },
                        None,
                    );
                }
            }
            OPEN => {
                if discard(window) {
                    let initial_path = state().path.clone();
                    let initial = initial_path.as_deref().unwrap_or(&[]);
                    if let Some(path) = comdlg32::pick(
                        window,
                        "Open",
                        "Text documents (*.txt)\0*.txt\0All files (*.*)\0*.*\0",
                        initial,
                        false,
                        "txt",
                    ) {
                        open_file(window, path);
                    }
                }
            }
            SAVE => {
                save(window, false);
            }
            SAVE_AS => {
                save(window, true);
            }
            EXIT => {
                if discard(window) {
                    DestroyWindow(window);
                }
                return;
            }
            UNDO | CUT | COPY | PASTE | DELETE => {
                let msg = match id {
                    UNDO => 0x304,
                    CUT => 0x300,
                    COPY => 0x301,
                    PASTE => 0x302,
                    _ => 0x303,
                };
                SendMessageW(state().edit, msg, 0, 0);
            }
            SELECT_ALL => {
                SendMessageW(state().edit, 0xb1, 0, -1);
            }
            TIME => {
                let mut time = SystemTime::default();
                GetLocalTime(&mut time);
                let text = win32::runtime::wide(&format!(
                    "{:02}:{:02} {:04}-{:02}-{:02}",
                    time.hour, time.minute, time.year, time.month, time.day
                ));
                SendMessageW(state().edit, 0xc2, 1, text.as_ptr() as isize);
            }
            STATUS => {
                state().show_status = !state().show_status;
                CheckMenuItem(
                    GetMenu(window),
                    STATUS as u32,
                    if state().show_status { 8 } else { 0 },
                );
                resize(window);
                status();
            }
            WRAP => toggle_wrap(window),
            NORMAL | LARGER => font_size(window, id == LARGER),
            ABOUT => {
                gui::alert(
                    window,
                    "About Notepad",
                    "DeadOS Notepad\nA native Unicode text editor.",
                    0,
                );
            }
            _ => {}
        }
        SetFocus(state().edit);
        status();
    }
}
unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_GETMINMAXINFO if lp != 0 => {
                (*(lp as *mut MinMaxInfo)).minimum_track_size = Point { x: 300, y: 180 };
                0
            }
            WM_SIZE => {
                resize(window);
                0
            }
            WM_COMMAND if wp as u16 == EDIT => {
                if wp >> 16 == 0x300 && !state().loading && !state().edit.is_null() {
                    title(window);
                    status();
                }
                if wp >> 16 == 0x501 {
                    gui::alert(
                        window,
                        "Notepad",
                        "The document has reached its size limit.",
                        MB_ICONWARNING,
                    );
                }
                0
            }
            WM_COMMAND => {
                action(window, wp as u16 as usize);
                0
            }
            WM_TIMER if wp == 1 => {
                status();
                0
            }
            WM_CLOSE => {
                if discard(window) {
                    DestroyWindow(window);
                }
                0
            }
            WM_DESTROY => {
                gui::release_caption_icon(window);
                KillTimer(window, 1);
                if !state().font.is_null() {
                    DeleteObject(state().font);
                }
                PostQuitMessage(0);
                0
            }
            7 => {
                if !state().edit.is_null() {
                    SetFocus(state().edit);
                }
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}
fn shortcut(window: Handle, m: &Message) -> bool {
    if m.message != WM_KEYDOWN {
        return false;
    }
    let id = if m.wparam == 116 {
        TIME
    } else if unsafe { GetKeyState(17) } < 0 {
        match m.wparam {
            78 => NEW,
            79 => OPEN,
            83 => {
                if unsafe { GetKeyState(16) } < 0 {
                    SAVE_AS
                } else {
                    SAVE
                }
            }
            _ => return false,
        }
    } else {
        return false;
    };
    unsafe { action(window, id) };
    true
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        STATE = Some(State {
            edit: null_mut(),
            status: null_mut(),
            path: None,
            encoding: Encoding::Utf8,
            ending: LineEnding::CrLf,
            loading: false,
            show_status: true,
            wrap: false,
            font: null_mut(),
            status_cache: core::array::from_fn(|_| String::new()),
        });
        if InitCommonControlsEx(&InitCommonControls {
            size: 8,
            classes: ICC_BAR_CLASSES,
        }) == 0
        {
            ExitProcess(1);
        }
        let window = gui::Window {
            class: "DeadOS_Notepad",
            title: "Untitled - Notepad",
            procedure: &PROCEDURE,
            width: 474,
            height: 372,
            style: WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_THICKFRAME,
            background: 15,
        }
        .create();
        gui::caption_icon(
            window,
            &[
                "................",
                "..dddddddddd....",
                "..dwwwwwwwbd....",
                "..dwwwwwwwbd....",
                "..dwwwwwwwbd....",
                "..dwwbbbwwbd....",
                "..dwwwwwwgbd....",
                "..dwwbbbggbd....",
                "..dwwwwggydd....",
                "..dwbggyydd.....",
                "..dwggyywbd.....",
                "..dggyywwbd.....",
                "..dgyywwwbd.....",
                "..dywwwwwbd.....",
                "..dddddddddd....",
                "................",
            ],
            &[
                (b'd', 0x536170),
                (b'w', 0xfff9df),
                (b'b', 0xa8b1cc),
                (b'g', 0x8c5a17),
                (b'y', 0xe4ac47),
            ],
        );
        if !gui::menu_bar(
            window,
            &[
                (
                    "&File",
                    &[
                        (NEW, "&New\tCtrl+N"),
                        (OPEN, "&Open...\tCtrl+O"),
                        (SAVE, "&Save\tCtrl+S"),
                        (SAVE_AS, "Save &As...\tCtrl+Shift+S"),
                        (0, ""),
                        (EXIT, "E&xit"),
                    ],
                ),
                (
                    "&Edit",
                    &[
                        (UNDO, "&Undo\tCtrl+Z"),
                        (0, ""),
                        (CUT, "Cu&t\tCtrl+X"),
                        (COPY, "&Copy\tCtrl+C"),
                        (PASTE, "&Paste\tCtrl+V"),
                        (DELETE, "&Delete\tDel"),
                        (0, ""),
                        (SELECT_ALL, "Select &All\tCtrl+A"),
                        (TIME, "Time/&date\tF5"),
                    ],
                ),
                (
                    "F&ormat",
                    &[
                        (WRAP, "&Word Wrap"),
                        (0, ""),
                        (NORMAL, "&Normal font"),
                        (LARGER, "&Large font"),
                    ],
                ),
                ("&View", &[(STATUS, "&Status Bar")]),
                ("&Help", &[(ABOUT, "&About Notepad")]),
            ],
        ) {
            ExitProcess(3);
        }
        CheckMenuItem(GetMenu(window), STATUS as u32, 8);
        CheckMenuItem(GetMenu(window), NORMAL as u32, 8);
        let edit = create_editor(window, false);
        let bar = gui::control(
            window,
            "msctls_statusbar32",
            "",
            101,
            gui::rect(0, 330, 474, 21),
            SBARS_SIZEGRIP,
            0,
        );
        if edit.is_null() || bar.is_null() {
            ExitProcess(4);
        }
        state().edit = edit;
        state().status = bar;
        SendMessageW(edit, 0xc5, MAX_UNITS, 0);
        resize(window);
        SetFocus(edit);
        let (path, _) = command::argument(command::command_tail(command::command_line()));
        if !path.is_empty() {
            open_file(window, path);
        }
        status();
        SetTimer(window, 1, 250, None);
        gui::run_loop(window, |m| shortcut(window, m), false)
    }
}
