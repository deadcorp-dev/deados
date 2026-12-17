//! i686 comparison of IP Helper, Winsock, Automation and USERENV outputs.
#![no_std]
#![no_main]
use core::ptr::null_mut;
const _: () = assert!(size_of::<usize>() == 4);
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn ExitProcess(n: u32) -> !;
}
#[link(
    name = "iphlpapi",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn GetIfTable2(out: *mut *mut u32) -> u32;
    fn FreeMibTable(table: *mut u32);
    fn GetNetworkParams(out: *mut u32, n: *mut u32) -> u32;
    fn GetBestInterface(ip: u32, index: *mut u32) -> u32;
    fn ConvertInterfaceIndexToLuid(index: u32, luid: *mut u64) -> u32;
    fn ConvertInterfaceLuidToIndex(luid: *const u64, index: *mut u32) -> u32;
    fn ConvertInterfaceLuidToGuid(luid: *const u64, guid: *mut u32) -> u32;
    fn ConvertInterfaceLuidToNameW(luid: *const u64, name: *mut u16, n: usize) -> u32;
    fn ConvertInterfaceNameToLuidW(name: *const u16, luid: *mut u64) -> u32;
}
#[link(name = "ws2_32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn WSAStartup(v: u16, data: *mut u32) -> i32;
    fn WSACleanup() -> i32;
    fn socket(f: i32, t: i32, p: i32) -> usize;
    fn closesocket(s: usize) -> i32;
    fn WSAHtonl(s: usize, input: u32, out: *mut u32) -> i32;
    fn WSANtohl(s: usize, input: u32, out: *mut u32) -> i32;
    fn WSANtohs(s: usize, input: u16, out: *mut u16) -> i32;
}
#[link(
    name = "oleaut32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn VariantTimeToSystemTime(d: f64, t: *mut u16) -> i32;
}
#[link(name = "userenv", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CreateEnvironmentBlock(out: *mut *mut u16, token: usize, inherit: i32) -> i32;
    fn DestroyEnvironmentBlock(p: *mut u16) -> i32;
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe { ExitProcess(probe()) }
}
unsafe fn probe() -> u32 {
    unsafe {
        let mut table = null_mut();
        check(GetIfTable2(&mut table) == 0 && !table.is_null(), 1);
        let mut index = 0;
        check(
            GetBestInterface(0x0100007f, &mut index) == 0 && index != 0,
            2,
        );
        let mut luid = 0;
        check(
            ConvertInterfaceIndexToLuid(index, &mut luid) == 0 && luid >> 48 == 24,
            3,
        );
        let mut back = 0;
        check(
            ConvertInterfaceLuidToIndex(&luid, &mut back) == 0 && index == back,
            4,
        );
        let mut name = [0u16; 257];
        check(
            ConvertInterfaceLuidToNameW(&luid, name.as_mut_ptr(), 1) == 8,
            5,
        );
        check(
            ConvertInterfaceLuidToNameW(&luid, name.as_mut_ptr(), 257) == 0 && name[0] != 0,
            6,
        );
        let mut other = 0;
        check(
            ConvertInterfaceNameToLuidW(name.as_ptr(), &mut other) == 0 && other == luid,
            7,
        );
        let mut guid = [0u32; 4];
        check(ConvertInterfaceLuidToGuid(&luid, guid.as_mut_ptr()) == 0, 8);
        let mut found = false;
        for i in 0..*table {
            let r = table.add(2 + 338 * i as usize);
            if *r.add(2) == index {
                check(*r.cast::<u64>() == luid && *r.add(282) == 24, 9);
                for j in 0..4 {
                    check(*r.add(j + 3) == guid[j], 10)
                }
                found = true;
            }
        }
        FreeMibTable(table);
        check(found, 11);
        let mut size = 0;
        check(
            GetNetworkParams(null_mut(), &mut size) == 111 && size >= 584 && size <= 2048,
            12,
        );
        let mut fixed = [0u32; 512];
        check(
            GetNetworkParams(fixed.as_mut_ptr(), &mut size) == 0 && fixed[0] != 0,
            13,
        );
        let mut startup = [0u32; 128];
        check(WSAStartup(0x202, startup.as_mut_ptr()) == 0, 14);
        let s = socket(2, 2, 17);
        check(s != usize::MAX, 15);
        let mut v = 0;
        check(WSAHtonl(s, 0x12345678, &mut v) == 0 && v == 0x78563412, 16);
        check(WSANtohl(s, v, &mut v) == 0 && v == 0x12345678, 17);
        let mut v16 = 0;
        check(WSANtohs(s, 0x1234, &mut v16) == 0 && v16 == 0x3412, 18);
        check(
            closesocket(s) == 0 && WSAHtonl(s, 0, &mut v) == -1 && WSACleanup() == 0,
            19,
        );
        let mut t = [0u16; 8];
        check(
            VariantTimeToSystemTime(-1.25, t.as_mut_ptr()) != 0
                && t == [1899, 12, 5, 29, 6, 0, 0, 0],
            20,
        );
        check(
            VariantTimeToSystemTime(-657434.0, t.as_mut_ptr()) != 0 && t[0] == 100,
            21,
        );
        check(VariantTimeToSystemTime(2958466.0, t.as_mut_ptr()) == 0, 22);
        let mut block = null_mut();
        check(
            CreateEnvironmentBlock(&mut block, 0, 0) != 0 && !block.is_null() && *block != 0,
            23,
        );
        check(DestroyEnvironmentBlock(block) != 0, 24);
        0
    }
}
#[unsafe(no_mangle)]
static _fltused: i32 = 0;
#[unsafe(no_mangle)]
unsafe extern "C" fn memset(p: *mut core::ffi::c_void, v: i32, n: usize) -> *mut core::ffi::c_void {
    for i in 0..n {
        unsafe { p.cast::<u8>().add(i).write_volatile(v as u8) }
    }
    p
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}
