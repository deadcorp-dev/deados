//! Task Manager owns its data, refresh/sort policy and performance graphs.
//! Report views, menus, dialogs and statistics are shared Win32 services.
//! Layout and default column widths follow the ReactOS Task Manager reference.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
mod performance;
use alloc::{format, string::String, vec::Vec};
use core::ptr::{null, null_mut};
use win32::{
    comctl32::*,
    runtime::{OwnedHandle, string, wide},
    *,
};

const TIMER: usize = 1;
const APPS: i32 = 20;
const PROCESSES: i32 = 21;
const END: i32 = 22;
const STATUS: i32 = 24;
const END_TASK: i32 = 27;
const COLUMNS: [(&str, i32); 8] = [
    ("Image Name", 105),
    ("PID", 50),
    ("CPU", 35),
    ("CPU Time", 70),
    ("Mem Usage", 70),
    ("Peak Mem Usage", 90),
    ("Page Faults", 75),
    ("Threads", 65),
];
static mut REFRESHING: bool = false;
const PAGE_MARGIN: i32 = 6;
const TAB_TOP: i32 = 6;
const TAB_HEIGHT: i32 = 21;
const PAGE_BOTTOM_MARGIN: i32 = 25;

// The dialog owns the contents of the tab page. The shared tab strip paints
// its top edge; these sides/bottom continue that edge around the page.
unsafe fn paint_page_frame(dc: Handle, client: Rect) {
    let r = Rect {
        left: PAGE_MARGIN,
        top: TAB_TOP + TAB_HEIGHT,
        right: client.right - PAGE_MARGIN,
        bottom: client.bottom - PAGE_BOTTOM_MARGIN,
    };
    if r.right - r.left < 4 || r.bottom - r.top < 4 {
        return;
    }
    unsafe {
        for (area, color) in [
            (
                Rect {
                    right: r.left + 1,
                    ..r
                },
                20,
            ),
            (
                Rect {
                    left: r.left + 1,
                    right: r.left + 2,
                    bottom: r.bottom - 1,
                    ..r
                },
                22,
            ),
            (
                Rect {
                    left: r.right - 1,
                    ..r
                },
                21,
            ),
            (
                Rect {
                    left: r.right - 2,
                    right: r.right - 1,
                    bottom: r.bottom - 1,
                    ..r
                },
                16,
            ),
            (
                Rect {
                    top: r.bottom - 1,
                    ..r
                },
                21,
            ),
            (
                Rect {
                    left: r.left + 1,
                    right: r.right - 1,
                    top: r.bottom - 2,
                    bottom: r.bottom - 1,
                    ..r
                },
                16,
            ),
        ] {
            FillRect(dc, &area, GetSysColorBrush(color));
        }
    }
}
#[derive(Clone, PartialEq, Eq)]
struct ProcessRow {
    pid: u32,
    name: String,
    threads: u32,
    created: Option<u64>,
    ticks: Option<u64>,
    cpu: Option<u32>,
    mem: Option<usize>,
    peak: Option<usize>,
    faults: Option<u32>,
}
struct State {
    rows: Vec<ProcessRow>,
    page: usize,
    apps: Vec<(Handle, String)>,
    displayed: [Vec<usize>; 2],
    sorting: [(usize, bool); 2],
    columns: u32,
    speed: u16,
    minimize: bool,
    kernel_times: bool,
    per_cpu: bool,
    statistics: performance::Statistics,
}
impl State {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            page: 0,
            apps: Vec::new(),
            displayed: [Vec::new(), Vec::new()],
            sorting: [(0, true), (0, true)],
            columns: 0x1f,
            speed: 1022,
            minimize: true,
            kernel_times: false,
            per_cpu: false,
            statistics: performance::Statistics::new(),
        }
    }
}
unsafe fn child(window: Handle, id: i32) -> Handle {
    unsafe { GetDlgItem(window, id) }
}
unsafe fn text(window: Handle, id: i32, value: &str) {
    unsafe {
        SetWindowTextW(child(window, id), wide(value).as_ptr());
    }
}
unsafe fn status(window: Handle, pane: usize, value: &str) {
    unsafe {
        SendMessageW(
            child(window, STATUS),
            SB_SETTEXTW,
            pane,
            wide(value).as_ptr() as isize,
        );
    }
}
unsafe fn list(window: Handle, page: usize) -> Handle {
    unsafe { child(window, if page == 0 { APPS } else { PROCESSES }) }
}
unsafe fn selected(window: Handle, page: usize) -> Option<usize> {
    if page > 1 {
        return None;
    }
    unsafe {
        let list = list(window, page);
        let row = SendMessageW(list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED);
        if row < 0 {
            return None;
        }
        let mut item: ListItem = core::mem::zeroed();
        item.mask = LVIF_PARAM;
        item.item = row as i32;
        (SendMessageW(list, LVM_GETITEMW, 0, (&raw mut item) as isize) != 0)
            .then_some(item.parameter as usize)
    }
}
unsafe fn add_column(list: Handle, index: usize, title: &str, width: i32, right: bool) -> bool {
    unsafe {
        let mut title = wide(title);
        let mut col: ListColumn = core::mem::zeroed();
        col.mask = LVCF_FMT | LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM;
        col.format = i32::from(right);
        col.width = width;
        col.text = title.as_mut_ptr();
        col.subitem = index as i32;
        SendMessageW(list, LVM_INSERTCOLUMNW, index, (&raw const col) as isize) >= 0
    }
}
unsafe fn process_columns(window: Handle, state: &mut State) -> bool {
    unsafe {
        let list = list(window, 1);
        SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        while SendMessageW(list, LVM_DELETECOLUMN, 0, 0) != 0 {}
        state.displayed[1].clear();
        let mut index = 0;
        for (i, (name, width)) in COLUMNS.into_iter().enumerate() {
            if state.columns & (1 << i) != 0 {
                if !add_column(list, index, name, width, i != 0) {
                    return false;
                }
                index += 1;
            }
        }
        true
    }
}
fn value<T: core::fmt::Display>(item: Option<T>) -> String {
    item.map_or_else(|| String::from("N/A"), |v| format!("{v}"))
}
fn duration(ticks: Option<u64>) -> String {
    ticks.map_or_else(
        || String::from("N/A"),
        |t| {
            let s = t / 10_000_000;
            format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
        },
    )
}
fn snapshot(old: &[ProcessRow], interval: Option<u64>) -> Result<Vec<ProcessRow>, u32> {
    unsafe {
        let snapshot =
            OwnedHandle::new(CreateToolhelp32Snapshot(2, 0)).ok_or_else(|| GetLastError())?;
        let mut entry: ProcessEntry = core::mem::zeroed();
        entry.size = size_of::<ProcessEntry>() as u32;
        let mut rows = Vec::new();
        let mut more = Process32FirstW(snapshot.raw(), &mut entry);
        while more != 0 {
            let mut row = ProcessRow {
                pid: entry.pid,
                name: string(&entry.image),
                threads: entry.threads,
                created: None,
                ticks: None,
                cpu: None,
                mem: None,
                peak: None,
                faults: None,
            };
            if let Some(proc) = OwnedHandle::new(OpenProcess(0x1000, 0, entry.pid)) {
                let (mut created, mut exited, mut kernel, mut user) = (
                    FileTime::default(),
                    FileTime::default(),
                    FileTime::default(),
                    FileTime::default(),
                );
                if GetProcessTimes(
                    proc.raw(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                ) != 0
                {
                    row.created = Some(created.ticks());
                    row.ticks = kernel.ticks().checked_add(user.ticks());
                    row.cpu = interval.filter(|v| *v != 0).and_then(|elapsed| {
                        let before = old
                            .iter()
                            .find(|r| r.pid == row.pid && r.created == row.created)?
                            .ticks?;
                        let delta = row.ticks?.checked_sub(before)?;
                        Some(((u128::from(delta) * 100 / u128::from(elapsed)).min(100)) as u32)
                    });
                }
                let mut mem: ProcessMemory = core::mem::zeroed();
                if K32GetProcessMemoryInfo(proc.raw(), &mut mem, size_of::<ProcessMemory>() as u32)
                    != 0
                {
                    row.mem = Some(mem.working_set);
                    row.peak = Some(mem.peak_working_set);
                    row.faults = Some(mem.page_faults);
                }
            }
            rows.push(row);
            more = Process32NextW(snapshot.raw(), &mut entry);
        }
        if GetLastError() != 18 {
            return Err(GetLastError());
        }
        Ok(rows)
    }
}
fn process_cell(row: &ProcessRow, column: usize) -> String {
    match column {
        0 => row.name.clone(),
        1 => format!("{}", row.pid),
        2 => row
            .cpu
            .map_or_else(|| String::from("N/A"), |n| format!("{n:02}")),
        3 => duration(row.ticks),
        4 => row
            .mem
            .map_or_else(|| String::from("N/A"), |n| format!("{} K", n / 1024)),
        5 => row
            .peak
            .map_or_else(|| String::from("N/A"), |n| format!("{} K", n / 1024)),
        6 => value(row.faults),
        _ => format!("{}", row.threads),
    }
}
unsafe fn update_buttons(window: Handle, state: &State) {
    unsafe {
        let selected = selected(window, state.page);
        EnableWindow(
            child(window, END),
            i32::from(
                selected.is_some_and(|id| state.page == 0 || id != GetCurrentProcessId() as usize),
            ),
        );
        EnableWindow(
            child(window, END_TASK),
            i32::from(state.page == 0 && selected.is_some()),
        );
        if state.page == 0 {
            let menu = GetMenu(window);
            for id in [1042, 1043, 1045] {
                EnableMenuItem(menu, id, if selected.is_some() { 0 } else { 1 });
            }
        }
    }
}
unsafe fn populate(window: Handle, state: &mut State) {
    if state.page > 1 {
        return;
    }
    unsafe {
        let page = state.page;
        let (column, ascending) = state.sorting[page];
        if page == 0 {
            state.apps.sort_by(|a, b| {
                let order = if column == 0 {
                    a.1.cmp(&b.1)
                } else {
                    a.0.cmp(&b.0)
                };
                if ascending { order } else { order.reverse() }
            });
        } else {
            state.rows.sort_by(|a, b| {
                let order = match column {
                    0 => a.name.cmp(&b.name),
                    1 => a.pid.cmp(&b.pid),
                    2 => a.cpu.cmp(&b.cpu),
                    3 => a.ticks.cmp(&b.ticks),
                    4 => a.mem.cmp(&b.mem),
                    5 => a.peak.cmp(&b.peak),
                    6 => a.faults.cmp(&b.faults),
                    _ => a.threads.cmp(&b.threads),
                }
                .then(a.pid.cmp(&b.pid));
                if ascending { order } else { order.reverse() }
            });
        }
        let ids: Vec<usize> = if page == 0 {
            state.apps.iter().map(|r| r.0 as usize).collect()
        } else {
            state.rows.iter().map(|r| r.pid as usize).collect()
        };
        let list = list(window, page);
        let previous = selected(window, page);
        let rebuild = state.displayed[page] != ids;
        SendMessageW(list, 0xb, 0, 0);
        if rebuild {
            SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        }
        let mut complete = true;
        for (i, id) in ids.iter().copied().enumerate() {
            let values: Vec<String> = if page == 0 {
                // A titled window belongs to an active application. This
                // profile does not implement the hung-window diagnostic.
                alloc::vec![state.apps[i].1.clone(), String::from("Running")]
            } else {
                (0..COLUMNS.len())
                    .filter(|c| state.columns & (1 << c) != 0)
                    .map(|c| process_cell(&state.rows[i], c))
                    .collect()
            };
            if rebuild {
                let mut item: ListItem = core::mem::zeroed();
                let mut title = wide(&values[0]);
                item.mask = LVIF_TEXT | LVIF_PARAM;
                item.item = i as i32;
                item.text = title.as_mut_ptr();
                item.parameter = id as isize;
                if SendMessageW(list, LVM_INSERTITEMW, 0, (&raw const item) as isize) < 0 {
                    complete = false;
                    break;
                }
                if previous == Some(id) {
                    item.state = LVIS_SELECTED | LVIS_FOCUSED;
                    item.state_mask = item.state;
                    SendMessageW(list, LVM_SETITEMSTATE, i, (&raw const item) as isize);
                }
            }
            for (j, value) in values.iter().enumerate().skip(usize::from(rebuild)) {
                let mut item: ListItem = core::mem::zeroed();
                let mut label = wide(value);
                item.subitem = j as i32;
                item.text = label.as_mut_ptr();
                if SendMessageW(list, LVM_SETITEMTEXTW, i, (&raw const item) as isize) == 0 {
                    complete = false;
                }
            }
        }
        SendMessageW(list, 0xb, 1, 0);
        if complete {
            state.displayed[page] = ids;
        } else {
            state.displayed[page].clear();
        }
        update_buttons(window, state);
    }
}
unsafe fn refresh(window: Handle, state: &mut State) {
    unsafe {
        REFRESHING = true;
        state.statistics.sample();
        match snapshot(&state.rows, state.statistics.interval) {
            Ok(rows) => {
                state.rows = rows;
            }
            Err(_) => {
                state.rows.clear();
            }
        }
        if let Ok(apps) = win32::gui::titled_windows() {
            state.apps = apps;
        } else {
            state.apps.clear();
        }
        populate(window, state);
        let count = state.statistics.info.map(|p| p.process_count);
        status(window, 0, &format!("Processes: {}", value(count)));
        status(
            window,
            1,
            &format!(
                "CPU: {}",
                state
                    .statistics
                    .cpu
                    .map_or_else(|| String::from("N/A"), |v| format!("{v:3}%"))
            ),
        );
        let charge = state.statistics.info.map_or_else(
            || String::from("N/A"),
            |p| {
                let total = p.commit_total * p.page_size / 1048576;
                let limit = p.commit_limit * p.page_size;
                let percent = p.commit_total * 100 / p.commit_limit.max(1);
                format!("{total} MB / {} MB ({percent}%)", limit / 1048576)
            },
        );
        status(window, 2, &format!("Commit Charge: {charge}"));
        if state.page == 2 {
            InvalidateRect(window, null(), 1);
        }
        REFRESHING = false;
    }
}
unsafe fn end_process(window: Handle, state: &mut State) {
    unsafe {
        let Some(pid) = selected(window, 1).map(|v| v as u32) else {
            return;
        };
        if pid == GetCurrentProcessId() {
            return;
        }
        let Some(name) = state
            .rows
            .iter()
            .find(|r| r.pid == pid)
            .map(|r| r.name.clone())
        else {
            return;
        };
        // Retain the process before asking; a reused PID cannot change the target.
        let success = if let Some(process) = OwnedHandle::new(OpenProcess(1, 0, pid)) {
            REFRESHING = true;
            let answer = MessageBoxW(
                window,
                wide(&format!(
                    "End {name} (PID {pid})? Unsaved data may be lost."
                ))
                .as_ptr(),
                wide("Task Manager Warning").as_ptr(),
                MB_YESNO | MB_ICONWARNING,
            );
            REFRESHING = false;
            if answer != IDYES {
                return;
            }
            TerminateProcess(process.raw(), 1) != 0
        } else {
            false
        };
        if !success {
            MessageBoxW(
                window,
                wide("Unable to end the process.").as_ptr(),
                wide("Task Manager").as_ptr(),
                MB_ICONERROR,
            );
        }
        refresh(window, state);
    }
}
unsafe fn switch_to(window: Handle, state: &State) {
    unsafe {
        if let Some(hwnd) = selected(window, 0).map(|v| v as Handle) {
            if hwnd == window {
                return;
            }
            if SetForegroundWindow(hwnd) != 0 && state.minimize {
                ShowWindow(window, 6);
            }
        }
    }
}
unsafe fn checks(window: Handle, state: &State) {
    unsafe {
        let menu = GetMenu(window);
        for id in 1021..=1024 {
            CheckMenuItem(menu, id, if state.speed == id as u16 { 8 } else { 0 });
        }
        CheckMenuItem(menu, 1011, if state.minimize { 8 } else { 0 });
        if state.page == 2 {
            CheckMenuItem(menu, 1027, if state.kernel_times { 8 } else { 0 });
            CheckMenuItem(menu, 1026, if state.per_cpu { 0 } else { 8 });
            CheckMenuItem(menu, 1028, if state.per_cpu { 8 } else { 0 });
        }
    }
}
unsafe extern "system" fn column_dialog(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(window, 16, lp);
            let bits = *(lp as *mut u32);
            for i in 1..COLUMNS.len() {
                SendMessageW(
                    child(window, 30 + i as i32),
                    0xf1,
                    usize::from(bits & (1 << i) != 0),
                    0,
                );
            }
            return 1;
        }
        if msg == WM_COMMAND {
            match wp as u16 {
                1 => {
                    let p = GetWindowLongPtrW(window, 16) as *mut u32;
                    if !p.is_null() {
                        let mut bits = 1;
                        for i in 1..COLUMNS.len() {
                            if SendMessageW(child(window, 30 + i as i32), 0xf0, 0, 0) != 0 {
                                bits |= 1 << i;
                            }
                        }
                        *p = bits;
                    }
                    EndDialog(window, 1);
                    return 1;
                }
                2 => {
                    EndDialog(window, 0);
                    return 1;
                }
                _ => {}
            }
        }
        0
    }
}
struct AffinitySelection {
    available: usize,
    chosen: usize,
}

