//! Performance page: live CPU utilization and system commit history.
//! Graphs use the classic black/green palette; no fabricated samples.
use crate::State;
use alloc::{format, string::String, vec, vec::Vec};
use win32::ntdll::{
    NtQuerySystemInformation, ProcessorPerformanceInformation,
    SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
};
use win32::{runtime::wide, *};

const HISTORY: usize = 114;
struct CoreHistory {
    previous: Option<[u64; 3]>,
    cpu: [Option<u32>; HISTORY],
    kernel: [Option<u32>; HISTORY],
}
impl CoreHistory {
    fn new() -> Self {
        Self {
            previous: None,
            cpu: [None; HISTORY],
            kernel: [None; HISTORY],
        }
    }
    fn sample(&mut self, record: ProcessorPerformanceInformation) {
        let mut total_percent = None;
        let mut kernel_percent = None;
        if let (Ok(idle), Ok(kernel), Ok(user)) = (
            u64::try_from(record.idle_time),
            u64::try_from(record.kernel_time),
            u64::try_from(record.user_time),
        ) {
            let times = [idle, kernel, user];
            if let Some((duration, busy, user)) = self.previous.and_then(|p| delta(times, p)) {
                total_percent =
                    Some(((u128::from(busy + user) * 100) / u128::from(duration)) as u32);
                kernel_percent = Some(((u128::from(busy) * 100) / u128::from(duration)) as u32);
            }
            self.previous = Some(times);
        } else {
            self.previous = None;
        }
        self.cpu.rotate_left(1);
        self.kernel.rotate_left(1);
        self.cpu[HISTORY - 1] = total_percent;
        self.kernel[HISTORY - 1] = kernel_percent;
    }
}
fn delta(times: [u64; 3], prev: [u64; 3]) -> Option<(u64, u64, u64)> {
    let idle = times[0].checked_sub(prev[0])?;
    let kernel = times[1].checked_sub(prev[1])?;
    let user = times[2].checked_sub(prev[2])?;
    let total = kernel.checked_add(user)?;
    (total != 0 && idle <= kernel).then_some((total, kernel.saturating_sub(idle), user))
}
pub struct Statistics {
    previous: Option<[u64; 3]>,
    pub cpu: Option<u32>,
    pub info: Option<PerformanceInformation>,
    pub interval: Option<u64>,
    kernel_history: [Option<u32>; HISTORY],
    cpu_history: [Option<u32>; HISTORY],
    memory_history: [Option<u32>; HISTORY],
    cores: Vec<CoreHistory>,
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
            cores: Vec::new(),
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
                let delta = self.previous.and_then(|prev| delta(times, prev));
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
            let count = GetActiveProcessorCount(0) as usize;
            // The native query is group-scoped. Bound the graph allocation to
            // a genuine AMD64 processor group; never synthesize missing CPUs.
            if (1..=64).contains(&count) {
                let mut records = vec![ProcessorPerformanceInformation::default(); count];
                let bytes = (count * size_of::<ProcessorPerformanceInformation>()) as u32;
                let mut returned = 0;
                if NtQuerySystemInformation(
                    SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
                    records.as_mut_ptr().cast(),
                    bytes,
                    &mut returned,
                ) == 0
                    && returned == bytes
                {
                    if self.cores.len() != count {
                        self.cores.clear();
                        self.cores.resize_with(count, CoreHistory::new);
                    }
                    for (history, record) in self.cores.iter_mut().zip(records) {
                        history.sample(record);
                    }
                } else {
                    self.cores.clear();
                }
            } else {
                self.cores.clear();
            }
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
            let area = rect(right + 10, top + 17, full - 20, gh - 25);
            if state.per_cpu && !stat.cores.is_empty() {
                // Keep a minimum useful horizontal graph width and wrap
                // larger processor groups into rows. All samples are real.
                let width = area.right - area.left;
                let height = area.bottom - area.top;
                let cols = (width / 44).max(1).min(stat.cores.len() as i32);
                let rows = (stat.cores.len() as i32 + cols - 1) / cols;
                if rows <= height / 7 {
                    for (i, core) in stat.cores.iter().enumerate() {
                        let x = i as i32 % cols;
                        let y = i as i32 / cols;
                        let l = area.left + x * width / cols;
                        let t = area.top + y * height / rows;
                        let r = area.left + (x + 1) * width / cols;
                        let b = area.top + (y + 1) * height / rows;
                        graph(
                            dc,
                            Rect {
                                left: l,
                                top: t,
                                right: r - 2,
                                bottom: b - 2,
                            },
                            None,
                            Some(&core.cpu),
                            state.kernel_times.then_some(&core.kernel),
                            None,
                        );
                    }
                } else {
                    graph(dc, area, None, None, None, Some("Resize for CPU graphs"));
                }
            } else if state.per_cpu {
                graph(dc, area, None, None, None, Some("N/A"));
            } else {
                graph(
                    dc,
                    area,
                    None,
                    Some(&stat.cpu_history),
                    state.kernel_times.then_some(&stat.kernel_history),
                    None,
                );
            }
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
