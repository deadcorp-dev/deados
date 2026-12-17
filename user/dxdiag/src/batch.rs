//! Unattended runs use the same visible presentation windows as the dialog.
//! The caller can capture stdout or inspect the process exit flags.
use crate::{
    Results,
    graphics::{self, APIS, Api},
};
use alloc::{format, string::String, vec::Vec};
use core::ptr::null_mut;
use win32::{
    DeleteFileW, FlushFileBuffers, GetCurrentProcessId, GetLastError, GetStdHandle, GetTickCount64,
    OutputDebugStringA, command, files, runtime::OwnedHandle,
};

const FAILED: u32 = 1;
const GPU_WARNING: u32 = 2;
const STOPPED: u32 = 4;
const FILE_ERROR: u32 = 8;
const INVALID_ARGS: u32 = 16;

fn log(message: &str) {
    let line = format!("dxdiag {message}\r\n\0");
    // stdout is borrowed and may be absent when launched from the desktop.
    unsafe {
        OutputDebugStringA(line.as_ptr());
        let stdout = GetStdHandle(-11i32 as u32);
        if !stdout.is_null() && stdout as isize != -1 {
            let _ = files::write_all(stdout, &line.as_bytes()[..line.len() - 1]);
        }
    }
}

struct Options {
    checks: bool,
    benchmarks: bool,
    api: Option<Api>,
    prefix: Option<String>,
}

fn parse(mut args: &[u16]) -> Option<Options> {
    let (mode, used) = command::argument(args);
    args = &args[used..];
    let (checks, benchmarks) = match String::from_utf16(&mode)
        .ok()?
        .to_ascii_lowercase()
        .as_str()
    {
        "/auto" => (true, true),
        "/test" => (true, false),
        "/benchmark" => (false, true),
        _ => return None,
    };
    let mut api = None;
    let mut prefix = None;
    while !args.is_empty() {
        let (flag, used) = command::argument(args);
        let (value, n) = command::argument(&args[used..]);
        args = &args[used + n..];
        let value = String::from_utf16(&value).ok()?;
        match String::from_utf16(&flag)
            .ok()?
            .to_ascii_lowercase()
            .as_str()
        {
            "/api" if api.is_none() => {
                api = Some(match value.to_ascii_lowercase().as_str() {
                    "d3d9" => Api::D3D9,
                    "d3d9i" => Api::D3D9Indexed,
                    "gl" | "opengl" => Api::Gl,
                    "gl2" | "gl2.0" => Api::Gl20,
                    "gl3" | "gl3.0" => Api::Gl30,
                    "gl3.1" => Api::Gl31,
                    "d3d10" => Api::D3D10,
                    "d3d10.1" => Api::D3D101,
                    "d3d11" => Api::D3D11,
                    "compute" => Api::Compute,
                    _ => return None,
                });
            }
            "/out" if prefix.is_none() => {
                let leaf = value.rsplit(['\\', '/', ':']).next()?;
                if value.starts_with('/')
                    || matches!(leaf, "" | "." | "..")
                    || value.contains(['"', '*', '?'])
                {
                    return None;
                }
                prefix = Some(value);
            }
            _ => return None,
        }
    }
    Some(Options {
        checks,
        benchmarks,
        api,
        prefix,
    })
}

// Reserve both paths before running. CREATE_NEW keeps previous results intact.
// On failure remove only the incomplete files created by this invocation.
struct Output {
    name: String,
    file: Option<OwnedHandle>,
}

impl Output {
    fn create(name: String) -> Result<Self, u32> {
        let path: Vec<_> = name.encode_utf16().collect();
        let file = files::open(&path, files::WRITE, 0, files::CREATE_NEW)?;
        Ok(Self {
            name,
            file: Some(file),
        })
    }

    fn finish(mut self, data: &str) -> Result<(), u32> {
        let handle = self.file.as_ref().unwrap().raw();
        files::write_all(handle, data.as_bytes())?;
        if unsafe { FlushFileBuffers(handle) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        drop(self.file.take());
        log(&format!("saved {}", self.name));
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            drop(file);
            let name = win32::runtime::wide(&self.name);
            unsafe { DeleteFileW(name.as_ptr()) };
        }
    }
}

fn reserve(prefix: &str) -> Result<[Output; 2], u32> {
    Ok([
        Output::create(format!("{prefix}.txt"))?,
        Output::create(format!("{prefix}.csv"))?,
    ])
}

pub fn run(args: &[u16], results: &mut Results) -> u32 {
    let Some(options) = parse(args) else {
        log(
            "usage: dxdiag /auto|/test|/benchmark [/api d3d9|d3d9i|gl|gl2|gl3|gl3.1|d3d10|d3d10.1|d3d11|compute] [/out prefix]",
        );
        return INVALID_ARGS;
    };
    let prefix = options.prefix.unwrap_or_else(|| {
        let root = if files::attributes(&[68, 58, 92]) != files::INVALID_ATTRIBUTES {
            'D'
        } else {
            'C'
        };
        let (ticks, pid) = unsafe { (GetTickCount64(), GetCurrentProcessId()) };
        format!(r"{root}:\dxdiag-{ticks}-{pid}")
    });
    let [txt, csv] = match reserve(&prefix) {
        Ok(pair) => pair,
        Err(code) => {
            log(&format!(
                "cannot create reports for {prefix} (error {code})"
            ));
            return FILE_ERROR;
        }
    };

    let mut flags = 0;
    'suite: for (enabled, benchmark, output) in [
        (options.checks, false, &mut results.checks),
        (options.benchmarks, true, &mut results.benchmarks),
    ] {
        if !enabled {
            continue;
        }
        let kind = if benchmark { "benchmark" } else { "check" };
        for (api, slot) in APIS.into_iter().zip(output) {
            if options.api.is_some_and(|selected| selected != api) {
                continue;
            }
            *slot = graphics::run(null_mut(), api, benchmark);
            log(&format!(
                "{kind} {} | {} | {}",
                api.name(),
                slot.status(),
                slot.gpu_status()
            ));
            if slot.stopped() {
                flags |= STOPPED;
                break 'suite;
            }
            if !slot.passed() {
                flags |= FAILED;
            } else if !slot.has_gpu_readbacks() {
                flags |= GPU_WARNING;
            }
        }
    }
    for (file, data) in [
        (txt, graphics::text(results)),
        (csv, graphics::csv(results)),
    ] {
        if let Err(code) = file.finish(&data) {
            log(&format!("write failed (error {code})"));
            flags |= FILE_ERROR;
        }
    }
    log(&format!("exit flags {flags}"));
    flags
}
