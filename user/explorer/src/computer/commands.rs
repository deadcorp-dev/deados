use super::*;
use win32::dialog::{Buffer, Font, Item};

pub(super) fn allowed(b: &Browser, cmd: u16) -> bool {
    let single = b.single().is_some();
    let any = !b.marked.is_empty();
    let folder = b.directory.is_some() && !b.in_bin();
    match cmd {
        HIDDEN => folder,
        OPEN => single && !b.in_bin(),
        PROPERTIES => single || (any && folder),
        RESTORE | DELETE if b.in_bin() => any && b.selection().all(|r| !r.read_only),
        EMPTY => b.in_bin() && !b.rows.is_empty() && b.rows.iter().all(|r| !r.read_only),
        RESTORE => false,
        SELECT_ALL => !b.rows.is_empty(),
        COPY => folder && any,
        CUT | DELETE | PERMANENT => folder && any && b.writable,
        RENAME => folder && single && b.writable,
        NEW => folder && b.writable,
        PASTE => folder && b.writable && b.transfer.is_some(),
        BACK => !b.back.is_empty(),
        FORWARD => !b.forward.is_empty(),
        UP => b.directory.is_some(),
        EJECT => !b.in_bin() && (folder || single),
        _ => true,
    }
}

pub(super) fn menus(w: Handle) -> bool {
    gui::menu_bar(
        w,
        &[
            (
                "&File",
                &[
                    (OPEN as usize, "&Open\tEnter"),
                    (NEW as usize, "New &Folder\tCtrl+Shift+N"),
                    (0, ""),
                    (DELETE as usize, "&Delete\tDel"),
                    (RENAME as usize, "Rena&me\tF2"),
                    (0, ""),
                    (RESTORE as usize, "&Restore"),
                    (EMPTY as usize, "Empty Recycle &Bin"),
                    (0, ""),
                    (EJECT as usize, "E&ject USB device"),
                    (PROPERTIES as usize, "P&roperties\tAlt+Enter"),
                    (CLOSE as usize, "&Close"),
                ],
            ),
            (
                "&Edit",
                &[
                    (CUT as usize, "Cu&t\tCtrl+X"),
                    (COPY as usize, "&Copy\tCtrl+C"),
                    (PASTE as usize, "&Paste\tCtrl+V"),
                    (0, ""),
                    (SELECT_ALL as usize, "Select &All\tCtrl+A"),
                ],
            ),
            (
                "&View",
                &[
                    (ICONS as usize, "Large &Icons"),
                    (DETAILS as usize, "&Details"),
                    (0, ""),
                    (SORT_FIRST as usize, "Sort by Drive"),
                    (SORT_FIRST as usize + 1, "Sort by File System"),
                    (SORT_FIRST as usize + 2, "Sort by Total Size"),
                    (SORT_FIRST as usize + 3, "Sort by Free Space"),
                    (SORT_LAST as usize, "Sort by Status"),
                    (DESCENDING as usize, "Descendin&g"),
                    (0, ""),
                    (HIDDEN as usize, "Show &Hidden Files\tCtrl+H"),
                    (REFRESH as usize, "&Refresh\tF5"),
                ],
            ),
            (
                "&Go",
                &[
                    (BACK as usize, "&Back\tAlt+Left"),
                    (FORWARD as usize, "&Forward\tAlt+Right"),
                    (UP as usize, "&Up One Level\tBackspace"),
                    (HOME as usize, "&My Computer"),
                    (BIN as usize, "&Recycle Bin"),
                ],
            ),
        ],
    )
}

pub(super) unsafe fn sort_menu(w: Handle, layout: Layout, order: Order, relabel: bool) {
    unsafe {
        let menu = GetSubMenu(GetMenu(w), 2);
        for (i, label) in layout.labels().iter().enumerate() {
            let id = SORT_FIRST as usize + i;
            let checked = if i == order.column { 8 } else { 0 };
            if relabel {
                ModifyMenuW(
                    menu,
                    id as u32,
                    checked,
                    id,
                    wide(&format!("Sort by {label}")).as_ptr(),
                );
            } else {
                CheckMenuItem(menu, id as u32, checked);
            }
        }
        CheckMenuItem(
            menu,
            DESCENDING as u32,
            if order.descending { 8 } else { 0 },
        );
    }
}

