//! Unsubscribed ETW providers with test-only GUIDs.
use super::{H, record};
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterTraceGuidsW(
        callback: H,
        context: H,
        control: *const u32,
        count: u32,
        events: *mut H,
        image: H,
        resource: H,
        out: *mut u64,
    ) -> u32;
    fn UnregisterTraceGuids(h: u64) -> u32;
    fn EventRegister(id: *const u32, callback: H, context: H, out: *mut u64) -> u32;
    fn EventUnregister(h: u64) -> u32;
    fn EventWrite(h: u64, descriptor: *const u64, count: u32, data: H) -> u32;
    fn EventWriteTransfer(
        h: u64,
        descriptor: *const u64,
        activity: H,
        related: H,
        count: u32,
        data: H,
    ) -> u32;
    fn EventSetInformation(h: u64, class: u32, data: *const u8, len: u32) -> u32;
}
unsafe extern "system" fn control(_: u32, _: H, _: H, _: H) -> u32 {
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
        let guid = [0xd840b451, 0x443b4ee1, 0x51b34e9a, 0x1af46682];
        let event = [0x8ddf89c8u32, 0x4ab4c35b, 0x4b77a48c, 0x2d98c064];
        let mut h = 43;
        let mut entry = [event.as_ptr() as H, 0];
        let f = RegisterTraceGuidsW;
        check!(
            "trace.invalid",
            f(0, 0, guid.as_ptr(), 0, core::ptr::null_mut(), 0, 0, &mut h) == 87 && h == 43
        );
        check!(
            "trace.classic",
            f(
                control as *const () as H,
                0,
                guid.as_ptr(),
                1,
                entry.as_mut_ptr(),
                0,
                0,
                &mut h
            ) == 0
                && h != 0
                && entry[1] != 0
        );
        check!("trace.remove", UnregisterTraceGuids(h) == 0);
        h = 0;
        check!(
            "trace.provider",
            EventRegister(guid.as_ptr(), 0, 0, &mut h) == 0 && h != 0
        );
        let desc = [1u64, 0];
        check!(
            "trace.typed",
            EventSetInformation(h, 3, [1].as_ptr(), 1) == 0
        );
        check!("trace.disabled", EventWrite(h, desc.as_ptr(), 0, 0) == 0);
        check!(
            "trace.transfer",
            EventWriteTransfer(h, desc.as_ptr(), 0, 0, 0, 0) == 0
        );
        check!("trace.release", EventUnregister(h) == 0);
        check!(
            "trace.stale",
            EventWrite(h, desc.as_ptr(), 0, 0) == 6 && EventUnregister(h) == 6
        );
    }
    failures
}
