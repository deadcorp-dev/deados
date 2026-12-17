//! Classic controls, owned image strips, natural ordering and SList removal.
#![no_std]
#![no_main]
use core::ptr;
#[repr(C, align(16))]
struct Aligned([usize; 2]);
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn InitializeSListHead(head: *mut Aligned);
    fn InterlockedPushEntrySList(head: *mut Aligned, node: *mut Aligned) -> *mut Aligned;
    fn InterlockedPopEntrySList(head: *mut Aligned) -> *mut Aligned;
    fn InterlockedFlushSList(head: *mut Aligned) -> *mut Aligned;
    fn DosDateTimeToFileTime(date: u16, time: u16, out: *mut u64) -> i32;
    fn NormalizeString(form: i32, src: *const u16, n: i32, out: *mut u16, count: i32) -> i32;
    fn GetNumberFormatW(
        locale: u32,
        flags: u32,
        value: *const u16,
        format: usize,
        out: *mut u16,
        count: i32,
    ) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "shlwapi", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "shlwapi", kind = "raw-dylib"))]
unsafe extern "system" {
    fn StrCmpLogicalW(a: *const u16, b: *const u16) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "comctl32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "comctl32", kind = "raw-dylib"))]
unsafe extern "system" {
    #[link_ordinal(17)]
    fn InitCommonControls();
    fn ImageList_Create(cx: i32, cy: i32, flags: u32, initial: i32, grow: i32) -> usize;
    fn ImageList_Add(list: usize, bitmap: usize, mask: usize) -> i32;
    fn ImageList_GetImageCount(list: usize) -> i32;
    fn ImageList_Destroy(list: usize) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "gdi32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn CreateBitmap(cx: i32, cy: i32, planes: u32, bits: u32, init: *const u32) -> usize;
    fn DeleteObject(object: usize) -> i32;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        InitCommonControls();
        let list = ImageList_Create(16, 16, 24, 1, 1);
        check(list != 0 && ImageList_GetImageCount(list) == 0, 1);
        let image = CreateBitmap(32, 16, 1, 32, [0x123456; 512].as_ptr());
        check(image != 0, 2);
        check(
            ImageList_Add(list, image, 0) == 0 && ImageList_Add(list, image, 0) == 2,
            3,
        );
        check(
            DeleteObject(image) != 0 && ImageList_GetImageCount(list) == 4,
            4,
        );
        check(ImageList_Destroy(list) != 0, 5);
        let cmp = |a: &[u16], b: &[u16]| StrCmpLogicalW(a.as_ptr(), b.as_ptr());
        check(cmp(&[65, 57, 0], &[97, 49, 48, 0]) < 0, 6);
        check(cmp(&[48, 50, 0], &[50, 0]) < 0, 7);
        check(cmp(&[65, 0], &[97, 0]) == 0, 8);
        let mut time = 0u64;
        check(
            DosDateTimeToFileTime(33, 0, &mut time) != 0 && time == 119600064000000000,
            9,
        );
        let mut data = [0u16; 16];
        check(
            NormalizeString(1, [101, 769, 0].as_ptr(), -1, data.as_mut_ptr(), 16) == 2
                && data[0] == 233
                && data[1] == 0,
            10,
        );
        check(
            NormalizeString(2, [233].as_ptr(), 1, data.as_mut_ptr(), 16) == 2
                && data[0] == 101
                && data[1] == 769,
            11,
        );
        check(
            GetNumberFormatW(
                0x409,
                0,
                [49, 50, 51, 52, 0].as_ptr(),
                0,
                data.as_mut_ptr(),
                16,
            ) == 9
                && data[1] == 44
                && data[5] == 46,
            12,
        );
        let mut h = Aligned([0; 2]);
        let mut a = Aligned([0; 2]);
        let mut b = Aligned([0; 2]);
        InitializeSListHead(&mut h);
        check(InterlockedPopEntrySList(&mut h).is_null(), 13);
        check(InterlockedPushEntrySList(&mut h, &mut a).is_null(), 14);
        check(ptr::eq(InterlockedPushEntrySList(&mut h, &mut b), &a), 15);
        check(ptr::eq(InterlockedPopEntrySList(&mut h), &b), 16);
        check(ptr::eq(InterlockedFlushSList(&mut h), &a), 17);
        check(InterlockedPopEntrySList(&mut h).is_null(), 18);
        ExitProcess(0)
    }
}
