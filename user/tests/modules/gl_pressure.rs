//! Each worker owns its WGL context and allocations. Only its two
//! named events cross the process boundary. Neither shares a GPU handle.
use core::ptr::{null, null_mut};
use win32::*;

pub struct Peer {
    ready: Handle,
    stop: Handle,
    process: Handle,
}

fn name(key: [u16; 9], kind: u8) -> [u16; 17] {
    let mut name = [0u16; 17];
    for (out, ch) in name.iter_mut().zip(b"GLWork") {
        *out = *ch as u16;
    }
    name[6] = kind as u16;
    name[7..16].copy_from_slice(&key);
    name
}

impl Peer {
    pub fn child() -> Option<Self> {
        unsafe {
            let cmd = GetCommandLineW();
            for (i, &ch) in b"gl +".iter().enumerate() {
                if *cmd.add(i) != ch as u16 {
                    return None;
                }
            }
            let mut key = [0; 9];
            for (i, v) in key.iter_mut().enumerate() {
                *v = *cmd.add(i + 4);
                if *v == 0 {
                    return None;
                }
            }
            let ready = OpenEventW(2, 0, name(key, b'R').as_ptr());
            let stop = OpenEventW(0x100000, 0, name(key, b'S').as_ptr());
            if ready.is_null() || stop.is_null() {
                ExitProcess(240);
            }
            Some(Self {
                ready,
                stop,
                process: null_mut(),
            })
        }
    }

    #[inline(never)]
    pub fn launch(index: u8) -> Self {
        unsafe {
            let key = core::array::from_fn(|i| {
                if i == 8 {
                    return u16::from(b'0' + index);
                }
                b"0123456789abcdef"[(GetCurrentProcessId() >> (4 * i) & 15) as usize] as u16
            });
            let mut path = [0u16; 260];
            let mut cmd = [0u16; 14];
            cmd[..4].copy_from_slice(&[103, 108, 32, 43]);
            cmd[4..13].copy_from_slice(&key);
            let ready = CreateEventW(null(), 1, 0, name(key, b'R').as_ptr());
            let stop = CreateEventW(null(), 1, 0, name(key, b'S').as_ptr());
            let mut info = ProcessInformation::new();
            if ready.is_null()
                || stop.is_null()
                || !(1..260).contains(&GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 260))
                || CreateProcessW(
                    path.as_ptr(),
                    cmd.as_mut_ptr(),
                    null(),
                    null(),
                    0,
                    0,
                    null(),
                    null(),
                    &StartupInfo::new(),
                    &mut info,
                ) == 0
            {
                ExitProcess(241);
            }
            CloseHandle(info.thread);
            if WaitForSingleObject(ready, 20000) != 0 {
                SetEvent(stop);
                ExitProcess(242);
            }
            Self {
                ready,
                stop,
                process: info.process,
            }
        }
    }

    pub fn ready(&self) {
        unsafe {
            if SetEvent(self.ready) == 0 {
                ExitProcess(243);
            }
        }
    }

    pub fn stopping(&self) -> bool {
        match unsafe { WaitForSingleObject(self.stop, 1) } {
            0 => true,
            258 => false,
            _ => unsafe { ExitProcess(244) },
        }
    }

    pub fn finish(self) -> bool {
        unsafe {
            let mut code = 0;
            let ok = SetEvent(self.stop) != 0
                && WaitForSingleObject(self.process, 20000) == 0
                && GetExitCodeProcess(self.process, &mut code) != 0
                && code == 0;
            CloseHandle(self.process);
            CloseHandle(self.ready);
            CloseHandle(self.stop);
            ok
        }
    }
}
