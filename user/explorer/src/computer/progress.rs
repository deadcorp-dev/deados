//! Explorer owns the plan and all windows. The worker only runs file APIs
//! and publishes counters; the dialog never borrows a worker's stack.
use super::{operations::Step, *};
use alloc::sync::Arc;
use core::{
    cell::Cell,
    ffi::c_void,
    sync::atomic::{
        AtomicBool, AtomicU64, AtomicUsize,
        Ordering::{Acquire, Release},
    },
};
use win32::{
    dialog::{Buffer, Font, Item},
    gui::rect,
};

const BAR: u16 = 101;
const USER: i32 = 16;
const ABORTED: u32 = 1235;

pub(super) struct Job {
    pub(super) steps: Vec<Step>,
    moving: bool,
    total: AtomicU64,
    completed: AtomicUsize,
    transferred: AtomicU64,
    cancel: AtomicBool,
}

impl Job {
    pub(super) fn new(steps: Vec<Step>, moving: bool) -> Self {
        let total = steps
            .iter()
            .map(|s| match s {
                Step::Copy(_, _, bytes) => *bytes,
                _ => 0,
            })
            .sum();
        Self {
            steps,
            moving,
            total: AtomicU64::new(total),
            completed: AtomicUsize::new(0),
            transferred: AtomicU64::new(0),
            cancel: AtomicBool::new(false),
        }
    }
    pub(super) fn cancel(&self) {
        self.cancel.store(true, Release);
    }
    pub(super) fn cancelled(&self) -> bool {
        self.cancel.load(Acquire)
    }

    pub(super) fn copy(&self, from: &str, to: &str) -> Result<(), u32> {
        // CopyFileExW invokes the callback synchronously on this same thread.
        let mut current = Current {
            job: self,
            base: self.transferred.load(Acquire),
        };
        let source = wide(from);
        let target = wide(to);
        unsafe {
            if CopyFileExW(
                source.as_ptr(),
                target.as_ptr(),
                Some(report),
                (&raw mut current).cast(),
                null(),
                COPY_FILE_FAIL_IF_EXISTS,
            ) == 0
            {
                return Err(GetLastError());
            }
        }
        Ok(())
    }

    pub(super) fn execute(&self) -> (usize, Option<u32>) {
        for (i, step) in self.steps.iter().enumerate() {
            if self.cancelled() {
                return (i, Some(ABORTED));
            }
            if let Err(error) = step.run(self) {
                return (i, Some(error));
            }
            self.completed.store(i + 1, Release);
        }
        (self.steps.len(), None)
    }

    pub(super) fn transfer(self: &Arc<Self>, owner: Handle) -> (usize, Option<u32>) {
        unsafe {
            let raw = Arc::into_raw(self.clone());
            let thread = CreateThread(
                null(),
                0,
                Some(worker),
                raw.cast_mut().cast(),
                0,
                null_mut(),
            );
            if thread.is_null() {
                let error = GetLastError();
                drop(Arc::from_raw(raw));
                return (0, Some(error));
            }
            let mut ui_error = None;
            // Do not show a modal window for an ordinary small paste.
            if WaitForSingleObject(thread, 120) == 258 {
                let ui = Dialog {
                    job: self,
                    thread,
                    frame: Cell::new(Frame::read(self)),
                };
                if !ui.show(owner) {
                    ui_error = Some(8);
                    self.cancel();
                }
            }
            // Also join after a dialog creation failure or a WM_QUIT. The
            // worker holds its own Arc until it has closed the file handles.
            let mut error = 0;
            if WaitForSingleObject(thread, u32::MAX) != 0
                || GetExitCodeThread(thread, &mut error) == 0
            {
                error = GetLastError();
                self.cancel();
            }
            CloseHandle(thread);
            let completed = self.completed.load(Acquire);
            let failure = if error == ABORTED && ui_error.is_some() {
                ui_error
            } else if error != 0 {
                Some(error)
            } else if completed != self.steps.len() {
                Some(31)
            } else {
                None
            };
            (completed, failure)
        }
    }
}

