//! A child receives the same section and event values, with one inheritable
//! event deliberately omitted from the explicit handle list.
use super::provider_local_process::WriteProcessMemory;
use super::{CloseHandle, GetModuleFileNameW, H, WaitForSingleObject, record, w};
// This fixture launches a second instance of its own image. Require a
// matching data cookie at the same address before exchanging the marker.
const COOKIE: u64 = 0x5374_6172_7444_6174;
static mut MARKER: u64 = COOKIE;
static REPLY: u64 = COOKIE + 1;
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
    fn CreateJobObjectW(attributes: H, name: *const u16) -> H;
    fn QueryInformationJobObject(
        job: H,
        class: u32,
        data: *mut u32,
        len: u32,
        returned: *mut u32,
    ) -> i32;
    fn ResumeThread(thread: H) -> u32;
    fn ReadProcessMemory(h: H, src: *const u64, dst: *mut u64, len: H, n: *mut H) -> i32;
    fn CreateEventW(sa: H, manual: i32, set: i32, name: H) -> H;
    fn SetEvent(h: H) -> i32;
    fn SetHandleInformation(h: H, mask: u32, flags: u32) -> i32;
    fn CreateFileMappingW(
        file: H,
        attributes: *const H,
        protection: u32,
        high: u32,
        low: u32,
        name: *const u16,
    ) -> H;
    fn MapViewOfFile(h: H, access: u32, hi: u32, lo: u32, size: H) -> *mut u8;
    fn UnmapViewOfFile(view: *mut u8) -> i32;
    fn InitializeProcThreadAttributeList(list: *mut H, count: u32, flags: u32, size: *mut H)
    -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut H,
        flags: u32,
        key: H,
        value: *const H,
        n: H,
        prev: H,
        returned: H,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut H);
    fn GetStartupInfoW(info: *mut H);
    fn CreateProcessW(
        path: *const u16,
        cmd: *mut u16,
        pa: H,
        ta: H,
        inherit: i32,
        flags: u32,
        env: H,
        dir: H,
        start: *const H,
        child: *mut Process,
    ) -> i32;
    fn GetExitCodeProcess(h: H, code: *mut u32) -> i32;
}
pub unsafe fn child(text: *const u16) -> u32 {
    unsafe {
        let mut handles = [0usize; 3];
        for (i, h) in handles.iter_mut().enumerate() {
            for j in 0..8 {
                let Some(n) =
                    char::from_u32(*text.add(8 * i + j) as u32).and_then(|c| c.to_digit(16))
                else {
                    return 9;
                };
                *h = *h * 16 + n as usize;
            }
        }
        let [event, section, excluded] = handles;
        let mut startup = [0usize; 13];
        GetStartupInfoW(startup.as_mut_ptr());
        if (startup[7] >> 32) & 0x81 != 0x81 || startup[8] & 65535 != 1 {
            return 1;
        }
        if (&raw const MARKER).read_volatile() != COOKIE + 1 {
            return 5;
        }
        if SetEvent(event) == 0 {
            return 2;
        }
        let p = MapViewOfFile(section, 2, 0, 0, 4096);
        if p.is_null() {
            return 3;
        }
        p.cast::<u32>().write_volatile(0x5152);
        if UnmapViewOfFile(p) == 0 || CloseHandle(section) == 0 || CloseHandle(event) == 0 {
            return 4;
        }
        SetEvent(excluded);
        0
    }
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
        let mut cmd = w(b"ct.exe 000000000000000000000000 i\0");
        let event = CreateEventW(0, 1, 0, 0);
        let section = CreateFileMappingW(H::MAX, core::ptr::null(), 4, 0, 4096, core::ptr::null());
        let excluded = CreateEventW(0, 1, 0, 0);
        let mut valid = GetModuleFileNameW(0, path.as_mut_ptr(), 520) != 0;
        for (i, h) in [event, section, excluded].into_iter().enumerate() {
            valid &= h != 0 && SetHandleInformation(h, 1, 1) != 0;
            for j in 0..8 {
                cmd[7 + 8 * i + j] = u16::from(b"0123456789abcdef"[(h >> (28 - j * 4)) & 15])
            }
        }
        let mut store = [0usize; 64];
        let list = store.as_mut_ptr();
        let mut size = core::mem::size_of_val(&store);
        let job = CreateJobObjectW(0, core::ptr::null());
        let init = InitializeProcThreadAttributeList(list, 2, 0, &mut size) != 0;
        let selected = [section, event];
        let ready =
            init && UpdateProcThreadAttribute(list, 0, 0x20002, selected.as_ptr(), 16, 0, 0) != 0;
        let ready =
            ready && job != 0 && UpdateProcThreadAttribute(list, 0, 0x2000d, &job, 8, 0, 0) != 0;
        check!("inherit.prepare", valid && ready);
        let mut start = [0usize; 14];
        start[0] = 112;
        start[7] = 0x81 << 32;
        start[8] = 1;
        start[13] = list as H;
        let mut child = Process::default();
        let started = valid
            && ready
            && CreateProcessW(
                path.as_ptr(),
                cmd.as_mut_ptr(),
                0,
                0,
                1,
                0x80004,
                0,
                0,
                start.as_ptr(),
                &mut child,
            ) != 0;
        if init {
            DeleteProcThreadAttributeList(list)
        }
        check!("inherit.start", started);
        let mut ids = [0usize; 3];
        let mut written = 0;
        check!(
            "inherit.job",
            started
                && QueryInformationJobObject(job, 3, ids.as_mut_ptr().cast(), 24, &mut written)
                    != 0
                && ids[0] == 0x100000001
                && ids[1] == child.pid as usize
        );
        let mut copy = u64::MAX;
        let mut bytes = 0;
        let data = if started {
            super::VirtualAllocEx(child.process, 0, 232, 0x1000, 4)
        } else {
            0
        };
        check!(
            "inherit.zero",
            data != 0
                && ReadProcessMemory(child.process, data as *const u64, &mut copy, 8, &mut bytes)
                    != 0
                && bytes == 8
                && copy == 0
        );
        let reservation = if started {
            super::VirtualAllocEx(child.process, 0, 65536, 0x2000, 1)
        } else {
            0
        };
        check!(
            "inherit.reserved",
            reservation != 0
                && reservation != data
                && reservation & 65535 == 0
                && ReadProcessMemory(
                    child.process,
                    reservation as *const u64,
                    &mut copy,
                    8,
                    &mut bytes
                ) == 0
                && bytes == 0
        );
        // Commit a read-only page in the middle of the reservation. A
        // repeated commit succeeds without committing either neighbor.
        let page = reservation + 4096;
        copy = u64::MAX;
        check!(
            "inherit.commit",
            reservation != 0
                && super::VirtualAllocEx(child.process, page + 16, 8, 0x1000, 2) == page
                && ReadProcessMemory(child.process, page as *const u64, &mut copy, 8, &mut bytes)
                    != 0
                && bytes == 8
                && copy == 0
        );
        check!(
            "inherit.recommit",
            reservation != 0 && super::VirtualAllocEx(child.process, page, 4096, 0x1000, 2) == page
        );
        check!(
            "inherit.neighbors",
            reservation != 0
                && [reservation, page + 4096].into_iter().all(|other| {
                    bytes = 8;
                    ReadProcessMemory(child.process, other as *const u64, &mut copy, 8, &mut bytes)
                        == 0
                        && bytes == 0
                })
        );
        check!(
            "inherit.release-reserved",
            reservation != 0 && super::VirtualFreeEx(child.process, reservation, 0, 0x8000) != 0
        );
        check!(
            "inherit.release",
            data != 0 && super::VirtualFreeEx(child.process, data, 0, 0x8000) != 0
        );
        bytes = 0;
        let same_marker = started
            && ReadProcessMemory(child.process, &raw const MARKER, &mut copy, 8, &mut bytes) != 0
            && bytes == 8
            && copy == COOKIE;
        let mut limited = 0;
        check!(
            "inherit.no-write",
            same_marker
                && super::DuplicateHandle(H::MAX, child.process, H::MAX, &mut limited, 8, 0, 0)
                    != 0
                && WriteProcessMemory(
                    limited,
                    (&raw mut MARKER).cast(),
                    (&raw const REPLY).cast(),
                    8,
                    &mut bytes
                ) == 0
                && super::GetLastError() == 5
        );
        if limited != 0 {
            CloseHandle(limited);
        }
        check!(
            "inherit.data",
            same_marker
                && {
                    bytes = 0;
                    WriteProcessMemory(
                        child.process,
                        (&raw mut MARKER).cast(),
                        (&raw const REPLY).cast(),
                        8,
                        &mut bytes,
                    ) != 0
                }
                && bytes == 8
                && (&raw const MARKER).read_volatile() == COOKIE
        );
        check!(
            "inherit.suspended",
            started && WaitForSingleObject(event, 50) == 258 && ResumeThread(child.thread) == 1
        );
        let mut code = 0xffff;
        check!(
            "inherit.exit",
            started
                && WaitForSingleObject(child.process, 10000) == 0
                && GetExitCodeProcess(child.process, &mut code) != 0
                && code == 0
        );
        check!(
            "inherit.events",
            WaitForSingleObject(event, 0) == 0 && WaitForSingleObject(excluded, 0) == 258
        );
        let p = MapViewOfFile(section, 4, 0, 0, 4096);
        check!(
            "inherit.section",
            !p.is_null() && p.cast::<u32>().read_volatile() == 0x5152
        );
        if !p.is_null() {
            UnmapViewOfFile(p);
        }
        for h in [event, section, excluded, child.process, child.thread, job] {
            if h != 0 {
                CloseHandle(h);
            }
        }
    }
    failures
}
