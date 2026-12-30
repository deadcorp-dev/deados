//! Verify OWNER RIGHTS on a named mapping and a derived token's default ACL.
#![no_std]
#![no_main]

use win32::*;

#[cfg_attr(
    target_arch = "x86",
    link(
        name = "advapi32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(target_arch = "x86_64", link(name = "advapi32", kind = "raw-dylib"))]
unsafe extern "system" {
    fn OpenProcessToken(h: Handle, access: u32, out: *mut Handle) -> i32;
    fn CreateRestrictedToken(
        token: Handle,
        flags: u32,
        disable: u32,
        disabled: usize,
        delete: u32,
        privileges: usize,
        restrict: u32,
        restricting: usize,
        result: *mut Handle,
    ) -> i32;
    fn SetTokenInformation(token: Handle, class: u32, data: usize, n: u32) -> i32;
    fn GetTokenInformation(token: Handle, class: u32, data: usize, n: u32, len: *mut u32) -> i32;
}

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    let mut name = *b"Local\\DeadOSOwner00000000\0";
    let pid = unsafe { GetCurrentProcessId() };
    for i in 0..8 {
        name[name.len() - 2 - i] = b"0123456789abcdef"[((pid >> (4 * i)) & 15) as usize];
    }
    let wide = name.map(u16::from);
    let name = wide.as_ptr();
    // D:(A;;0x4;;;OW) grants only FILE_MAP_READ to the owner.
    let mut sd = [
        0x80040001u32,
        0,
        0,
        0,
        20,
        0x1c0002,
        1,
        0x140000,
        4,
        0x101,
        0x03000000,
        4,
    ];
    let attrs = SecurityAttributes {
        length: size_of::<SecurityAttributes>() as u32,
        descriptor: sd.as_mut_ptr().cast(),
        inherit: 0,
    };
    unsafe {
        let map = CreateFileMappingW(
            usize::MAX as Handle,
            (&raw const attrs).cast(),
            4,
            0,
            1024,
            name,
        );
        require(!map.is_null() && GetLastError() == 0, 1);
        let reader = OpenFileMappingW(4, 0, name);
        require(!reader.is_null() && CloseHandle(reader) != 0, 2);
        for (access, code) in [(2, 3), (0x20000, 4), (0x40000, 5)] {
            require(
                OpenFileMappingW(access, 0, name).is_null() && GetLastError() == 5,
                code,
            );
        }
        require(CloseHandle(map) != 0, 6);
        // Only modify a private derivative. No change to the caller's token.
        let mut token = core::ptr::null_mut();
        let mut filtered = core::ptr::null_mut();
        require(
            OpenProcessToken(usize::MAX as Handle, 0x8a, &mut token) != 0,
            7,
        );
        require(
            CreateRestrictedToken(token, 1, 0, 0, 0, 0, 0, 0, &mut filtered) != 0,
            8,
        );
        // The default ACL grants the owner READ_CONTROL only.
        sd[8] = 0x20000;
        let acl = sd.as_ptr().add(5);
        let word = size_of::<usize>() as u32;
        require(
            SetTokenInformation(filtered, 6, (&raw const acl) as usize, word) != 0,
            9,
        );
        sd[8] = 2;
        core::hint::black_box(&sd);
        let mut out = [0usize; 16];
        let mut n = 0;
        require(
            GetTokenInformation(
                filtered,
                6,
                out.as_mut_ptr() as usize,
                size_of_val(&out) as u32,
                &mut n,
            ) != 0,
            10,
        );
        require(n == word + 28 && out[0] == out.as_ptr().add(1) as usize, 11);
        let copied = out.as_ptr().add(1).cast::<u32>();
        require(
            copied.add(3).read() == 0x20000
                && copied.add(5).read() == 0x03000000
                && copied.add(6).read() == 4,
            12,
        );
        require(CloseHandle(filtered) != 0 && CloseHandle(token) != 0, 13);
        ExitProcess(0)
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
