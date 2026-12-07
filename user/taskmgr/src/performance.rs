//! Performance page: live CPU utilization and system commit history.
//! Graphs use the classic black/green palette; no fabricated samples.
use crate::State;
use alloc::{format, string::String, vec};
use win32::{runtime::wide, *};

const HISTORY: usize = 114;
pub struct Statistics {
    previous: Option<[u64; 3]>,
    pub cpu: Option<u32>,
    pub info: Option<PerformanceInformation>,
    pub interval: Option<u64>,
    kernel_history: [Option<u32>; HISTORY],
    cpu_history: [Option<u32>; HISTORY],
    memory_history: [Option<u32>; HISTORY],
}
impl Statistics {
    pub fn new() -> Self {
        Self {
            previous: None,
            cpu: None,
            info: None,
            interval: None,
            kernel_history: [None; HISTORY],
            cpu_history: [None; HISTORY],
            memory_history: [None; HISTORY],
        }
    }
    pub fn sample(&mut self) {
        unsafe {
            let (mut idle, mut kernel, mut user) = (
                FileTime::default(),
                FileTime::default(),
                FileTime::default(),
            );
            let mut kernel_percent = None;
            self.interval = None;
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                let times = [idle.ticks(), kernel.ticks(), user.ticks()];
                let delta = self.previous.and_then(|prev| {
                    let idle = times[0].checked_sub(prev[0])?;
                    let kernel = times[1].checked_sub(prev[1])?;
                    let user = times[2].checked_sub(prev[2])?;
                    let total = kernel.checked_add(user)?;
                    (total != 0 && idle <= kernel)
                        .then_some((total, kernel - idle))
                        .map(|(total, kernel)| (total, kernel, user))
                });
                self.interval = delta.map(|v| v.0);
                self.cpu = delta.map(|(total, kernel, user)| {
                    ((u128::from(kernel + user) * 100) / u128::from(total)) as u32
                });
                kernel_percent = delta.map(|(total, kernel, _)| {
                    ((u128::from(kernel) * 100) / u128::from(total)) as u32
                });
                self.previous = Some(times);
            } else {
                self.previous = None;
                self.cpu = None;
            }
            let mut info = PerformanceInformation::default();
            self.info =
                (K32GetPerformanceInfo(&mut info, size_of::<PerformanceInformation>() as u32) != 0
                    && info.commit_limit != 0
                    && info.page_size != 0
                    && info.physical_available <= info.physical_total)
                    .then_some(info);
            self.cpu_history.rotate_left(1);
            self.kernel_history.rotate_left(1);
            self.memory_history.rotate_left(1);
            self.cpu_history[HISTORY - 1] = self.cpu;
            self.kernel_history[HISTORY - 1] = kernel_percent;
            self.memory_history[HISTORY - 1] = self
                .info
                .map(|p| (p.commit_total * 100 / p.commit_limit).min(100) as u32);
        }
    }
}
fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
unsafe fn face(dc: Handle, r: Rect, c: i32) {
    unsafe {
        FillRect(dc, &r, GetSysColorBrush(c));
    }
}
unsafe fn outline(dc: Handle, r: Rect, raised: bool) {
    let (light, dark) = if raised { (20, 16) } else { (16, 20) };
    unsafe {
        face(dc, rect(r.left, r.top, r.right - r.left, 1), light);
        face(dc, rect(r.left, r.top, 1, r.bottom - r.top), light);
        face(dc, rect(r.right - 1, r.top, 1, r.bottom - r.top), dark);
        face(dc, rect(r.left, r.bottom - 1, r.right - r.left, 1), dark);
    }
}
unsafe fn label(dc: Handle, text: &str, mut r: Rect, color: u32, background: u32, flags: u32) {
    let text = wide(text);
    unsafe {
        SetTextColor(dc, color);
        SetBkColor(dc, background);
        DrawTextW(
            dc,
            text.as_ptr(),
            text.len() as i32 - 1,
            &mut r,
            DT_SINGLELINE | DT_NOPREFIX | flags,
        );
    }
}
unsafe fn group(dc: Handle, title: &str, r: Rect) {
    unsafe {
        outline(
            dc,
            rect(r.left, r.top + 6, r.right - r.left, r.bottom - r.top - 6),
            false,
        );
        outline(
            dc,
            rect(
                r.left + 1,
                r.top + 7,
                r.right - r.left - 2,
                r.bottom - r.top - 8,
            ),
            true,
        );
        label(
            dc,
            title,
            rect(r.left + 6, r.top, r.right - r.left - 12, 14),
            GetSysColor(18),
            GetSysColor(15),
            0,
        );
    }
}
unsafe fn graph(
    dc: Handle,
    area: Rect,
    percent: Option<u32>,
    values: Option<&[Option<u32>; HISTORY]>,
    secondary: Option<&[Option<u32>; HISTORY]>,
    readout: Option<&str>,
) {
    let w = (area.right - area.left - 4).max(1) as usize;
    let h = (area.bottom - area.top - 4).max(1) as usize;
    let mut pixels = vec![0u32; w * h];
    if let Some(values) = values {
        for y in 0..h {
            for x in 0..w {
                if x % 11 == 0 || y % 12 == 0 {
                    pixels[y * w + x] = 0x006000;
                }
            }
        }
        let mut previous = None;
        for x in 0..w {
            let at = x * HISTORY / w;
            let value = values[at].map(|v| (h - 1) * (100 - v.min(100) as usize) / 100);
            if let Some(y) = value {
                let prior = previous.unwrap_or(y);
                for row in prior.min(y)..=prior.max(y) {
                    pixels[row * w + x] = 0x00ff00;
                }
            }
            previous = value;
        }
        if let Some(values) = secondary {
            let mut previous = None;
            for x in 0..w {
                let value =
                    values[x * HISTORY / w].map(|v| (h - 1) * (100 - v.min(100) as usize) / 100);
                if let Some(y) = value {
                    let prior = previous.unwrap_or(y);
                    for row in prior.min(y)..=prior.max(y) {
                        pixels[row * w + x] = 0xff0000;
                    }
                }
                previous = value;
            }
        }
    } else if let Some(value) = percent {
        let bars = (h.saturating_sub(15)) / 3;
        for row in 0..bars {
            let y = h - 16 - row * 3;
            let color = if (row + 1) * 100 <= value as usize * bars {
                0x00ff00
            } else {
                0x004000
            };
            for x in w / 4..w - w / 4 {
                pixels[y * w + x] = color;
            }
        }
    }
    let info = BitmapInfoHeader::top_down_32(w as i32, h as i32);
    unsafe {
        outline(dc, area, false);
        SetDIBitsToDevice(
            dc,
            area.left + 2,
            area.top + 2,
            w as u32,
            h as u32,
            0,
            0,
            0,
            h as u32,
            pixels.as_ptr().cast(),
            (&raw const info).cast(),
            0,
        );
        if values.is_none() {
            label(
                dc,
                readout.unwrap_or(&percent.map_or(String::from("N/A"), |v| format!("{v}%"))),
                rect(area.left + 3, area.bottom - 17, w as i32 - 2, 14),
                rgb(0, 255, 0),
                0,
                1,
            );
        }
    }
}
pub unsafe fn paint(window: Handle, state: &State) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc.is_null() {
            return;
        }
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        face(dc, client, 15);
        super::paint_page_frame(dc, client);
        let font = SendMessageW(window, 0x31, 0, 0) as Handle;
        if !font.is_null() {
            let old = SelectObject(dc, font);
            // The resource uses 8-point shell-dialog units; these offsets
            // match the classic two-column page at the initial 96-DPI size.
            let x = 21;
            let panel = 89;
            let right = x + panel + 13;
            let full = (client.right - right - 19).max(110);
            let top = 36;
            let gh = ((client.bottom - 222) / 2).max(64);
            group(dc, "CPU Usage", rect(x, top, panel, gh));
            group(dc, "CPU Usage History", rect(right, top, full, gh));
            group(dc, "MEM Usage", rect(x, top + gh + 8, panel, gh));
            group(
                dc,
                "Memory Usage History",
                rect(right, top + gh + 8, full, gh),
            );
            let stat = &state.statistics;
            graph(
                dc,
                rect(x + 9, top + 17, panel - 18, gh - 25),
                stat.cpu,
                None,
                None,
                None,
            );
            graph(
                dc,
                rect(right + 10, top + 17, full - 20, gh - 25),
                None,
                Some(&stat.cpu_history),
                state.kernel_times.then_some(&stat.kernel_history),
                None,
            );
            let mem = stat
                .info
                .map(|p| (p.commit_total * 100 / p.commit_limit).min(100) as u32);
            let mem_label = stat.info.map_or(String::from("N/A"), |p| {
                format!("{} MB", p.commit_total * p.page_size / 1048576)
            });
            graph(
                dc,
                rect(x + 9, top + gh + 25, panel - 18, gh - 25),
                mem,
                None,
                None,
                Some(&mem_label),
            );
            graph(
                dc,
                rect(right + 10, top + gh + 25, full - 20, gh - 25),
                None,
                Some(&stat.memory_history),
                None,
                None,
            );
            let y = top + 2 * gh + 18;
            let half = (client.right - 2 * x - 13) / 2;
            let right = x + half + 13;
            let info = stat.info;
            let count = |f: fn(PerformanceInformation) -> u32| info.map(|p| f(p) as u64);
            let kb = |f: fn(PerformanceInformation) -> usize| {
                info.map(|p| (f(p) * p.page_size / 1024) as u64)
            };
            for (xx, yy, title, fields) in [
                (
                    x,
                    y,
                    "Totals",
                    [
                        ("Handles", count(|p| p.handle_count)),
                        ("Threads", count(|p| p.thread_count)),
                        ("Processes", count(|p| p.process_count)),
                    ],
                ),
                (
                    right,
                    y,
                    "Physical Memory (K)",
                    [
                        ("Total", kb(|p| p.physical_total)),
                        ("Available", kb(|p| p.physical_available)),
                        ("System Cache", kb(|p| p.system_cache)),
                    ],
                ),
                (
                    x,
                    y + 69,
                    "Commit Charge (K)",
                    [
                        ("Total", kb(|p| p.commit_total)),
                        ("Limit", kb(|p| p.commit_limit)),
                        ("Peak", kb(|p| p.commit_peak)),
                    ],
                ),
                (
                    right,
                    y + 69,
                    "Kernel Memory (K)",
                    [
                        ("Total", kb(|p| p.kernel_total)),
                        ("Paged", kb(|p| p.kernel_paged)),
                        ("Nonpaged", kb(|p| p.kernel_nonpaged)),
                    ],
                ),
            ] {
                group(dc, title, rect(xx, yy, half, 65));
                for (i, (name, number)) in fields.into_iter().enumerate() {
                    let y = yy + 15 + i as i32 * 15;
                    label(
                        dc,
                        name,
                        rect(xx + 7, y, half - 14, 14),
                        GetSysColor(18),
                        GetSysColor(15),
                        0,
                    );
                    label(
                        dc,
                        &number.map_or(String::from("N/A"), |v| format!("{v}")),
                        rect(xx + half / 2, y, half / 2 - 8, 14),
                        GetSysColor(18),
                        GetSysColor(15),
                        DT_RIGHT,
                    );
                }
            }
            SelectObject(dc, old);
        }
        EndPaint(window, &ps);
    }
}
