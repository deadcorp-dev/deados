//! Private development image. Run unmodified probes and check each
//! child's diagnostics against the Windows results embedded at build time.
#![no_std]
#![no_main]
use core::ffi::CStr;
use core::ptr::{null, null_mut};
use win32::*;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn DeadosLabRead(op: u32, cursor: u64, out: *mut u8, size: u32) -> u64;
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}

struct Probe {
    expected: &'static [u8],
    intel: u64,
    fallback: u64,
    cursor: u64,
    line: [u8; 160],
    used: usize,
    valid: bool,
}

impl Probe {
    fn coverage(&self, bit: u64) -> &'static str {
        // A successful sampler must also complete a varying-alpha
        // request. Failure retires the sampler on its first draw.
        let base = bit;
        let bit = if (1 << 12..1 << 18).contains(&bit) {
            bit | (bit << 6)
        } else {
            bit
        };
        match (self.valid, self.intel & bit, self.fallback & bit) {
            (false, ..) => "probe incomplete",
            (_, i, 0) if i == bit => "Intel Gen6",
            (_, 0, f) if f & base == base => "CPU fallback",
            (_, i, f) if i != 0 && f != 0 => "Intel + CPU",
            (_, i, f) if i | f != 0 => "alpha missing",
            (_, 0, 0) if bit == 1 << 29 && self.fallback & (3 << 27) == 3 << 27 => {
                "CPU (no integer)"
            }
            _ => "no result",
        }
    }

    fn event(&mut self, pid: u32) {
        let line = self.line[..self.used].trim_ascii();
        let Some(mut text) = line.strip_prefix(b"deados: debug A pid=") else {
            return;
        };
        let mut id = 0u32;
        while let [digit @ b'0'..=b'9', rest @ ..] = text {
            id = id
                .saturating_mul(10)
                .saturating_add(u32::from(*digit - b'0'));
            text = rest;
        }
        if id != pid {
            return;
        }
        let Some(payload) = text
            .strip_prefix(b" \"")
            .and_then(|s| s.strip_suffix(b"\""))
        else {
            return;
        };
        if let Some(path) = payload.strip_prefix(b"coverage ") {
            for (api, bit) in [(b"GL ".as_slice(), 1), (b"D3D9 ", 2), (b"D3D ", 4)] {
                match path.strip_prefix(api) {
                    Some(b"block fetch Gen6 readback") if bit == 4 => self.intel |= 1 << 43,
                    Some(b"block fetch software fallback") if bit == 4 => self.fallback |= 1 << 43,
                    Some(b"pixel Gen6 readback") => self.intel |= bit << 51,
                    Some(b"pixel software fallback") => self.fallback |= bit << 51,
                    Some(b"multi Gen6 readback") => self.intel |= bit << 47,
                    Some(b"multi software fallback") => self.fallback |= bit << 47,
                    Some(b"depth fetch Gen6 readback") if bit == 1 => self.intel |= 1 << 54,
                    Some(b"depth fetch software fallback") if bit == 1 => self.fallback |= 1 << 54,
                    Some(b"shadow fetch Gen6 readback") if bit == 1 => self.intel |= 1 << 55,
                    Some(b"shadow fetch software fallback") if bit == 1 => self.fallback |= 1 << 55,
                    Some(b"srgb Gen6 readback") => self.intel |= bit << 44,
                    Some(b"srgb software fallback") => self.fallback |= bit << 44,
                    Some(b"blocks Gen6 readback") => self.intel |= bit << 40,
                    Some(b"blocks software fallback") => self.fallback |= bit << 40,
                    Some(b"fetch Gen6 readback") if bit == 4 => self.intel |= 1 << 39,
                    Some(b"fetch software fallback") if bit == 4 => self.fallback |= 1 << 39,
                    Some(b"raw Gen6 readback") if bit == 4 => self.intel |= 1 << 29,
                    Some(b"raw software fallback") if bit == 4 => self.fallback |= 1 << 29,
                    Some(b"float Gen6 readback") if bit == 4 => self.intel |= 1 << 50,
                    Some(b"float software fallback") if bit == 4 => self.fallback |= 1 << 50,
                    Some(b"pair Gen6 readback") if bit == 4 => self.intel |= 1 << 28,
                    Some(b"pair software fallback") if bit == 4 => self.fallback |= 1 << 28,
                    Some(b"words Gen6 readback") if bit == 4 => self.intel |= 1 << 27,
                    Some(b"words software fallback") if bit == 4 => self.fallback |= 1 << 27,
                    Some(b"reduce Gen6 readback") => self.intel |= bit << 36,
                    Some(b"reduce software fallback") => self.fallback |= bit << 36,
                    Some(b"mip Gen6 readback") => self.intel |= bit << 33,
                    Some(b"mip software fallback") => self.fallback |= bit << 33,
                    Some(b"project linear Gen6 readback") => self.intel |= bit << 30,
                    Some(b"project linear software fallback") => self.fallback |= bit << 30,
                    Some(b"project Gen6 readback") => self.intel |= bit << 24,
                    Some(b"project software fallback") => self.fallback |= bit << 24,
                    Some(b"linear alpha Gen6 readback") => self.intel |= bit << 21,
                    Some(b"linear alpha software fallback") => self.fallback |= bit << 21,
                    Some(b"texture alpha Gen6 readback") => self.intel |= bit << 18,
                    Some(b"texture alpha software fallback") => self.fallback |= bit << 18,
                    Some(b"linear Gen6 readback") => self.intel |= bit << 15,
                    Some(b"linear software fallback") => self.fallback |= bit << 15,
                    Some(b"texture Gen6 readback") => self.intel |= bit << 12,
                    Some(b"texture software fallback") => self.fallback |= bit << 12,
                    Some(b"affine Gen6 readback") => self.intel |= bit << 9,
                    Some(b"affine software fallback") => self.fallback |= bit << 9,
                    Some(b"raster Gen6 readback") => self.intel |= bit << 6,
                    Some(b"raster software fallback") => self.fallback |= bit << 6,
                    Some(b"Gen6 readback") => self.intel |= bit,
                    Some(b"canvas Gen6 readback") => self.intel |= bit << 3,
                    Some(b"canvas software fallback") => self.fallback |= bit << 3,
                    Some(b"software fallback") => self.fallback |= bit,
                    _ => {}
                }
            }
        } else if let Some(result) = payload.strip_suffix(b"\\n") {
            let Some(end) = self.expected.iter().position(|&x| x == b'\n') else {
                self.valid = false;
                return;
            };
            self.valid &= self.expected[..end].trim_ascii() == result;
            self.expected = &self.expected[end + 1..];
        }
    }

    fn drain(&mut self, pid: u32) {
        let mut bytes = [0; 2048];
        for _ in 0..64 {
            // SAFETY: private LAB_LOG returns the actual start followed by
            // at most the remaining capacity of this writable buffer.
            let n = unsafe { DeadosLabRead(1, self.cursor, bytes.as_mut_ptr(), bytes.len() as u32) }
                as usize;
            if !(8..=bytes.len()).contains(&n) {
                self.valid = false;
                return;
            }
            let start = u64::from_le_bytes(bytes[..8].try_into().unwrap());
            if self.cursor != u64::MAX && self.cursor != start {
                self.valid = false;
                self.used = 0;
            }
            self.cursor = start + (n - 8) as u64;
            for &b in &bytes[8..n] {
                if b == b'\n' {
                    if self.used < self.line.len() {
                        self.event(pid);
                    }
                    self.used = 0;
                } else if self.used < self.line.len() {
                    self.line[self.used] = b;
                    self.used += 1;
                }
            }
            if n < bytes.len() {
                return;
            }
        }
        self.valid = false;
    }
}

