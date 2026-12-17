//! i686 comparison of memory property stores, path capture and pixel outputs.
#![no_std]
#![no_main]
use core::ptr::null_mut;
const _: () = assert!(size_of::<usize>() == 4);
type H = usize;
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn ExitProcess(n: u32) -> !;
}
#[link(name = "propsys", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn PSCreateMemoryPropertyStore(iid: *const u32, out: *mut H) -> i32;
    fn InitPropVariantFromCLSID(id: *const u32, v: *mut u64) -> i32;
    fn PSGetPropertyKeyFromName(name: *const u16, key: *mut u32) -> i32;
    fn VariantCompare(a: *const u64, b: *const u64) -> i32;
}
#[link(name = "ole32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn PropVariantClear(v: *mut u64) -> i32;
    fn CoInitializeEx(p: H, f: u32) -> i32;
    fn CoUninitialize();
}
#[link(name = "gdi32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CreateCompatibleDC(h: H) -> H;
    fn CreateBitmap(w: i32, h: i32, planes: u32, bpp: u32, bits: H) -> H;
    fn SelectObject(dc: H, obj: H) -> H;
    fn SetPixel(dc: H, x: i32, y: i32, color: u32) -> u32;
    fn GetPixel(dc: H, x: i32, y: i32) -> u32;
    fn DeleteObject(obj: H) -> i32;
    fn DeleteDC(dc: H) -> i32;
    fn BeginPath(dc: H) -> i32;
    fn EndPath(dc: H) -> i32;
    fn CloseFigure(dc: H) -> i32;
    fn MoveToEx(dc: H, x: i32, y: i32, old: H) -> i32;
    fn LineTo(dc: H, x: i32, y: i32) -> i32;
    fn FillPath(dc: H) -> i32;
    fn SelectClipPath(dc: H, how: u32) -> i32;
    fn SetMiterLimit(dc: H, n: f32, old: *mut f32) -> i32;
    fn GetMiterLimit(dc: H, n: *mut f32) -> i32;
    fn GdiAlphaBlend(
        dst: H,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        src: H,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        blend: u32,
    ) -> i32;
    fn GetTextFaceA(dc: H, n: i32, text: *mut u8) -> i32;
    fn GetTextFaceW(dc: H, n: i32, text: *mut u16) -> i32;
    fn SetEnhMetaFileBits(n: u32, bits: *const u32) -> H;
    fn GetEnhMetaFileBits(h: H, n: u32, bits: *mut u32) -> u32;
    fn DeleteEnhMetaFile(h: H) -> i32;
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
        let iid = [0x886d8eeb, 0x44468cf2, 0xbacd028d, 0x99cfbd1d];
        check(CoInitializeEx(0, 2) == 0, 1);
        let mut obj = 0;
        check(
            PSCreateMemoryPropertyStore(iid.as_ptr(), &mut obj) == 0 && obj != 0,
            2,
        );
        let vt = *(obj as *const *const usize);
        let release: unsafe extern "system" fn(H) -> u32 = core::mem::transmute(*vt.add(2));
        let count: unsafe extern "system" fn(H, *mut u32) -> i32 = core::mem::transmute(*vt.add(3));
        let get: unsafe extern "system" fn(H, *const u32, *mut u64) -> i32 =
            core::mem::transmute(*vt.add(5));
        let set: unsafe extern "system" fn(H, *const u32, *const u64) -> i32 =
            core::mem::transmute(*vt.add(6));
        let mut key = [0u32; 5];
        let mut name = [0u16; 64];
        for (i, &b) in b"System.AppUserModel.ID".iter().enumerate() {
            name[i] = b.into()
        }
        check(
            PSGetPropertyKeyFromName(name.as_ptr(), key.as_mut_ptr()) == 0
                && key[0] == 0x9f4c2855
                && key[4] == 5,
            3,
        );
        let mut v = [0u64; 2];
        check(
            InitPropVariantFromCLSID(iid.as_ptr(), v.as_mut_ptr()) == 0 && v[0] as u16 == 72,
            4,
        );
        check(
            set(obj, key.as_ptr(), v.as_ptr()) == 0 && PropVariantClear(v.as_mut_ptr()) == 0,
            5,
        );
        let mut n = 0;
        check(count(obj, &mut n) == 0 && n == 1, 6);
        check(
            get(obj, key.as_ptr(), v.as_mut_ptr()) == 0 && v[0] as u16 == 72,
            7,
        );
        release(obj);
        check(
            *(v[1] as *const [u32; 4]) == iid && PropVariantClear(v.as_mut_ptr()) == 0,
            8,
        );
        check(VariantCompare([3, 5].as_ptr(), [3, 12].as_ptr()) < 0, 9);
        CoUninitialize();

        let dc = CreateCompatibleDC(0);
        let bmp = CreateBitmap(16, 16, 1, 32, 0);
        let old = SelectObject(dc, bmp);
        check(dc != 0 && bmp != 0 && old != 0, 10);
        check(
            SetPixel(dc, 5, 5, 0x00ff00) == 0x00ff00 && SetPixel(dc, 10, 10, 0x00ff00) == 0x00ff00,
            11,
        );
        check(
            BeginPath(dc) != 0
                && MoveToEx(dc, 2, 2, 0) != 0
                && LineTo(dc, 13, 2) != 0
                && LineTo(dc, 2, 13) != 0
                && CloseFigure(dc) != 0
                && EndPath(dc) != 0,
            12,
        );
        check(GetPixel(dc, 5, 5) == 0x00ff00 && FillPath(dc) != 0, 13);
        check(
            GetPixel(dc, 5, 5) == 0xffffff && GetPixel(dc, 10, 10) == 0x00ff00,
            14,
        );
        check(FillPath(dc) == 0, 15);
        let mut m = 0.0;
        check(
            SetMiterLimit(dc, 4.0, &mut m) != 0
                && m == 10.0
                && GetMiterLimit(dc, &mut m) != 0
                && m == 4.0,
            16,
        );
        check(
            GdiAlphaBlend(dc, 1, 1, 1, 1, dc, 10, 10, 1, 1, 0xff0000) != 0
                && GetPixel(dc, 1, 1) == 0x00ff00,
            17,
        );
        let needed = GetTextFaceW(dc, 0, null_mut());
        let mut ansi = [0u8; 64];
        check(
            needed > 1
                && needed <= 64
                && GetTextFaceW(dc, 64, name.as_mut_ptr()) == needed
                && name[0] != 0
                && name[needed as usize - 1] == 0
                && GetTextFaceW(dc, 2, name.as_mut_ptr()) == 2
                && name[1] == 0,
            18,
        );
        check(
            GetTextFaceA(dc, 0, null_mut()) == needed
                && GetTextFaceA(dc, 64, ansi.as_mut_ptr()) == needed - 1
                && GetTextFaceA(dc, 2, ansi.as_mut_ptr()) == 1
                && ansi[1] == 0,
            24,
        );
        check(
            BeginPath(dc) != 0
                && MoveToEx(dc, 2, 2, 0) != 0
                && LineTo(dc, 13, 2) != 0
                && LineTo(dc, 2, 13) != 0
                && EndPath(dc) != 0
                && SelectClipPath(dc, 5) != 0,
            19,
        );
        check(
            SelectObject(dc, old) == bmp && DeleteObject(bmp) != 0 && DeleteDC(dc) != 0,
            20,
        );
        let mut emf = [0u32; 32];
        emf[0] = 1;
        emf[1] = 108;
        emf[10] = 0x464d4520;
        emf[11] = 0x10000;
        emf[12] = 128;
        emf[13] = 2;
        emf[14] = 1;
        emf[18] = 1024;
        emf[19] = 768;
        emf[20] = 300;
        emf[21] = 200;
        emf[25] = 300000;
        emf[26] = 200000;
        emf[27] = 14;
        emf[28] = 20;
        emf[30] = 16;
        emf[31] = 20;
        let h = SetEnhMetaFileBits(128, emf.as_ptr());
        check(h != 0 && GetEnhMetaFileBits(h, 0, null_mut()) == 128, 21);
        let mut copy = [0u32; 32];
        check(
            GetEnhMetaFileBits(h, 128, copy.as_mut_ptr()) == 128
                && (0..32).all(|i| core::hint::black_box(copy[i]) == emf[i]),
            22,
        );
        check(DeleteEnhMetaFile(h) != 0 && DeleteEnhMetaFile(h) == 0, 23);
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
