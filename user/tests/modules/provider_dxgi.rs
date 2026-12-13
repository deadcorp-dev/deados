//! DXGI 1.1 discovery, COM identity and ownership without a D3D device.
use super::{H, record};
const IID: [u32; 4] = [0x770aae78, 0x4dbaf26f, 0x3c2529a8, 0x87b3d183];
#[link(name = "dxgi", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateDXGIFactory1(iid: *const u32, out: *mut H) -> u32;
}
unsafe fn method<T: Copy>(object: H, slot: usize) -> T {
    unsafe {
        let vtable = *(object as *const *const H);
        core::mem::transmute_copy(&*vtable.add(slot))
    }
}
type Release = unsafe extern "system" fn(H) -> u32;
type Enum = unsafe extern "system" fn(H, u32, *mut H) -> u32;
type Query = unsafe extern "system" fn(H, *const u32, *mut H) -> u32;
type Description = unsafe extern "system" fn(H, *mut u64) -> u32;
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
        let mut f = 0;
        let bad = [0u32; 4];
        check!(
            "dxgi.invalid",
            CreateDXGIFactory1(bad.as_ptr(), &mut f) == 0x80004002
        );
        let ok = CreateDXGIFactory1(IID.as_ptr(), &mut f) == 0 && f != 0;
        check!("dxgi.factory", ok);
        if !ok {
            return failures;
        }
        let release: Release = method(f, 2);
        let current: unsafe extern "system" fn(H) -> i32 = method(f, 13);
        check!("dxgi.current", current(f) != 0);
        let mut a = 0;
        let enumerate: Enum = method(f, 12);
        check!("dxgi.end", enumerate(f, u32::MAX, &mut a) == 0x887a0002);
        let found = enumerate(f, 0, &mut a) == 0 && a != 0;
        check!("dxgi.first", found);
        if found {
            let get: Description = method(a, 10);
            let mut data = [0u64; 40];
            data[39] = 111;
            check!(
                "dxgi.desc",
                get(a, data.as_mut_ptr()) == 0 && data[0] != 0 && data[37] != 0 && data[39] == 111
            );
            let parent: Query = method(a, 6);
            let mut p = 0;
            check!(
                "dxgi.parent",
                parent(a, IID.as_ptr(), &mut p) == 0 && p == f
            );
            if p != 0 {
                release(p);
            }
            let free: Release = method(a, 2);
            free(a);
        }
        check!("dxgi.release", release(f) == 0);
    }
    failures
}