fn run(path: &CStr, expected: &'static [u8]) -> Probe {
    let mut p = Probe {
        expected,
        intel: 0,
        fallback: 0,
        cursor: u64::MAX,
        line: [0; 160],
        used: 0,
        valid: true,
    };
    p.drain(0);
    let mut child = ProcessInformation::new();
    // SAFETY: fixed absolute executable names on the read-only boot volume.
    // The launcher owns both handles after a successful creation.
    unsafe {
        if CreateProcessA(
            path.as_ptr().cast(),
            null_mut(),
            null(),
            null(),
            0,
            0,
            null(),
            null(),
            &StartupInfoA::new(),
            &mut child,
        ) == 0
        {
            p.valid = false;
            return p;
        }
        CloseHandle(child.thread);
        let mut finished = false;
        for _ in 0..2400 {
            let status = WaitForSingleObject(child.process, 100);
            p.drain(child.process_id);
            if status != 258 {
                let mut code = 1;
                finished =
                    status == 0 && GetExitCodeProcess(child.process, &mut code) != 0 && code == 0;
                break;
            }
        }
        CloseHandle(child.process);
        p.valid &= finished && p.expected.is_empty();
    }
    p
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        OutputDebugStringA(c"GPU suite started".as_ptr().cast());
    }
    let fb = run(c"C:\\fbo.exe", include_bytes!(env!("FBO_EXPECTED")));
    let gl = run(c"C:\\gl.exe", include_bytes!(env!("GL_EXPECTED")));
    let d3d = run(c"C:\\d3d.exe", include_bytes!(env!("D3D_EXPECTED")));
    // GL, D3D9, D3D bits repeat for compact, canvas, signed, affine and textured draws.
    const SHARED_GL: u64 = 1
        | (1 << 3)
        | (1 << 6)
        | (1 << 12)
        | (1 << 15)
        | (1 << 18)
        | (1 << 21)
        | (1 << 24)
        | (1 << 30)
        | (1 << 33)
        | (1 << 36);
    const GL_PATHS: u64 = SHARED_GL | (1 << 40) | (1 << 44);
    const FB_PATHS: u64 = SHARED_GL | (1 << 9) | (1 << 44) | (1 << 47) | (1 << 51) | (3 << 54);
    const D3D_PATHS: u64 = 6
        | (6 << 3)
        | (6 << 6)
        | (6 << 9)
        | (6 << 12)
        | (6 << 15)
        | (6 << 18)
        | (6 << 21)
        | (6 << 24)
        | (1 << 27)
        | (1 << 28)
        | (1 << 29)
        | (6 << 30)
        | (6 << 33)
        | (6 << 36)
        | (1 << 39)
        | (6 << 40)
        | (1 << 43)
        | (6 << 44)
        | (6 << 47)
        | (1 << 50)
        | (6 << 51);
    // If the device rejects an earlier constant-alpha request the
    // renderer will never submit the later alpha ramp. The ordered
    // pixel checks must still pass and all base fallbacks must occur.
    let software = |p: &Probe, required: u64| {
        // The raw probe follows both structured formats. Rejection of
        // both retires their callbacks before the raw dispatch.
        let base = required & !(63 << 18 | 1 << 29);
        p.fallback & base == base && p.fallback & !required == 0
    };
    let (message, code) = if !fb.valid || !gl.valid || !d3d.valid {
        (c"Graphics verification incomplete", 1)
    } else if fb.intel == FB_PATHS
        && gl.intel == GL_PATHS
        && d3d.intel == D3D_PATHS
        && (fb.fallback | gl.fallback | d3d.fallback) == 0
    {
        (c"Intel graphics and compute checks passed", 0)
    } else if software(&fb, FB_PATHS)
        && software(&gl, GL_PATHS)
        && software(&d3d, D3D_PATHS)
        && (fb.intel | gl.intel | d3d.intel) == 0
    {
        (c"Graphics checks passed using software fallback", 2)
    } else {
        (c"Graphics passed with mixed or missing coverage", 3)
    };
    show(&fb, &gl, &d3d, message, code)
}

