//! Shell-owned My Computer browser using ordinary volume and file APIs.
//! Drive assignments and filesystem admission are supplied by the OS, not a
//! built-in collection of fictional disk icons.
use alloc::{
    collections::BTreeSet,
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
mod art;
mod commands;
mod drag;
mod operations;
mod progress;
mod properties;
mod recycle;
mod report;
pub(super) mod system;
use report::{Layout, Order};
mod view;
pub(crate) use commands::pretranslate;
const BACK: u16 = 109;
const FORWARD: u16 = 110;
const CUT: u16 = 111;
const COPY: u16 = 112;
const PASTE: u16 = 113;
const DELETE: u16 = 114;
const NEW: u16 = 115;
const RENAME: u16 = 116;
const ICONS: u16 = 117;
const DETAILS: u16 = 118;
const OPEN: u16 = 119;
const HOME: u16 = 120;
const REFRESH: u16 = 106;
const CLOSE: u16 = 107;
const EJECT: u16 = 108;
const SELECT_ALL: u16 = 121;
const BIN: u16 = 122;
const RESTORE: u16 = 123;
const EMPTY: u16 = 124;
const PERMANENT: u16 = 125;
const PROPERTIES: u16 = 126;
const HIDDEN: u16 = 127;
const DESCENDING: u16 = 128;
const SORT_FIRST: u16 = 130;
const SORT_LAST: u16 = SORT_FIRST + 4;
const SELECTION_CHANGED: u32 = 0x8001;

#[derive(Clone)]
struct Row {
    icon: u16,
    bytes: u64,
    attributes: u32,
    written: [u32; 2],
    space: Option<(u64, u64)>,
    name: String,
    detail: String,
    status: String,
    path: String,
    directory: bool,
    read_only: bool,
}
fn file_kind(name: &str, directory: bool) -> (u16, &'static str) {
    if directory {
        return (art::FOLDER, "File folder");
    }
    let extension = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    match extension.to_ascii_lowercase().as_str() {
        "exe" | "com" => (art::APP, "Application"),
        "bat" | "cmd" => (art::APP, "Batch file"),
        "txt" | "log" | "md" => (art::TEXT, "Text document"),
        "ini" | "cfg" => (art::TEXT, "Configuration file"),
        "png" | "bmp" | "jpg" | "jpeg" | "gif" | "ico" => (art::PICTURE, "Image file"),
        "wav" | "mp3" | "mid" | "ogg" => (art::MUSIC, "Audio file"),
        _ => (art::FILE, "File"),
    }
}

fn size(bytes: u64) -> String {
    for (unit, n) in [("GB", 1 << 30), ("MB", 1 << 20), ("KB", 1 << 10)] {
        if bytes >= n {
            return format!("{}.{} {unit}", bytes / n, (bytes % n) * 10 / n);
        }
    }
    format!("{bytes} bytes")
}
#[derive(Clone)]
struct Transfer {
    items: Vec<Row>,
    cut: bool,
}

#[derive(Default)]
struct Browser {
    // The keyboard cursor may be outside the selection after Ctrl+click.
    chosen: Option<usize>,
    anchor: Option<usize>,
    marked: BTreeSet<usize>,
    pending_update: bool,
    details: bool,
    show_hidden: bool,
    hidden: Vec<Row>,
    orders: [Order; 3],
    widths: [[i32; 5]; 3],
    report: Option<(Layout, Order)>,
    writable: bool,
    transfer: Option<Transfer>,
    running: Option<alloc::sync::Arc<progress::Job>>,
    epoch: u64,
    back: Vec<Option<String>>,
    forward: Vec<Option<String>>,
    pressed: u16,
    hot: u16,
    top: usize,
    drag: Option<(i32, usize)>,
    gesture: Option<drag::Gesture>,
    heading: Handle,
    directory: Option<String>,
    rows: Vec<Row>,
}
impl Browser {
    fn layout(&self) -> Layout {
        Layout::for_path(self.directory.as_deref())
    }

    fn in_bin(&self) -> bool {
        self.directory.as_deref() == Some(recycle::LOCATION)
    }

    fn single(&self) -> Option<&Row> {
        if self.marked.len() != 1 {
            return None;
        }
        self.rows.get(*self.marked.first()?)
    }

    fn selection(&self) -> impl Iterator<Item = &Row> {
        self.marked.iter().filter_map(|&i| self.rows.get(i))
    }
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
            let (mut total, mut free) = (0, 0);
            let space = if mounted
                && unsafe {
                    GetDiskFreeSpaceExW(wide(&path).as_ptr(), null_mut(), &mut total, &mut free)
                } != 0
            {
                Some((total, free))
            } else {
                None
            };
            Row {
                icon: art::DRIVE,
                bytes: 0,
                attributes: 0,
                written: [0; 2],
                space,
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
                read_only: false,
            }
        })
        .collect()
}
fn writable(path: &str) -> bool {
    let Some(root) = path.get(..3).filter(|s| s.ends_with(":\\")) else {
        return false;
    };
    let mut flags = 0;
    unsafe {
        GetVolumeInformationW(
            wide(root).as_ptr(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        ) != 0
            && flags & 0x80000 == 0
    }
}

fn contents(path: &str) -> Result<Vec<Row>, u32> {
    if recycle::private(path) {
        return Err(5);
    }
    let mut rows = enumerate(path)?;
    if path.len() == 3 {
        rows.retain(|row| !recycle::private(&row.path));
    }
    Ok(rows)
}

// A search can span several dialog timer ticks. The owner closes it even
// on a partial enumeration, device removal or early dialog dismissal.
struct Search {
    handle: Handle,
    data: FindData,
    first: bool,
}

impl Search {
    fn open(pattern: &str) -> Result<Option<Self>, u32> {
        let pattern = wide(pattern);
        let mut data = unsafe { core::mem::zeroed() };
        let handle = unsafe { FindFirstFileW(pattern.as_ptr(), &mut data) };
        if handle as isize == -1 {
            return match unsafe { GetLastError() } {
                2 | 18 => Ok(None),
                error => Err(error),
            };
        }
        Ok(Some(Self {
            handle,
            data,
            first: true,
        }))
    }

    fn next(&mut self) -> Result<Option<&FindData>, u32> {
        if self.first {
            self.first = false;
        } else if unsafe { FindNextFileW(self.handle, &mut self.data) } == 0 {
            return match unsafe { GetLastError() } {
                18 => Ok(None),
                error => Err(error),
            };
        }
        Ok(Some(&self.data))
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        unsafe {
            FindClose(self.handle);
        }
    }
}

fn enumerate(path: &str) -> Result<Vec<Row>, u32> {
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
    let Some(mut search) = Search::open(&format!("{prefix}*"))? else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    while let Some(data) = search.next()? {
        let name = string(&data.file_name);
        let directory = data.attributes & 16 != 0;
        if name != "."
            && name != ".."
            && !(path.eq_ignore_ascii_case("C:\\") && name.eq_ignore_ascii_case("Volumes"))
        {
            let bytes = (u64::from(data.size_high) << 32) | u64::from(data.size_low);
            let (icon, kind) = file_kind(&name, directory);
            rows.push(Row {
                icon,
                bytes,
                attributes: data.attributes,
                written: data.written,
                space: None,
                path: format!("{prefix}{name}"),
                detail: kind.to_string(),
                status: if directory {
                    String::new()
                } else {
                    size(bytes)
                },
                name,
                directory,
                read_only: false,
            });
        }
    }
    Ok(rows)
}

unsafe fn child(w: Handle, id: u16) -> Handle {
    unsafe { GetDlgItem(w, i32::from(id)) }
}
fn load(dir: &Option<String>) -> Result<Vec<Row>, u32> {
    match dir {
        Some(path) if path == recycle::LOCATION => recycle::list(),
        Some(path) => contents(path),
        None => Ok(drives()),
    }
}
unsafe fn focus_view(w: Handle) {
    unsafe {
        SetFocus(
            if (&*(&raw const STATE)).as_ref().is_some_and(|b| b.details) {
                child(w, LIST)
            } else {
                w
            },
        );
    }
}
unsafe fn publish(w: Handle, dir: Option<String>, mut rows: Vec<Row>) {
    unsafe {
        drag::cancel(w);
        let list = child(w, LIST);
        let Some(b) = (&*(&raw const STATE)).as_ref() else {
            return;
        };
        let details = b.details;
        let layout = Layout::for_path(dir.as_deref());
        let order = b.orders[layout as usize];
        // Filter only the visible selection model. Transfers, Properties and
        // directory removal checks must still see every descendant.
        let hidden = if layout == Layout::Folder && !b.show_hidden {
            rows.extract_if(.., |r| r.attributes & 2 != 0).collect()
        } else {
            Vec::new()
        };
        layout.sort(&mut rows, order);
        commands::sort_menu(w, layout, order, layout != b.layout());
        if (GetWindowLongW(list, -16) as u32 & WS_VISIBLE != 0) != details {
            ShowWindow(list, if details { 5 } else { 0 });
        }
        SendMessageW(list, 0xb, 0, 0);
        SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        if details {
            report::populate(list, layout, order, &rows);
        }
        SendMessageW(list, 0xb, 1, 0);
        InvalidateRect(list, null(), 0);
        gui::set_text(child(w, ADDRESS), dir.as_deref().unwrap_or("My Computer"));

        let bin = dir.as_deref() == Some(recycle::LOCATION);
        if (&*(&raw const STATE)).as_ref().is_some_and(Browser::in_bin) != bin {
            art::caption(w, bin);
        }
        gui::set_text(w, dir.as_deref().unwrap_or("My Computer"));
        let writable = dir.as_deref().is_some_and(writable);
        EnableWindow(
            child(w, EJECT),
            i32::from(dir.as_deref() != Some(recycle::LOCATION)),
        );
        if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
            b.directory = dir;
            b.rows = rows;
            b.hidden = hidden;
            b.chosen = None;
            b.marked.clear();
            b.anchor = None;
            b.top = 0;
            b.writable = writable;
        }
        commands::update(w);
    }
}
unsafe fn navigate(w: Handle, path: Option<String>) {
    match load(&path) {
        Ok(rows) => unsafe {
            if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                if path != b.directory {
                    if b.back.len() >= 64 {
                        b.back.remove(0);
                    }
                    b.back.push(b.directory.clone());
                    b.forward.clear();
                }
            }
            publish(w, path, rows);
            focus_view(w);
        },
        Err(err) => {
            gui::alert(
                w,
                "My Computer",
                &format!(
                    "Unable to open {} (error {err}).",
                    path.as_deref().unwrap_or("")
                ),
                MB_ICONWARNING,
            );
        }
    }
}
unsafe fn selected(w: Handle) {
    unsafe {
        if (&*(&raw const STATE)).as_ref().is_some_and(Browser::in_bin) {
            commands::command(w, RESTORE);
            return;
        }
        let row = (&*(&raw const STATE))
            .as_ref()
            .and_then(Browser::single)
            .map(|r| (r.path.clone(), r.directory));
        if let Some((path, directory)) = row {
            if directory {
                navigate(w, Some(path));
            } else if path.to_ascii_lowercase().ends_with(".exe") {
                crate::launch(&format!("\"{path}\""));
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
unsafe fn eject(w: Handle, directory: Option<String>) {
    unsafe {
        let path = directory.or_else(|| {
            let state = (&*(&raw const STATE)).as_ref()?;
            state.single().map(|row| row.path.clone())
        });
        let Some(root) = path.as_deref().and_then(|path| path.get(..3)) else {
            gui::alert(w, "Eject", "Select a USB drive first.", MB_ICONWARNING);
            return;
        };
        let verb = wide("eject");
        let file = wide(root);
        let mut info = shell32::ExecuteInfo {
            size: core::mem::size_of::<shell32::ExecuteInfo>() as u32,
            window: w,
            verb: verb.as_ptr(),
            file: file.as_ptr(),
            show: 1,
            ..core::mem::zeroed()
        };
        if shell32::ShellExecuteExW(&mut info) != 0 {
            navigate(w, None);
            gui::alert(
                w,
                "Safe to Remove Hardware",
                "You can now unplug this USB storage device.",
                0,
            );
        } else {
            let message = match GetLastError() {
                32 => {
                    "This USB device is in use. Close files and programs on all its drives and try again."
                }
                50 => "This drive does not support USB ejection.",
                21 => "The USB device is no longer available.",
                _ => {
                    "Could not safely eject this USB device. Check for disk errors before unplugging it."
                }
            };
            gui::alert(w, "Eject", message, MB_ICONWARNING);
        }
    }
}

unsafe fn layout(w: Handle) {
    unsafe {
        let area = gui::client(w);
        let width = area.right.max(230);
        gui::resize(child(w, ADDRESS), gui::rect(60, 53, width - 195, 22));
        gui::resize(child(w, GO), gui::rect(width - 130, 53, 57, 22));
        gui::resize(child(w, EJECT), gui::rect(width - 69, 53, 63, 22));
        gui::resize(
            child(w, LIST),
            gui::rect(3, 80, width - 6, (area.bottom - 105).max(1)),
        );
        if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
            view::reveal(w, b);
        }
        InvalidateRect(w, null(), 0);
    }
}
unsafe extern "system" fn procedure(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_CREATE => {
                if !commands::menus(w) {
                    return -1;
                }
                STATE = Some(Browser {
                    heading: CreateFontIndirectW(&LogFont::new(-18, 700, "Tahoma")),
                    ..Browser::default()
                });
                art::caption(w, false);
                for (class, text, id, style, ex) in [
                    (
                        "Edit",
                        "",
                        ADDRESS,
                        WS_TABSTOP | ES_AUTOHSCROLL,
                        WS_EX_CLIENTEDGE,
                    ),
                    ("Button", "&Go", GO, WS_TABSTOP, 0),
                    ("Button", "E&ject", EJECT, WS_TABSTOP, 0),
                    (
                        "SysListView32",
                        "",
                        LIST,
                        WS_TABSTOP | WS_VSCROLL | 1 | 8,
                        WS_EX_CLIENTEDGE,
                    ),
                ] {
                    if gui::control(w, class, text, id, gui::rect(0, 0, 40, 22), style, ex)
                        .is_null()
                    {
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
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                view::paint(w);
                0
            }
            0x200..=0x205 | 0x20a | 0x215 => {
                if !drag::pointer(w, msg, lp) {
                    view::pointer(w, msg, wp, lp);
                }
                0
            }
            // Cancel mode, deactivation and capture loss all abort a pending drop.
            0x1f | 0x1c | 6 if msg == 0x1f || wp as u16 == 0 => {
                drag::cancel(w);
                DefWindowProcW(w, msg, wp, lp)
            }
            WM_COMMAND => {
                if wp >> 16 == 0 {
                    commands::command(w, wp as u16);
                }
                0
            }
            0x4e if lp != 0 => {
                let header = &*(lp as *const NotifyHeader);
                if header.id == LIST as usize {
                    if header.code == LVN_ITEMCHANGED {
                        let change = &*(lp as *const ListNotification);
                        if (change.new_state ^ change.old_state) & (LVIS_SELECTED | LVIS_FOCUSED)
                            == 0
                        {
                            return 0;
                        }
                        if let Some(b) = (&mut *(&raw mut STATE)).as_mut().filter(|b| b.details) {
                            let index = change.item as usize;
                            if index < b.rows.len() {
                                if change.new_state & LVIS_SELECTED != 0 {
                                    b.marked.insert(index);
                                } else {
                                    b.marked.remove(&index);
                                }
                                if change.new_state & LVIS_FOCUSED != 0 {
                                    b.chosen = Some(index);
                                } else if b.chosen == Some(index) {
                                    b.chosen = None;
                                }
                                // One command can change thousands of rows. Coalesce only
                                // the menu/paint work; commands see the new set immediately.
                                if !b.pending_update {
                                    b.pending_update =
                                        PostMessageW(w, SELECTION_CHANGED, 0, 0) != 0;
                                    if !b.pending_update {
                                        commands::update(w);
                                    }
                                }
                            }
                        }
                    } else if header.code == LVN_COLUMNCLICK {
                        let column = (*(lp as *const ListNotification)).subitem;
                        if (0..5).contains(&column) {
                            commands::command(w, SORT_FIRST + column as u16);
                        }
                    } else if header.code == (-3i32) as u32 {
                        selected(w);
                    } else if header.code == (-5i32) as u32 {
                        commands::popup(w);
                    }
                }
                0
            }
            SELECTION_CHANGED => {
                if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                    b.pending_update = false;
                }
                commands::update(w);
                0
            }
            // WM_DEVICECHANGE / DBT_DEVNODES_CHANGED. Recheck the
            // directory too, since the current drive may have disappeared.
            0x219 if wp == 7 => {
                if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                    if let Some(job) = &b.running {
                        job.cancel();
                    }
                    b.epoch = b.epoch.wrapping_add(1);
                    b.transfer = None;
                    b.back.clear();
                    b.forward.clear();
                }
                let directory = (&*(&raw const STATE))
                    .as_ref()
                    .and_then(|s| s.directory.clone());
                match load(&directory) {
                    Ok(rows) => publish(w, directory, rows),
                    // A device broadcast can arrive while another program is
                    // active. Refresh in place without taking keyboard focus.
                    _ => publish(w, None, drives()),
                }
                1
            }
            WM_CLOSE => {
                DestroyWindow(w);
                0
            }
            WM_DESTROY => {
                drag::cancel(w);
                WINDOW = null_mut();
                gui::release_caption_icon(w);
                if let Some(b) = (&mut *(&raw mut STATE)).take() {
                    if let Some(job) = b.running {
                        job.cancel();
                    }
                    if !b.heading.is_null() {
                        DeleteObject(b.heading);
                    }
                }
                0
            }
            _ => DefWindowProcW(w, msg, wp, lp),
        }
    }
}

// Restore only paths which survived the new enumeration. Each publish
// starts with an empty selection in both the grid and the report control.
fn highlight(window: Handle, paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    unsafe {
        let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
            return;
        };
        // Sorting can move a previously selected path beyond the report
        // control's item limit. Never select a different row in its place.
        let count = if b.details {
            SendMessageW(child(window, LIST), LVM_GETITEMCOUNT, 0, 0) as usize
        } else {
            b.rows.len()
        };
        let names: BTreeSet<_> = paths.iter().map(|p| p.to_ascii_lowercase()).collect();
        let indices: Vec<_> = b
            .rows
            .iter()
            .take(count)
            .enumerate()
            .filter_map(|(i, r)| names.contains(&r.path.to_ascii_lowercase()).then_some(i))
            .collect();
        let Some(&first) = indices.first() else {
            return;
        };
        if !b.details {
            b.marked.extend(indices);
            b.chosen = Some(first);
            b.anchor = b.chosen;
            view::reveal(window, b);
            commands::update(window);
            return;
        }
        let list = child(window, LIST);
        let mut item: ListItem = core::mem::zeroed();
        item.state_mask = LVIS_SELECTED;
        item.state = LVIS_SELECTED;
        if indices.len() == count {
            SendMessageW(
                list,
                LVM_SETITEMSTATE,
                usize::MAX,
                (&raw const item) as isize,
            );
        } else {
            for i in indices {
                SendMessageW(list, LVM_SETITEMSTATE, i, (&raw const item) as isize);
            }
        }
        item.state_mask = LVIS_FOCUSED;
        item.state = LVIS_FOCUSED;
        SendMessageW(list, LVM_SETITEMSTATE, first, (&raw const item) as isize);
        SendMessageW(list, LVM_ENSUREVISIBLE, first, 0);
    }
}

