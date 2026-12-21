use super::*;
use win32::dialog::{Buffer, Font, Item};

pub(super) fn allowed(b: &Browser, cmd: u16) -> bool {
    let single = b.single().is_some();
    let any = !b.marked.is_empty();
    let folder = b.layout() == Layout::Folder;
    match cmd {
        HIDDEN => folder,
        OPEN => single && !b.in_bin(),
        PROPERTIES => !b.in_panel() && (single || (any && folder)),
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
        EJECT => folder || (b.layout() == Layout::Drives && single),
        SORT_FIRST..=SORT_LAST => usize::from(cmd - SORT_FIRST) < b.layout().labels().len(),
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
                    (NEW_WINDOW as usize, "New &Window\tCtrl+N"),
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
                    (FIND as usize, "&Find in This Folder\tCtrl+F"),
                ],
            ),
            (
                "&View",
                &[
                    (ICONS as usize, "Large &Icons"),
                    (DETAILS as usize, "&Details"),
                    (FOLDERS as usize, "&Folders"),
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
                    (DOCUMENTS as usize, "My &Documents"),
                    (CONTROL_PANEL as usize, "Control &Panel"),
                    (BIN as usize, "&Recycle Bin"),
                ],
            ),
        ],
    )
}

pub(super) unsafe fn sort_menu(w: Handle, layout: Layout, order: Order, previous: Layout) {
    unsafe {
        let menu = GetSubMenu(GetMenu(w), 2);
        let old_count = previous.labels().len();
        for i in layout.labels().len()..old_count {
            RemoveMenu(menu, SORT_FIRST as u32 + i as u32, 0);
        }
        for (i, label) in layout.labels().enumerate() {
            let id = SORT_FIRST as usize + i;
            let checked = if i == order.column { 8 } else { 0 };
            if layout != previous {
                let text = wide(&format!("Sort by {label}"));
                if i < old_count {
                    ModifyMenuW(menu, id as u32, checked, id, text.as_ptr());
                } else {
                    InsertMenuW(menu, DESCENDING as u32, checked, id, text.as_ptr());
                }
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
            &[ICONS, DETAILS, FOLDERS, HIDDEN],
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
                            FOLDERS => Some(b.folders),
                            HIDDEN => Some(b.show_hidden),
                            _ => None,
                        },
                    )
                }) else {
                    return;
                };
                EnableMenuItem(menu, id as u32, if enabled { 0 } else { 1 });
                if id == EJECT {
                    EnableWindow(child(w, EJECT), i32::from(enabled));
                }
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
                if b.layout() == Layout::Folder {
                    entries.extend([
                        (0, ""),
                        (CUT, "Cu&t"),
                        (COPY, "&Copy"),
                        (0, ""),
                        (DELETE, "&Delete"),
                        (RENAME, "Rena&me"),
                    ]);
                } else if b.layout() == Layout::Drives {
                    entries.push((EJECT, "E&ject USB device"));
                }
            } else {
                entries.extend([
                    (ICONS, "Large &Icons"),
                    (DETAILS, "&Details"),
                    (REFRESH, "&Refresh"),
                ]);
                if b.layout() == Layout::Folder {
                    entries.extend([(0, ""), (PASTE, "&Paste"), (NEW, "New &Folder")]);
                }
            }
            if !b.marked.is_empty() && !b.in_panel() {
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

pub(super) fn failure(w: Handle, error: u32) {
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
            folders::invalidate();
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

fn locations(w: Handle) {
    unsafe {
        let Some(b) = (&*(&raw const STATE)).as_ref() else {
            return;
        };
        let epoch = b.epoch;
        let mut places = Vec::new();
        for path in b.back.iter().rev().flatten() {
            if path.len() > 3
                && Layout::for_path(Some(path)) == Layout::Folder
                && !places.contains(path)
            {
                places.push(path.clone());
                if places.len() == 8 {
                    break;
                }
            }
        }
        let drives = drives();
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, 0, HOME as usize, wide("My &Computer").as_ptr());
        AppendMenuW(menu, 0, DOCUMENTS as usize, wide("My &Documents").as_ptr());
        AppendMenuW(
            menu,
            0,
            CONTROL_PANEL as usize,
            wide("Control &Panel").as_ptr(),
        );
        AppendMenuW(menu, 0, BIN as usize, wide("&Recycle Bin").as_ptr());
        let mut paths = Vec::new();
        for (i, drive) in drives.into_iter().enumerate() {
            if i == 0 {
                AppendMenuW(menu, 0x800, 0, null());
            }
            paths.push(drive.path);
            AppendMenuW(
                menu,
                0,
                paths.len(),
                wide(&drive.name.replace('&', "&&")).as_ptr(),
            );
        }
        for (i, path) in places.into_iter().enumerate() {
            if i == 0 {
                AppendMenuW(menu, 0x800, 0, null());
            }
            let label = wide(&path.replace('&', "&&"));
            paths.push(path);
            AppendMenuW(menu, 0, paths.len(), label.as_ptr());
        }
        let mut pt = Point { x: 77, y: 58 };
        ClientToScreen(w, &mut pt);
        let id = TrackPopupMenu(menu, 0x100, pt.x, pt.y, 0, w, null());
        DestroyMenu(menu);
        if id <= 0
            || !(&*(&raw const STATE))
                .as_ref()
                .is_some_and(|b| b.epoch == epoch)
        {
            return;
        }
        if let Some(path) = paths.get(id as usize - 1) {
            navigate(w, Some(path.clone()));
        } else {
            command(w, id as u16);
        }
    }
}

fn address_mode(w: Handle, finding: bool) {
    unsafe {
        let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
            return;
        };
        let address = child(w, ADDRESS);
        if b.finding != finding {
            b.finding = finding;
            gui::set_text(child(w, GO), if finding { "&Next" } else { "&Go" });
        }
        gui::set_text(
            address,
            if finding {
                ""
            } else {
                b.directory.as_deref().unwrap_or("My Computer")
            },
        );
        SetFocus(address);
        SendMessageW(address, EM_SETSEL, 0, -1);
        InvalidateRect(w, null(), 0);
    }
}

