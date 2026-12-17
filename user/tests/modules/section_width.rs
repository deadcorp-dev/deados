//! Compare named and anonymous shared sections and caller-width outputs.
#![no_std]
#![no_main]

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn ExitProcess(n: u32) -> !;
}

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "kernel32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "kernel32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn CreateFileMappingA(
        file: usize,
        attrs: usize,
        protect: u32,
        hi: u32,
        lo: u32,
        name: *const u8,
    ) -> usize;
    fn OpenFileMappingA(access: u32, inherit: i32, name: *const u8) -> usize;
    fn CloseHandle(h: usize) -> i32;
    fn GetLastError() -> u32;
    fn MapViewOfFile(h: usize, access: u32, hi: u32, lo: u32, len: usize) -> *mut u32;
    fn UnmapViewOfFile(base: *mut u32) -> i32;
}
#[cfg_attr(
    target_arch = "x86",
    link(name = "ntdll", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(target_arch = "x86_64", link(name = "ntdll", kind = "raw-dylib"))]
unsafe extern "system" {
    fn NtQuerySection(h: usize, kind: u32, info: *mut u32, bytes: usize, out: *mut usize) -> i32;
    fn NtMapViewOfSection(
        h: usize,
        p: usize,
        base: *mut usize,
        z: usize,
        commit: usize,
        offset: *mut i64,
        len: *mut usize,
        inherit: u32,
        alloc: u32,
        protect: u32,
    ) -> i32;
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
        let name = b"Local\\DeadOSMapWidthCheck\0".as_ptr();
        let a = CreateFileMappingA(usize::MAX, 0, 4, 0, 65536, name);
        check(a != 0, 1);
        let b = OpenFileMappingA(4, 0, name);
        check(b != 0, 2);
        let c = CreateFileMappingA(usize::MAX, 0, 4, 0, 4096, name);
        check(c != 0 && GetLastError() == 183 && CloseHandle(c) != 0, 3);
        let x = MapViewOfFile(a, 2, 0, 0, 0);
        check(!x.is_null(), 4);
        let mut words = [0usize, 0, 0xdeadbeef];
        let mut offset = 0i64;
        check(
            NtMapViewOfSection(
                b,
                usize::MAX,
                words.as_mut_ptr(),
                0,
                0,
                &mut offset,
                words.as_mut_ptr().add(1),
                2,
                0,
                2,
            ) == 0,
            5,
        );
        check(
            words[0] != 0 && words[1] == 65536 && words[2] == 0xdeadbeef,
            6,
        );
        let y = words[0] as *mut u32;
        x.write_volatile(0xa1234567);
        check(y.read_volatile() == 0xa1234567, 7);
        let word = size_of::<usize>() / 4;
        let size = word * 8 + 8;
        let mut info = [0x12345678; 7];
        let mut ret = [0usize, 0xfeed];
        check(
            NtQuerySection(a, 0, info.as_mut_ptr(), size, ret.as_mut_ptr()) == 0,
            8,
        );
        check(
            info[..word].iter().all(|&b| b == 0)
                && info[word] & 0x08000000 != 0
                && info[2 * word] == 65536
                && info[2 * word + 1] == 0
                && info[size / 4] == 0x12345678
                && ret == [size, 0xfeed],
            9,
        );
        check(CloseHandle(a) != 0 && CloseHandle(b) != 0, 10);
        check(
            UnmapViewOfFile(x) != 0 && y.read_volatile() == 0xa1234567 && UnmapViewOfFile(y) != 0,
            11,
        );
        check(OpenFileMappingA(4, 0, name) == 0 && GetLastError() == 2, 12);
        let anon = CreateFileMappingA(usize::MAX, 0, 4, 0, 4096, core::ptr::null());
        check(anon != 0, 13);
        let z = MapViewOfFile(anon, 2, 0, 0, 4096);
        check(!z.is_null() && z.read_volatile() == 0, 14);
        check(UnmapViewOfFile(z) != 0 && CloseHandle(anon) != 0, 15);
        0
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