pub(crate) fn select_path(path: &str) {
    let Some(split) = path.rfind('\\').filter(|i| *i >= 2) else {
        return;
    };
    let Ok(parent) = operations::resolved(&path[..split.max(3)]) else {
        return;
    };
    let Ok(rows) = contents(&parent) else { return };
    open();
    unsafe {
        if !WINDOW.is_null() {
            publish(WINDOW, Some(parent), rows);
            highlight(WINDOW, &[path.to_string()]);
            focus_view(WINDOW);
        }
    }
}

pub(crate) fn refresh_open() {
    unsafe {
        let w = WINDOW;
        if w.is_null() {
            return;
        }
        let Some((directory, selected)) = (&*(&raw const STATE)).as_ref().map(|state| {
            (
                state.directory.clone(),
                state
                    .selection()
                    .map(|row| row.path.clone())
                    .collect::<Vec<_>>(),
            )
        }) else {
            return;
        };
        let Ok(rows) = load(&directory) else { return };
        publish(w, directory, rows);
        highlight(w, &selected);
    }
}

pub(crate) fn open_bin() {
    ensure_window();
    unsafe {
        if !WINDOW.is_null() {
            commands::command(WINDOW, BIN);
        }
    }
}

pub(crate) fn open() {
    ensure_window();
    unsafe {
        if !WINDOW.is_null() && (&*(&raw const STATE)).as_ref().is_some_and(Browser::in_bin) {
            commands::command(WINDOW, HOME);
        }
    }
}

fn ensure_window() {
    unsafe {
        if !WINDOW.is_null() {
            ShowWindow(WINDOW, 9);
            SetForegroundWindow(WINDOW);
            return;
        }
        if InitCommonControlsEx(&InitCommonControls {
            size: 8,
            classes: ICC_LISTVIEW_CLASSES | 0x20, // ICC_PROGRESS_CLASS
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
                660,
                460,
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