// Keep the report and its slice table off the frame holding the probes.
// This freestanding executable has no CRT stack probe.
#[inline(never)]
fn show(fb: &Probe, gl: &Probe, d3d: &Probe, message: &CStr, code: u32) -> ! {
    let mut report = [0u8; 2048];
    format_report(&mut report, fb, gl, d3d, message);
    unsafe {
        OutputDebugStringA(message.as_ptr().cast());
        MessageBoxA(
            null_mut(),
            report.as_ptr(),
            c"DeadOS graphics checks".as_ptr().cast(),
            0,
        );
        ExitProcess(code)
    }
}

#[inline(never)]
fn format_report(report: &mut [u8], fb: &Probe, gl: &Probe, d3d: &Probe, message: &CStr) {
    let mut used = 0;
    for part in [
        message.to_bytes(),
        b"\n32x32 triangle coverage\nOpenGL window   ",
        gl.coverage(1).as_bytes(),
        b"\nOpenGL framebuffer   ",
        fb.coverage(1).as_bytes(),
        b"\nDirect3D 9   ",
        d3d.coverage(2).as_bytes(),
        b"\nDirect3D 10/11   ",
        d3d.coverage(4).as_bytes(),
        b"\n64x64 triangle coverage\nOpenGL window   ",
        gl.coverage(8).as_bytes(),
        b"\nOpenGL framebuffer   ",
        fb.coverage(8).as_bytes(),
        b"\nDirect3D 9   ",
        d3d.coverage(16).as_bytes(),
        b"\nDirect3D 10/11   ",
        d3d.coverage(32).as_bytes(),
        b"\nSigned raster tiles\nOpenGL window   ",
        gl.coverage(64).as_bytes(),
        b"\nOpenGL framebuffer   ",
        fb.coverage(64).as_bytes(),
        b"\nDirect3D 9   ",
        d3d.coverage(128).as_bytes(),
        b"\nDirect3D 10/11   ",
        d3d.coverage(256).as_bytes(),
        b"\nAffine RGB shading\nOpenGL framebuffer   ",
        fb.coverage(512).as_bytes(),
        b"\nD3D9 / D3D10/11   ",
        d3d.coverage(1024).as_bytes(),
        b" / ",
        d3d.coverage(2048).as_bytes(),
        b"\nSampling with alpha (nearest / bilinear)\nOpenGL fixed function   ",
        gl.coverage(4096).as_bytes(),
        b" / ",
        gl.coverage(32768).as_bytes(),
        b"\nOpenGL GLSL   ",
        fb.coverage(4096).as_bytes(),
        b" / ",
        fb.coverage(32768).as_bytes(),
        b"\nDirect3D 9   ",
        d3d.coverage(8192).as_bytes(),
        b" / ",
        d3d.coverage(65536).as_bytes(),
        b"\nDirect3D 10/11   ",
        d3d.coverage(16384).as_bytes(),
        b" / ",
        d3d.coverage(131072).as_bytes(),
        b"\nPerspective sampling (nearest / bilinear)\nOpenGL fixed function   ",
        gl.coverage(1 << 24).as_bytes(),
        b" / ",
        gl.coverage(1 << 30).as_bytes(),
        b"\nOpenGL GLSL   ",
        fb.coverage(1 << 24).as_bytes(),
        b" / ",
        fb.coverage(1 << 30).as_bytes(),
        b"\nDirect3D 9   ",
        d3d.coverage(2 << 24).as_bytes(),
        b" / ",
        d3d.coverage(2 << 30).as_bytes(),
        b"\nDirect3D 10/11   ",
        d3d.coverage(4 << 24).as_bytes(),
        b" / ",
        d3d.coverage(4 << 30).as_bytes(),
        b"\nMipmaps (sample / generate)\nOpenGL fixed function   ",
        gl.coverage(1 << 33).as_bytes(),
        b" / ",
        gl.coverage(1 << 36).as_bytes(),
        b"\nOpenGL GLSL   ",
        fb.coverage(1 << 33).as_bytes(),
        b" / ",
        fb.coverage(1 << 36).as_bytes(),
        b"\nDirect3D 9   ",
        d3d.coverage(2 << 33).as_bytes(),
        b" / ",
        d3d.coverage(2 << 36).as_bytes(),
        b"\nDirect3D 10/11   ",
        d3d.coverage(4 << 33).as_bytes(),
        b" / ",
        d3d.coverage(4 << 36).as_bytes(),
        b"\nDepth reads (raw / shadow)   ",
        fb.coverage(1 << 54).as_bytes(),
        b" / ",
        fb.coverage(1 << 55).as_bytes(),
        b"\nBC (GL / 9 / 10-11)   ",
        gl.coverage(1 << 40).as_bytes(),
        b" / ",
        d3d.coverage(2 << 40).as_bytes(),
        b" / ",
        d3d.coverage(4 << 40).as_bytes(),
        b"\nsRGB (GL window / FBO)   ",
        gl.coverage(1 << 44).as_bytes(),
        b" / ",
        fb.coverage(1 << 44).as_bytes(),
        b"\nsRGB (D3D9 / D3D10/11)   ",
        d3d.coverage(2 << 44).as_bytes(),
        b" / ",
        d3d.coverage(4 << 44).as_bytes(),
        b"\nTextures (GL / 9 / 10-11)   ",
        fb.coverage(1 << 47).as_bytes(),
        b" / ",
        d3d.coverage(2 << 47).as_bytes(),
        b" / ",
        d3d.coverage(4 << 47).as_bytes(),
        b"\nPixel math (GL / 9 / 10-11)   ",
        fb.coverage(1 << 51).as_bytes(),
        b" / ",
        d3d.coverage(2 << 51).as_bytes(),
        b" / ",
        d3d.coverage(4 << 51).as_bytes(),
        b"\nDirectCompute 4.x scalar integers   ",
        d3d.coverage(1 << 27).as_bytes(),
        b"\nVectors (integer / float)   ",
        d3d.coverage(1 << 28).as_bytes(),
        b" / ",
        d3d.coverage(1 << 50).as_bytes(),
        b"\nRaw buffer writes   ",
        d3d.coverage(1 << 29).as_bytes(),
        b"\nTexture loads (RGBA / BC)   ",
        d3d.coverage(1 << 39).as_bytes(),
        b" / ",
        d3d.coverage(1 << 43).as_bytes(),
    ] {
        if used + part.len() >= report.len() {
            unsafe {
                OutputDebugStringA(c"GPU report too long".as_ptr().cast());
                ExitProcess(1)
            }
        }
        report[used..used + part.len()].copy_from_slice(part);
        used += part.len();
    }
}
