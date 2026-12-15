//! Properties of an Explorer selection. Folder totals use one
//! search at a time, with bounded work between UI messages.
use super::{
    operations::joined,
    view::{edge, fill, text},
    *,
};
use core::cell::{Cell, RefCell};
use win32::{
    dialog::{Buffer, Font, Item},
    gui::rect,
};

const USER: i32 = 16;
const LOCATION: u16 = 101;
const TIMER: usize = 1;
const APPLY: u16 = 102;
const FLAGS: [(u16, u32, &str); 3] = [
    (103, 1, "&Read-only"),
    (104, 2, "&Hidden"),
    (105, 32, "&Archive"),
];

struct Editor {
    path: String,
    created: [u32; 2],
    saved: Cell<u32>,
}

impl Editor {
    fn requested(&self, w: Handle) -> u32 {
        // NORMAL is valid only in the absence of all other attributes.
        let mut flags = self.saved.get() & !0x80;
        for (id, mask, _) in FLAGS {
            if unsafe { IsDlgButtonChecked(w, id.into()) } != 0 {
                flags |= mask;
            } else {
                flags &= !mask;
            }
        }
        if flags == 0 { 0x80 } else { flags }
    }

    fn save(&self, w: Handle, epoch: u64) -> Result<(), u32> {
        let flags = self.requested(w);
        if flags == self.saved.get() {
            return Ok(());
        }
        // Never apply an old dialog to a replacement drive. Recheck
        // metadata too, so another writer's attribute changes win.
        if !unsafe {
            (&*(&raw const STATE))
                .as_ref()
                .is_some_and(|b| b.epoch == epoch)
        } {
            return Err(21);
        }
        let entry = Search::open(&self.path)?.ok_or(2u32)?;
        if entry.data.created != self.created || entry.data.attributes != self.saved.get() {
            return Err(13);
        }
        drop(entry);
        let path = wide(&self.path);
        unsafe {
            if SetFileAttributesW(path.as_ptr(), flags) == 0 {
                return Err(GetLastError());
            }
            self.saved.set(flags);
            EnableWindow(GetDlgItem(w, APPLY.into()), 0);
        }
        Ok(())
    }
}

fn bytes(data: &FindData) -> u64 {
    (u64::from(data.size_high) << 32) | u64::from(data.size_low)
}

