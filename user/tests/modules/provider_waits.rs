use super::{CloseHandle, GetLastError, H, WaitForSingleObject, record, w};
use core::{
    ptr::null_mut,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateEventW(sa: H, manual: i32, set: i32, name: H) -> H;
    fn SetEvent(h: H) -> i32;
    fn RegisterWaitForSingleObject(
        h: *mut H,
        target: H,
        f: unsafe extern "system" fn(H, u8),
        param: H,
        ms: u32,
        flags: u32,
    ) -> i32;
    fn UnregisterWait(h: H) -> i32;
    fn UnregisterWaitEx(h: H, event: H) -> i32;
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
    fn SetDefaultDllDirectories(flags: u32) -> i32;
    fn LoadLibraryW(name: *const u16) -> H;
    fn FreeLibrary(h: H) -> i32;
}
static SIGNAL: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn complete(ctx: H, timed: u8) {
    let events = ctx as *const H;
    SIGNAL.store(timed as u32 + 1, SeqCst);
    unsafe {
        SetEvent(events.read());
        let release = events.add(1).read();
        if release != 0 {
            WaitForSingleObject(release, 5000);
        }
    }
}
pub(super) unsafe fn test() -> u32 {
    let mut failures = 0;
    let mut check = |tag: &str, ok: bool| {
        record(tag, ok as u32);
        failures += u32::from(!ok)
    };
    unsafe {
        let mut size = 0;
        check(
            "attribute-size",
            InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size) == 0
                && GetLastError() == 122
                && size == 72,
        );
        let mut storage = [0usize; 16];
        let list = storage.as_mut_ptr();
        check(
            "attribute-init",
            InitializeProcThreadAttributeList(list, 2, 0, &mut size) != 0,
        );
        let zero = 0;
        check(
            "attribute-length",
            UpdateProcThreadAttribute(list, 0, 0x20007, &zero, 1, 0, 0) == 0
                && GetLastError() == 24,
        );
        check(
            "attribute-put",
            UpdateProcThreadAttribute(list, 0, 0x20007, &zero, 8, 0, 0) != 0,
        );
        check(
            "attribute-duplicate",
            UpdateProcThreadAttribute(list, 0, 0x20007, &zero, 8, 0, 0) == 0
                && GetLastError() == 698,
        );
        DeleteProcThreadAttributeList(list);
        check(
            "dll-flags",
            SetDefaultDllDirectories(1) == 0 && GetLastError() == 87,
        );
        let ok = SetDefaultDllDirectories(0x800);
        let dll = LoadLibraryW(w(b"version.dll\0").as_ptr());
        check("dll-search", ok != 0 && dll != 0 && FreeLibrary(dll) != 0);
        let ev = CreateEventW(0, 0, 0, 0);
        let started = CreateEventW(0, 0, 0, 0);
        let release = CreateEventW(0, 0, 0, 0);
        let done = CreateEventW(0, 0, 0, 0);
        let mut h = 0;
        let a = [started, 0];
        let b = [started, release];
        check(
            "wait-timeout",
            RegisterWaitForSingleObject(&mut h, ev, complete, a.as_ptr() as H, 15, 8) != 0
                && WaitForSingleObject(started, 5000) == 0
                && SIGNAL.load(SeqCst) == 2
                && UnregisterWaitEx(h, H::MAX) != 0,
        );
        check(
            "wait-remove",
            RegisterWaitForSingleObject(&mut h, ev, complete, a.as_ptr() as H, u32::MAX, 8) != 0
                && UnregisterWait(h) != 0,
        );
        check(
            "wait-signal",
            RegisterWaitForSingleObject(&mut h, ev, complete, b.as_ptr() as H, u32::MAX, 8) != 0
                && SetEvent(ev) != 0
                && WaitForSingleObject(started, 5000) == 0
                && SIGNAL.load(SeqCst) == 1,
        );
        let ok = UnregisterWaitEx(h, done);
        check(
            "wait-pending",
            ok == 0 && GetLastError() == 997 && WaitForSingleObject(done, 0) == 258,
        );
        check(
            "wait-drain",
            SetEvent(release) != 0 && WaitForSingleObject(done, 5000) == 0,
        );
        for h in [ev, started, release, done] {
            CloseHandle(h);
        }
    }
    failures
}
