//! Look up an installed sans-serif family in the system DirectWrite
//! collection, then use its faces after releasing the collection.
#![no_std]
#![no_main]

use win32::ExitProcess;

type H = usize;
const FACTORY: [u32; 4] = [0xb859ee5a, 0x4b5bd838, 0xdc1ae8a2, 0x48db937d];

#[cfg_attr(
    target_arch = "x86",
    link(name = "dwrite", kind = "raw-dylib", import_name_type = "undecorated")
)]
#[cfg_attr(target_arch = "x86_64", link(name = "dwrite", kind = "raw-dylib"))]
unsafe extern "system" {
    fn DWriteCreateFactory(kind: u32, iid: *const u32, out: *mut H) -> i32;
}

// Vtable slots and signatures from dwrite.h.
macro_rules! com {
    ($obj:expr, $slot:expr, $ret:ty $(,$ty:ty => $arg:expr)*) => {{
        let this: H = $obj;
        let table = *(this as *const *const usize);
        let f:unsafe extern "system" fn(H,$($ty),*)->$ret=core::mem::transmute(*table.add($slot));
        f(this,$($arg),*)
    }}
}
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
fn lookup(catalog: H, text: &str) -> Option<u32> {
    let mut name = [0u16; 32];
    for (a, b) in name.iter_mut().zip(text.encode_utf16()) {
        *a = b;
    }
    let mut index = 0;
    let mut exists = 0;
    unsafe {
        require(
            com!(catalog,5,i32,*const u16=>name.as_ptr(),*mut u32=>&mut index,*mut i32=>&mut exists)
                == 0,
            3,
        );
        if exists == 0 {
            require(index == u32::MAX, 4);
            return None;
        }
        require(index < com!(catalog, 3, u32), 5);
    }
    Some(index)
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut factory = 0;
        let mut catalog = 0;
        require(
            DWriteCreateFactory(0, FACTORY.as_ptr(), &mut factory) == 0 && factory != 0,
            1,
        );
        require(
            com!(factory,3,i32,*mut H=>&mut catalog,i32=>0) == 0 && catalog != 0,
            2,
        );
        com!(factory, 2, u32);
        require(lookup(catalog, "Sans Missing 7922").is_none(), 6);
        // Check the installed fallback family. Use the underlying Selawik
        // family to diagnose loader failures even if Sans is missing.
        let (family_name, index) = if let Some(index) = lookup(catalog, "sAnS") {
            ("Sans", index)
        } else if let Some(index) = lookup(catalog, "sEGOE ui") {
            ("Segoe UI", index)
        } else {
            (
                "Selawik",
                lookup(catalog, "Selawik").unwrap_or_else(|| ExitProcess(7)),
            )
        };
        let mut family = 0;
        require(
            com!(catalog,4,i32,u32=>index,*mut H=>&mut family) == 0 && family != 0,
            8,
        );
        com!(catalog, 2, u32);
        let mut names = 0;
        require(com!(family,6,i32,*mut H=>&mut names) == 0 && names != 0, 9);
        let mut name = [0u16; 32];
        require(
            com!(names,8,i32,u32=>0,*mut u16=>name.as_mut_ptr(),u32=>32) == 0
                && name[..=family_name.len()]
                    .iter()
                    .copied()
                    .eq(family_name.encode_utf16().chain([0])),
            10,
        );
        com!(names, 2, u32);
        for weight in [400, 700] {
            let mut font = 0;
            require(
                com!(family,7,i32,u32=>weight,u32=>5,u32=>0,*mut H=>&mut font) == 0 && font != 0,
                11,
            );
            require(com!(font, 4, u32) == weight, 12);
            let mut face = 0;
            require(com!(font,13,i32,*mut H=>&mut face) == 0 && face != 0, 13);
            com!(font, 2, u32);
            let mut glyph = 0;
            require(
                com!(face,11,i32,*const u32=>&65,u32=>1,*mut u16=>&mut glyph) == 0
                    && glyph > 0
                    && glyph < com!(face, 9, u16),
                14,
            );
            let mut count = 1u32;
            let mut file = 0;
            require(
                com!(face,4,i32,*mut u32=>&mut count,*mut H=>&mut file) == 0
                    && file != 0
                    && count == 1,
                15,
            );
            com!(face, 2, u32);
            let mut key = core::ptr::null();
            let mut size = 0;
            require(
                com!(file,3,i32,*mut *const u8=>&mut key,*mut u32=>&mut size) == 0
                    && !key.is_null()
                    && size > 0,
                16,
            );
            let mut loader = 0;
            require(com!(file,4,i32,*mut H=>&mut loader) == 0 && loader != 0, 17);
            let mut local = 0;
            let iid = [0xb2d9f3ecu32, 0x4a11c9fe, 0x62d8eca2, 0xa2c0f708];
            require(
                com!(loader,0,i32,*const u32=>iid.as_ptr(),*mut H=>&mut local) == 0 && local != 0,
                18,
            );
            com!(loader, 2, u32);
            let mut length = 0;
            require(
                com!(local,4,i32,*const u8=>key,u32=>size,*mut u32=>&mut length) == 0
                    && (1..260).contains(&length),
                19,
            );
            let mut path = [0x3333u16; 261];
            let short =
                com!(local,5,i32,*const u8=>key,u32=>size,*mut u16=>path.as_mut_ptr(),u32=>length);
            require(short as u32 == 0x8007007a, 20);
            require(path[0] == 0 && path[length as usize] == 0x3333, 21);
            require(
                com!(local,5,i32,*const u8=>key,u32=>size,*mut u16=>path.as_mut_ptr(),u32=>length+1)
                    == 0
                    && path[length as usize] == 0
                    && path[1] == 58
                    && path[length as usize + 1] == 0x3333,
                22,
            );
            require(win32::GetFileAttributesW(path.as_ptr()) != u32::MAX, 24);
            let mut time = [u32::MAX; 2];
            require(
                com!(local,6,i32,*const u8=>key,u32=>size,*mut u32=>time.as_mut_ptr()) == 0,
                23,
            );
            com!(local, 2, u32);
            com!(file, 2, u32);
            let handle = win32::CreateFileW(
                path.as_ptr(),
                0x80000000,
                7,
                core::ptr::null(),
                3,
                0,
                core::ptr::null_mut(),
            );
            require(handle as usize != usize::MAX, 26);
            let mut written = win32::FileTime { low: 0, high: 0 };
            let ok = win32::GetFileTime(
                handle,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                &mut written,
            );
            require(win32::CloseHandle(handle) != 0, 27);
            require(ok != 0 && time == [written.low, written.high], 28);
        }
        com!(family, 2, u32);
        require(family_name != "Selawik", 25);
        ExitProcess(0)
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
