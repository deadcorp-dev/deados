//! Fixed development jobs. One child at a time, no shell interpolation.
use super::*;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn TerminateProcess(process: H, code: u32) -> i32;
    fn PeekNamedPipe(
        pipe: H,
        data: *mut u8,
        len: u32,
        read: *mut u32,
        available: *mut u32,
        remaining: *mut u32,
    ) -> i32;
    fn GetTickCount64() -> u64;
}
const CANCELLED: u32 = 1223;
const TIMEOUT: u32 = 1460;
const RUSTC: &[u8] = br"C:\rust\bin\rustc.exe";
const CMD: &[u8] = br"C:\Windows\System32\cmd.exe";

fn poll(link: &mut Link, output: &[u8]) -> Result<bool> {
    link.send(b'O', output)?;
    let mut reply = [0; 4094];
    loop {
        match link.receive(&mut reply)? {
            (b'C', b"") => return Ok(true),
            (b'R', b"") => return Ok(false),
            (b'L', arg) => diagnostics::log(link, arg)?,
            _ => return Err(PROTOCOL),
        }
    }
}

fn stop(process: H, code: u32) -> Result<()> {
    unsafe {
        if WaitForSingleObject(process, 0) != 0
            && TerminateProcess(process, code) == 0
            && WaitForSingleObject(process, 0) != 0
        {
            return Err(GetLastError());
        }
        if WaitForSingleObject(process, 5000) != 0 {
            return Err(TIMEOUT);
        }
    }
    Ok(())
}

fn supervise(link: &mut Link, process: H, pipe: H) -> Result<u32> {
    let mut data = [0; MAX];
    let start = unsafe { GetTickCount64() };
    let mut last = None;
    let mut done = false;
    loop {
        let now = unsafe { GetTickCount64() };
        if now.wrapping_sub(start) >= 300000 {
            stop(process, TIMEOUT)?;
            return Ok(TIMEOUT);
        }
        let mut available = 0;
        if unsafe {
            PeekNamedPipe(
                pipe,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut available,
                ptr::null_mut(),
            )
        } == 0
        {
            let code = unsafe { GetLastError() };
            if code != 109 {
                return Err(code);
            }
        }
        let mut n = 0;
        if available != 0 {
            if unsafe {
                ReadFile(
                    pipe,
                    data.as_mut_ptr(),
                    available.min(MAX as u32),
                    &mut n,
                    0,
                )
            } == 0
            {
                return Err(unsafe { GetLastError() });
            }
        }
        if n > 0 || last.is_none_or(|t| now.wrapping_sub(t) >= 200) {
            if poll(link, &data[..n as usize])? {
                stop(process, CANCELLED)?;
                return Ok(CANCELLED);
            }
            last = Some(now);
        }
        if done && n == 0 {
            let mut code = 0;
            if unsafe { GetExitCodeProcess(process, &mut code) } == 0 {
                return Err(unsafe { GetLastError() });
            }
            return Ok(code);
        }
        match unsafe { WaitForSingleObject(process, if n == 0 { 40 } else { 0 }) } {
            0 => done = true,
            258 => {}
            _ => return Err(unsafe { GetLastError() }),
        }
    }
}

fn child(link: &mut Link, program: &[u8], args: &[u8]) -> Result<u32> {
    let mut cmd = [0u16; 512];
    if program.len() + args.len() + 4 > cmd.len() {
        return Err(206);
    }
    for (out, &b) in cmd
        .iter_mut()
        .zip(b"\"".iter().chain(program).chain(b"\" ").chain(args))
    {
        *out = b as u16;
    }
    let mut dir = [0u16; 512];
    for (out, &b) in dir.iter_mut().zip(br"D:\DLAB") {
        *out = b as u16;
    }
    dir[0] = files::drive() as u16;
    let (process, pipe) = spawn_redirected(&mut cmd, &dir, false)?;
    let result = supervise(link, process.0, pipe.0);
    if result.is_err() {
        stop(process.0, CANCELLED)?;
    }
    result
}