fn exact(n: u64) -> String {
    if n < 1024 {
        return if n == 1 {
            "1 byte".to_string()
        } else {
            size(n)
        };
    }
    let digits = n.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i != 0 && (digits.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{} ({grouped} bytes)", size(n))
}

pub(super) fn timestamp([low, high]: [u32; 2], date_only: bool) -> String {
    let mut time = SystemTime::default();
    let mut local = FileTime::default();
    if (low | high) == 0
        || unsafe {
            FileTimeToLocalFileTime(&FileTime { low, high }, &mut local) == 0
                || FileTimeToSystemTime(&local, &mut time) == 0
        }
    {
        return "Unavailable".to_string();
    }
    let date = format!("{:04}-{:02}-{:02}", time.year, time.month, time.day);
    if date_only {
        date
    } else {
        format!(
            "{date}   {:02}:{:02}:{:02}",
            time.hour, time.minute, time.second
        )
    }
}

fn attributes(mut flags: u32) -> String {
    let mut names = Vec::new();
    for (mask, label) in [
        (1, "Read-only"),
        (2, "Hidden"),
        (4, "System"),
        (16, "Directory"),
        (32, "Archive"),
        (128, "Normal"),
        (256, "Temporary"),
        (1024, "Reparse point"),
        (2048, "Compressed"),
        (4096, "Offline"),
        (16384, "Encrypted"),
    ] {
        if flags & mask != 0 {
            names.push(label.to_string());
            flags &= !mask;
        }
    }
    if flags != 0 || names.is_empty() {
        names.push(format!("0x{flags:X}"));
    }
    names.join(", ")
}

#[derive(Default)]
struct Scan {
    folders: usize,
    files: usize,
    bytes: u64,
    pending: Vec<String>,
    current: Option<(String, Search)>,
    error: Option<u32>,
}

impl Scan {
    fn active(&self) -> bool {
        self.current.is_some() || !self.pending.is_empty()
    }

    fn add(&mut self, length: u64) -> Result<(), u32> {
        self.bytes = self.bytes.checked_add(length).ok_or(534u32)?;
        self.files += 1;
        Ok(())
    }

    fn step(&mut self) -> Result<(), u32> {
        for _ in 0..48 {
            let Some((parent, search)) = self.current.as_mut() else {
                let Some(path) = self.pending.pop() else {
                    break;
                };
                let attrs = unsafe { GetFileAttributesW(wide(&path).as_ptr()) };
                if attrs == u32::MAX {
                    return Err(unsafe { GetLastError() });
                }
                if attrs & (16 | 0x400) != 16 {
                    return Err(50);
                }
                if let Some(search) = Search::open(&joined(&path, "*"))? {
                    self.current = Some((path, search));
                }
                continue;
            };
            let Some(data) = search.next()? else {
                self.current = None;
                continue;
            };
            if data.attributes & 16 == 0 {
                let length = bytes(data);
                self.add(length)?;
            } else {
                let name = string(&data.file_name);
                if name != "." && name != ".." {
                    self.folders += 1;
                    self.pending.push(joined(parent, &name));
                }
            }
        }
        Ok(())
    }

    fn stop(&mut self, error: u32) {
        self.error = Some(error);
        self.current = None;
        self.pending.clear();
    }
}

struct Metadata {
    times: [String; 3],
    flags: String,
    short_name: String,
}

pub(super) struct Properties {
    epoch: u64,
    icon: u16,
    name: String,
    kind: String,
    location: String,
    original: bool,
    metadata: Option<Metadata>,
    editor: Option<Editor>,
    drive: Option<Row>,
    scan: RefCell<Scan>,
}

pub(super) fn inspect(b: &Browser) -> Result<Properties, u32> {
    let mut scan = Scan::default();
    let mut metadata = None;
    let mut editor = None;
    let mut volume = None;
    let (icon, name, kind, location) = if let Some(row) = b.single() {
        if b.directory.is_none() {
            let drive = drives()
                .into_iter()
                .find(|d| d.path == row.path)
                .ok_or(21u32)?;
            let header = (
                drive.icon,
                drive.name.clone(),
                drive.detail.clone(),
                drive.path.clone(),
            );
            volume = Some(drive);
            header
        } else {
            let entry = Search::open(&row.path)?.ok_or(2u32)?;
            let data = &entry.data;
            if (data.attributes & 16 != 0) != row.directory {
                return Err(13);
            }
            if row.directory {
                scan.pending.push(row.path.clone());
            } else {
                scan.add(bytes(data))?;
            }
            let mut fs = [0u16; 32];
            let root = wide(&row.path[..3]);
            let known = unsafe {
                GetVolumeInformationW(
                    root.as_ptr(),
                    null_mut(),
                    0,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    fs.as_mut_ptr(),
                    fs.len() as u32,
                ) != 0
            };
            let filesystem = string(&fs);
            let fat = known && matches!(filesystem.as_str(), "FAT" | "FAT32");
            if known
                && !row.directory
                && !b.in_bin()
                && b.writable
                && matches!(filesystem.as_str(), "FAT32" | "DeadOSFS")
                && data.attributes & !0xa3 == 0
            {
                editor = Some(Editor {
                    path: row.path.clone(),
                    created: data.created,
                    saved: Cell::new(data.attributes),
                });
            }
            metadata = Some(Metadata {
                times: [
                    timestamp(data.created, false),
                    timestamp(data.written, false),
                    timestamp(data.accessed, fat),
                ],
                flags: attributes(data.attributes),
                short_name: string(&data.alternate_name),
            });
            let location = if b.in_bin() {
                row.detail.clone()
            } else {
                b.directory.clone().ok_or(3u32)?
            };
            (
                row.icon,
                row.name.clone(),
                file_kind(&row.name, row.directory).1.to_string(),
                location,
            )
        }
    } else {
        for item in b.selection() {
            if item.directory {
                scan.folders += 1;
                scan.pending.push(item.path.clone());
            } else {
                scan.add(item.bytes)?;
            }
        }
        (
            art::FILE,
            format!("{} items selected", b.marked.len()),
            "Multiple items".to_string(),
            b.directory.clone().ok_or(3u32)?,
        )
    };
    Ok(Properties {
        epoch: b.epoch,
        icon,
        name,
        kind,
        location,
        original: b.in_bin(),
        metadata,
        editor,
        drive: volume,
        scan: RefCell::new(scan),
    })
}

impl Properties {
    pub(super) fn show(&self, owner: Handle) -> Result<(), u32> {
        let template = Buffer::new();
        let mut writer = unsafe { template.writer() };
        let title = if self.metadata.is_none() && self.drive.is_none() {
            wide("Selection Properties")
        } else {
            wide(&format!("{} Properties", self.name))
        };
        let font = wide("MS Shell Dlg");
        let height = if self.metadata.is_some() {
            191
        } else if self.drive.as_ref().is_some_and(|d| d.space.is_some()) {
            168
        } else {
            124
        };
        writer.dialog(
            WS_POPUP
                | WS_CAPTION
                | WS_SYSMENU
                | WS_CLIPCHILDREN
                | DS_MODALFRAME
                | DS_CENTER
                | DS_SHELLFONT,
            if self.editor.is_some() { 7 } else { 2 },
            [0, 0, 262, height],
            &title[..title.len() - 1],
            &Font {
                points: 9,
                weight: 400,
                italic: 0,
                charset: 1,
                face: &font[..font.len() - 1],
            },
        );
        writer.item(&Item {
            class: BUTTON,
            id: IDOK,
            x: 202,
            y: height - 23,
            cx: 50,
            cy: 14,
            text: &[79, 75],
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
        });
        // ES_READONLY keeps long locations selectable and horizontally scrollable.
        writer.item(&Item {
            class: EDIT,
            id: LOCATION,
            x: 75,
            y: 40,
            cx: 176,
            cy: 14,
            text: &[],
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL | 0x800,
        });
        if self.editor.is_some() {
            for (id, caption, style) in FLAGS
                .map(|(id, _, label)| (id, label, 3)) // BS_AUTOCHECKBOX
                .into_iter()
                .chain([(IDCANCEL, "Cancel", 0), (APPLY, "Apply", 0)])
            {
                let text = wide(caption);
                writer.item(&Item {
                    class: BUTTON,
                    id,
                    x: 0,
                    y: 0,
                    cx: 48,
                    cy: 14,
                    text: &text[..text.len() - 1],
                    style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | style,
                });
            }
        }
        static PROC: DialogProc = procedure;
        // The modal call owns the lifetime of the pointer stored in DWLP_USER.
        let saved = || self.editor.as_ref().map(|editor| editor.saved.get());
        let before = saved();
        let result = unsafe {
            DialogBoxIndirectParamW(
                GetModuleHandleW(null()),
                writer.finish(),
                owner,
                Some(core::ptr::read_volatile(&PROC)),
                (self as *const Self) as isize,
            )
        };
        if result == -1 {
            Err(unsafe { GetLastError() })
        } else {
            // Apply followed by Cancel still changes the parent's listing.
            if saved() != before && unsafe { WINDOW == owner } {
                refresh_open();
            }
            Ok(())
        }
    }

    fn tick(&self, w: Handle) {
        let valid = unsafe {
            (&*(&raw const STATE))
                .as_ref()
                .is_some_and(|b| b.epoch == self.epoch)
        };
        let mut scan = self.scan.borrow_mut();
        if !valid {
            scan.stop(21);
        } else if let Err(error) = scan.step() {
            scan.stop(error);
        }
        let done = !scan.active();
        drop(scan);
        unsafe {
            if done {
                KillTimer(w, TIMER);
            }
            InvalidateRect(w, null(), 0);
        }
    }

    fn paint(&self, w: Handle) {
        unsafe {
            let mut ps = PaintStruct::new();
            let dc = BeginPaint(w, &mut ps);
            if dc.is_null() {
                return;
            }
            let r = gui::client(w);
            let width = r.right;
            fill(dc, r, 15);
            let old = SelectObject(dc, crate::paint::caption_font());
            let mode = SetBkMode(dc, 1);
            art::dialog_icon(dc, self.icon, 18, 14);
            text(dc, &self.name, rect(65, 10, width - 84, 20), false, 18);
            SelectObject(dc, GetStockObject(17));
            text(dc, &self.kind, rect(65, 30, width - 84, 18), false, 18);
            let rule = |y| edge(dc, rect(15, y, width - 30, 2), true);
            let field = |y, label, value: &str| {
                text(dc, label, rect(18, y, 108, 19), false, 18);
                text(dc, value, rect(130, y, width - 148, 19), false, 18);
            };
            rule(57);
            field(
                69,
                if self.original {
                    "Original location:"
                } else {
                    "Location:"
                },
                "",
            );
            if let Some(drive) = &self.drive {
                field(99, "Status:", &drive.status);
                if let Some((total, free)) = drive.space.filter(|(total, free)| free <= total) {
                    rule(125);
                    field(136, "Used space:", &exact(total - free));
                    field(159, "Free space:", &exact(free));
                    field(182, "Capacity:", &exact(total));
                    if total > 0 {
                        let bar = rect(18, 213, width - 36, 20);
                        fill(dc, bar, 5);
                        let used = ((width - 38) as u128 * u128::from(total - free)
                            / u128::from(total)) as i32;
                        fill(dc, rect(19, 214, used, 18), 13);
                        edge(dc, bar, true);
                    }
                } else {
                    field(122, "Capacity:", "Unavailable");
                }
            } else {
                let scan = self.scan.borrow();
                let (length, count) = if let Some(error) = scan.error {
                    (format!("Unavailable (error {error})"), String::new())
                } else if scan.active() {
                    ("Calculating...".to_string(), String::new())
                } else {
                    let plural = |n| if n == 1 { "" } else { "s" };
                    (
                        exact(scan.bytes),
                        format!(
                            "{} file{}, {} folder{}",
                            scan.files,
                            plural(scan.files),
                            scan.folders,
                            plural(scan.folders)
                        ),
                    )
                };
                drop(scan);
                field(99, "Size:", &length);
                if self.icon == art::FOLDER || self.metadata.is_none() {
                    field(122, "Contains:", &count);
                } else if let Some(info) = &self.metadata {
                    if !info.short_name.is_empty() {
                        field(122, "Short name:", &info.short_name);
                    }
                }
                if let Some(info) = &self.metadata {
                    rule(150);
                    for (i, label) in ["Created:", "Modified:", "Accessed:"]
                        .into_iter()
                        .enumerate()
                    {
                        field(161 + 23 * i as i32, label, &info.times[i]);
                    }
                    rule(236);
                    field(
                        247,
                        "Attributes:",
                        if self.editor.is_some() {
                            ""
                        } else {
                            &info.flags
                        },
                    );
                }
            }
            rule(r.bottom - 49);
            SelectObject(dc, old);
            SetBkMode(dc, mode);
            EndPaint(w, &ps);
        }
    }
}

unsafe extern "system" fn procedure(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(w, USER, lp);
            let ui = &*(lp as *const Properties);
            let r = gui::client(w);
            let button = |id: u16, offset| {
                gui::resize(
                    GetDlgItem(w, id.into()),
                    rect(r.right - 96 - offset, r.bottom - 37, 80, 25),
                )
            };
            if let Some(editor) = &ui.editor {
                button(IDOK, 174);
                button(IDCANCEL, 87);
                button(APPLY, 0);
                EnableWindow(GetDlgItem(w, APPLY.into()), 0);
                for (i, (id, mask, _)) in FLAGS.into_iter().enumerate() {
                    gui::resize(
                        GetDlgItem(w, id.into()),
                        rect(130 + i as i32 * 105, 245, 100, 23),
                    );
                    CheckDlgButton(w, id.into(), u32::from(editor.saved.get() & mask != 0));
                }
            } else {
                button(IDOK, 0);
            }
            let location = GetDlgItem(w, LOCATION as i32);
            gui::resize(location, rect(130, 67, r.right - 148, 22));
            gui::set_text(location, &ui.location);
            let active = ui.scan.borrow().active();
            if active && SetTimer(w, TIMER, 30, None) == 0 {
                ui.scan.borrow_mut().stop(GetLastError());
            }
            return 1;
        }
        let p = GetWindowLongPtrW(w, USER) as *const Properties;
        if p.is_null() {
            return 0;
        }
        match msg {
            WM_TIMER if wp == TIMER => (*p).tick(w),
            WM_PAINT => (*p).paint(w),
            WM_COMMAND if matches!(wp as u16, IDOK | APPLY) => {
                let ui = &*p;
                if let Some(editor) = &ui.editor {
                    if let Err(error) = editor.save(w, ui.epoch) {
                        let reason = match error {
                            13 | 21 => "The file or drive has changed. Reopen Properties.",
                            _ => "Could not save the file attributes.",
                        };
                        gui::alert(
                            w,
                            "Properties",
                            &format!("{reason} (Error {error})"),
                            MB_ICONWARNING,
                        );
                        return 1;
                    }
                }
                if wp as u16 == IDOK {
                    EndDialog(w, 1);
                }
            }
            WM_COMMAND if FLAGS.iter().any(|&(id, _, _)| id == wp as u16) => {
                if let Some(editor) = &(*p).editor {
                    let changed = editor.requested(w) != editor.saved.get();
                    EnableWindow(GetDlgItem(w, APPLY.into()), i32::from(changed));
                }
            }
            WM_CLOSE | WM_COMMAND if msg == WM_CLOSE || wp as u16 == IDCANCEL => {
                EndDialog(w, 1);
            }
            WM_DESTROY => {
                KillTimer(w, TIMER);
                SetWindowLongPtrW(w, USER, 0);
                return 0;
            }
            _ => return 0,
        }
        1
    }
}
