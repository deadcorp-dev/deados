use super::{CloseHandle, GetLastError, H, WaitForSingleObject, record};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateThread(
        sa: H,
        size: H,
        start: extern "system" fn(H) -> u32,
        arg: H,
        flags: u32,
        id: *mut u32,
    ) -> H;
    fn QueryThreadCycleTime(h: H, out: *mut u64) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn ResumeThread(h: H) -> u32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> H;
    fn GetThreadId(h: H) -> u32;
    fn GetThreadTimes(h: H, c: *mut u64, e: *mut u64, k: *mut u64, u: *mut u64) -> i32;
    fn GetThreadGroupAffinity(h: H, g: *mut u64) -> i32;
    fn SetThreadPriorityBoost(h: H, disabled: i32) -> i32;
    fn GetThreadPriorityBoost(h: H, disabled: *mut i32) -> i32;
    fn GetThreadContext(h: H, c: *mut u64) -> i32;
    fn Wow64GetThreadContext(h: H, c: *mut u64) -> i32;
}
#[repr(align(16))]
struct Context([u64; 154]);
extern "system" fn worker(_: H) -> u32 {
    0
}
pub(super) unsafe fn test() -> u32 {
    let mut failures = 0;
    let mut check = |tag: &str, ok: bool| {
        record(tag, ok as u32);
        failures += u32::from(!ok)
    };
    unsafe {
        check(
            "thread-self",
            GetThreadId(H::MAX - 1) == GetCurrentThreadId(),
        );
        let mut id = 0;
        let h = CreateThread(0, 0, worker, 0, 4, &mut id);
        check("thread-start", h != 0 && id != 0 && GetThreadId(h) == id);
        if h != 0 {
            let limited = OpenThread(0x800, 0, id);
            check("thread-open", limited != 0 && GetThreadId(limited) == id);
            let mut context = Context([0; 154]);
            context.0[6] = 0x100003;
            check(
                "thread-denied",
                GetThreadContext(limited, context.0.as_mut_ptr()) == 0 && GetLastError() == 5,
            );
            check(
                "thread-registers",
                GetThreadContext(h, context.0.as_mut_ptr()) != 0
                    && context.0[31] != 0
                    && context.0[19] != 0,
            );
            let mut wow = Context([0; 154]);
            wow.0[0] = 0x10003;
            check(
                "thread-mode",
                Wow64GetThreadContext(h, wow.0.as_mut_ptr()) == 0,
            );
            let mut group = [0u64; 2];
            check(
                "thread-group",
                GetThreadGroupAffinity(h, group.as_mut_ptr()) != 0 && group[0] != 0,
            );
            let mut disabled = 0;
            check(
                "thread-boost",
                SetThreadPriorityBoost(h, 1) != 0
                    && GetThreadPriorityBoost(h, &mut disabled) != 0
                    && disabled != 0
                    && SetThreadPriorityBoost(h, 0) != 0
                    && GetThreadPriorityBoost(h, &mut disabled) != 0
                    && disabled == 0,
            );
            check(
                "thread-wait",
                ResumeThread(h) == 1 && WaitForSingleObject(h, 5000) == 0,
            );
            let (mut c, mut e, mut k, mut u) = (0, 0, 0, 0);
            check(
                "thread-times",
                GetThreadTimes(h, &mut c, &mut e, &mut k, &mut u) != 0 && c != 0 && e >= c,
            );
            let mut cycles = 0;
            check("thread-cycles", QueryThreadCycleTime(h, &mut cycles) != 0);
            check(
                "thread-retained",
                GetThreadId(limited) == id && CloseHandle(limited) != 0 && CloseHandle(h) != 0,
            );
        }
        // Keep every worker alive together, then verify each retained
        // handle remains usable through resume, retirement and close.
        let mut batch = [0; 32];
        for handle in &mut batch {
            *handle = CreateThread(0, 0, worker, 0, 4, core::ptr::null_mut());
        }
        check("thread-batch", batch.iter().all(|h| *h != 0));
        let mut retired = 0;
        for handle in batch.into_iter().filter(|h| *h != 0) {
            let ran = ResumeThread(handle) == 1 && WaitForSingleObject(handle, 5000) == 0;
            if CloseHandle(handle) != 0 && ran {
                retired += 1;
            }
        }
        check("thread-reclaim", retired == batch.len());
    }
    failures
}
