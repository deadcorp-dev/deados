//! Enumerate local device nodes without assuming any particular bus.
use super::{GetLastError, H, record};
use core::ptr::{null, null_mut};
#[link(name = "hid", kind = "raw-dylib")]
unsafe extern "system" {
    fn HidD_GetHidGuid(out: *mut [u32; 4]);
}
#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Get_Device_Interface_List_SizeW(
        n: *mut u32,
        g: *const u32,
        id: *const u16,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        g: *const u32,
        id: *const u16,
        out: *mut u16,
        n: u32,
        flags: u32,
    ) -> u32;
}
#[link(name = "setupapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetupDiGetClassDevsW(class: *const u32, name: *const u16, owner: H, flags: u32) -> H;
    fn SetupDiGetDeviceInstanceIdW(
        h: H,
        d: *const u32,
        out: *mut u16,
        n: u32,
        required: *mut u32,
    ) -> i32;
    fn SetupDiCreateDeviceInfoList(class: *const u32, owner: H) -> H;
    fn SetupDiDestroyDeviceInfoList(set: H) -> i32;
    fn SetupDiEnumDeviceInfo(set: H, index: u32, out: *mut u32) -> i32;
    fn SetupDiGetDevicePropertyW(
        set: H,
        info: *const u32,
        key: *const u32,
        t: *mut u32,
        data: *mut u8,
        len: u32,
        need: *mut u32,
        flags: u32,
    ) -> i32;
    fn SetupDiOpenDeviceInfoW(set: H, name: *const u16, owner: H, flags: u32, out: *mut u32)
    -> i32;
    fn SetupDiEnumDeviceInterfaces(
        set: H,
        device: *const u32,
        guid: *const u32,
        index: u32,
        out: *mut u32,
    ) -> i32;
}
#[repr(C, align(8))]
struct Record([u32; 8]);
impl Record {
    fn new() -> Self {
        Self([32, 0, 0, 0, 0, 0, 0, 0])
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
        let empty = SetupDiCreateDeviceInfoList(null(), 0);
        let set = SetupDiGetClassDevsW(null(), null(), 0, 6);
        check!(
            "setup.open",
            empty != H::MAX && set != H::MAX && set != empty
        );
        let mut d = Record::new();
        check!(
            "setup.empty",
            SetupDiEnumDeviceInfo(empty, 0, d.0.as_mut_ptr()) == 0 && GetLastError() == 259
        );
        let mut it = Record::new();
        check!(
            "setup.interface",
            SetupDiEnumDeviceInterfaces(empty, null(), [0; 4].as_ptr(), 0, it.0.as_mut_ptr()) == 0
                && GetLastError() == 259
        );
        check!(
            "setup.first",
            SetupDiEnumDeviceInfo(set, 0, d.0.as_mut_ptr()) != 0 && d.0[0] == 32
        );
        let instance = [0x78c34fc8, 0x4aca104a, 0x4d52a49e, 0x576e9952, 256];
        let (mut t, mut n) = (0, 0);
        check!(
            "setup.capacity",
            SetupDiGetDevicePropertyW(
                set,
                d.0.as_ptr(),
                instance.as_ptr(),
                &mut t,
                null_mut(),
                0,
                &mut n,
                0
            ) == 0
                && GetLastError() == 122
                && n > 2
                && n <= 1024
                && n % 2 == 0
        );
        let mut buf = [0u16; 512];
        check!(
            "setup.instance",
            SetupDiGetDevicePropertyW(
                set,
                d.0.as_ptr(),
                instance.as_ptr(),
                &mut t,
                buf.as_mut_ptr().cast(),
                1024,
                &mut n,
                0
            ) != 0
                && t == 18
                && buf[0] != 0
                && (2..=1024).contains(&n)
                && buf[n as usize / 2 - 1] == 0
        );
        let mut id = [0u16; 512];
        let mut size = 0;
        check!(
            "setup.id-size",
            SetupDiGetDeviceInstanceIdW(set, d.0.as_ptr(), null_mut(), 0, &mut size) == 0
                && GetLastError() == 122
                && size * 2 == n
        );
        check!(
            "setup.id",
            SetupDiGetDeviceInstanceIdW(set, d.0.as_ptr(), id.as_mut_ptr(), 512, &mut size) != 0
                && id == buf
        );
        let mut hid = [0; 4];
        HidD_GetHidGuid(&mut hid);
        check!(
            "hid.class",
            hid == [0x4d1e55b2, 0x11cff16f, 0x1100cb88, 0x30000011]
        );
        let absent = [0x51439123, 0x2111, 0x123, 1];
        let mut output = [7; 2];
        check!(
            "setup.no-links",
            CM_Get_Device_Interface_List_SizeW(&mut size, absent.as_ptr(), null(), 0) == 0
                && size == 1
                && CM_Get_Device_Interface_ListW(
                    absent.as_ptr(),
                    null(),
                    output.as_mut_ptr(),
                    size,
                    0
                ) == 0
                && output == [0, 7]
        );
        let mut second = Record::new();
        check!(
            "setup.reopen",
            SetupDiOpenDeviceInfoW(empty, buf.as_ptr(), 0, 0, second.0.as_mut_ptr()) != 0
                && second.0[1..6] == d.0[1..6]
        );
        check!(
            "setup.added",
            SetupDiEnumDeviceInfo(empty, 0, second.0.as_mut_ptr()) != 0
                && second.0[1..6] == d.0[1..6]
        );
        check!(
            "setup.cleanup",
            SetupDiDestroyDeviceInfoList(empty) != 0 && SetupDiDestroyDeviceInfoList(set) != 0
        );
        check!(
            "setup.stale",
            SetupDiEnumDeviceInfo(set, 0, d.0.as_mut_ptr()) == 0 && GetLastError() == 6
        );
    }
    failures
}