pub(super) unsafe fn update(w: Handle) {
    unsafe {
        let bar = GetMenu(w);
        for (i, commands) in [
            &[OPEN, NEW, DELETE, RENAME, RESTORE, EMPTY, EJECT, PROPERTIES][..],
            &[CUT, COPY, PASTE, SELECT_ALL],
            &[ICONS, DETAILS, HIDDEN],
            &[BACK, FORWARD, UP],
        ]
        .into_iter()
        .enumerate()
        {
            let menu = GetSubMenu(bar, i as i32);
            for &id in commands {
                let Some((enabled, checked)) = (&*(&raw const STATE)).as_ref().map(|b| {
                    (
                        allowed(b, id),
                        match id {
                            ICONS => Some(!b.details),
                            DETAILS => Some(b.details),
                            HIDDEN => Some(b.show_hidden),
                            _ => None,
                        },
                    )
                }) else {
                    return;
                };
                EnableMenuItem(menu, id as u32, if enabled { 0 } else { 1 });
                if let Some(checked) = checked {
                    CheckMenuItem(menu, id as u32, if checked { 8 } else { 0 });
                }
            }
        }
        InvalidateRect(w, null(), 0);
    }
}

pub(super) unsafe fn popup(w: Handle) {
    unsafe {
        let mut pt = Point { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let mut entries = Vec::new();
        if let Some(b) = (&*(&raw const STATE)).as_ref() {
            if b.in_bin() {
                if !b.marked.is_empty() {
                    entries.extend([(RESTORE, "&Restore"), (DELETE, "&Delete permanently")]);
                } else {
                    entries.extend([
                        (EMPTY, "&Empty Recycle Bin"),
                        (0, ""),
                        (ICONS, "Large &Icons"),
                        (DETAILS, "&Details"),
                        (REFRESH, "&Refresh"),
                    ]);
                }
            } else if !b.marked.is_empty() {
                entries.push((OPEN, "&Open"));
                if b.directory.is_some() {
                    entries.extend([
                        (0, ""),
                        (CUT, "Cu&t"),
                        (COPY, "&Copy"),
                        (0, ""),
                        (DELETE, "&Delete"),
                        (RENAME, "Rena&me"),
                    ]);
                } else {
                    entries.push((EJECT, "E&ject USB device"));
                }
            } else {
                entries.extend([
                    (ICONS, "Large &Icons"),
                    (DETAILS, "&Details"),
                    (REFRESH, "&Refresh"),
                ]);
                if b.directory.is_some() {
                    entries.extend([(0, ""), (PASTE, "&Paste"), (NEW, "New &Folder")]);
                }
            }
            if !b.marked.is_empty() {
                entries.extend([(0, ""), (PROPERTIES, "P&roperties")]);
            }
            for (id, label) in entries {
                let flags = if id == 0 {
                    0x800
                } else if !allowed(b, id) {
                    1
                } else if id == if b.details { DETAILS } else { ICONS } {
                    8
                } else {
                    0
                };
                AppendMenuW(menu, flags, id as usize, wide(label).as_ptr());
            }
        }
        let cmd = TrackPopupMenu(menu, 0x100 | 2, pt.x, pt.y, 0, w, null());
        DestroyMenu(menu);
        if cmd > 0 {
            command(w, cmd as u16);
        }
    }
}

unsafe extern "system" fn prompt_proc(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    const USER: i32 = 16;
    unsafe {
        match msg {
            WM_INITDIALOG => {
                SetWindowLongPtrW(w, USER, lp);
                let edit = GetDlgItem(w, 100);
                let name = &*(lp as *const String);
                SendMessageW(edit, EM_LIMITTEXT, 255, 0);
                gui::set_text(edit, name);
                SendMessageW(edit, EM_SETSEL, 0, -1);
                1
            }
            WM_COMMAND if wp as u16 == IDOK => {
                let name = gui::text(GetDlgItem(w, 100));
                if name.is_empty()
                    || name.ends_with(['.', ' '])
                    || name.encode_utf16().count() > 255
                    || name.chars().any(|c| c < ' ' || "\\/:*?\"<>|".contains(c))
                {
                    gui::alert(
                        w,
                        "Invalid name",
                        "Enter one file or folder name without a trailing space or period.",
                        MB_ICONWARNING,
                    );
                    return 1;
                }
                *(GetWindowLongPtrW(w, USER) as *mut String) = name;
                EndDialog(w, 1);
                1
            }
            WM_CLOSE | WM_COMMAND if msg == WM_CLOSE || wp as u16 == IDCANCEL => {
                EndDialog(w, 0);
                1
            }
            _ => 0,
        }
    }
}

fn prompt(w: Handle, title: &str, mut name: String) -> Option<String> {
    let template = Buffer::new();
    let mut writer = unsafe { template.writer() };
    let title = wide(title);
    let font = wide("MS Shell Dlg");
    writer.dialog(
        WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME | DS_CENTER | DS_SHELLFONT,
        4,
        [0, 0, 222, 68],
        &title[..title.len() - 1],
        &Font {
            points: 9,
            weight: 400,
            italic: 0,
            charset: 1,
            face: &font[..font.len() - 1],
        },
    );
    for (class, id, x, y, cx, cy, extra, label) in [
        (STATIC, 0, 8, 7, 206, 11, 0, "Name:"),
        (
            EDIT,
            100,
            8,
            20,
            206,
            14,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
            "",
        ),
        (
            BUTTON,
            IDOK,
            109,
            45,
            50,
            14,
            WS_TABSTOP | BS_DEFPUSHBUTTON,
            "OK",
        ),
        (BUTTON, IDCANCEL, 164, 45, 50, 14, WS_TABSTOP, "Cancel"),
    ] {
        let text = wide(label);
        writer.item(&Item {
            class,
            id,
            x,
            y,
            cx,
            cy,
            text: &text[..text.len() - 1],
            style: WS_CHILD | WS_VISIBLE | extra,
        });
    }
    static PROC: DialogProc = prompt_proc;
    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null()),
            writer.finish(),
            w,
            Some(core::ptr::read_volatile(&PROC)),
            (&raw mut name) as isize,
        )
    };
    (result == 1).then_some(name)
}