unsafe extern "system" fn affinity_dialog(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(window, 16, lp);
            let selection = &*(lp as *const AffinitySelection);
            for i in 0..16 {
                let control = child(window, 50 + i);
                let bit = 1usize << i;
                ShowWindow(control, if selection.available & bit != 0 { 5 } else { 0 });
                SendMessageW(control, 0xf1, usize::from(selection.chosen & bit != 0), 0);
            }
            return 1;
        }
        if msg == WM_COMMAND {
            match wp as u16 {
                1 => {
                    let selection = &mut *(GetWindowLongPtrW(window, 16) as *mut AffinitySelection);
                    let mut mask = 0;
                    for i in 0..16 {
                        if SendMessageW(child(window, 50 + i), 0xf0, 0, 0) != 0 {
                            mask |= 1usize << i;
                        }
                    }
                    mask &= selection.available;
                    if mask == 0 {
                        MessageBoxW(
                            window,
                            wide("Select at least one processor.").as_ptr(),
                            wide("Processor Affinity").as_ptr(),
                            MB_ICONERROR,
                        );
                    } else {
                        selection.chosen = mask;
                        EndDialog(window, 1);
                    }
                    return 1;
                }
                2 => {
                    EndDialog(window, 0);
                    return 1;
                }
                _ => {}
            }
        }
        0
    }
}

