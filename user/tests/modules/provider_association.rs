use super::{H, record, w};
#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHCreateAssociationRegistration(id: *const [u32; 4], out: *mut H) -> u32;
}
#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoTaskMemFree(p: *mut u16);
}
const REG: [u32; 4] = [0x4e530b0a, 0x4c77e611, 0x3190aca3, 0x1b2822d0];
pub unsafe fn test(guest: bool) -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let mut obj = 1;
        let hr = SHCreateAssociationRegistration(&[0; 4], &mut obj);
        record("assoc.unsupported", hr);
        check!("assoc.cleared", obj == 0);
        let hr = SHCreateAssociationRegistration(&REG, &mut obj);
        check!("assoc.create", hr == 0 && obj != 0);
        if hr == 0 && obj != 0 {
            let table = *(obj as *const *const H);
            let query: unsafe extern "system" fn(H, *const [u32; 4], *mut H) -> u32 =
                core::mem::transmute(*table);
            let release: unsafe extern "system" fn(H) -> u32 = core::mem::transmute(*table.add(2));
            let current: unsafe extern "system" fn(H, *const u16, u32, u32, *mut H) -> u32 =
                core::mem::transmute(*table.add(3));
            let mut p = 0;
            check!(
                "assoc.identity",
                query(obj, &[0, 0, 0xc0, 0x46000000], &mut p) == 0 && p == obj
            );
            if p != 0 {
                release(p);
            }
            for (key, name, kind, level) in [
                (
                    "assoc.url",
                    w(b"deados-probe-missing-31858\0").as_slice(),
                    1,
                    1,
                ),
                (
                    "assoc.ext",
                    w(b".deados-probe-missing-31858\0").as_slice(),
                    0,
                    1,
                ),
                (
                    "assoc.machine",
                    w(b"deados-probe-missing-31858\0").as_slice(),
                    1,
                    0,
                ),
                (
                    "assoc.user",
                    w(b"deados-probe-missing-31858\0").as_slice(),
                    1,
                    2,
                ),
            ] {
                let mut out = 1;
                let hr = current(obj, name.as_ptr(), kind, level, &mut out);
                record(key, hr);
                if hr == 0 {
                    CoTaskMemFree(out as *mut u16);
                }
                if out != 0 {
                    failures += 1;
                }
            }
            if guest {
                let mut out = 0;
                let hr = current(obj, w(b"deados\0").as_ptr(), 1, 0, &mut out);
                let expected = w(b"\"%SystemRoot%\\System32\\winver.exe\" \"%1\"\0");
                if hr != 0
                    || out == 0
                    || !expected
                        .iter()
                        .enumerate()
                        .all(|(i, &unit)| *(out as *const u16).add(i) == unit)
                {
                    failures += 1;
                }
                if hr == 0 {
                    CoTaskMemFree(out as *mut u16);
                }
            }
            check!("assoc.release", release(obj) == 0);
        }
    }
    failures
}
