//! Compare a zero-sized band, button layout and command delivery on both systems.
#![no_std]
#![no_main]
use core::sync::atomic::{AtomicUsize, Ordering};
type H = usize;
#[repr(C)]
struct Button {
    image: i32,
    id: i32,
    state: u8,
    style: u8,
    reserved: [u8; size_of::<H>() - 2],
    data: usize,
    string: isize,
}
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
    fn GetModuleHandleW(name: usize) -> H;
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
    fn InitCommonControlsEx(info: *const [u32; 2]) -> i32;
    fn ImageList_Create(cx: i32, cy: i32, flags: u32, initial: i32, grow: i32) -> H;
    fn ImageList_ReplaceIcon(list: H, index: i32, icon: H) -> i32;
    fn ImageList_GetImageCount(list: H) -> i32;
    fn ImageList_Destroy(list: H) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "user32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        title: usize,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: H,
        id: H,
        instance: H,
        p: usize,
    ) -> H;
    fn GetClassLongW(h: H, index: i32) -> u32;
    fn CreateIconFromResourceEx(
        data: *mut u8,
        bytes: u32,
        icon: i32,
        version: u32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> H;
    fn DestroyIcon(h: H) -> i32;
    fn GetClassInfoExW(instance: H, name: *const u16, record: *mut usize) -> i32;
    fn SendMessageW(h: H, m: u32, w: usize, l: isize) -> isize;
    fn DefWindowProcW(h: H, m: u32, w: usize, l: isize) -> isize;
    #[cfg_attr(target_arch = "x86", link_name = "SetWindowLongW")]
    fn SetWindowLongPtrW(h: H, index: i32, v: isize) -> isize;
    fn DestroyWindow(h: H) -> i32;
    fn IsWindow(h: H) -> i32;
    fn MoveWindow(h: H, x: i32, y: i32, width: i32, height: i32, repaint: i32) -> i32;
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(255) }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
static COMMAND: AtomicUsize = AtomicUsize::new(0);
unsafe extern "system" fn receive(h: H, m: u32, w: usize, l: isize) -> isize {
    if m == 0x111 {
        COMMAND.store(w, Ordering::Relaxed);
        return 0;
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}
fn create(name: &[u8], parent: H, style: u32) -> H {
    let mut class = [0u16; 20];
    for (v, c) in class.iter_mut().zip(name) {
        *v = *c as u16;
    }
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            0,
            style,
            0,
            0,
            if parent == 0 { 256 } else { 0 },
            if parent == 0 { 96 } else { 0 },
            parent,
            0,
            GetModuleHandleW(0),
            0,
        )
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        check(InitCommonControlsEx(&[8, 0x404]) != 0, 1);
        let parent = create(b"Static", 0, 0x80000000);
        check(parent != 0, 2);
        let band = create(b"ReBarWindow32", parent, 0x50800000);
        check(band != 0, 3);
        check(MoveWindow(band, 0, 0, 240, 40, 1) != 0, 4);
        let old = SetWindowLongPtrW(band, -4, receive as *const () as isize);
        check(old != 0, 5);
        let tb = create(b"ToolbarWindow32", band, 0x5000004d);
        check(tb != 0, 6);
        let mut class = [0u16; 16];
        for (c, b) in class.iter_mut().zip(b"ToolbarWindow32") {
            *c = *b as u16;
        }
        let mut record = [0usize; 12];
        record[0] = if size_of::<usize>() == 4 { 48 } else { 80 };
        let atom = GetClassInfoExW(0, class.as_ptr(), record.as_mut_ptr());
        check(atom > 0 && atom as u32 == GetClassLongW(tb, -32), 16);
        check(MoveWindow(tb, 0, 0, 220, 32, 1) != 0, 7);
        SendMessageW(tb, 0x41e, size_of::<Button>(), 0);
        // A 32-bpp RT_ICON with antialiased edges and a padded AND mask.
        static mut ICON_DATA: [u32; 282] = [0; 282];
        let dib = &mut *(&raw mut ICON_DATA);
        dib[..5].copy_from_slice(&[40, 16, 32, 0x00200001, 0]);
        for line in dib[10..266].chunks_exact_mut(16) {
            line[1] = 0x60000000;
            line[2..14].fill(0xff204080);
            line[14] = 0xc0183060;
        }
        let icon = CreateIconFromResourceEx(dib.as_mut_ptr().cast(), 1128, 1, 0x30000, 16, 16, 0);
        check(icon != 0, 17);
        let list = ImageList_Create(16, 16, 0x21, 1, 1);
        check(list != 0 && ImageList_ReplaceIcon(list, -1, icon) == 0, 18);
        check(
            DestroyIcon(icon) != 0 && ImageList_GetImageCount(list) == 1,
            19,
        );
        check(SendMessageW(tb, 0x430, 0, list as isize) == 0, 20);
        let b = Button {
            image: 0,
            id: 43,
            state: 4,
            style: 0,
            reserved: [0; size_of::<H>() - 2],
            data: 12,
            string: -1,
        };
        check(SendMessageW(tb, 0x444, 1, &raw const b as isize) != 0, 8);
        check(
            SendMessageW(tb, 0x418, 0, 0) == 1 && SendMessageW(tb, 0x419, 43, 0) == 0,
            9,
        );
        let mut rect = [0i32; 4];
        check(
            SendMessageW(tb, 0x41d, 0, &raw mut rect as isize) != 0
                && rect[2] > rect[0]
                && rect[3] > rect[1],
            10,
        );
        let point = (((rect[3] + rect[1]) / 2) << 16 | (rect[2] + rect[0]) / 2) as isize;
        for enabled in [0, 1] {
            check(SendMessageW(tb, 0x401, 43, enabled) != 0, 11);
            SendMessageW(tb, 0x201, 1, point);
            SendMessageW(tb, 0x202, 0, point);
            check(
                COMMAND.load(Ordering::Relaxed) == enabled as usize * 43,
                12 + enabled as u32,
            );
        }
        check(
            SendMessageW(tb, 0x416, 0, 0) != 0 && SendMessageW(tb, 0x418, 0, 0) == 0,
            14,
        );
        SetWindowLongPtrW(band, -4, old);
        check(
            DestroyWindow(parent) != 0 && IsWindow(tb) == 0 && IsWindow(band) == 0,
            15,
        );
        check(
            ImageList_GetImageCount(list) == 1 && ImageList_Destroy(list) != 0,
            21,
        );
        ExitProcess(0)
    }
}