unsafe fn set_affinity(window: Handle, state: &mut State) {
    unsafe {
        let Some(pid) = selected(window, 1).map(|id| id as u32) else {
            return;
        };
        let mut selection = AffinitySelection {
            available: 0,
            chosen: 0,
        };
        // Hold an authorized process reference for the whole dialog lifetime.
        let success = if let Some(process) = OwnedHandle::new(OpenProcess(0x1200, 0, pid)) {
            if GetProcessAffinityMask(
                process.raw(),
                &mut selection.chosen,
                &mut selection.available,
            ) != 0
            {
                REFRESHING = true;
                let result = DialogBoxParamW(
                    GetModuleHandleW(null()),
                    102usize as *const u16,
                    window,
                    Some(affinity_dialog),
                    (&raw mut selection) as isize,
                );
                REFRESHING = false;
                result == 0
                    || (result == 1 && SetProcessAffinityMask(process.raw(), selection.chosen) != 0)
            } else {
                false
            }
        } else {
            false
        };
        if !success {
            MessageBoxW(
                window,
                wide("Unable to change processor affinity.").as_ptr(),
                wide("Task Manager").as_ptr(),
                MB_ICONERROR,
            );
        }
        refresh(window, state);
    }
}

unsafe fn command(window: Handle, state: &mut State, id: u16) -> bool {
    unsafe {
        match id {
            2 | 1002 => {
                EndDialog(window, 0);
            }
            22 => {
                if state.page == 0 {
                    switch_to(window, state);
                } else if state.page == 1 {
                    end_process(window, state);
                }
            }
            27 => {
                if let Some(hwnd) = selected(window, 0) {
                    if PostMessageW(hwnd as Handle, WM_CLOSE, 0, 0) == 0 {
                        REFRESHING = true;
                        MessageBoxW(
                            window,
                            wide("Unable to close the selected task.").as_ptr(),
                            wide("Task Manager").as_ptr(),
                            MB_ICONERROR,
                        );
                        REFRESHING = false;
                    }
                }
            }
            23 | 1001 => {
                REFRESHING = true;
                win32::shell32::RunFileDlg(
                    window,
                    null_mut(),
                    null(),
                    wide("Create New Task").as_ptr(),
                    null(),
                    0,
                );
                REFRESHING = false;
            }
            1011 => {
                state.minimize = !state.minimize;
                checks(window, state);
            }
            1020 => refresh(window, state),
            1021..=1024 => {
                KillTimer(window, TIMER);
                state.speed = id;
                let interval = match id {
                    1021 => 500,
                    1022 => 1000,
                    1023 => 4000,
                    _ => 0,
                };
                if interval != 0 && SetTimer(window, TIMER, interval, None) == 0 {
                    state.speed = 1024;
                }
                checks(window, state);
            }
            1070 if state.page == 1 => set_affinity(window, state),
            1025 => {
                let mut bits = state.columns;
                REFRESHING = true;
                let answer = DialogBoxParamW(
                    GetModuleHandleW(null()),
                    101usize as *const u16,
                    window,
                    Some(column_dialog),
                    (&raw mut bits) as isize,
                );
                REFRESHING = false;
                if answer == 1 {
                    let previous = selected(window, 1);
                    state.columns = bits;
                    if bits & (1 << state.sorting[1].0) == 0 {
                        state.sorting[1] = (0, true);
                    }
                    REFRESHING = true;
                    process_columns(window, state);
                    populate(window, state);
                    if let Some(id) = previous {
                        if let Some(index) = state.displayed[1].iter().position(|v| *v == id) {
                            let mut item: ListItem = core::mem::zeroed();
                            item.state = LVIS_SELECTED | LVIS_FOCUSED;
                            item.state_mask = item.state;
                            SendMessageW(
                                list(window, 1),
                                LVM_SETITEMSTATE,
                                index,
                                (&raw const item) as isize,
                            );
                        }
                    }
                    update_buttons(window, state);
                    REFRESHING = false;
                }
            }
            1026 | 1028 => {
                state.per_cpu = id == 1028;
                checks(window, state);
                InvalidateRect(window, null(), 1);
            }
            1027 => {
                state.kernel_times = !state.kernel_times;
                checks(window, state);
                InvalidateRect(window, null(), 1);
            }
            1032 => {}
            1042 | 1043 | 1045 => {
                if let Some(hwnd) = selected(window, 0).map(|v| v as Handle) {
                    if id == 1042 {
                        ShowWindow(hwnd, 6);
                    } else if id == 1043 {
                        ShowWindow(hwnd, 3);
                    } else {
                        SetForegroundWindow(hwnd);
                    }
                }
            }
            1052 | 1053 => {
                REFRESHING = true;
                if MessageBoxW(
                    window,
                    wide(if id == 1052 {
                        "Shut down DeadOS?"
                    } else {
                        "Restart DeadOS?"
                    })
                    .as_ptr(),
                    wide("Task Manager").as_ptr(),
                    MB_YESNO | MB_ICONWARNING,
                ) == IDYES
                {
                    let mut previous = 0;
                    let status = RtlAdjustPrivilege(SE_SHUTDOWN_PRIVILEGE, 1, 0, &mut previous);
                    let status = if status >= 0 {
                        let result = NtShutdownSystem(if id == 1052 {
                            SHUTDOWN_POWER_OFF
                        } else {
                            SHUTDOWN_REBOOT
                        });
                        RtlAdjustPrivilege(SE_SHUTDOWN_PRIVILEGE, previous, 0, &mut previous);
                        result
                    } else {
                        status
                    };
                    if status < 0 {
                        MessageBoxW(
                            window,
                            wide("Unable to perform the requested shutdown.").as_ptr(),
                            wide("Task Manager").as_ptr(),
                            MB_ICONERROR,
                        );
                    }
                }
                REFRESHING = false;
            }
            1061 => {
                REFRESHING = true;
                win32::shell32::ShellAboutW(
                    window,
                    wide("Task Manager").as_ptr(),
                    null(),
                    null_mut(),
                );
                REFRESHING = false;
            }
            _ => return false,
        }
        true
    }
}
unsafe fn layout(window: Handle, page: usize) {
    unsafe {
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        let (w, h) = (client.right, client.bottom);
        // Hidden report pages do not need a full-sized backing surface.
        // Reclaim their area before growing the visible page on resize;
        // retained list records remain intact when a different tab opens.
        for (index, id) in [(0, APPS), (1, PROCESSES)] {
            if page != index {
                MoveWindow(child(window, id), 10, 33, 80, 32, 0);
            }
        }
        if page < 2 && w > 20 && h > 96 {
            MoveWindow(list(window, page), 10, 33, w - 20, h - 96, 1);
        }
        for (id, x, y, cx, cy) in [
            (10, PAGE_MARGIN, TAB_TOP, w - 2 * PAGE_MARGIN, TAB_HEIGHT),
            (END_TASK, w - 280, h - 58, 90, 23),
            (
                END,
                if page == 1 { w - 100 } else { w - 186 },
                h - 58,
                90,
                23,
            ),
            (23, w - 92, h - 58, 82, 23),
        ] {
            if cx > 0 && cy > 0 {
                MoveWindow(child(window, id), x, y, cx, cy, 1);
            }
        }
        SendMessageW(child(window, STATUS), WM_SIZE, 0, 0);
        InvalidateRect(window, null(), 1);
    }
}
unsafe extern "system" fn dialog(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(window, 16, lp);
            gui::program_icon(window, &program::TASKS);
            let parts = [85i32, 157, -1];
            if SendMessageW(
                child(window, STATUS),
                SB_SETPARTS,
                parts.len(),
                parts.as_ptr() as isize,
            ) == 0
            {
                EndDialog(window, -1);
                return 1;
            }
            let tabs = child(window, 10);
            for (i, title) in ["Applications", "Processes", "Performance"]
                .into_iter()
                .enumerate()
            {
                let mut label = wide(title);
                let item = TabItem {
                    mask: TCIF_TEXT,
                    state: 0,
                    state_mask: 0,
                    text: label.as_mut_ptr(),
                    text_max: 0,
                    image: -1,
                    parameter: 0,
                };
                if SendMessageW(tabs, TCM_INSERTITEMW, i, (&raw const item) as isize) < 0 {
                    EndDialog(window, -1);
                    return 1;
                }
            }
            let state = &mut *(lp as *mut State);
            let apps = list(window, 0);
            if !add_column(apps, 0, "Task", 260, false)
                || !add_column(apps, 1, "Status", 100, false)
                || !process_columns(window, state)
            {
                EndDialog(window, -1);
                return 1;
            }
            for page in 0..2 {
                SendMessageW(
                    list(window, page),
                    LVM_SETEXTENDEDLISTVIEWSTYLE,
                    LVS_EX_FULLROWSELECT as usize,
                    LVS_EX_FULLROWSELECT as isize,
                );
            }
            ShowWindow(list(window, 1), 0);
            layout(window, state.page);
            checks(window, state);
            refresh(window, state);
            if SetTimer(window, TIMER, 1000, None) == 0 {
                EndDialog(window, -1);
            }
            return 1;
        }
        let pointer = GetWindowLongPtrW(window, 16) as *mut State;
        if pointer.is_null() {
            return 0;
        }
        if REFRESHING && matches!(msg, WM_TIMER | WM_PAINT | WM_COMMAND | WM_SIZE | 0x4e) {
            return 0;
        }
        match msg {
            WM_GETMINMAXINFO if lp != 0 => {
                let limits = &mut *(lp as *mut MinMaxInfo);
                limits.minimum_track_size = Point { x: 400, y: 443 };
                1
            }
            WM_TIMER if wp == TIMER => {
                refresh(window, &mut *pointer);
                1
            }
            WM_COMMAND => isize::from(command(window, &mut *pointer, wp as u16)),
            0x4e if lp != 0 => {
                let note = &*(lp as *const NotifyHeader);
                let state = &mut *pointer;
                if wp == 10 && note.code == TCN_SELCHANGE {
                    let page = SendMessageW(child(window, 10), TCM_GETCURSEL, 0, 0);
                    if !(0..=2).contains(&page) {
                        return 0;
                    }
                    REFRESHING = true;
                    let new = LoadMenuW(
                        GetModuleHandleW(null()),
                        (200 + page as usize) as *const u16,
                    );
                    let old = GetMenu(window);
                    if !new.is_null() {
                        if SetMenu(window, new) != 0 {
                            if !old.is_null() {
                                DestroyMenu(old);
                            }
                        } else {
                            DestroyMenu(new);
                        }
                    }
                    state.page = page as usize;
                    text(
                        window,
                        END,
                        if page == 0 {
                            "&Switch To"
                        } else {
                            "&End Process"
                        },
                    );
                    for (id, show) in [
                        (APPS, page == 0),
                        (PROCESSES, page == 1),
                        (END, page < 2),
                        (END_TASK, page == 0),
                        (23, page == 0),
                    ] {
                        ShowWindow(child(window, id), if show { 5 } else { 0 });
                    }
                    layout(window, state.page);
                    checks(window, state);
                    REFRESHING = true;
                    populate(window, state);
                    REFRESHING = false;
                    InvalidateRect(window, null(), 1);
                    1
                } else if wp == APPS as usize || wp == PROCESSES as usize {
                    match note.code {
                        LVN_ITEMCHANGED => {
                            update_buttons(window, state);
                            1
                        }
                        LVN_COLUMNCLICK => {
                            let n = &*(lp as *const ListNotification);
                            let index = n.subitem as usize;
                            let column = if state.page == 0 {
                                Some(index)
                            } else {
                                (0..COLUMNS.len())
                                    .filter(|i| state.columns & (1 << i) != 0)
                                    .nth(index)
                            };
                            if let Some(column) = column {
                                let sort = &mut state.sorting[state.page];
                                *sort = (column, if sort.0 == column { !sort.1 } else { true });
                                REFRESHING = true;
                                populate(window, state);
                                REFRESHING = false;
                            }
                            1
                        }
                        code if code == (-5i32) as u32 && state.page == 1 => {
                            let n = &*(lp as *const ListNotification);
                            let mut rect = Rect::default();
                            if GetWindowRect(child(window, PROCESSES), &mut rect) != 0 {
                                let menu = CreatePopupMenu();
                                if !menu.is_null() {
                                    AppendMenuW(menu, 0, 22, wide("&End Process").as_ptr());
                                    AppendMenuW(menu, 0, 1070, wide("Set &Affinity...").as_ptr());
                                    REFRESHING = true;
                                    let id = TrackPopupMenu(
                                        menu,
                                        0x100 | 2,
                                        rect.left + n.point.x,
                                        rect.top + n.point.y,
                                        0,
                                        window,
                                        null(),
                                    );
                                    REFRESHING = false;
                                    DestroyMenu(menu);
                                    if id != 0 {
                                        command(window, state, id as u16);
                                    }
                                }
                            }
                            1
                        }
                        code if code == (-3i32) as u32 && state.page == 0 => {
                            switch_to(window, state);
                            1
                        }
                        _ => 0,
                    }
                } else {
                    0
                }
            }
            WM_SIZE if wp != 1 => {
                layout(window, (*pointer).page);
                1
            }
            WM_PAINT => {
                let state = &*pointer;
                if state.page == 2 {
                    performance::paint(window, state);
                } else {
                    let mut paint = PaintStruct::new();
                    let dc = BeginPaint(window, &mut paint);
                    let mut client = Rect::default();
                    GetClientRect(window, &mut client);
                    FillRect(dc, &client, GetSysColorBrush(15));
                    paint_page_frame(dc, client);
                    EndPaint(window, &paint);
                }
                1
            }
            WM_CTLCOLORSTATIC => {
                SetTextColor(wp as Handle, GetSysColor(18));
                SetBkColor(wp as Handle, GetSysColor(15));
                GetSysColorBrush(15) as isize
            }
            WM_DESTROY => {
                gui::release_caption_icon(window);
                KillTimer(window, TIMER);
                0
            }
            _ => 0,
        }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut state = State::new();
    unsafe {
        if InitCommonControlsEx(&InitCommonControls {
            size: 8,
            classes: ICC_TAB_CLASSES | ICC_LISTVIEW_CLASSES | ICC_BAR_CLASSES,
        }) == 0
        {
            ExitProcess(1);
        }
        let status = DialogBoxParamW(
            GetModuleHandleW(null()),
            100usize as *const u16,
            null_mut(),
            Some(dialog),
            (&raw mut state) as isize,
        );
        ExitProcess(u32::from(status < 0));
    }
}
