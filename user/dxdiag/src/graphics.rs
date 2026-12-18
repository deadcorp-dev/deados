//! Timed visual checks and fixed-work benchmarks share the same renderers.
#[macro_use]
mod com;
mod d3d;
mod evidence;
mod gl;
mod modern;
mod profile;
mod report;
mod scene;
mod timing;
use evidence::Activity;
pub use report::{benchmark_page, save};
pub(crate) use report::{csv, text};
use timing::{COUNT, Timing};

use super::Page;
use alloc::{format, string::String};
use core::ptr::null;
use win32::*;

#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;

type TestResult<T> = Result<T, String>;
const DURATION: u64 = 5000;
const TIMER: usize = 1;

use profile::Renderer;
pub use profile::{APIS, Api, Report};

impl Api {
    pub fn name(self) -> &'static str {
        match self {
            Self::D3D9 => "Direct3D 9",
            Self::Gl => "OpenGL",
            Self::D3D10 => "Direct3D 10",
            Self::D3D101 => "Direct3D 10.1",
            Self::D3D11 => "Direct3D 11",
            Self::Compute => "DirectCompute 4.1",
            Self::D3D9Indexed => "D3D9 indexed",
            Self::Gl20 => "GL 2.0 shaders",
            Self::Gl30 => "GL 3.0 VAO",
            Self::Gl31 => "GL 3.1 instances",
        }
    }
    pub fn button(self) -> &'static str {
        match self {
            Self::D3D9 => "Test &Direct3D 9",
            Self::Gl => "Test &OpenGL",
            Self::D3D10 => "Test &Direct3D 10",
            Self::D3D101 => "Test Direct3D 10.&1",
            Self::D3D11 => "Test Direct3D &11",
            Self::Compute => "Test Direct&Compute",
            Self::D3D9Indexed => "Test &Indexed",
            Self::Gl20 => "Test GL &2.0",
            Self::Gl30 => "Test GL &3.0",
            Self::Gl31 => "Test GL 3.&1",
        }
    }
}

impl Report {
    pub fn passed(&self) -> bool {
        self.result == "Passed" && !self.cancelled
    }

    // Warm-up can disable an acceleration path before the first timed draw.
    // A successful warm-up alone must never satisfy the benchmark check.
    pub fn gpu_status(&self) -> &'static str {
        if !self.passed() {
            return "Not assessed";
        }
        let measured = if self.timing.is_some() {
            self.timed_activity
        } else {
            self.activity
        };
        match (self.activity, measured) {
            (Some(all), Some(work)) => work.status(all.rejected),
            _ => "Counters unavailable",
        }
    }

    pub fn has_gpu_activity(&self) -> bool {
        matches!(
            self.gpu_status(),
            "GPU readbacks" | "VirGL readbacks" | "VirGL presents" | "VirGL presents and readbacks"
        )
    }

    pub fn stopped(&self) -> bool {
        self.cancelled
    }

    fn path(&self) -> String {
        if self.renderer.is_empty() {
            return "-".into();
        }
        self.activity
            .map_or_else(|| "Counters unavailable".into(), Activity::label)
    }

    fn rows(&self, api: Api) -> [(&'static str, String); 5] {
        let timing = if self.frames != 0 && self.elapsed != 0 {
            let tenths = self.frames * 10000 / self.elapsed;
            format!(
                "{} frames in {} ms  ({}.{:01} FPS)",
                self.frames,
                self.elapsed,
                tenths / 10,
                tenths % 10
            )
        } else {
            "-".into()
        };
        [
            (
                "Result",
                if self.result.is_empty() {
                    if api == Api::Compute {
                        "Ready for a 512-value dispatch"
                    } else {
                        "Ready for a 5-second rotation"
                    }
                    .into()
                } else {
                    self.result.clone()
                },
            ),
            (
                "Renderer",
                if self.renderer.is_empty() {
                    "-".into()
                } else {
                    self.renderer.clone()
                },
            ),
            ("Rendering path", self.path()),
            if api == Api::Compute {
                (
                    "Value checks",
                    self.compute.map_or_else(
                        || "-".into(),
                        |(n, _)| {
                            let dispatches = self.timing.as_ref().map_or(1, |t| t.len.max(1));
                            format!("{n} of {} matched", dispatches * modern::WORDS)
                        },
                    ),
                )
            } else {
                (
                    "Pixel checks",
                    if self.frames == 0 && self.checks == 0 {
                        "-".into()
                    } else {
                        format!("{} of 2 views matched", self.checks)
                    },
                )
            },
            if api == Api::Compute {
                (
                    "Compute advertised",
                    self.compute
                        .map_or("-", |(_, flag)| if flag { "Yes" } else { "No" })
                        .into(),
                )
            } else {
                ("Presentation", timing)
            },
        ]
    }
}

pub fn page(reports: &[Report; APIS.len()], first: usize) -> Page {
    let [a, b, c, d, e] = reports[first].rows(APIS[first]);
    let [f, g, h, i, j] = reports[first + 1].rows(APIS[first + 1]);
    Page {
        groups: [APIS[first].name(), APIS[first + 1].name()],
        rows: [a, b, c, d, e, f, g, h, i, j],
    }
}