fn find_next(w: Handle) {
    unsafe {
        let address = child(w, ADDRESS);
        let query = gui::text(address).to_lowercase();
        let Some(b) = (&mut *(&raw mut STATE)).as_mut() else {
            return;
        };
        let list = child(w, LIST);
        let count = if b.details {
            (SendMessageW(list, LVM_GETITEMCOUNT, 0, 0) as usize).min(b.rows.len())
        } else {
            b.rows.len()
        };
        let start = b.chosen.map_or(0, |i| (i + 1).min(count));
        if query.is_empty() {
            SetFocus(address);
            return;
        }
        let Some(index) = (start..count)
            .chain(0..start)
            .find(|&i| b.rows[i].name.to_lowercase().contains(&query))
        else {
            gui::alert(
                w,
                "Find in This Folder",
                "No visible item matches that name.",
                0,
            );
            SetFocus(address);
            SendMessageW(address, EM_SETSEL, 0, -1);
            return;
        };
        let path = b.rows[index].path.clone();
        if b.details {
            let mut item: ListItem = core::mem::zeroed();
            item.state_mask = LVIS_SELECTED;
            SendMessageW(
                list,
                LVM_SETITEMSTATE,
                usize::MAX,
                (&raw const item) as isize,
            );
        } else {
            b.marked.clear();
        }
        highlight(w, &[path]);
        focus_view(w);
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
            REFRESH => {
                if let Err(error) = refresh() {
                    failure(w, error);
                }
            }
            LOCATIONS => locations(w),
            NEW_WINDOW => {
                let path = dir.as_deref().unwrap_or("My Computer");
                if path.ends_with('\\') {
                    crate::launch(&format!("explorer.exe {path}"));
                } else {
                    crate::launch(&format!("explorer.exe \"{path}\""));
                }
            }
            FOLDERS | HIDE_PANE => {
                if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                    b.folders = id == FOLDERS && !b.folders;
                }
                folders::sync(w);
                layout(w);
                update(w);
                focus_view(w);
            }
            FIND => {
                let finding = (&*(&raw const STATE)).as_ref().is_some_and(|b| b.finding);
                address_mode(w, !finding);
                if finding {
                    focus_view(w);
                }
            }
            HOME => navigate(w, None),
            CONTROL_PANEL => navigate(w, Some(panel::LOCATION.to_string())),
            DOCUMENTS => match documents(true) {
                Ok(path) => {
                    folders::invalidate();
                    navigate(w, Some(path));
                }
                Err(error) => failure(w, error),
            },
            BIN => navigate(w, Some(recycle::LOCATION.to_string())),
            EJECT => eject(w, dir),
            GO => {
                if (&*(&raw const STATE)).as_ref().is_some_and(|b| b.finding) {
                    find_next(w);
                    return;
                }
                let mut path = gui::text(child(w, ADDRESS)).replace('/', "\\");
                if path.eq_ignore_ascii_case("My Computer") {
                    navigate(w, None);
                } else if path.eq_ignore_ascii_case("My Documents") {
                    command(w, DOCUMENTS);
                } else if path.eq_ignore_ascii_case(panel::LOCATION) {
                    command(w, CONTROL_PANEL);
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
                            Ok(mut path) => {
                                while path.len() > 3 && path.ends_with('\\') {
                                    path.pop();
                                }
                                navigate(w, Some(path));
                            }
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
                    let rows = match load(&path) {
                        Ok(rows) => rows,
                        Err(error) => {
                            update(w);
                            failure(w, error);
                            return;
                        }
                    };
                    if let Some(b) = (&mut *(&raw mut STATE)).as_mut() {
                        if id == BACK {
                            b.forward.push(dir);
                        } else {
                            b.back.push(dir);
                        }
                    }
                    publish(w, path, rows);
                    focus_view(w);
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
                    HIDDEN => {
                        b.show_hidden = !b.show_hidden;
                        b.pane = None;
                    }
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
        let tree = child(w, TREE);
        let finding = (&*(&raw const STATE)).as_ref().is_some_and(|b| b.finding);
        let ctrl = GetKeyState(17) < 0;
        let shift = GetKeyState(16) < 0;
        let alt = GetKeyState(18) < 0 || message.message == 0x104;
        let cmd = match key {
            37 if alt => BACK,
            39 if alt => FORWARD,
            38 if alt => UP,
            40 if alt && edit => LOCATIONS,
            115 if !alt => LOCATIONS,
            _ if key == 76 && ctrl || key == 68 && alt => {
                address_mode(w, false);
                return true;
            }
            70 if ctrl => {
                address_mode(w, true);
                return true;
            }
            114 if finding => GO,
            114 => FIND,
            9 | 117 => {
                let has_tree = IsWindowVisible(tree) != 0;
                let in_tree = message.window == tree;
                if edit && (shift || !has_tree) || !shift && in_tree {
                    focus_view(w);
                } else if has_tree && !in_tree && edit != shift {
                    SetFocus(tree);
                } else {
                    let address = child(w, ADDRESS);
                    SetFocus(address);
                    SendMessageW(address, EM_SETSEL, 0, -1);
                }
                return true;
            }
            13 if alt && !edit && message.window != tree => PROPERTIES,
            13 if edit => GO,
            27 if edit || finding => {
                address_mode(w, false);
                focus_view(w);
                return true;
            }
            116 => REFRESH,
            78 if ctrl && !shift => NEW_WINDOW,
            _ if edit => return false,
            8 => UP,
            78 if ctrl && shift => NEW,
            72 if ctrl && !alt => HIDDEN,
            86 if ctrl => PASTE,
            13 if message.window == tree => {
                focus_view(w);
                return true;
            }
            _ if message.window == tree => return false,
            65 if ctrl => SELECT_ALL,
            88 if ctrl => CUT,
            67 if ctrl => COPY,
            113 => RENAME,
            46 if shift && !(&*(&raw const STATE)).as_ref().is_some_and(Browser::in_bin) => {
                PERMANENT
            }
            46 => DELETE,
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