pub(super) fn run(link: &mut Link, job: &[u8]) -> Result<()> {
    let code = match job {
        b"gpu-compare" => {
            // Fixed benchmark and arguments on the selected work volume.
            let mut path = *br"D:\DLAB\exchange\gen6\bench.exe";
            path[0] = files::drive();
            child(link, &path, b"/compare")?
        }
        b"rustc" => child(link, RUSTC, b"--version")?,
        b"net" => child(link, CMD, b"/c netdiag")?,
        b"wlan" => child(link, CMD, b"/c netdiag /wlan")?,
        b"wlan-handshake" => if !handshake_check() {
            13
        } else if poll(
            link,
            b"Synthetic WPA2 handshake passed. Intel framing and CCMP passed. No radio access.\r\n",
        )? {
            CANCELLED
        } else {
            0
        },
        b"wlan-report" => child(link, CMD, b"/c netdiag /wlan /report")?,
        b"wlan-setup" => child(link, CMD, b"/c netdiag /wlan /test 2")?,
        b"wlan-listen-2g" => child(link, CMD, b"/c netdiag /wlan /listen 2.4")?,
        b"wlan-listen-5g" => child(link, CMD, b"/c netdiag /wlan /listen 5")?,
        _ if job.starts_with(b"wlan-find ")
            || job.starts_with(b"wlan-station ")
            || job.starts_with(b"wlan-link ")
            || job.starts_with(b"wlan-auth ")
            || job.starts_with(b"wlan-assoc ")
            || job.starts_with(b"wlan-eapol ") =>
        {
            const FIND: &[u8] = b"/c netdiag /wlan /find ";
            const STATION: &[u8] = b"/c netdiag /wlan /station ";
            let (prefix, hex) = if let Some(hex) = job.strip_prefix(b"wlan-station ") {
                (STATION, hex)
            } else if let Some(hex) = job.strip_prefix(b"wlan-link ") {
                (b"/c netdiag /wlan /link ".as_slice(), hex)
            } else if let Some(hex) = job.strip_prefix(b"wlan-auth ") {
                (b"/c netdiag /wlan /auth ".as_slice(), hex)
            } else if let Some(hex) = job.strip_prefix(b"wlan-assoc ") {
                (b"/c netdiag /wlan /assoc ".as_slice(), hex)
            } else if let Some(hex) = job.strip_prefix(b"wlan-eapol ") {
                (b"/c netdiag /wlan /eapol ".as_slice(), hex)
            } else {
                (FIND, job.strip_prefix(b"wlan-find ").ok_or(INVALID)?)
            };
            if !(2..=64).contains(&hex.len())
                || hex.len() % 2 != 0
                || !hex.iter().all(u8::is_ascii_hexdigit)
                || hex.iter().all(|&b| b == b'0')
            {
                return Err(INVALID);
            }
            let mut args = [0; STATION.len() + 64];
            let end = prefix.len() + hex.len();
            args[..prefix.len()].copy_from_slice(prefix);
            args[prefix.len()..end].copy_from_slice(hex);
            child(link, CMD, &args[..end])?
        }
        b"scan iwl6300" | b"test gen6" => {
            // Start the same agent image in worker mode. Its private command
            // line and the DLL path never come from the peer.
            let mut path = [0u16; 240];
            let n = unsafe { GetModuleFileNameW(0, path.as_mut_ptr(), 240) } as usize;
            if n == 0 || n >= path.len() {
                return Err(206);
            }
            let mut program = [0; 240];
            for (dst, &c) in program.iter_mut().zip(&path[..n]) {
                if !(32..127).contains(&c) || c == 34 {
                    return Err(INVALID);
                }
                *dst = c as u8;
            }
            let mode = if job == b"test gen6" { b"gen6-worker" } else { b"wlan-worker" };
            child(link, &program[..n], mode)?
        }
        b"build gen6" => {
            let args = br"--edition=2024 -Cpanic=abort -O --cfg gen6_worker --emit=obj src\gen6\driver.rs -o out\gen6.obj";
            let code = child(link, RUSTC, args)?;
            if code == 0 {
                let args = br"-flavor link /dll /noentry /nodefaultlib /export:Gen6VisibleV1 /base:0x1d9000000 /out:out\gen6.dll out\gen6.obj";
                child(link, br"C:\rust\bin\rust-lld.exe", args)?
            } else {
                code
            }
        }
        b"build iwl6300" => {
            let args = br"--edition=2024 -Cpanic=abort -O --cfg wlan_probe --emit=obj src\iwl6300\driver.rs -o out\driver.obj";
            let code = child(link, RUSTC, args)?;
            if code == 0 {
                let args = br"-flavor link /dll /noentry /nodefaultlib /export:DriverDispatch /export:DriverDiscover /base:0x1d8000000 /out:out\driver.dll out\driver.obj";
                child(link, br"C:\rust\bin\rust-lld.exe", args)?
            } else {
                code
            }
        }
        b"test iwl6300" => child(link, br"C:\reload.exe", b"-t")?,
        _ => {
            let name = job.strip_prefix(b"build ").ok_or(INVALID)?;
            if !files::valid(name) || !name.ends_with(b".rs") {
                return Err(INVALID);
            }
            let mut args = [0; 360];
            let mut n = 0;
            for &b in br#"--edition=2024 -Cpanic=abort -O --emit=obj "src\"#
                .iter()
                .chain(name)
                .chain(br#"" -o out\work.obj"#)
            {
                args[n] = if b == b'/' { 92 } else { b };
                n += 1;
            }
            child(link, RUSTC, &args[..n])?
        }
    };
    link.send(b'K', &code.to_le_bytes())
}