fn reason(error: u32) -> &'static str {
    match error {
        13 => "The Recycle Bin record is invalid or has changed.",
        123 => "This path cannot be stored in the Recycle Bin.",
        50 => "The drive does not support this operation.",
        267 => "The folder name is invalid.",
        80 | 183 => "A file or folder with that name already exists.",
        2 | 3 => "The file or folder could not be found.",
        5 | 19 => "Access denied. The file or drive may be read-only.",
        17 => "Move is only available within the same drive. Copy the file instead.",
        32 => "The file is in use. Close it and try again.",
        112 => "There is not enough space on this drive.",
        145 => "The folder is not empty.",
        206 => "The name or path is too long.",
        _ => "The file operation could not be completed.",
    }
}

fn failure(w: Handle, error: u32) {
    let text = reason(error);
    gui::alert(
        w,
        "My Computer",
        &format!("{text} (Error {error})"),
        MB_ICONWARNING,
    );
}

// Capture the source before opening modal UI. A device change during
// confirmation invalidates the path even when another disk takes its letter.
pub(super) unsafe fn change(w: Handle, id: u16, drop: Option<(String, bool)>) {
    use operations::{Step, joined};
    unsafe {
        let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
            return;
        };
        let Some(dir) = b.directory.clone() else {
            return;
        };
        let epoch = b.epoch;
        let bin = b.in_bin();
        if matches!(id, CUT | COPY) {
            b.transfer = Some(Transfer {
                items: b.selection().cloned().collect(),
                cut: id == CUT,
            });
            update(w);
            return;
        }
        let destination = drop
            .as_ref()
            .map_or(dir.as_str(), |(path, _)| path.as_str());
        let (items, cut) = if let Some((_, moving)) = &drop {
            if !b.writable || bin || b.running.is_some() || b.marked.is_empty() {
                return;
            }
            (b.selection().cloned().collect(), *moving)
        } else if id == PASTE {
            let Some(t) = b.transfer.as_ref() else {
                return;
            };
            (t.items.clone(), t.cut)
        } else if id == EMPTY {
            (b.rows.clone(), false)
        } else if id == NEW {
            (Vec::new(), false)
        } else {
            (b.selection().cloned().collect(), false)
        };
        let plan = match id {
            NEW => {
                let mut initial = "New Folder".to_string();
                for n in 2..=4097 {
                    if GetFileAttributesW(wide(&joined(&dir, &initial)).as_ptr()) == u32::MAX {
                        break;
                    }
                    initial = format!("New Folder ({n})");
                }
                let Some(name) = prompt(w, "New Folder", initial) else {
                    return;
                };
                Ok(alloc::vec![Step::Create(joined(&dir, &name))])
            }
            RENAME => {
                let [r] = items.as_slice() else {
                    return;
                };
                let Some(name) = prompt(w, "Rename", r.name.clone()) else {
                    return;
                };
                if name == r.name {
                    return;
                }
                Ok(alloc::vec![Step::Move(r.path.clone(), joined(&dir, &name))])
            }
            DELETE | PERMANENT | EMPTY | RESTORE => {
                let description = match items.as_slice() {
                    [] => return,
                    [r] => format!("\"{}\"", r.name),
                    _ if id == EMPTY => format!("all {} items in the Recycle Bin", items.len()),
                    _ => format!("these {} selected items", items.len()),
                };
                let (title, question, plan) = if id == RESTORE {
                    let target = match items.as_slice() {
                        [r] => format!("\"{}\"", r.detail),
                        _ => "their original locations".to_string(),
                    };
                    (
                        "Confirm Restore",
                        format!("Restore {description} to {target}?"),
                        Ok(items.iter().cloned().map(Step::Restore).collect()),
                    )
                } else if id == DELETE && !bin {
                    (
                        "Confirm Delete",
                        format!("Move {description} to the Recycle Bin?"),
                        Ok(items.iter().cloned().map(Step::Recycle).collect()),
                    )
                } else {
                    let steps = if bin {
                        Ok(items.iter().cloned().map(Step::Purge).collect())
                    } else {
                        operations::deletion(&items)
                    };
                    (
                        "Confirm Permanent Delete",
                        format!("Permanently delete {description}?"),
                        steps,
                    )
                };
                if plan.is_ok()
                    && gui::alert(w, title, &question, MB_YESNO | MB_ICONWARNING | 0x100) != IDYES
                {
                    return;
                }
                plan
            }
            PASTE => match operations::inside_source(destination, &items) {
                Ok(true) => {
                    gui::alert(
                        w,
                        "My Computer",
                        "You cannot copy or move a folder into itself or a subfolder.",
                        MB_ICONWARNING,
                    );
                    return;
                }
                Ok(false) => operations::paste(destination, &items, cut),
                Err(error) => Err(error),
            },
            _ => return,
        };
        if !(&*(&raw const STATE))
            .as_ref()
            .is_some_and(|b| b.epoch == epoch && b.directory.as_ref() == Some(&dir))
        {
            return;
        }
        let steps = match plan {
            Ok(steps) => steps,
            Err(error) => {
                failure(w, error);
                return;
            }
        };
        let job = alloc::sync::Arc::new(progress::Job::new(steps, cut));
        let (completed, failed) = if id == PASTE {
            let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
                return;
            };
            b.running = Some(job.clone());
            let result = job.transfer(w);
            let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
                return;
            };
            if !b
                .running
                .as_ref()
                .is_some_and(|active| alloc::sync::Arc::ptr_eq(active, &job))
            {
                return;
            }
            b.running = None;
            if b.epoch != epoch || b.directory.as_ref() != Some(&dir) {
                return;
            }
            result
        } else {
            job.execute()
        };
        let steps = &job.steps;
        if completed > 0 || bin {
            if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                if cut && drop.is_none() {
                    // A retry only moves the remaining items.
                    if let Some(t) = b.transfer.as_mut() {
                        t.items.drain(..completed);
                        if t.items.is_empty() {
                            b.transfer = None;
                        }
                    }
                } else if (cut || matches!(id, DELETE | PERMANENT | RENAME))
                    && b.transfer.as_ref().is_some_and(|t| {
                        t.items.iter().any(|r| {
                            items[..completed].iter().any(|src| {
                                src.path.eq_ignore_ascii_case(&r.path)
                                    || (src.directory
                                        && r.path.as_bytes().get(src.path.len()) == Some(&b'\\')
                                        && r.path
                                            .get(..src.path.len())
                                            .is_some_and(|p| p.eq_ignore_ascii_case(&src.path)))
                            })
                        })
                    })
                {
                    b.transfer = None;
                }
            }
            let paths: Vec<_> = if let Some((path, _)) = drop {
                alloc::vec![path]
            } else if bin {
                items[completed..].iter().map(|r| r.path.clone()).collect()
            } else {
                steps
                    .iter()
                    .take(completed.min(if id == PASTE { items.len() } else { 1 }))
                    .filter_map(|s| s.target().map(String::from))
                    .collect()
            };
            navigate(w, Some(dir));
            highlight(w, &paths);
        }
        if let Some(error) = failed {
            if error == 1235 && job.cancelled() {
                return;
            }
            if id == RESTORE && matches!(error, 80 | 183) {
                gui::alert(
                    w,
                    recycle::LOCATION,
                    &format!(
                        "\"{}\" already exists in \"{}\".\nThe existing item was kept. This item remains in the Recycle Bin.",
                        items[completed].name, items[completed].detail
                    ),
                    MB_ICONWARNING,
                );
            } else if completed == 0 {
                failure(w, error);
            } else {
                gui::alert(
                    w,
                    "Operation stopped",
                    &format!(
                        "{} of {} operations completed. Changes already made were kept.\n{} (Error {error})",
                        completed,
                        steps.len(),
                        reason(error)
                    ),
                    MB_ICONWARNING,
                );
            }
        }
    }
}

