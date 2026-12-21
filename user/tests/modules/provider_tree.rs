use super::{H, record, w};
use core::ptr::{null, null_mut};
#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Locate_DevNodeW(d: *mut u32, name: *const u16, flags: u32) -> u32;
    fn CM_Get_Child(out: *mut u32, d: u32, flags: u32) -> u32;
    fn CM_Get_Parent(out: *mut u32, d: u32, flags: u32) -> u32;
    fn CM_Get_Sibling(out: *mut u32, d: u32, flags: u32) -> u32;
    fn CM_Get_Device_IDW(d: u32, out: *mut u16, count: u32, flags: u32) -> u32;
    fn CM_Open_DevNode_Key(
        d: u32,
        access: u32,
        profile: u32,
        disposition: u32,
        k: *mut H,
        flags: u32,
    ) -> u32;
}
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegOpenKeyExW(root: H, name: *const u16, options: u32, access: u32, out: *mut H) -> i32;
    fn RegCloseKey(k: H) -> i32;
    fn RegEnumValueW(
        k: H,
        index: u32,
        name: *mut u16,
        count: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        bytes: *mut u8,
        n: *mut u32,
    ) -> i32;
    fn RegQueryValueExW(
        k: H,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        bytes: *mut u32,
        n: *mut u32,
    ) -> i32;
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
        let mut root = 0;
        let mut first = 0;
        let mut second = 0;
        let mut name = [0u16; 512];
        let mut key = 0;
        check!(
            "tree.root",
            CM_Locate_DevNodeW(&mut root, null(), 0) == 0 && root != 0
        );
        check!(
            "tree.id",
            CM_Get_Device_IDW(root, name.as_mut_ptr(), 512, 0) == 0
                && name[..13] == w(b"HTREE\\ROOT\\0\0")
        );
        name.fill(42);
        check!(
            "tree.short",
            CM_Get_Device_IDW(root, name.as_mut_ptr(), 3, 0) == 26
                && name[..3] == w(b"HTR")
                && name[3] == 42
        );
        check!(
            "tree.end",
            CM_Get_Sibling(&mut first, root, 0) == 13 && first == 0
        );
        check!(
            "tree.child",
            CM_Get_Child(&mut first, root, 0) == 0 && first != root && first != 0
        );
        check!(
            "tree.sibling",
            CM_Get_Sibling(&mut second, first, 0) == 0 && second != 0 && second != first
        );
        let mut again = 0;
        check!(
            "tree.parents",
            CM_Get_Parent(&mut again, first, 0) == 0
                && again == root
                && CM_Get_Parent(&mut again, second, 0) == 0
                && again == root
        );
        check!("tree.root.parent", CM_Get_Parent(&mut again, root, 0) == 13);
        check!(
            "tree.locate",
            CM_Get_Device_IDW(first, name.as_mut_ptr(), 512, 0) == 0
                && CM_Locate_DevNodeW(&mut again, name.as_ptr(), 0) == 0
                && first == again
        );
        check!("tree.invalid", CM_Get_Child(&mut second, 0, 0) == 5);
        check!(
            "tree.flags",
            CM_Open_DevNode_Key(first, 0x20019, 0, 1, &mut key, 0x80000000) == 4
        );
        check!(
            "tree.disposition",
            CM_Open_DevNode_Key(first, 0x20019, 0, 2, &mut key, 0) == 31
        );
        let path = w(b"SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0");
        let ok = RegOpenKeyExW(
            0x80000002u32 as i32 as isize as H,
            path.as_ptr(),
            0,
            0x20019,
            &mut key,
        ) == 0;
        check!("values.open", ok);
        if ok {
            let mut t = 0;
            let mut n = 512;
            let mut size = 0;
            let mut data = [0u32; 512];
            check!(
                "values.measure",
                RegEnumValueW(
                    key,
                    0,
                    name.as_mut_ptr(),
                    &mut n,
                    null_mut(),
                    &mut t,
                    null_mut(),
                    &mut size
                ) == 0
                    && n > 0
                    && n < 512
                    && name[n as usize] == 0
                    && size > 0
            );
            let mut len = 512;
            let mut bytes = 0;
            check!(
                "values.short",
                RegEnumValueW(
                    key,
                    0,
                    name.as_mut_ptr(),
                    &mut len,
                    null_mut(),
                    &mut t,
                    data.as_mut_ptr().cast(),
                    &mut bytes
                ) == 234
                    && len == n
                    && size == bytes
            );
            len = 512;
            bytes = 2048;
            check!(
                "values.read",
                RegEnumValueW(
                    key,
                    0,
                    name.as_mut_ptr(),
                    &mut len,
                    null_mut(),
                    &mut t,
                    data.as_mut_ptr().cast(),
                    &mut bytes
                ) == 0
                    && len == n
                    && size == bytes
            );
            let mut other = [0u32; 512];
            let mut actual = 2048;
            let mut ty = 0;
            check!(
                "values.compare",
                RegQueryValueExW(
                    key,
                    name.as_ptr(),
                    null_mut(),
                    &mut ty,
                    other.as_mut_ptr(),
                    &mut actual
                ) == 0
                    && ty == t
                    && actual == size
                    && data == other
            );
            len = 512;
            check!(
                "values.end",
                RegEnumValueW(
                    key,
                    10000,
                    name.as_mut_ptr(),
                    &mut len,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut()
                ) == 259
            );
            check!("values.close", RegCloseKey(key) == 0);
        }
    }
    failures
}