struct Current<'a> {
    job: &'a Job,
    base: u64,
}
unsafe extern "system" fn report(
    size: i64,
    done: i64,
    _: i64,
    _: i64,
    _: u32,
    reason: u32,
    _: Handle,
    _: Handle,
    context: *mut c_void,
) -> u32 {
    let current = unsafe { &*context.cast::<Current>() };
    // The user may have copied the path before another program saved it.
    if reason == CALLBACK_STREAM_SWITCH {
        let job = current.job;
        if let Some(Step::Copy(_, _, estimate)) = job.steps.get(job.completed.load(Acquire)) {
            let total = job.total.load(Acquire).saturating_sub(*estimate);
            job.total.store(total.saturating_add(size as u64), Release);
        }
    }
    current
        .job
        .transferred
        .store(current.base + done as u64, Release);
    if current.job.cancelled() {
        PROGRESS_CANCEL
    } else {
        PROGRESS_CONTINUE
    }
}

unsafe extern "system" fn worker(context: *mut c_void) -> u32 {
    let job = unsafe { Arc::from_raw(context.cast::<Job>()) };
    job.execute().1.unwrap_or(0)
}

// Both the child progress bar and parent paint use the same sample.
#[derive(Clone, Copy, PartialEq)]
struct Frame {
    index: usize,
    total: u64,
    transferred: u64,
    percent: usize,
}

impl Frame {
    fn read(job: &Job) -> Self {
        let count = job.steps.len();
        let done = job.completed.load(Acquire);
        let transferred = job.transferred.load(Acquire);
        let total = job.total.load(Acquire);
        let percent = if done == count {
            100
        } else if total == 0 {
            done * 100 / count
        } else {
            ((transferred as u128 * 100 / total as u128) as usize).min(99)
        };
        Self {
            index: done.min(count - 1),
            total,
            transferred,
            percent,
        }
    }
}

struct Dialog<'a> {
    frame: Cell<Frame>,
    job: &'a Job,
    thread: Handle,
}

impl Dialog<'_> {
    fn show(&self, owner: Handle) -> bool {
        let template = Buffer::new();
        let mut writer = unsafe { template.writer() };
        let title = wide(if self.job.moving {
            "Moving..."
        } else {
            "Copying..."
        });
        let font = wide("MS Shell Dlg");
        writer.dialog(
            WS_POPUP
                | WS_CAPTION
                | WS_SYSMENU
                | WS_CLIPCHILDREN
                | DS_MODALFRAME
                | DS_CENTER
                | DS_SHELLFONT,
            1,
            [0, 0, 240, 115],
            &title[..title.len() - 1],
            &Font {
                points: 9,
                weight: 400,
                italic: 0,
                charset: 1,
                face: &font[..font.len() - 1],
            },
        );
        let cancel = wide("Cancel");
        writer.item(&Item {
            class: BUTTON,
            id: IDCANCEL,
            x: 181,
            y: 93,
            cx: 50,
            cy: 14,
            text: &cancel[..cancel.len() - 1],
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
        });
        static PROC: DialogProc = procedure;
        unsafe {
            DialogBoxIndirectParamW(
                GetModuleHandleW(null()),
                writer.finish(),
                owner,
                Some(core::ptr::read_volatile(&PROC)),
                (self as *const Self) as isize,
            ) == 1
        }
    }

    unsafe fn paint(&self, w: Handle) {
        unsafe {
            let mut ps = PaintStruct::new();
            let dc = BeginPaint(w, &mut ps);
            if dc.is_null() {
                return;
            }
            let r = gui::client(w);
            FillRect(dc, &r, GetSysColorBrush(15));
            let old = SelectObject(dc, GetStockObject(17));
            let mode = SetBkMode(dc, 1);
            let j = self.job;
            let Frame {
                index,
                total,
                transferred,
                percent,
            } = self.frame.get();
            let path = j.steps[index].target().unwrap_or("");
            let (folder, name) = path.rsplit_once('\\').unwrap_or(("", path));
            let folder = if folder.len() == 2 {
                format!("{folder}\\")
            } else {
                folder.to_string()
            };
            let center = r.right / 2;
            for x in (center - 64..center + 65).step_by(5) {
                FillRect(dc, &rect(x, 26, 2, 2), GetSysColorBrush(16));
            }
            art::dialog_icon(dc, art::FOLDER, center - 107, 10);
            art::dialog_icon(dc, art::FOLDER, center + 75, 10);
            art::dialog_icon(dc, art::TEXT, center - 74 + percent as i32 * 116 / 100, 7);
            let verb = if j.moving { "Moving" } else { "Copying" };
            let caption = if j.cancelled() {
                "Cancelling...".to_string()
            } else {
                format!("{verb} {name}")
            };
            view::text(dc, &caption, rect(14, 47, r.right - 135, 18), false, 18);
            let counter = format!("Item {} of {}", index + 1, j.steps.len());
            view::text(dc, &counter, rect(r.right - 118, 47, 104, 18), true, 18);
            if let Step::Copy(source, ..) | Step::Move(source, ..) = &j.steps[index] {
                if let Some((parent, _)) = source.rsplit_once('\\') {
                    let slash = if parent.len() == 2 { "\\" } else { "" };
                    view::text(
                        dc,
                        &format!("From {parent}{slash}"),
                        rect(14, 66, r.right - 28, 18),
                        false,
                        18,
                    );
                }
            }
            view::text(
                dc,
                &format!("To {folder}"),
                rect(14, 85, r.right - 28, 18),
                false,
                18,
            );
            let status = if total == 0 {
                format!("{percent}% complete")
            } else {
                format!("{} of {}   ({}%)", size(transferred), size(total), percent)
            };
            view::text(
                dc,
                &status,
                rect(14, r.bottom - 39, r.right - 121, 24),
                false,
                18,
            );
            SetBkMode(dc, mode);
            SelectObject(dc, old);
            EndPaint(w, &ps);
        }
    }
}