pub(super) unsafe fn command(w: Handle, id: u16) {
    unsafe {
        let Some(dir) = (&*(&raw const STATE))
            .as_ref()
            .filter(|b| b.running.is_none() && allowed(b, id))
            .map(|b| b.directory.clone())
        else {
            return;
        };
        match id {
            CLOSE => {
                DestroyWindow(w);
            }
            OPEN => selected(w),
            PROPERTIES => {
                let Some(b) = (&*(&raw const STATE)).as_ref() else {
                    return;
                };
                let result = properties::inspect(b).and_then(|ui| ui.show(w));
                if let Err(error) = result {
                    failure(w, error);
                }
            }
            REFRESH => refresh_open(),
            HOME => navigate(w, None),
            BIN => navigate(w, Some(recycle::LOCATION.to_string())),
            EJECT => eject(w, dir),
            GO => {
                let mut path = gui::text(child(w, ADDRESS)).replace('/', "\\");
                if path.eq_ignore_ascii_case("My Computer") {
                    navigate(w, None);
                } else if path.eq_ignore_ascii_case(recycle::LOCATION) {
                    navigate(w, Some(recycle::LOCATION.to_string()));
                } else if path.as_bytes().get(1) == Some(&b':')
                    && path.as_bytes()[0].is_ascii_alphabetic()
                {
                    if path.len() == 2 {
                        path.push('\\');
                    }
                    if path.as_bytes()[2] == b'\\' {
                        match operations::resolved(&path) {
                            Ok(path) => navigate(w, Some(path)),
                            Err(error) => failure(w, error),
                        }
                    } else {
                        failure(w, 3);
                    }
                } else {
                    failure(w, 3);
                }
            }
            BACK | FORWARD => {
                let path = (&mut *(&raw mut STATE)).as_mut().and_then(|b| {
                    if id == BACK {
                        b.back.pop()
                    } else {
                        b.forward.pop()
                    }
                });
                if let Some(path) = path {
                    if let Ok(rows) = load(&path) {
                        if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                            if id == BACK {
                                b.forward.push(dir);
                            } else {
                                b.back.push(dir);
                            }
                        }
                        publish(w, path, rows);
                    } else {
                        failure(w, 3);
                    }
                }
            }
            UP => {
                let parent = dir.as_deref().and_then(operations::parent);
                navigate(w, parent);
                if let Some(path) = dir {
                    highlight(w, &[path]);
                }
            }
            SELECT_ALL => view::select_all(w),
            ICONS | DETAILS | HIDDEN | DESCENDING | SORT_FIRST..=SORT_LAST => {
                let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
                    return;
                };
                // A view change needs no new disk reads or history entry.
                let selected: Vec<_> = b.selection().map(|r| r.path.clone()).collect();
                let layout = b.layout();
                let order = &mut b.orders[layout as usize];
                match id {
                    ICONS | DETAILS => b.details = id == DETAILS,
                    HIDDEN => b.show_hidden = !b.show_hidden,
                    DESCENDING => order.descending = !order.descending,
                    _ => {
                        let column = usize::from(id - SORT_FIRST);
                        order.descending = order.column == column && !order.descending;
                        order.column = column;
                    }
                }
                let mut rows = core::mem::take(&mut b.rows);
                rows.append(&mut b.hidden);
                publish(w, dir, rows);
                highlight(w, &selected);
                focus_view(w);
            }
            CUT | COPY | PASTE | NEW | RENAME | DELETE | PERMANENT | EMPTY | RESTORE => {
                change(w, id, None)
            }
            _ => {}
        }
    }
}

