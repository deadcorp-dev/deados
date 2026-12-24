use super::{
    APIS, Api, Page, Report,
    timing::{COUNT, Summary},
};
use crate::{Results, display, system};
use alloc::{
    format,
    string::{String, ToString},
};
use core::fmt::Write;
use win32::{Handle, MB_ICONERROR, comdlg32, files, gui, runtime::string};

fn rate(s: &Summary) -> String {
    format!("{}.{}", s.rate_tenths / 10, s.rate_tenths % 10)
}

fn latency(s: &Summary) -> String {
    let ms = |us: u64| format!("{}.{:03}", us / 1000, us % 1000);
    format!("{} / {} ms", ms(s.median_us), ms(s.p95_us))
}

impl Report {
    fn summary(&self) -> Option<Summary> {
        if !self.passed() {
            return None;
        }
        self.timing.as_ref()?.summary()
    }
    pub fn status(&self) -> &str {
        if self.result.is_empty() {
            "Not run"
        } else {
            &self.result
        }
    }
    fn counts(&self) -> String {
        self.activity.map_or_else(
            || "-".into(),
            |a| format!("{} / {} / {}", a.valid, a.presents, a.rejected),
        )
    }
}

pub fn benchmark_page(reports: &[Report; APIS.len()]) -> Page {
    let rows = core::array::from_fn(|i| {
        let api = APIS[i];
        let r = &reports[i];
        let units = if api == Api::Compute { "/s" } else { " FPS" };
        let value = r.summary().map_or_else(
            || r.status().into(),
            |s| {
                format!(
                    "{}{units}     {}     GPU {}",
                    rate(&s),
                    latency(&s),
                    r.counts()
                )
            },
        );
        (api.name(), value)
    });
    Page {
        groups: [
            "60 frames   -   FPS, median / P95, readbacks / presents / rejected",
            "Additional tests   -   60 frames or 60 compute dispatches with readback",
        ],
        rows,
    }
}

pub(crate) fn text(results: &Results) -> String {
    let mut out = String::from("DeadOS DirectX Diagnostic Tool\r\n");
    for page in [system::page(), display::page()] {
        for (i, (field, value)) in page.rows.into_iter().enumerate() {
            if i % 5 == 0 {
                let _ = write!(out, "\r\n[{}]\r\n", page.groups[i / 5]);
            }
            let _ = write!(
                out,
                "{field} = {}\r\n",
                if value.is_empty() {
                    crate::UNKNOWN
                } else {
                    &value
                }
            );
        }
    }
    out.push_str("\r\n[Method]\r\nGraphics timings include draw and present. They exclude the two validation views, mesh generation and timer waits.\r\nCompute timings include dispatch and staging readback. Input upload and result comparison are excluded.\r\nGPU counts include warm-up. Timed counts cover measured operations only. Readbacks count Intel tiles, VirGL batches or retained color transfers. Presents count direct DXGI or retained surface presents.\r\n");
    for (name, reports) in [
        ("Visual and compute checks", &results.checks),
        ("Benchmark", &results.benchmarks),
    ] {
        for (api, r) in APIS.into_iter().zip(reports) {
            let _ = write!(
                out,
                "\r\n[{name} - {}]\r\nResult = {}\r\n",
                api.name(),
                r.status()
            );
            if r.result.is_empty() {
                continue;
            }
            let _ = write!(out, "GPU activity = {}\r\n", r.gpu_status());
            for (field, value) in r.rows(api).into_iter().skip(1) {
                if r.timing.is_some() && field == "Presentation" {
                    continue;
                }
                let _ = write!(out, "{field} = {value}\r\n");
            }
            if let Some(t) = &r.timing {
                let _ = write!(out, "Completed samples = {} of {COUNT}\r\n", t.len);
            }
            if let Some(s) = r.summary() {
                let units = if api == Api::Compute {
                    "Dispatches/sec"
                } else {
                    "Render FPS"
                };
                let _ = write!(
                    out,
                    "{units} = {}\r\nMedian / P95 = {}\r\nTotal measured = {} us\r\n",
                    rate(&s),
                    latency(&s),
                    s.total_us
                );
            }
            for (label, data) in [("GPU", r.activity), ("Timed GPU", r.timed_activity)] {
                if let Some(a) = data {
                    let _ = write!(
                        out,
                        "{label} readbacks = {}\r\n{label} presents = {}\r\n{label} rejected = {}\r\n",
                        a.valid, a.presents, a.rejected
                    );
                }
            }
        }
    }
    out
}

pub(crate) fn csv(results: &Results) -> String {
    let mut out = String::from(
        "build,test,api,result,renderer,path,checks_passed,compute_advertised,samples,operations_per_second,median_us,p95_us,total_us,gpu_readbacks,gpu_rejected,timed_gpu_readbacks,timed_gpu_rejected,gpu_activity,gpu_presents,timed_gpu_presents\r\n",
    );
    let build = option_env!("DEADOS_RELEASE_ID").unwrap_or(crate::UNKNOWN);
    for (name, reports) in [
        ("check", &results.checks),
        ("benchmark", &results.benchmarks),
    ] {
        for (api, r) in APIS.into_iter().zip(reports) {
            let stats = r.summary();
            let counts = |a: Option<super::Activity>| {
                a.map_or_else(|| ",".into(), |v| format!("{},{}", v.valid, v.rejected))
            };
            let (checks, advertised) = if let Some((n, flag)) = r.compute {
                (n.to_string(), flag.to_string())
            } else if r.frames > 0 {
                (r.checks.to_string(), String::new())
            } else {
                Default::default()
            };
            let measurements = stats.map_or_else(
                || ",,,".into(),
                |s| format!("{},{},{},{}", rate(&s), s.median_us, s.p95_us, s.total_us),
            );
            let samples = r
                .timing
                .as_ref()
                .map_or_else(String::new, |t| t.len.to_string());
            for value in [build, name, api.name(), r.status(), &r.renderer, &r.path()] {
                let _ = write!(out, "\"{}\",", value.replace('"', "\"\""));
            }
            let _ = write!(
                out,
                "{checks},{advertised},{samples},{measurements},{},{},{},{},{}\r\n",
                counts(r.activity),
                counts(r.timed_activity),
                r.gpu_status(),
                r.activity
                    .map(|a| a.presents.to_string())
                    .unwrap_or_default(),
                r.timed_activity
                    .map(|a| a.presents.to_string())
                    .unwrap_or_default()
            );
        }
    }
    out
}

pub fn save(window: Handle, results: &Results) {
    let initial = if files::attributes(&[68, 58, 92]) != files::INVALID_ATTRIBUTES {
        r"D:\dxdiag.txt"
    } else {
        r"C:\dxdiag.txt"
    };
    let Some(path) = comdlg32::pick(
        window,
        "Save Results (type .csv for spreadsheet data)",
        "Diagnostic reports (*.txt, *.csv)\0*.txt;*.csv\0",
        &initial.encode_utf16().collect::<alloc::vec::Vec<_>>(),
        true,
        "txt",
    ) else {
        return;
    };
    let filename = string(&path);
    let data = if filename.to_ascii_lowercase().ends_with(".csv") {
        csv(results)
    } else {
        text(results)
    };
    if let Err(code) = files::replace(&path, data.as_bytes()) {
        gui::alert(
            window,
            "Save Results",
            &format!("Could not save {filename} (error {code})."),
            MB_ICONERROR,
        );
    }
}
