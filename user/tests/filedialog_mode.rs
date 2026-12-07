//! OPENFILENAME ABI consumer. All inputs are real files and ordinary controls.
use super::{require, wide};
use core::{ffi::c_void, ptr};
use win32::*;
#[repr(C)]
struct Config {
    size: u32,
    window: Handle,
    instance: Handle,
    filter: *const u16,
    custom_filter: *mut u16,
    custom_filter_size: u32,
    filter_index: u32,
    file: *mut u16,
    max_file: u32,
    file_title: *mut u16,
    max_file_title: u32,
    directory: *const u16,
    title: *const u16,
    flags: u32,
    file_offset: u16,
    extension_offset: u16,
    default_extension: *const u16,
    parameter: isize,
    hook: Handle,
    template_name: *const u16,
    reserved: *mut c_void,
    reserved_flags: u32,
    extended_flags: u32,
}
const ROOT: &str = "C:\\Users\\Default\\AppData\\Local\\Browse Contract";
const FOLDER: &str = "C:\\Users\\Default\\AppData\\Local\\Browse Contract\\alpha dir";
const CHOSEN: &str =
    "C:\\Users\\Default\\AppData\\Local\\Browse Contract\\alpha dir\\chosen tool.exe";
type Choose = unsafe extern "system" fn(*mut Config) -> i32;
type Error = unsafe extern "system" fn() -> u32;
unsafe fn config(buffer: &mut [u16], title: *const u16, directory: *const u16) -> Config {
    Config {
        size: core::mem::size_of::<Config>() as u32,
        window: ptr::null_mut(),
        instance: ptr::null_mut(),
        filter: w!("Programs\0*.exe;*.com\0All files\0*.*\0").as_ptr(),
        custom_filter: ptr::null_mut(),
        custom_filter_size: 0,
        filter_index: 1,
        file: buffer.as_mut_ptr(),
        max_file: buffer.len() as u32,
        file_title: ptr::null_mut(),
        max_file_title: 0,
        directory,
        title,
        flags: 0x81808,
        file_offset: 0x1234,
        extension_offset: 0x5678,
        default_extension: ptr::null(),
        parameter: 0,
        hook: ptr::null_mut(),
        template_name: ptr::null(),
        reserved: ptr::null_mut(),
        reserved_flags: 0,
        extended_flags: 0,
    }
}
fn create_file(path: &str, bytes: &[u8]) {
    let path = runtime::wide(path);
    let file = files::open(
        &path[..path.len() - 1],
        files::WRITE,
        0,
        files::CREATE_ALWAYS,
    );
    require(file.is_ok(), 681);
    let file = file.unwrap();
    require(files::write_all(file.raw(), bytes).is_ok(), 682);
    require(unsafe { FlushFileBuffers(file.raw()) } != 0, 683);
}
pub unsafe fn interactive() {
    unsafe {
        require(core::mem::size_of::<Config>() == 152, 680);
        for path in [ROOT, FOLDER] {
            require(
                CreateDirectoryW(runtime::wide(path).as_ptr(), ptr::null()) != 0,
                684,
            );
        }
        let bytes = files::contents(&w!("C:\\Windows\\System32\\winver.exe")[..30], 512 * 1024);
        require(bytes.is_ok(), 685);
        let bytes = bytes.unwrap();
        create_file(CHOSEN, &bytes);
        let reread = files::contents(&runtime::wide(CHOSEN)[..CHOSEN.len()], 512 * 1024);
        require(reread.is_ok_and(|value| value == bytes), 686);
        create_file(&alloc::format!("{FOLDER}\\note.txt"), b"Filter contract");
        create_file(
            &alloc::format!("{ROOT}\\root.exe"),
            b"not an executable; picker only",
        );
        let root = runtime::wide(ROOT);
        let folder = runtime::wide(FOLDER);
        let dll = runtime::Library::system("comdlg32.dll");
        require(dll.is_some(), 687);
        let dll = dll.unwrap();
        let choose = dll.function::<Choose>(c"GetOpenFileNameW");
        let error = dll.function::<Error>(c"CommDlgExtendedError");
        require(choose.is_some() && error.is_some(), 688);
        let choose = choose.unwrap();
        let error = error.unwrap();
        let mut buffer = [0; 512];
        buffer[..12].copy_from_slice(&w!("sentinel.txt")[..12]);
        let before = buffer;
        let mut request = config(&mut buffer, w!("Cancel contract").as_ptr(), root.as_ptr());
        request.size = 0;
        require(choose(&mut request) == 0 && error() == 1, 689);
        request.size = 152;
        request.flags |= 0x200;
        require(
            choose(&mut request) == 0 && error() == 2 && GetLastError() == 50,
            690,
        );
        request.flags &= !0x200;
        require(
            choose(&mut request) == 0
                && error() == 0
                && buffer == before
                && request.file_offset == 0x1234
                && request.extension_offset == 0x5678,
            691,
        );
        buffer.fill(0);
        let mut title = [0u16; 64];
        request = config(&mut buffer, w!("Choose contract").as_ptr(), root.as_ptr());
        request.file_title = title.as_mut_ptr();
        request.max_file_title = title.len() as u32;
        require(choose(&mut request) != 0 && error() == 0, 692);
        let result = runtime::units(buffer.as_ptr());
        let expected = runtime::wide(CHOSEN);
        require(
            result == &expected[..expected.len() - 1]
                && request.filter_index == 2
                && request.flags & 1 != 0,
            693,
        );
        let leaf = CHOSEN.rfind('\\').unwrap() + 1;
        let extension = CHOSEN.rfind('.').unwrap() + 1;
        require(
            request.file_offset as usize == leaf
                && request.extension_offset as usize == extension
                && runtime::units(title.as_ptr()) == &w!("chosen tool.exe")[..15],
            694,
        );
        let mut small = [0u16; 4];
        request = config(
            &mut small,
            w!("Small buffer contract").as_ptr(),
            folder.as_ptr(),
        );
        require(
            choose(&mut request) == 0 && error() == 0x3003 && small[0] as usize == CHOSEN.len() + 1,
            695,
        );
        buffer.fill(0);
        request = config(
            &mut buffer,
            w!("Extension contract").as_ptr(),
            folder.as_ptr(),
        );
        request.default_extension = w!("exe").as_ptr();
        request.flags |= 4;
        require(
            choose(&mut request) != 0
                && error() == 0
                && runtime::units(buffer.as_ptr()) == &expected[..expected.len() - 1],
            696,
        );
        let mut cwd = [0; 512];
        let count = GetCurrentDirectoryW(512, cwd.as_mut_ptr());
        require(
            count != 0 && runtime::units(cwd.as_ptr()) == &w!("C:\\Windows\\System32")[..19],
            697,
        );
        drop(dll);
        require(GetModuleHandleW(w!("comdlg32.dll").as_ptr()).is_null(), 698);
    }
}
pub unsafe fn recovered() {
    let original = files::contents(&w!("C:\\Windows\\System32\\winver.exe")[..30], 512 * 1024);
    let stored = files::contents(&runtime::wide(CHOSEN)[..CHOSEN.len()], 512 * 1024);
    require(
        original.is_ok() && stored.is_ok() && original.unwrap() == stored.unwrap(),
        699,
    );
}