pub(crate) fn pretranslate(message: &Message) -> bool {
    unsafe {
        let w = WINDOW;
        if !w.is_null() && message.message == 0x201 {
            return drag::press(w, message);
        }
        if w.is_null()
            || !matches!(message.message, WM_KEYDOWN | 0x101 | 0x104 | 0x105)
            || !(message.window == w || GetParent(message.window) == w)
        {
            return false;
        }
        let key = message.wparam;
        if drag::key(w, key) {
            return true;
        }
        if matches!(message.message, 0x101 | 0x105) {
            return false;
        }
        let edit = message.window == child(w, ADDRESS);
        let ctrl = GetKeyState(17) < 0;
        let shift = GetKeyState(16) < 0;
        let alt = GetKeyState(18) < 0 || message.message == 0x104;
        let cmd = match key {
            37 if alt => BACK,
            39 if alt => FORWARD,
            38 if alt => UP,
            76 if ctrl => {
                SetFocus(child(w, ADDRESS));
                SendMessageW(child(w, ADDRESS), EM_SETSEL, 0, -1);
                return true;
            }
            13 if alt && !edit => PROPERTIES,
            13 if edit => GO,
            27 if edit => {
                focus_view(w);
                return true;
            }
            116 => REFRESH,
            _ if edit => return false,
            78 if ctrl && shift => NEW,
            65 if ctrl => SELECT_ALL,
            72 if ctrl && !alt => HIDDEN,
            88 if ctrl => CUT,
            67 if ctrl => COPY,
            86 if ctrl => PASTE,
            113 => RENAME,
            46 if shift && !(&*(&raw const STATE)).as_ref().is_some_and(Browser::in_bin) => {
                PERMANENT
            }
            46 => DELETE,
            8 => UP,
            13 if (&*(&raw const STATE)).as_ref().is_some_and(Browser::in_bin) => RESTORE,
            13 => OPEN,
            93 | 121 if key == 93 || shift => {
                popup(w);
                return true;
            }
            _ => return view::key(w, key),
        };
        command(w, cmd);
        true
    }
}