unsafe extern "system" fn procedure(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            SetWindowLongPtrW(w, USER, lp);
            let r = gui::client(w);
            gui::resize(
                GetDlgItem(w, IDCANCEL as i32),
                rect(r.right - 95, r.bottom - 38, 81, 25),
            );
            let bar = gui::control(
                w,
                "msctls_progress32",
                "",
                BAR,
                rect(14, r.bottom - 70, r.right - 28, 20),
                0,
                WS_EX_CLIENTEDGE,
            );
            if bar.is_null() || SetTimer(w, 1, 60, None) == 0 {
                EndDialog(w, 0);
            } else {
                let ui = &*(lp as *const Dialog);
                SendMessageW(bar, 0x402, ui.frame.get().percent, 0);
            }
            return 1;
        }
        let p = GetWindowLongPtrW(w, USER) as *const Dialog;
        if p.is_null() {
            return 0;
        }
        let ui = &*p;
        match msg {
            WM_PAINT => {
                ui.paint(w);
                1
            }
            0x113 if wp == 1 => {
                if WaitForSingleObject(ui.thread, 0) != 258 {
                    KillTimer(w, 1);
                    EndDialog(w, 1);
                } else {
                    let frame = Frame::read(ui.job);
                    if ui.frame.replace(frame) != frame {
                        // Flush both dirty regions on this timer tick. Otherwise
                        // file traffic can delay the label behind the child bar.
                        let bar = GetDlgItem(w, BAR as i32);
                        SendMessageW(bar, 0x402, frame.percent, 0);
                        InvalidateRect(w, null(), 0);
                        UpdateWindow(w);
                        UpdateWindow(bar);
                    }
                }
                1
            }
            WM_COMMAND | WM_CLOSE if msg == WM_CLOSE || wp as u16 == IDCANCEL => {
                ui.job.cancel();
                EnableWindow(GetDlgItem(w, IDCANCEL as i32), 0);
                InvalidateRect(w, null(), 0);
                1
            }
            WM_DESTROY => {
                SetWindowLongPtrW(w, USER, 0);
                0
            }
            _ => 0,
        }
    }
}
