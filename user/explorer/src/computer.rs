//! Shell-owned My Computer browser using ordinary volume and file APIs.
//! Drive assignments and filesystem admission are supplied by the OS, not a
//! built-in collection of fictional disk icons.
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::ptr::{null, null_mut};
use win32::{
    comctl32::*,
    gui,
    runtime::{string, wide},
    *,
};

const ADDRESS: u16 = 101;
const UP: u16 = 102;
const GO: u16 = 103;
const LIST: u16 = 104;
const STATUS: u16 = 105;
const REFRESH: u16 = 106;
const CLOSE: u16 = 107;

struct Row {
    name: String,
    detail: String,
    status: String,
    path: String,
    directory: bool,
}
struct Browser {
    directory: Option<String>,
    rows: Vec<Row>,
}
static mut WINDOW: Handle = null_mut();
static mut REGISTERED: bool = false;
static mut STATE: Option<Browser> = None;

fn drives() -> Vec<Row> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| {
            let letter = (b'A' + i as u8) as char;
            let path = format!("{letter}:\\");
            let mut label = [0u16; 33];
            let mut filesystem = [0u16; 32];
            let mut flags = 0;
            let mounted = unsafe {
                GetVolumeInformationW(
                    wide(&path).as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    null_mut(),
                    null_mut(),
                    &mut flags,
                    filesystem.as_mut_ptr(),
                    32,
                )
            } != 0;
            let name = if mounted && label[0] != 0 {
                string(&label)
            } else {
                "Local Disk".to_string()
            };
            Row {
                name: format!("{name} ({letter}:)"),
                detail: if mounted {
                    string(&filesystem)
                } else {
                    "Unrecognized volume".to_string()
                },
                status: if mounted {
                    if flags & 0x80000 != 0 {
                        "Read-only"
                    } else {
                        "Mounted"
                    }
                } else {
                    "No filesystem driver"
                }
                .to_string(),
                path,
                directory: true,
            }
        })
        .collect()
}
fn contents(path: &str) -> Result<Vec<Row>, u32> {
    let full = wide(path);
    let attrs = unsafe { GetFileAttributesW(full.as_ptr()) };
    if attrs == u32::MAX {
        return Err(unsafe { GetLastError() });
    }
    if attrs & 16 == 0 {
        return Err(267);
    }
    let prefix = if path.ends_with('\\') {
        path.to_string()
    } else {
        format!("{path}\\")
    };
    let expression = wide(&format!("{prefix}*"));
    let mut data: FindData = unsafe { core::mem::zeroed() };
    let search = unsafe { FindFirstFileW(expression.as_ptr(), &mut data) };
    if search as isize == -1 {
        let error = unsafe { GetLastError() };
        return if error == 2 || error == 18 {
            Ok(Vec::new())
        } else {
            Err(error)
        };
    }
    let mut rows = Vec::new();
    let result = loop {
        let name = string(&data.file_name);
        let directory = data.attributes & 16 != 0;
        if name != "."
            && name != ".."
            && !(path.eq_ignore_ascii_case("C:\\") && name.eq_ignore_ascii_case("Volumes"))
        {
            let bytes = (u64::from(data.size_high) << 32) | u64::from(data.size_low);
            rows.push(Row {
                path: format!("{prefix}{name}"),
                detail: if directory { "File folder" } else { "File" }.to_string(),
                status: if directory {
                    String::new()
                } else {
                    format!("{bytes} bytes")
                },
                name,
                directory,
            });
        }
        if unsafe { FindNextFileW(search, &mut data) } == 0 {
            let err = unsafe { GetLastError() };
            break if err == 18 { Ok(()) } else { Err(err) };
        }
    };
    unsafe {
        FindClose(search);
    }
    result?;
    rows.sort_unstable_by(|a, b| {
        b.directory.cmp(&a.directory).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    Ok(rows)
}

unsafe fn child(w: Handle, id: u16) -> Handle {
    unsafe { GetDlgItem(w, i32::from(id)) }
}
unsafe fn publish(w: Handle, dir: Option<String>, rows: Vec<Row>) {
    unsafe {
        let list = child(w, LIST);
        SendMessageW(list, 0xb, 0, 0);
        SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        for (i, row) in rows.iter().enumerate() {
            let mut item: ListItem = core::mem::zeroed();
            let mut name = wide(&row.name);
            item.mask = LVIF_TEXT | LVIF_PARAM;
            item.item = i as i32;
            item.text = name.as_mut_ptr();
            item.parameter = i as isize;
            if SendMessageW(list, LVM_INSERTITEMW, 0, (&raw const item) as isize) < 0 {
                break;
            }
            for (j, value) in [&row.detail, &row.status].into_iter().enumerate() {
                let mut text = wide(value);
                item.subitem = j as i32 + 1;
                item.text = text.as_mut_ptr();
                SendMessageW(list, LVM_SETITEMTEXTW, i, (&raw const item) as isize);
            }
        }
        SendMessageW(list, 0xb, 1, 0);
        InvalidateRect(list, null(), 0);
        gui::set_text(child(w, ADDRESS), dir.as_deref().unwrap_or("My Computer"));
        gui::set_text(child(w, STATUS), &format!("{} objects", rows.len()));
        gui::set_text(w, dir.as_deref().unwrap_or("My Computer"));
        STATE = Some(Browser {
            directory: dir,
            rows,
        });
    }
}
unsafe fn navigate(w: Handle, path: Option<String>) {
    match path {
        Some(p) => match contents(&p) {
            Ok(rows) => unsafe { publish(w, Some(p), rows) },
            Err(err) => {
                gui::alert(
                    w,
                    "My Computer",
                    &format!("Unable to open {p} (error {err})."),
                    MB_ICONWARNING,
                );
            }
        },
        None => unsafe { publish(w, None, drives()) },
    }
}
unsafe fn selected(w: Handle) {
    unsafe {
        let index = SendMessageW(child(w, LIST), LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED);
        let row = (&*(&raw const STATE))
            .as_ref()
            .and_then(|s| s.rows.get(index as usize))
            .map(|r| (r.path.clone(), r.directory));
        if let Some((path, directory)) = row {
            if directory {
                navigate(w, Some(path));
            } else if path.to_ascii_lowercase().ends_with(".txt") {
                crate::launch(&format!("notepad.exe \"{path}\""));
            } else {
                gui::alert(
                    w,
                    "My Computer",
                    "No file association is installed for this file.",
                    MB_ICONWARNING,
                );
            }
        }
    }
}
unsafe fn layout(w: Handle) {
    unsafe {
        let area = gui::client(w);
        let width = area.right.max(260);
        let height = area.bottom.max(130);
        gui::resize(child(w, ADDRESS), gui::rect(59, 7, width - 194, 22));
        gui::resize(child(w, GO), gui::rect(width - 129, 7, 58, 22));
        gui::resize(child(w, UP), gui::rect(width - 65, 7, 58, 22));
        gui::resize(child(w, LIST), gui::rect(6, 35, width - 12, height - 62));
        gui::resize(child(w, STATUS), gui::rect(8, height - 23, width - 16, 19));
    }
}
unsafe extern "system" fn procedure(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_CREATE => {
                if !gui::menu_bar(
                    w,
                    &[
                        ("&File", &[(CLOSE as usize, "&Close")]),
                        ("&View", &[(REFRESH as usize, "&Refresh")]),
                    ],
                ) {
                    return -1;
                }
                for (class, text, id, rect, style, ex) in [
                    ("Static", "Address:", 100, gui::rect(7, 11, 48, 17), 0, 0),
                    (
                        "Edit",
                        "",
                        ADDRESS,
                        gui::rect(59, 7, 300, 22),
                        WS_TABSTOP | ES_AUTOHSCROLL,
                        WS_EX_CLIENTEDGE,
                    ),
                    (
                        "Button",
                        "&Go",
                        GO,
                        gui::rect(400, 7, 58, 22),
                        WS_TABSTOP,
                        0,
                    ),
                    (
                        "Button",
                        "&Up",
                        UP,
                        gui::rect(464, 7, 58, 22),
                        WS_TABSTOP,
                        0,
                    ),
                    (
                        "SysListView32",
                        "",
                        LIST,
                        gui::rect(6, 35, 512, 300),
                        WS_TABSTOP | WS_VSCROLL | 1 | 4,
                        WS_EX_CLIENTEDGE,
                    ),
                    ("Static", "", STATUS, gui::rect(8, 340, 500, 20), 0, 0),
                ] {
                    if gui::control(w, class, text, id, rect, style, ex).is_null() {
                        return -1;
                    }
                }
                let list = child(w, LIST);
                SendMessageW(
                    list,
                    LVM_SETEXTENDEDLISTVIEWSTYLE,
                    LVS_EX_FULLROWSELECT as usize,
                    LVS_EX_FULLROWSELECT as isize,
                );
                for (i, (name, width)) in [("Name", 220), ("Type", 130), ("Status / Size", 165)]
                    .into_iter()
                    .enumerate()
                {
                    let mut col: ListColumn = core::mem::zeroed();
                    let mut text = wide(name);
                    col.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM;
                    col.width = width;
                    col.subitem = i as i32;
                    col.text = text.as_mut_ptr();
                    if SendMessageW(list, LVM_INSERTCOLUMNW, i, (&raw const col) as isize) < 0 {
                        return -1;
                    }
                }
                navigate(w, None);
                layout(w);
                0
            }
            WM_SIZE => {
                if !child(w, LIST).is_null() {
                    layout(w);
                }
                0
            }
            WM_COMMAND => {
                let dir = (&*(&raw const STATE))
                    .as_ref()
                    .and_then(|s| s.directory.clone());
                match wp as u16 {
                    CLOSE => {
                        DestroyWindow(w);
                    }
                    REFRESH => navigate(w, dir),
                    GO => {
                        let text = gui::text(child(w, ADDRESS));
                        if text.eq_ignore_ascii_case("My Computer") {
                            navigate(w, None);
                        } else if text.len() >= 3 {
                            navigate(w, Some(text));
                        }
                    }
                    UP => {
                        let parent = dir.and_then(|p| {
                            let p = p.trim_end_matches('\\');
                            if p.len() == 2 {
                                None
                            } else {
                                p.rfind('\\')
                                    .map(|i| p[..if i == 2 { 3 } else { i }].to_string())
                            }
                        });
                        navigate(w, parent);
                    }
                    _ => {}
                }
                0
            }
            0x4e if lp != 0 => {
                let header = &*(lp as *const NotifyHeader);
                if header.id == LIST as usize && header.code == (-3i32) as u32 {
                    selected(w);
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(w);
                0
            }
            WM_DESTROY => {
                WINDOW = null_mut();
                STATE = None;
                0
            }
            _ => DefWindowProcW(w, msg, wp, lp),
        }
    }
}

fn highlight(window: Handle, path: &str) {
    unsafe {
        let index = (&*(&raw const STATE)).as_ref().and_then(|state| {
            state
                .rows
                .iter()
                .position(|row| row.path.eq_ignore_ascii_case(path))
        });
        if let Some(i) = index {
            let list = child(window, LIST);
            let mut item: ListItem = core::mem::zeroed();
            item.state_mask = LVIS_SELECTED | LVIS_FOCUSED;
            item.state = item.state_mask;
            SendMessageW(list, LVM_SETITEMSTATE, i, (&raw const item) as isize);
            SendMessageW(list, LVM_ENSUREVISIBLE, i, 0);
            SetFocus(list);
        }
    }
}

pub(crate) fn select_path(path: &str) {
    let Some(split) = path.rfind('\\').filter(|i| *i >= 2) else {
        return;
    };
    let parent = &path[..split.max(3)];
    let Ok(rows) = contents(parent) else { return };
    open();
    unsafe {
        if !WINDOW.is_null() {
            publish(WINDOW, Some(parent.to_string()), rows);
            highlight(WINDOW, path);
        }
    }
}

pub(crate) fn refresh_open() {
    unsafe {
        let w = WINDOW;
        if w.is_null() {
            return;
        }
        let list = child(w, LIST);
        let index = SendMessageW(list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED);
        let Some((directory, selected)) = (&*(&raw const STATE)).as_ref().map(|state| {
            (
                state.directory.clone(),
                state.rows.get(index as usize).map(|row| row.path.clone()),
            )
        }) else {
            return;
        };
        let rows = match &directory {
            Some(path) => {
                let Ok(rows) = contents(path) else { return };
                rows
            }
            None => drives(),
        };
        publish(w, directory, rows);
        if let Some(path) = selected {
            highlight(w, &path);
        }
    }
}

pub(crate) fn open() {
    unsafe {
        if !WINDOW.is_null() {
            ShowWindow(WINDOW, 9);
            SetForegroundWindow(WINDOW);
            return;
        }
        if InitCommonControlsEx(&InitCommonControls {
            size: 8,
            classes: ICC_LISTVIEW_CLASSES,
        }) == 0
        {
            return;
        }
        let class = wide("DeadOS_MyComputer");
        let instance = GetModuleHandleW(null());
        if !REGISTERED {
            REGISTERED = RegisterClassExW(&WindowClass {
                size: size_of::<WindowClass>() as u32,
                style: 8,
                procedure: Some(procedure),
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: null_mut(),
                cursor: null_mut(),
                background: GetSysColorBrush(15),
                menu_name: null(),
                class_name: class.as_ptr(),
                small_icon: null_mut(),
            }) != 0;
        }
        if REGISTERED {
            WINDOW = CreateWindowExW(
                0,
                class.as_ptr(),
                wide("My Computer").as_ptr(),
                WS_CAPTION
                    | WS_SYSMENU
                    | WS_THICKFRAME
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX
                    | WS_CLIPCHILDREN,
                75,
                60,
                560,
                400,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
        }
        if WINDOW.is_null() {
            gui::alert(
                null_mut(),
                "My Computer",
                "Unable to open the file browser.",
                MB_ICONERROR,
            );
        } else {
            ShowWindow(WINDOW, 5);
            SetForegroundWindow(WINDOW);
        }
    }
}
