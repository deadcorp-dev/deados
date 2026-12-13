use super::{CloseHandle, H, WaitForSingleObject, record};
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateEventW(attr: H, manual: i32, initial: i32, name: H) -> H;
    fn SetEvent(h: H) -> i32;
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
        let mut events = [0; 160];
        for h in &mut events {
            *h = CreateEventW(0, 0, 0, 0);
        }
        check!("event.batch", events.iter().all(|h| *h != 0));
        let last = events[159];
        check!(
            "event.isolated",
            last != 0
                && SetEvent(last) != 0
                && WaitForSingleObject(events[0], 0) == 258
                && WaitForSingleObject(last, 0) == 0
                && WaitForSingleObject(last, 0) == 258
        );
        let mut closed = 0;
        for h in events {
            if h != 0 && CloseHandle(h) != 0 {
                closed += 1;
            }
        }
        check!("event.release", closed == 160);
        let h = CreateEventW(0, 1, 1, 0);
        check!(
            "event.reuse",
            h != 0 && WaitForSingleObject(h, 0) == 0 && CloseHandle(h) != 0
        );
    }
    failures
}
