use super::{H, record};
use core::sync::atomic::{AtomicU32, Ordering};
#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoRegisterMessageFilter(filter: H, previous: *mut H) -> i32;
    fn CoGetApartmentType(kind: *mut i32, q: *mut i32) -> i32;
    fn CoInitializeEx(reserved: H, flags: u32) -> i32;
    fn CoUninitialize();
}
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
}
static REFS: AtomicU32 = AtomicU32::new(1);
extern "system" fn add(_: H) -> u32 {
    REFS.fetch_add(1, Ordering::Relaxed) + 1
}
extern "system" fn release(_: H) -> u32 {
    REFS.fetch_sub(1, Ordering::Relaxed) - 1
}
unsafe extern "system" fn query(obj: H, id: *const [u32; 4], out: *mut H) -> i32 {
    let [v, b, c, d] = unsafe { *id };
    if matches!(v, 0 | 0x16) && [b, c, d] == [0, 0xc0, 0x46000000] {
        add(obj);
        unsafe { *out = obj };
        0
    } else {
        unsafe { *out = 0 };
        0x80004002u32 as i32
    }
}
extern "system" fn incoming(_: H, _: u32, _: H, _: u32, _: H) -> u32 {
    0
}
extern "system" fn retry(_: H, _: H, _: u32, _: u32) -> u32 {
    u32::MAX
}
extern "system" fn pending(_: H, _: H, _: u32, _: u32) -> u32 {
    2
}
fn state() -> (i32, i32, i32) {
    let (mut a, mut q) = (91, 92);
    let hr = unsafe { CoGetApartmentType(&mut a, &mut q) };
    (hr, a, q)
}
static RESULT: AtomicU32 = AtomicU32::new(0);
extern "system" fn child(mta: H) -> u32 {
    let mut good = if mta == 1 {
        state() == (0, 1, 1)
    } else {
        state().0 == 0x800401f0u32 as i32
    };
    unsafe {
        if CoInitializeEx(0, 2) >= 0 {
            good &= state() == (0, if mta == 1 { 3 } else { 0 }, 0);
            CoUninitialize();
        } else {
            good = false;
        }
    }
    RESULT.store(good as u32, Ordering::Release);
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
        let table = [
            query as *const (),
            add as *const (),
            release as *const (),
            incoming as *const (),
            retry as *const (),
            pending as *const (),
        ];
        let vt = table.as_ptr();
        let obj = (&raw const vt) as H;
        let mut old = 1;
        record("filter.before", CoRegisterMessageFilter(0, &mut old) as u32);
        record("filter.before.old", u32::from(old == 0));
        let (hr, a, q) = state();
        record("apt.before", hr as u32);
        record("apt.a", a as u32);
        record("apt.q", q as u32);
        for (label, other, mode, kind) in [
            ("apt.main", "apt.secondary", 2, 3),
            ("apt.mta", "apt.implicit", 0, 1),
        ] {
            let init = CoInitializeEx(0, mode);
            check!(label, init >= 0 && state() == (0, kind, 0));
            old = 1;
            if mode == 2 {
                check!(
                    "filter.register",
                    CoRegisterMessageFilter(obj, &mut old) == 0
                        && old == 0
                        && REFS.load(Ordering::Relaxed) == 2
                );
                check!(
                    "filter.remove",
                    CoRegisterMessageFilter(0, &mut old) == 0
                        && old == obj
                        && REFS.load(Ordering::Relaxed) == 2
                );
                if old == obj {
                    release(obj);
                }
                check!(
                    "filter.drop",
                    CoRegisterMessageFilter(obj, core::ptr::null_mut()) == 0
                        && CoRegisterMessageFilter(0, core::ptr::null_mut()) == 0
                        && REFS.load(Ordering::Relaxed) == 1
                );
                check!(
                    "filter.store",
                    CoRegisterMessageFilter(obj, core::ptr::null_mut()) == 0
                );
            } else {
                record("filter.mta", CoRegisterMessageFilter(obj, &mut old) as u32);
                record("filter.mta.old", u32::from(old == 0));
            }
            RESULT.store(0, Ordering::Release);
            let worker = CreateThread(0, 0, child, (mode == 0) as H, 0, core::ptr::null_mut());
            check!(
                other,
                worker != 0
                    && super::WaitForSingleObject(worker, 5000) == 0
                    && RESULT.load(Ordering::Acquire) == 1
            );
            if worker != 0 {
                super::CloseHandle(worker);
            }
            if init >= 0 {
                CoUninitialize();
            }
        }
        check!("filter.cleanup", REFS.load(Ordering::Relaxed) == 1);
        check!("apt.after", state().0 == hr);
    }
    failures
}
