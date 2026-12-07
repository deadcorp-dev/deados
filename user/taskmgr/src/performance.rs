//! Performance page: live CPU utilization and physical RAM history.
//! Graphs use the classic black/green palette; no fabricated samples.
use crate::State;
use alloc::{format, string::String, vec};
use win32::{runtime::wide, *};

const HISTORY: usize = 114;
pub struct Statistics {
    previous: Option<[u64; 3]>,
    pub cpu: Option<u32>,
    pub memory: Option<(u64, u64)>,
    cpu_history: [Option<u32>; HISTORY],
    memory_history: [Option<u32>; HISTORY],
}
impl Statistics {
    pub fn new() -> Self {
        Self {
            previous: None,
            cpu: None,
            memory: None,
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
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                let times = [idle.ticks(), kernel.ticks(), user.ticks()];
                self.cpu = self.previous.and_then(|prev| {
                    let idle = times[0].checked_sub(prev[0])?;
                    let total = times[1]
                        .checked_sub(prev[1])?
                        .checked_add(times[2].checked_sub(prev[2])?)?;
                    (total != 0 && idle <= total)
                        .then(|| ((u128::from(total - idle) * 100) / u128::from(total)) as u32)
                });
                self.previous = Some(times);
            } else {
                self.previous = None;
                self.cpu = None;
            }
            let mut mem: MemoryStatus = core::mem::zeroed();
            mem.size = size_of::<MemoryStatus>() as u32;
            self.memory = (GlobalMemoryStatusEx(&mut mem) != 0
                && mem.available_physical <= mem.total_physical)
                .then_some((mem.total_physical, mem.available_physical));
            self.cpu_history.rotate_left(1);
            self.memory_history.rotate_left(1);
            self.cpu_history[HISTORY - 1] = self.cpu;
            self.memory_history[HISTORY - 1] = self.memory.map(|_| mem.load.min(100));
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
                &percent.map_or(String::from("N/A"), |v| format!("{v}%")),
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
        let font = CreateFontIndirectW(&LogFont::new(-11, 400, "Tahoma"));
        if !font.is_null() {
            let old = SelectObject(dc, font);
            let width = client.right - 20;
            let panel = (width / 4).max(65);
            let x = 10;
            let right = x + panel + 12;
            let full = client.right - right - 10;
            let top = 36;
            let gh = ((client.bottom - 98) / 4).clamp(62, 100);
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
                rect(x + 8, top + 17, panel - 16, gh - 25),
                stat.cpu,
                None,
            );
            graph(
                dc,
                rect(right + 8, top + 17, full - 16, gh - 25),
                None,
                Some(&stat.cpu_history),
            );
            let mem = stat.memory.map(|(total, free)| {
                if total == 0 {
                    0
                } else {
                    ((total - free) * 100 / total) as u32
                }
            });
            graph(
                dc,
                rect(x + 8, top + gh + 25, panel - 16, gh - 25),
                mem,
                None,
            );
            graph(
                dc,
                rect(right + 8, top + gh + 25, full - 16, gh - 25),
                None,
                Some(&stat.memory_history),
            );
            let y = top + 2 * gh + 20;
            let half = (client.right - 30) / 2;
            group(dc, "Totals", rect(x, y, half, 64));
            group(dc, "Physical Memory (K)", rect(x + half + 10, y, half, 64));
            let props = [
                ("Handles", String::from("N/A")),
                (
                    "Processes",
                    if state.available {
                        format!("{}", state.rows.len())
                    } else {
                        String::from("N/A")
                    },
                ),
                (
                    "Threads",
                    if state.available {
                        format!("{}", state.rows.iter().map(|row| row.2).sum::<u32>())
                    } else {
                        String::from("N/A")
                    },
                ),
            ];
            for (i, (name, value)) in props.iter().enumerate() {
                let yy = y + 17 + i as i32 * 15;
                label(
                    dc,
                    name,
                    rect(x + 7, yy, half / 2, 13),
                    GetSysColor(18),
                    GetSysColor(15),
                    0,
                );
                label(
                    dc,
                    value,
                    rect(x + half / 2, yy, half / 2 - 7, 13),
                    GetSysColor(18),
                    GetSysColor(15),
                    DT_RIGHT,
                );
            }
            for (i, (name, value)) in [
                ("Total", stat.memory.map(|v| v.0)),
                ("Available", stat.memory.map(|v| v.1)),
                ("System Cache", None),
            ]
            .iter()
            .enumerate()
            {
                let xx = x + half + 10;
                let yy = y + 17 + i as i32 * 15;
                label(
                    dc,
                    name,
                    rect(xx + 6, yy, half / 2, 13),
                    GetSysColor(18),
                    GetSysColor(15),
                    0,
                );
                label(
                    dc,
                    &value.map_or(String::from("N/A"), |v| format!("{}", v / 1024)),
                    rect(xx + half / 2, yy, half / 2 - 7, 13),
                    GetSysColor(18),
                    GetSysColor(15),
                    DT_RIGHT,
                );
            }
            let y = y + 68;
            group(dc, "Commit Charge (K)", rect(x, y, half, 64));
            group(dc, "Kernel Memory (K)", rect(x + half + 10, y, half, 64));
            for (column, fields) in [
                (x, ["Total", "Limit", "Peak"]),
                (x + half + 10, ["Total", "Paged", "Nonpaged"]),
            ] {
                for (i, name) in fields.into_iter().enumerate() {
                    let yy = y + 17 + i as i32 * 15;
                    label(
                        dc,
                        name,
                        rect(column + 6, yy, half / 2, 13),
                        GetSysColor(18),
                        GetSysColor(15),
                        0,
                    );
                    label(
                        dc,
                        "N/A",
                        rect(column + half / 2, yy, half / 2 - 7, 13),
                        GetSysColor(17),
                        GetSysColor(15),
                        DT_RIGHT,
                    );
                }
            }
            SelectObject(dc, old);
            DeleteObject(font);
        }
        EndPaint(window, &ps);
    }
}
