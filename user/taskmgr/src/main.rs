//! Task Manager owns task selection, refresh policy and performance graphs.
//! Process and CPU/memory information comes from ordinary Win32 providers.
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
static mut REFRESHING: bool = false;
const LIST: i32 = 20;
const END: i32 = 22;
struct State {
    rows: Vec<(u32, String, u32)>,
    available: bool,
    page: usize,
    apps: Vec<(Handle, String)>,
    populated: bool,
    statistics: performance::Statistics,
}
impl State {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            available: false,
            page: 0,
            apps: Vec::new(),
            populated: false,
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
unsafe fn selected(window: Handle) -> Option<usize> {
    unsafe {
        let list = child(window, LIST);
        let row = SendMessageW(list, 0x188, 0, 0);
        if row < 0 {
            return None;
        }
        let pid = SendMessageW(list, 0x199, row as usize, 0);
        (pid > 0).then_some(pid as usize)
    }
}
fn snapshot() -> Result<Vec<(u32, String, u32)>, u32> {
    unsafe {
        let snapshot =
            OwnedHandle::new(CreateToolhelp32Snapshot(2, 0)).ok_or_else(|| GetLastError())?;
        let mut entry: ProcessEntry = core::mem::zeroed();
        entry.size = size_of::<ProcessEntry>() as u32;
        let mut rows = Vec::new();
        let mut more = Process32FirstW(snapshot.raw(), &mut entry);
        while more != 0 {
            rows.push((entry.pid, string(&entry.image), entry.threads));
            more = Process32NextW(snapshot.raw(), &mut entry);
        }
        if GetLastError() != 18 {
            return Err(GetLastError());
        }
        rows.sort_by_key(|row| row.0);
        Ok(rows)
    }
}
unsafe fn refresh(window: Handle, state: &mut State) {
    unsafe {
        REFRESHING = true;
        state.statistics.sample();
        let old_rows = core::mem::take(&mut state.rows);
        state.available = match snapshot() {
            Ok(rows) => {
                state.rows = rows;
                true
            }
            Err(_) => false,
        };
        let old_apps = core::mem::take(&mut state.apps);
        if let Ok(apps) = win32::gui::titled_windows() {
            state.apps = apps;
        }
        if state.page < 2
            && (!state.populated
                || (state.page == 1 && old_rows != state.rows)
                || (state.page == 0 && old_apps != state.apps))
        {
            let list = child(window, LIST);
            let previous = if state.populated {
                selected(window)
            } else {
                None
            };
            SendMessageW(list, 0x184, 0, 0);
            let add = |id: usize, line: &str| {
                let title = wide(line);
                let row = SendMessageW(list, 0x180, 0, title.as_ptr() as isize);
                if row >= 0 {
                    SendMessageW(list, 0x19a, row as usize, id as isize);
                    if previous == Some(id) {
                        SendMessageW(list, 0x186, row as usize, 0);
                    }
                }
            };
            if state.page == 1 {
                for (pid, name, threads) in &state.rows {
                    add(
                        *pid as usize,
                        &format!("{name}    |    {pid}    |    {threads}"),
                    );
                }
            } else {
                for (hwnd, title) in &state.apps {
                    add(*hwnd as usize, title);
                }
            }
            state.populated = true;
        }
        let count = if state.available {
            format!("{}", state.rows.len())
        } else {
            String::from("N/A")
        };
        let cpu = state
            .statistics
            .cpu
            .map_or(String::from("N/A"), |v| format!("{v}%"));
        let mem = state.statistics.memory.map_or(String::from("N/A"), |v| {
            format!("{} MB", (v.0 - v.1) / 1048576)
        });
        text(window, 24, &format!("Processes: {count}"));
        text(window, 25, &format!("CPU: {cpu}"));
        text(window, 26, &format!("Physical memory: {mem}"));
        let enabled = selected(window).is_some_and(|id| {
            state.page == 0 || (state.available && id != GetCurrentProcessId() as usize)
        });
        EnableWindow(child(window, END), i32::from(enabled));
        if state.page == 2 {
            InvalidateRect(window, null(), 1);
        }
        REFRESHING = false;
    }
}
unsafe fn end_process(window: Handle, pointer: *mut State) {
    unsafe {
        let Some(pid) = selected(window).map(|v| v as u32) else {
            return;
        };
        if pid == GetCurrentProcessId() {
            return;
        }
        let Some(name) = (*pointer)
            .rows
            .iter()
            .find(|r| r.0 == pid)
            .map(|r| r.1.clone())
        else {
            return;
        };
        // Open before asking: a stale PID must never select a replacement after
        // the confirmation dialog has run. The handle is solely owned here.
        let process = OwnedHandle::new(OpenProcess(1, 0, pid));
        let success = if let Some(process) = process {
            if MessageBoxW(
                window,
                wide(&format!(
                    "End {name} (PID {pid})? Unsaved data may be lost."
                ))
                .as_ptr(),
                wide("Task Manager Warning").as_ptr(),
                MB_YESNO | MB_ICONWARNING,
            ) != IDYES
            {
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
        refresh(window, &mut *pointer);
    }
}
unsafe extern "system" fn dialog(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(window, 16, lp);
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
            text(window, 21, "Task");
            text(window, END, "&Switch To");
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
        if REFRESHING && matches!(msg, WM_TIMER | WM_PAINT | WM_COMMAND) {
            return 0;
        }
        match msg {
            WM_TIMER if wp == TIMER => {
                refresh(window, &mut *pointer);
                1
            }
            WM_COMMAND => {
                let id = wp as u16;
                match id {
                    2 => {
                        EndDialog(window, 0);
                        1
                    }
                    20 => {
                        let page = (*pointer).page;
                        EnableWindow(
                            child(window, END),
                            i32::from(selected(window).is_some_and(|id| {
                                page == 0 || id != GetCurrentProcessId() as usize
                            })),
                        );
                        1
                    }
                    22 => {
                        if (*pointer).page == 0 {
                            if let Some(hwnd) = selected(window) {
                                SetForegroundWindow(hwnd as Handle);
                            }
                        } else {
                            end_process(window, pointer);
                        }
                        1
                    }
                    23 => {
                        win32::shell32::RunFileDlg(
                            window,
                            null_mut(),
                            null(),
                            wide("Create New Task").as_ptr(),
                            null(),
                            0,
                        );
                        1
                    }
                    _ => 0,
                }
            }
            0x4e if lp != 0 && wp == 10 => {
                let note = &*(lp as *const NotifyHeader);
                if note.code != TCN_SELCHANGE {
                    return 0;
                }
                let page = SendMessageW(child(window, 10), TCM_GETCURSEL, 0, 0);
                if !(0..=2).contains(&page) {
                    return 0;
                }
                (*pointer).page = page as usize;
                (*pointer).populated = false;
                text(
                    window,
                    21,
                    if page == 0 {
                        "Task"
                    } else {
                        "Image Name / PID / Threads"
                    },
                );
                text(
                    window,
                    END,
                    if page == 0 {
                        "&Switch To"
                    } else {
                        "&End Process"
                    },
                );
                for id in [LIST, 21, END, 23] {
                    ShowWindow(child(window, id), if page == 2 { 0 } else { 5 });
                }
                refresh(window, &mut *pointer);
                InvalidateRect(window, null(), 1);
                1
            }
            WM_SIZE if wp != 1 => {
                let mut client = Rect::default();
                GetClientRect(window, &mut client);
                let (w, h) = (client.right, client.bottom);
                for (id, x, y, cx, cy) in [
                    (10, 6, 6, w - 12, 21),
                    (21, 10, 33, w - 20, 15),
                    (LIST, 10, 49, w - 20, h - 112),
                    (END, w - 186, h - 58, 90, 23),
                    (23, w - 92, h - 58, 82, 23),
                    (24, 4, h - 23, 86, 19),
                    (25, 91, h - 23, 70, 19),
                    (26, 162, h - 23, w - 166, 19),
                ] {
                    if cx > 0 && cy > 0 {
                        MoveWindow(child(window, id), x, y, cx, cy, 1);
                    }
                }
                InvalidateRect(window, null(), 1);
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
            classes: ICC_TAB_CLASSES,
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
