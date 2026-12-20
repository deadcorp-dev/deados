use super::{GetLastError, H, record};
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetRawInputDeviceList(list: H, n: *mut u32, size: u32) -> u32;
    fn GetRawInputData(h: H, command: u32, data: H, n: *mut u32, header: u32) -> u32;
    fn GetRawInputDeviceInfoW(h: H, command: u32, data: H, n: *mut u32) -> u32;
    fn RegisterRawInputDevices(devices: H, count: u32, size: u32) -> i32;
    fn DefRawInputProc(packets: H, count: i32, size: u32) -> isize;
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
        let mut n = u32::MAX;
        check!(
            "raw.query",
            GetRawInputDeviceList(0, &mut n, 16) == 0 && n != u32::MAX
        );
        check!(
            "raw.size",
            GetRawInputDeviceList(0, &mut n, 0) == u32::MAX && GetLastError() == 87
        );
        check!(
            "raw.hid",
            GetRawInputDeviceInfoW(0, 0x20000007, 0, &mut n) == u32::MAX && GetLastError() == 6
        );
        check!(
            "raw.packet",
            GetRawInputData(0, 0x10000003, 0, &mut n, 24) == u32::MAX && GetLastError() == 6
        );
        check!(
            "raw.register",
            RegisterRawInputDevices(0, 0, 16) == 0 && GetLastError() == 87
        );
        // RAWINPUTDEVICE: usage page, usage, RIDEV flags, target window.
        let device = |flags: u32| [1u16 as usize | 6 << 16 | (flags as usize) << 32, 0usize];
        let register = |flags| {
            let devices = device(flags);
            RegisterRawInputDevices(devices.as_ptr() as H, 1, 16)
        };
        check!("raw.sink", register(0x100) == 0 && GetLastError() == 87);
        check!("raw.keyboard", register(0) == 1 && register(1) == 1);
        check!(
            "raw.proc",
            DefRawInputProc(0, 0, 24) == 0 && DefRawInputProc(0, 0, 0) == -1
        );
    }
    failures
}