struct Run {
    api: Api,
    renderer: Option<Renderer>,
    size: [i32; 2],
    start: u64,
    timed_start: Option<Activity>,
    report: Report,
}

impl Run {
    fn initialize(&mut self, window: Handle) -> TestResult<()> {
        let (renderer, size) = Renderer::new(self.api, window, &mut self.report.renderer)?;
        self.size = size;
        self.renderer = Some(renderer);
        self.start = unsafe { GetTickCount64() };
        let period = if self.report.timing.is_some() { 1 } else { 16 };
        if unsafe { SetTimer(window, TIMER, period, None) } == 0 {
            return Err("Timer failed".into());
        }
        Ok(())
    }

    fn frame(&mut self) -> TestResult<bool> {
        let elapsed = unsafe { GetTickCount64() }.saturating_sub(self.start);
        let trial = self.report.timing.as_mut();
        let check = match self.report.checks {
            0 => Some(false),
            1 if trial.is_some() || elapsed >= DURATION / 2 => Some(true),
            _ => None,
        };
        let phase = match check {
            Some(false) => 0.,
            Some(true) => 0.5,
            None => match &trial {
                Some(t) => t.len as f32 / COUNT as f32,
                None => elapsed.min(DURATION) as f32 / DURATION as f32,
            },
        };
        let mesh = scene::mesh(phase);
        let renderer = self.renderer.as_ref().ok_or("Missing renderer")?;
        let draw = || renderer.draw(self.api, self.size, &mesh, check);
        if let (Some(t), None) = (trial, check) {
            if t.len == 0 {
                self.timed_start = Activity::snapshot();
            }
            t.measure(draw)?;
            if t.len == COUNT {
                // Dropping the renderer can resolve the last published
                // target. That transfer belongs to teardown, outside timing.
                self.report.timed_activity = self.timed_start.and_then(Activity::since);
            }
            return Ok(t.len == COUNT);
        }
        draw()?;
        let report = &mut self.report;
        report.frames += 1;
        report.elapsed = unsafe { GetTickCount64() }.saturating_sub(self.start);
        report.checks += u32::from(check.is_some());
        Ok(elapsed >= DURATION && check.is_none() && report.checks == 2)
    }
}

unsafe extern "system" fn preview(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        let ptr = GetWindowLongPtrW(window, 16) as *mut Run;
        match msg {
            WM_INITDIALOG => {
                // run() owns this state until the modal loop returns.
                SetWindowLongPtrW(window, 16, lp);
                let state = lp as *mut Run;
                let mode = if (*state).report.timing.is_some() {
                    "Benchmark"
                } else {
                    "DeadOS"
                };
                gui::set_text(
                    window,
                    &format!("{}  -  {mode}  |  Esc to stop", (*state).api.name()),
                );
                if let Err(message) = (*state).initialize(window) {
                    (*state).report.result = message;
                    EndDialog(window, 0);
                }
                1
            }
            WM_TIMER if wp == TIMER && !ptr.is_null() => {
                match (*ptr).frame() {
                    Ok(false) => return 1,
                    Ok(true) => (*ptr).report.result = "Passed".into(),
                    Err(message) => (*ptr).report.result = message,
                }
                EndDialog(window, 1);
                1
            }
            WM_CLOSE | WM_COMMAND if !ptr.is_null() && (msg == WM_CLOSE || wp as u16 == 2) => {
                (*ptr).report.result = "Stopped".into();
                (*ptr).report.cancelled = true;
                EndDialog(window, 0);
                1
            }
            WM_DESTROY if !ptr.is_null() => {
                SetWindowLongPtrW(window, 16, 0);
                KillTimer(window, TIMER);
                (*ptr).renderer.take();
                1
            }
            _ => 0,
        }
    }
}

pub fn run(owner: Handle, api: Api, benchmark: bool) -> Report {
    let mut report = Report::default();
    if benchmark {
        match Timing::new() {
            Ok(t) => report.timing = Some(t),
            Err(message) => {
                report.result = message;
                return report;
            }
        }
    }
    let before = Activity::snapshot();
    if api == Api::Compute {
        report.result = match modern::compute(&mut report) {
            Ok(()) => "Passed".into(),
            Err(reason) => reason,
        };
        report.timed_activity = report.timed_activity.and_then(Activity::since);
    } else {
        report = render(owner, api, report);
    }
    report.activity = before.and_then(Activity::since);
    report
}

fn render(owner: Handle, api: Api, report: Report) -> Report {
    let mut state = Run {
        api,
        renderer: None,
        size: [0; 2],
        start: 0,
        timed_start: None,
        report,
    };
    let status = unsafe {
        DialogBoxParamW(
            GetModuleHandleW(null()),
            101usize as *const u16,
            owner,
            Some(preview),
            (&raw mut state) as isize,
        )
    };
    if status < 0 || state.report.result.is_empty() {
        state.report.result = "Could not run the test window".into();
    }
    state.report
}
