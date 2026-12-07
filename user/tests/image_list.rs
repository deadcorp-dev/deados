//! Native/guest visual regression for mask preservation over patterned pixels.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{comctl32::*, runtime::wide, *};

static mut MASKED: Handle = null_mut();
static mut UNMASKED: Handle = null_mut();
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe extern "system" fn procedure(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PaintStruct::new();
                let dc = BeginPaint(w, &mut ps);
                require(!dc.is_null(), 80);
                let mut pixels = alloc::vec![0u32; 128 * 80];
                for y in 0..80 {
                    for x in 0..128 {
                        pixels[y * 128 + x] = if (x / 4 + y / 4) % 2 == 0 {
                            0x123456
                        } else {
                            0xabcdef
                        };
                    }
                }
                let info = BitmapInfoHeader::top_down_32(128, 80);
                require(
                    SetDIBitsToDevice(
                        dc,
                        0,
                        0,
                        128,
                        80,
                        0,
                        0,
                        0,
                        80,
                        pixels.as_ptr().cast(),
                        (&raw const info).cast(),
                        0,
                    ) != 0,
                    81,
                );
                // ILD_NORMAL defaults to transparent for a newly loaded list;
                // ILD_TRANSPARENT (1) must preserve the destination mask pixels.
                for (list, image, x, y, style) in [
                    (MASKED, 0, 8, 8, 1),
                    (MASKED, 0, 32, 8, 0),
                    (MASKED, 1, 56, 8, 1),
                    (UNMASKED, 0, 80, 8, 1),
                    (MASKED, 0, -4, 40, 1),
                    (MASKED, 0, 116, 40, 1),
                ] {
                    require(ImageList_Draw(list, image, dc, x, y, style) != 0, 82);
                }
                EndPaint(w, &ps);
                0
            }
            WM_KEYDOWN if wp == 27 => {
                DestroyWindow(w);
                0
            }
            WM_CLOSE => {
                DestroyWindow(w);
                0
            }
            WM_DESTROY => {
                require(ImageList_Destroy(MASKED) != 0, 83);
                require(ImageList_Destroy(UNMASKED) != 0, 84);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(w, msg, wp, lp),
        }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let instance = GetModuleHandleW(null());
        MASKED = ImageList_LoadImageW(instance, 101usize as *const u16, 16, 0, 0xff00ff, 0, 0);
        UNMASKED = ImageList_LoadImageW(instance, 101usize as *const u16, 16, 0, 0xffff_ffff, 0, 0);
        require(
            !MASKED.is_null() && !UNMASKED.is_null() && ImageList_GetImageCount(MASKED) == 2,
            85,
        );
        let class = wide("DeadOS.ImageListProbe");
        require(
            RegisterClassExW(&WindowClass {
                size: size_of::<WindowClass>() as u32,
                style: 0,
                procedure: Some(procedure),
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: null_mut(),
                cursor: null_mut(),
                background: GetSysColorBrush(15),
                menu_name: null(),
                class_name: class.as_ptr(),
                small_icon: null_mut(),
            }) != 0,
            86,
        );
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("Image list regression").as_ptr(),
            0x80000000,
            100,
            100,
            128,
            80,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!window.is_null(), 87);
        ShowWindow(window, 5);
        SetFocus(window);
        let mut message = Message::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        ExitProcess(0)
    }
}
