//! Exercise captured LOGFONT packets and packaged font files from real CPL3.
use core::ptr;
use deados_win32::*;
pub unsafe fn run() {
    unsafe {
        let mut brushes = [0; 64];
        for brush in &mut brushes {
            *brush = CreateSolidBrush(0x123456);
            assert_ne!(*brush, 0);
        }
        assert_eq!(CreateSolidBrush(0x123456), 0);
        assert_eq!(GetLastError(), 8);
        for brush in brushes {
            assert_eq!(DeleteObject(brush), 1);
        }
        static CLASS: [u16; 21] = wide("DeadOS_ProviderProbe\0");
        let class = WindowClass {
            size: core::mem::size_of::<WindowClass>() as u32,
            style: 0,
            procedure: Some(DefWindowProcW),
            class_extra: 0,
            window_extra: 0,
            instance: GetModuleHandleW(ptr::null()),
            icon: 0,
            cursor: 0,
            background: GetSysColorBrush(5),
            menu_name: ptr::null(),
            class_name: CLASS.as_ptr(),
            small_icon: 0,
        };
        assert_ne!(RegisterClassExW(&class), 0);
        for _ in 0..20 {
            assert_eq!(RegisterClassExW(&class), 0);
            assert_eq!(GetLastError(), 1410);
        }
        let window = CreateWindowExW(
            0,
            CLASS.as_ptr(),
            ptr::null(),
            0,
            0,
            0,
            80,
            64,
            0,
            0,
            0,
            ptr::null(),
        );
        assert_ne!(window, 0);
        // Native SetTimer accepts a short request and clamps its interval.
        assert_eq!(SetTimer(window, 1, 1, None), 1);
        assert_eq!(KillTimer(window, 1), 1);
        assert_eq!(SetTimer(window, 1, 1000, None), 1);
        let mut paint = PaintStruct::new();
        paint.dc = 42;
        assert_eq!(BeginPaint(0, &mut paint), 0);
        assert_eq!(paint.dc, 42);
        assert_eq!(DestroyWindow(window), 1);
        for (name, weight) in [
            ("Segoe UI\0", 400),
            ("Segoe UI\0", 700),
            ("Selawik\0", 300),
            ("Selawik\0", 350),
            ("Selawik\0", 600),
            ("MS Shell Dlg 2\0", 400),
            ("Tahoma\0", 700),
        ] {
            let mut face = [0u16; 32];
            for (unit, byte) in face.iter_mut().zip(name.bytes()) {
                *unit = byte as u16;
            }
            let font = CreateFontW(-16, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 0, 0, face.as_ptr());
            if font == 0 || DeleteObject(font | (1usize << 32)) != 0 || DeleteObject(font) == 0 {
                ExitProcess(140);
            }
        }
        if CreateFontW(-16, 0, 0, 0, 400, 1, 0, 0, 1, 0, 0, 0, 0, ptr::null()) != 0 {
            ExitProcess(141);
        }
        const FILE: &str = "C:\\Windows\\Fonts\\tahoma.ttf\0";
        let path = wide::<{ FILE.len() }>(FILE);
        let file = CreateFileW(path.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0);
        if file == usize::MAX {
            ExitProcess(142);
        }
        let mut tag = [0u8; 4];
        let mut read = 0;
        if ReadFile(file, tag.as_mut_ptr().cast(), 4, &mut read, ptr::null_mut()) == 0
            || read != 4
            || tag != [0, 1, 0, 0]
        {
            ExitProcess(143);
        }
        if CloseHandle(file) == 0 {
            ExitProcess(144);
        }
    }
}
