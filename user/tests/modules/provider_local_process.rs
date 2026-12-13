//! Self-targeted operations and WER registration lifetime. No external
//! process is opened, and no handler is installed system-wide or invoked.
use super::{CloseHandle, GetLastError, H, WaitForSingleObject, record, w};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub(super) fn WriteProcessMemory(
        h: H,
        dst: *mut u32,
        src: *const u32,
        len: H,
        n: *mut H,
    ) -> i32;
    fn CreateRemoteThread(
        h: H,
        sa: H,
        size: H,
        entry: extern "system" fn(H) -> u32,
        arg: H,
        flags: u32,
        tid: *mut u32,
    ) -> H;
    fn CreateRemoteThreadEx(
        h: H,
        sa: H,
        size: H,
        entry: extern "system" fn(H) -> u32,
        arg: H,
        flags: u32,
        list: H,
        tid: *mut u32,
    ) -> H;
    fn FlushInstructionCache(h: H, base: H, size: H) -> i32;
    fn GetLocalTime(out: *mut u16);
    fn GetThreadId(h: H) -> u32;
    fn WerRegisterRuntimeExceptionModule(path: *const u16, context: H) -> u32;
    fn WerUnregisterRuntimeExceptionModule(path: *const u16, context: H) -> u32;
}
extern "system" fn dated_worker(addr: H) -> u32 {
    unsafe { GetLocalTime(addr as *mut u16) };
    0
}
extern "system" fn worker(_: H) -> u32 {
    0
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
        let mut n = 0;
        let mut value = 0;
        let mut id = 0;
        check!(
            "local-copy",
            WriteProcessMemory(H::MAX, &mut value, &11235, 4, &mut n) != 0
                && value == 11235
                && n == 4
        );
        check!(
            "local-copy-invalid",
            WriteProcessMemory(0, &mut value, &123, 4, &mut n) == 0
                && GetLastError() == 6
                && value == 11235
        );
        let h = CreateRemoteThread(H::MAX, 0, 0, worker, 0, 0, &mut id);
        check!(
            "local-worker",
            h != 0
                && id != 0
                && WaitForSingleObject(h, 2000) == 0
                && GetThreadId(h) == id
                && CloseHandle(h) != 0
        );
        check!(
            "local-worker-invalid",
            CreateRemoteThread(0, 0, 0, worker, 0, 0, &mut id) == 0 && GetLastError() == 6
        );
        let mut date = [0u16; 8];
        let h = CreateRemoteThreadEx(
            H::MAX,
            0,
            0,
            dated_worker,
            date.as_mut_ptr() as H,
            0,
            0,
            &mut id,
        );
        let done = h != 0 && WaitForSingleObject(h, u32::MAX) == 0;
        check!(
            "local.extended",
            done && GetThreadId(h) == id && CloseHandle(h) != 0
        );
        check!(
            "local.worker.clock",
            done && date[0] >= 2020 && (1..=12).contains(&date[1]) && (1..=31).contains(&date[3])
        );
        check!("local.flush", FlushInstructionCache(H::MAX, 0, 0) != 0);
        check!(
            "local.flush.range",
            FlushInstructionCache(H::MAX, worker as *const () as H, 1) != 0
        );
        let path = w(b"C:\\DeadOS-Provider-Probe\\missing.dll\0");
        let p = path.as_ptr();
        record("wer-add", WerRegisterRuntimeExceptionModule(p, 123));
        record("wer-duplicate", WerRegisterRuntimeExceptionModule(p, 123));
        record("wer-other", WerUnregisterRuntimeExceptionModule(p, 321));
        record("wer-remove", WerUnregisterRuntimeExceptionModule(p, 123));
        record("wer-missing", WerUnregisterRuntimeExceptionModule(p, 123));
    }
    failures
}
