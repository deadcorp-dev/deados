//! i386 startup show state, first ShowWindow and process handle lifetime.
#![no_std]
#![no_main]

#[repr(C)]
struct Startup {
    size: u32,
    reserved: usize,
    desktop: usize,
    title: usize,
    position: [u32; 7],
    flags: u32,
    show: u16,
    reserved_len: u16,
    data: usize,
    standard: [usize; 3],
}
const _: () = assert!(size_of::<Startup>() == 68 && core::mem::offset_of!(Startup, show) == 48);
#[link(
    name = "kernel32",
    kind = "raw-dylib",
    import_name_type = "undecorated"
)]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn GetStartupInfoW(info: *mut Startup);
    fn GetModuleFileNameW(module: usize, path: *mut u16, len: u32) -> u32;
    fn CreateProcessW(
        path: *const u16,
        cmd: *mut u16,
        pa: usize,
        ta: usize,
        inherit: i32,
        flags: u32,
        env: usize,
        dir: usize,
        start: *const Startup,
        info: *mut u32,
    ) -> i32;
    fn CloseHandle(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn GetExitCodeProcess(h: usize, status: *mut u32) -> i32;
    fn ExitProcess(n: u32) -> !;
}
#[link(name = "user32", kind = "raw-dylib", import_name_type = "undecorated")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        name: usize,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: usize,
        menu: usize,
        instance: usize,
        param: usize,
    ) -> usize;
    fn ShowWindow(h: usize, state: i32) -> i32;
    fn IsWindowVisible(h: usize) -> i32;
    fn DestroyWindow(h: usize) -> i32;
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let mut si: Startup = core::mem::zeroed();
        if *GetCommandLineW() == 33 {
            GetStartupInfoW(&mut si);
            check(
                si.size == size_of::<Startup>() as u32 && si.flags & 1 != 0 && si.show == 0,
                11,
            );
            let class = [83, 84, 65, 84, 73, 67, 0];
            let h = CreateWindowExW(0, class.as_ptr(), 0, 0x00cf0000, 20, 20, 90, 35, 0, 0, 0, 0);
            check(h != 0 && IsWindowVisible(h) == 0, 12);
            ShowWindow(h, 5);
            check(IsWindowVisible(h) == 0, 13);
            ShowWindow(h, 5);
            check(IsWindowVisible(h) != 0, 14);
            check(DestroyWindow(h) != 0, 15);
            ExitProcess(0)
        }
        let mut path = [0u16; 260];
        let len = GetModuleFileNameW(0, path.as_mut_ptr(), 260);
        check(len > 0 && len < 260, 1);
        let mut cmd = [33u16, 0];
        let mut info = [0u32; 4];
        si.size = size_of::<Startup>() as u32;
        si.flags = 1; // STARTF_USESHOWWINDOW
        si.show = 0; // SW_HIDE
        check(
            CreateProcessW(
                path.as_ptr(),
                cmd.as_mut_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                &si,
                info.as_mut_ptr(),
            ) != 0,
            2,
        );
        check(CloseHandle(info[1] as usize) != 0, 3);
        let child = info[0] as usize;
        check(WaitForSingleObject(child, 15000) == 0, 4);
        let mut status = 99;
        check(GetExitCodeProcess(child, &mut status) != 0, 5);
        check(CloseHandle(child) != 0, 6);
        ExitProcess(status)
    }
}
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
