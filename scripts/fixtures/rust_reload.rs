//! Single-threaded development host. Load a candidate at a new path and
//! validate it before retiring the working receiver.
use super::{GetLastError, GetModuleFileNameW, launch, rust_driver_abi::*, trace};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadLibraryExW(path: *const u16, file: usize, flags: u32) -> usize;
    fn FreeLibrary(module: usize) -> i32;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
    fn GetCurrentDirectoryW(capacity: u32, buffer: *mut u16) -> u32;
    fn GetModuleHandleW(name: *const u16) -> usize;
}

struct Receiver {
    module: usize,
    dispatch: Dispatch,
}

impl Receiver {
    fn open(name: &str, request: &mut Request) -> Result<Self, u32> {
        let mut path = [0u16; 512];
        let n = unsafe { GetModuleFileNameW(0, path.as_mut_ptr(), 512) } as usize;
        if n == 0 || n >= path.len() {
            return Err(206);
        }
        let dir = path[..n].iter().rposition(|&x| x == 92).ok_or(3u32)? + 1;
        if dir + name.len() >= path.len() {
            return Err(206);
        }
        if super::scratch() {
            path[0] = 68;
        }
        if super::switch(b't') {
            let mut work = [0; 512];
            let length = unsafe { GetCurrentDirectoryW(512, work.as_mut_ptr()) } as usize;
            if dir != 3
                || length < 3
                || length >= work.len()
                || !(68..=75).contains(&work[0])
                || work[1..3] != [58, 92]
            {
                return Err(3);
            }
            path[0] = work[0];
        }
        path[dir..].fill(0);
        for (out, c) in path[dir..].iter_mut().zip(name.encode_utf16()) {
            *out = c;
        }
        unsafe {
            let module = LoadLibraryExW(path.as_ptr(), 0, 0x800);
            if module == 0 {
                return Err(GetLastError());
            }
            let entry = GetProcAddress(module, c"DriverDispatch".as_ptr().cast());
            let error = if entry == 0 {
                GetLastError()
            } else {
                // Both images are built from the staged, trusted development source.
                let dispatch = core::mem::transmute::<usize, Dispatch>(entry);
                let error = dispatch(START, request);
                if error == 0 {
                    return Ok(Self { module, dispatch });
                }
                error
            };
            if FreeLibrary(module) == 0 {
                return Err(GetLastError());
            }
            Err(error)
        }
    }

    fn call(&self, op: u32, request: &mut Request) -> u32 {
        unsafe { (self.dispatch)(op, request) }
    }

    fn check(&self, request: &mut Request, generation: u32) -> Result<(), u32> {
        // A synthetic 6300 MPDU containing one broadcast beacon. Validate
        // both the parsed bytes and rejection of a truncated status trailer.
        request.length = 52;
        request.packet[0] = 44;
        request.packet[4] = 0x80;
        request.packet[8..14].fill(0xff);
        request.packet[40..48].copy_from_slice(b"\0\x06DeadOS");
        request.packet[48] = 3;
        request.generation = 0;
        request.ssid.fill(0);
        if self.call(RECEIVE, request) != 0
            || request.generation != generation
            || request.used != 6
            || &request.ssid[..6] != b"DeadOS"
        {
            return Err(13);
        }
        request.length -= 1;
        if self.call(RECEIVE, request) != 13 || request.used != 0 {
            return Err(13);
        }
        Ok(())
    }

    fn stop(self, request: &mut Request) -> Result<(), u32> {
        if self.call(STOP, request) != 0 || self.call(RECEIVE, request) != 21 {
            // Refuse to unmap code when quiescence is uncertain.
            return Err(31);
        }
        if unsafe { FreeLibrary(self.module) } == 0 {
            return Err(unsafe { GetLastError() });
        }
        Ok(())
    }
}

fn unloaded(name: &str) -> bool {
    let mut path = [0u16; 16];
    for (out, c) in path.iter_mut().zip(name.encode_utf16()) {
        *out = c;
    }
    unsafe { GetModuleHandleW(path.as_ptr()) == 0 && GetLastError() == 126 }
}

pub(super) fn exercise() -> Result<(), u32> {
    let mut r = Request {
        size: size_of::<Request>() as u32,
        version: VERSION,
        generation: 0,
        length: 0,
        packet: [0; 4096],
        ssid: [0; 32],
        used: 0,
    };
    if super::switch(b't') {
        // Test the synchronized development receiver in a separate process.
        let candidate = Receiver::open(r"DLAB\out\driver.dll", &mut r)?;
        let checked = candidate.check(&mut r, 1);
        candidate.stop(&mut r)?;
        checked?;
        trace(b"Intel 6300 beacon receiver passed and unloaded\n");
        return Ok(());
    }
    let compiler = br"rust\bin\rustc.exe";
    let linker = br"rust\bin\rust-lld.exe";
    launch(
        compiler,
        if super::scratch() {
            br"--edition=2024 -Cpanic=abort -O --emit=obj C:\driver.rs -o rx1.obj"
        } else {
            b"--edition=2024 -Cpanic=abort -O --emit=obj driver.rs -o rx1.obj"
        },
    )?;
    launch(linker, b"-flavor link /dll /noentry /nodefaultlib /export:DriverDispatch /base:0x1d8000000 /out:rx1.dll rx1.obj")?;
    let old = Receiver::open("rx1.dll", &mut r)?;
    let upgrade = (|| {
        old.check(&mut r, 1)?;
        trace(b"receiver 1 ready\n");
        launch(
            compiler,
            if super::scratch() {
                br"--edition=2024 -Cpanic=abort -O --cfg replacement --emit=obj C:\driver.rs -o rx2.obj"
            } else {
                b"--edition=2024 -Cpanic=abort -O --cfg replacement --emit=obj driver.rs -o rx2.obj"
            },
        )?;
        launch(linker, b"-flavor link /dll /noentry /nodefaultlib /export:DriverDispatch /base:0x1d9000000 /out:rx2.dll rx2.obj")?;
        r.version = VERSION + 1;
        let rejected = Receiver::open("rx2.dll", &mut r);
        r.version = VERSION;
        if let Ok(unexpected) = rejected {
            unexpected.stop(&mut r)?;
            return Err(13);
        }
        if !matches!(rejected, Err(1306)) || !unloaded("rx2.dll") {
            return Err(1306);
        }
        old.check(&mut r, 1)?;
        trace(b"incompatible ABI rejected, receiver 1 retained\n");
        let next = Receiver::open("rx2.dll", &mut r)?;
        if let Err(e) = next.check(&mut r, 2) {
            next.stop(&mut r)?;
            return Err(e);
        }
        Ok(next)
    })();
    let stopped = old.stop(&mut r);
    let next = upgrade?;
    let result = stopped.and_then(|_| {
        if !unloaded("rx1.dll") {
            return Err(31);
        }
        next.check(&mut r, 2)
    });
    next.stop(&mut r)?;
    result?;
    if !unloaded("rx2.dll") {
        return Err(31);
    }
    trace(b"receiver 2 ready, both images unloaded\n");
    Ok(())
}
