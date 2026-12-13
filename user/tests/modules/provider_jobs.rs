//! Only assign and terminate descendants started by the comparison probe.
use super::{CloseHandle, GetLastError, GetModuleFileNameW, H, WaitForSingleObject, record, w};
#[repr(C)]
#[derive(Default)]
struct Process {
    process: H,
    thread: H,
    pid: u32,
    tid: u32,
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalAddAtomW(name: *const u16) -> u16;
    fn GlobalFindAtomW(name: *const u16) -> u16;
    fn GlobalDeleteAtom(id: u16) -> u16;
    fn GetErrorMode() -> u32;
    fn CreateJobObjectW(attributes: H, name: *const u16) -> H;
    fn AssignProcessToJobObject(job: H, process: H) -> i32;
    fn SetInformationJobObject(job: H, class: u32, data: *const u32, len: u32) -> i32;
    fn QueryInformationJobObject(
        job: H,
        class: u32,
        data: *mut u32,
        len: u32,
        actual: *mut u32,
    ) -> i32;
    fn TerminateJobObject(job: H, status: u32) -> i32;
    fn GetExitCodeProcess(h: H, code: *mut u32) -> i32;
    fn CreateProcessW(
        path: *const u16,
        cmd: *mut u16,
        pa: H,
        ta: H,
        inherit: i32,
        flags: u32,
        environment: H,
        dir: H,
        start: *const H,
        child: *mut Process,
    ) -> i32;
}
const NAME: &[u8; 30] = b"DeadOS.job.PrivateAtom.393A3F\0";
pub unsafe fn child() -> u32 {
    unsafe {
        let mut flags = 0;
        for _ in 0..250 {
            if QueryInformationJobObject(0, 4, &mut flags, 4, core::ptr::null_mut()) != 0
                && flags == 0xff
            {
                let name = w(NAME);
                if GlobalFindAtomW(name.as_ptr()) != 0 {
                    return 2;
                }
                let id = GlobalAddAtomW(name.as_ptr());
                if id == 0 || GlobalFindAtomW(name.as_ptr()) != id || GlobalDeleteAtom(id) != 0 {
                    return 3;
                }
                if GetErrorMode() & 2 != 0 {
                    return 4;
                }
                return 0;
            }
            super::SleepEx(10, 0);
        }
    }
    1
}
pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let mut path = [0u16; 520];
        if GetModuleFileNameW(0, path.as_mut_ptr(), 520) == 0 {
            return 1;
        }
        let name = w(NAME);
        let id = GlobalAddAtomW(name.as_ptr());
        let job = CreateJobObjectW(0, core::ptr::null());
        let mut flags = 0u32;
        let mut n = 0;
        check!(
            "job-ui-set",
            job != 0 && id != 0 && SetInformationJobObject(job, 4, &0xff, 4) != 0
        );
        check!(
            "job-ui-read",
            QueryInformationJobObject(job, 4, &mut flags, 4, &mut n) != 0
                && flags == 0xff
                && n == 4
        );
        let mut limits = [0u64; 18];
        limits[2] = 0x2400;
        check!(
            "job-ui-mode",
            SetInformationJobObject(job, 9, limits.as_ptr().cast(), 144) != 0
        );
        let mut child = Process::default();
        let mut start = [0usize; 13];
        start[0] = 104;
        let mut line = w(b"ct.exe q\0");
        check!(
            "job-ui-child",
            CreateProcessW(
                path.as_ptr(),
                line.as_mut_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                start.as_ptr(),
                &mut child
            ) != 0
        );
        if child.process != 0 {
            check!(
                "job-ui-assign",
                AssignProcessToJobObject(job, child.process) != 0
            );
            let mut status = 99;
            check!(
                "job-ui-exit",
                WaitForSingleObject(child.process, 5000) == 0
                    && GetExitCodeProcess(child.process, &mut status) != 0
            );
            record("job-ui-result", status);
            CloseHandle(child.process);
            CloseHandle(child.thread);
        }
        check!(
            "job-ui-release",
            CloseHandle(job) != 0
                && GlobalFindAtomW(name.as_ptr()) == id
                && GlobalDeleteAtom(id) == 0
        );
        for close in [false, true] {
            let mut limits = [0u64; 18];
            let buf = limits.as_mut_ptr().cast::<u32>();
            let flags = 8 | if close { 0x2500 } else { 0 };
            *buf.add(4) = flags;
            if close {
                limits[14] = 1u64 << 32;
            }
            *buf.add(10) = 2;
            let job = CreateJobObjectW(0, core::ptr::null());
            check!(
                "job-create",
                job != 0 && SetInformationJobObject(job, 9, buf, 144) != 0
            );
            let mut len = 0;
            *buf.add(10) = 0;
            limits[14] = 0;
            check!(
                "job-limits",
                QueryInformationJobObject(job, 9, buf, 144, &mut len) != 0
                    && len == 144
                    && *buf.add(10) == 2
            );
            if close {
                check!(
                    "job-memory-cap",
                    limits[14] == 1u64 << 32 && *buf.add(4) == flags
                );
            }
            let mut start = [0usize; 13];
            start[0] = 104;
            let mut child = Process::default();
            let mut command = w(b"ct.exe j\0");
            if CreateProcessW(
                path.as_ptr(),
                command.as_mut_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                start.as_ptr(),
                &mut child,
            ) == 0
            {
                record("job-spawn-error", GetLastError());
                CloseHandle(job);
                return failures + 1;
            }
            check!(
                "job-assign",
                AssignProcessToJobObject(job, child.process) != 0
            );
            if close {
                // Lower the active limit on this single disposable child.
                *buf.add(10) = 0;
                let update = SetInformationJobObject(job, 9, buf, 144);
                record("job-zero-update", update as u32);
                record(
                    "job-zero-error",
                    if update == 0 { GetLastError() } else { 0 },
                );
                *buf.add(10) = 5;
                check!(
                    "job-zero-read",
                    QueryInformationJobObject(job, 9, buf, 144, &mut len) != 0
                );
                record("job-zero-limit", *buf.add(10));
                check!(
                    "job-memory-peak",
                    QueryInformationJobObject(job, 9, buf, 144, &mut len) != 0
                        && limits[16] > 0
                        && limits[17] >= limits[16]
                );
            }
            check!(
                "job-members",
                QueryInformationJobObject(job, 3, buf, 144, &mut len) != 0
                    && *buf == 1
                    && *buf.add(1) == 1
                    && *buf.add(2) == child.pid
            );
            if close {
                check!("job-kill-on-close", CloseHandle(job) != 0);
            } else {
                check!("job-terminate", TerminateJobObject(job, 42) != 0);
            }
            let mut code = 0;
            check!(
                "job-exited",
                WaitForSingleObject(child.process, 5000) == 0
                    && GetExitCodeProcess(child.process, &mut code) != 0
                    && (close || code == 42)
            );
            if !close {
                let over = QueryInformationJobObject(job, 1, buf, 144, &mut len);
                let error = GetLastError();
                check!("job-oversized", over == 0 && error == 24);
                check!(
                    "job-accounting",
                    QueryInformationJobObject(job, 1, buf, 48, &mut len) != 0
                        && len == 48
                        && *buf.add(9) == 1
                        && *buf.add(10) == 0
                );
                record("job-length", len);
                record("job-total", *buf.add(9));
                record("job-active", *buf.add(10));
                check!("job-close", CloseHandle(job) != 0);
            }
            check!(
                "job-handles",
                CloseHandle(child.process) != 0 && CloseHandle(child.thread) != 0
            );
        }
    }
    failures
}
