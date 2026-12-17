//! Selected ShellExecute provider over actual registry classes and process APIs.
mod extract;
mod association;
use crate::{files, ntdll, *};
use core::{ffi::c_void, ptr};

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn IsUserAnAdmin() -> i32 {
    unsafe { arch::service(abi::ADMIN_MEMBERSHIP_SERVICE, &[]) as i32 }
}

#[repr(C)]
pub struct ExecuteInfo {
    pub size: u32,
    pub mask: u32,
    pub window: Handle,
    pub verb: *const u16,
    pub file: *const u16,
    pub parameters: *const u16,
    pub directory: *const u16,
    pub show: i32,
    pub instance: Handle,
    pub id_list: *mut c_void,
    pub class: *const u16,
    pub class_key: Handle,
    pub hot_key: u32,
    pub icon: Handle,
    pub process: Handle,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<ExecuteInfo>() == 112);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<ExecuteInfo>() == 60);
struct Work {
    target: [u16; 32767],
    template: [u16; 32767],
    expanded: [u16; 32767],
    token: [u16; 32767],
    packet: [u64; 8194],
}
static mut WORK: Work = Work {
    target: [0; 32767],
    template: [0; 32767],
    expanded: [0; 32767],
    token: [0; 32767],
    packet: [0; 8194],
};
static mut ACTIVE: bool = false;
unsafe fn text<'a>(pointer: *const u16) -> Result<&'a [u16], u32> {
    if pointer.is_null() {
        return Ok(&[]);
    }
    let mut count = 0;
    while count < 32766 && unsafe { *pointer.add(count) } != 0 {
        count += 1;
    }
    if count == 32766 && unsafe { *pointer.add(count) } != 0 {
        return Err(206);
    }
    Ok(unsafe { core::slice::from_raw_parts(pointer, count) })
}
unsafe fn value(
    class: &[u16],
    suffix: &str,
    name: &[u16],
    output: &mut [u16],
    packet: &mut [u64],
) -> Result<usize, u32> {
    const PREFIX: &str = "\\Registry\\Machine\\Software\\Classes\\";
    let mut path = [0; 512];
    let length = PREFIX.len() + class.len() + usize::from(!suffix.is_empty()) + suffix.len();
    if length > path.len() {
        return Err(206);
    }
    for (out, byte) in path.iter_mut().zip(PREFIX.bytes()) {
        *out = u16::from(byte);
    }
    path[PREFIX.len()..PREFIX.len() + class.len()].copy_from_slice(class);
    let mut at = PREFIX.len() + class.len();
    if !suffix.is_empty() {
        path[at] = 92;
        at += 1;
        for (out, byte) in path[at..].iter_mut().zip(suffix.bytes()) {
            *out = u16::from(byte);
        }
    }
    let key = unsafe { ntdll::open_key(0, &path[..length], 1) }
        .map_err(|status| files::status_error(status))?;
    let name = ntdll::UnicodeString::from_slice(name);
    let mut returned = 0;
    let status = unsafe {
        ntdll::NtQueryValueKey(
            key,
            &name,
            2,
            packet.as_mut_ptr().cast(),
            (packet.len() * 8) as u32,
            &mut returned,
        )
    };
    unsafe {
        ntdll::NtClose(key);
    }
    if status < 0 {
        return Err(files::status_error(status));
    }
    let bytes =
        unsafe { core::slice::from_raw_parts(packet.as_ptr().cast::<u8>(), packet.len() * 8) };
    let kind = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let data = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    if !matches!(kind, 1 | 2)
        || data < 2
        || data & 1 != 0
        || data + 12 > returned as usize
        || data / 2 > output.len()
    {
        return Err(13);
    }
    let units = data / 2;
    for (out, pair) in output[..units]
        .iter_mut()
        .zip(bytes[12..12 + data].chunks_exact(2))
    {
        *out = u16::from_le_bytes(pair.try_into().unwrap());
    }
    if output[units - 1] != 0 || output[..units - 1].contains(&0) {
        return Err(13);
    }
    Ok(units - 1)
}
fn equal_ascii(text: &[u16], expected: &str) -> bool {
    text.len() == expected.len()
        && text
            .iter()
            .zip(expected.bytes())
            .all(|(&a, b)| a <= 127 && (a as u8).eq_ignore_ascii_case(&b))
}
unsafe fn execute(info: &mut ExecuteInfo) -> Result<Handle, u32> {
    if info.mask & !0x540 != 0
        || !info.id_list.is_null()
        || !info.class.is_null()
        || info.class_key != 0
        || !matches!(info.show, 1 | 5 | 10)
    {
        return Err(50);
    }
    let verb = unsafe { text(info.verb) }?;
    // DeadOS drive verb. Only explicit roots may retire a USB device.
    if equal_ascii(verb, "eject") {
        let root = unsafe { text(info.file) }?;
        if !matches!(root, [65..=90 | 97..=122, 58, 92])
            || !unsafe { text(info.parameters) }?.is_empty()
        {
            return Err(87);
        }
        let drive = (root[0] as u8).to_ascii_uppercase();
        let status = unsafe { arch::service(abi::VOLUME_EJECT_SERVICE, &[u64::from(drive)]) };
        return if status == 0 {
            Ok(0)
        } else {
            Err(status as u32)
        };
    }
    if !verb.is_empty() && !equal_ascii(verb, "open") {
        return Err(1155);
    }
    let input = unsafe { text(info.file) }?;
    if input.is_empty() {
        return Err(2);
    }
    let parameters = unsafe { text(info.parameters) }?;
    let work = unsafe { &mut *(&raw mut WORK) };
    work.target[..input.len()].copy_from_slice(input);
    work.target[input.len()] = 0;
    let mut target_units = input.len();
    let colon = input.iter().position(|u| *u == 58);
    let protocol = colon.filter(|index| {
        *index > 1
            && input[..*index].iter().enumerate().all(|(i, u)| {
                matches!(*u,65..=90|97..=122) || i > 0 && matches!(*u, 48..=57 | 43 | 45 | 46)
            })
    });
    let mut class = [0; 512];
    let class_units;
    if let Some(length) = protocol {
        if length > class.len() {
            return Err(206);
        }
        class[..length].copy_from_slice(&input[..length]);
        class_units = length;
        let marker = crate::wide::<12>("URL Protocol");
        unsafe {
            value(
                &class[..length],
                "",
                &marker,
                &mut work.template,
                &mut work.packet,
            )
        }
        .map_err(|e| if matches!(e, 2 | 3) { 1155 } else { e })?;
    } else {
        let mut directory = [0; 512];
        let count = unsafe { GetCurrentDirectoryW(512, directory.as_mut_ptr()) };
        if count == 0 || count >= 512 {
            return Err(3);
        }
        let requested_directory = unsafe { text(info.directory) }?;
        let count = if requested_directory.is_empty() {
            count as usize
        } else {
            let count = deados_filename::path::absolute(
                requested_directory,
                &directory[..count as usize],
                &mut work.token[..511],
            )?;
            directory[..count].copy_from_slice(&work.token[..count]);
            count
        };
        target_units =
            deados_filename::path::absolute(input, &directory[..count], &mut work.target[..32766])?;
        work.target[target_units] = 0;
        let attributes = unsafe { GetFileAttributesW(work.target.as_ptr()) };
        if attributes == u32::MAX {
            return Err(unsafe { GetLastError() });
        }
        if attributes & 16 != 0 {
            class[..6].copy_from_slice(&crate::wide::<6>("Folder"));
            class_units = 6;
        } else {
            let leaf = work.target[..target_units]
                .rsplit(|u| *u == 92)
                .next()
                .unwrap();
            let dot = leaf.iter().rposition(|u| *u == 46).ok_or(1155u32)?;
            let extension = &leaf[dot..];
            if equal_ascii(extension, ".exe") || equal_ascii(extension, ".com") {
                let count = deados_parameters::command::quote(
                    work.target[..target_units].iter().copied(),
                    &mut work.template[..32766],
                )
                .map_err(|_| 206u32)?;
                let total = count + usize::from(!parameters.is_empty()) + parameters.len();
                if total >= 32767 {
                    return Err(206);
                }
                let mut at = count;
                if !parameters.is_empty() {
                    work.template[at] = 32;
                    at += 1;
                    work.template[at..total].copy_from_slice(parameters);
                }
                work.template[total] = 0;
                return unsafe { spawn(work.template.as_mut_ptr(), info.directory) };
            }
            let units = unsafe { value(extension, "", &[], &mut work.template, &mut work.packet) }
                .map_err(|e| if matches!(e, 2 | 3) { 1155 } else { e })?;
            if units == 0 || units > class.len() {
                return Err(1155);
            }
            class[..units].copy_from_slice(&work.template[..units]);
            class_units = units;
        }
    }
    unsafe {
        value(
            &class[..class_units],
            "shell\\open\\command",
            &[],
            &mut work.template,
            &mut work.packet,
        )
    }
    .map_err(|e| if matches!(e, 2 | 3) { 1155 } else { e })?;
    let expanded = unsafe {
        ExpandEnvironmentStringsW(work.template.as_ptr(), work.expanded.as_mut_ptr(), 32767)
    };
    if expanded == 0 {
        return Err(unsafe { GetLastError() });
    }
    if expanded > 32767 {
        return Err(206);
    }
    deados_parameters::association::render(
        &work.expanded[..expanded as usize - 1],
        &work.target[..target_units],
        parameters,
        &mut work.token,
        &mut work.template,
    )?;
    unsafe { spawn(work.template.as_mut_ptr(), info.directory) }
}
unsafe fn spawn(command: *mut u16, directory: *const u16) -> Result<Handle, u32> {
    let mut startup: StartupInfo = unsafe { core::mem::zeroed() };
    startup.size = core::mem::size_of::<StartupInfo>() as u32;
    let mut process = ProcessInformation::default();
    if unsafe {
        CreateProcessW(
            ptr::null(),
            command,
            ptr::null(),
            ptr::null(),
            0,
            0,
            ptr::null(),
            directory,
            &startup,
            &mut process,
        )
    } == 0
    {
        return Err(unsafe { GetLastError() });
    }
    unsafe {
        CloseHandle(process.thread);
    }
    Ok(process.process)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShellExecuteExW(info: *mut ExecuteInfo) -> i32 {
    if info.is_null() {
        unsafe {
            SetLastError(87);
        }
        return 0;
    }
    let info = unsafe { &mut *info };
    if info.size as usize != core::mem::size_of::<ExecuteInfo>() {
        unsafe {
            SetLastError(87);
        }
        return 0;
    }
    if unsafe { ACTIVE } {
        unsafe {
            SetLastError(170);
        }
        return 0;
    }
    unsafe {
        ACTIVE = true;
    }
    info.process = 0;
    let result = unsafe { execute(info) };
    unsafe {
        ACTIVE = false;
    }
    match result {
        Ok(process) => {
            info.instance = 33;
            if info.mask & 0x40 != 0 {
                info.process = process;
            } else if process != 0 {
                unsafe {
                    CloseHandle(process);
                }
            }
            1
        }
        Err(error) => {
            info.instance = 31;
            unsafe {
                SetLastError(error);
            }
            0
        }
    }
}
pub unsafe fn open(window: Handle, target: *const u16, parameters: *const u16) -> Result<(), u32> {
    let mut info = ExecuteInfo {
        size: core::mem::size_of::<ExecuteInfo>() as u32,
        mask: 0x500,
        window,
        file: target,
        parameters,
        show: 1,
        ..unsafe { core::mem::zeroed() }
    };
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        Err(unsafe { GetLastError() })
    } else {
        Ok(())
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShellExecuteW(
    owner: Handle,
    verb: *const u16,
    file: *const u16,
    parameters: *const u16,
    directory: *const u16,
    show: i32,
) -> Handle {
    let mut info = ExecuteInfo {
        size: size_of::<ExecuteInfo>() as u32,
        window: owner,
        verb,
        file,
        parameters,
        directory,
        show,
        ..unsafe { core::mem::zeroed() }
    };
    if unsafe { ShellExecuteExW(&raw mut info) } != 0 {
        return info.instance;
    }
    match unsafe { GetLastError() } {
        2 => 2,
        3 => 3,
        5 | 740 => 5,
        8 | 14 => 8,
        11 | 193 => 11,
        32 => 26,
        126 => 32,
        1155 => 31,
        _ => 0,
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FindExecutableW(
    file: *const u16,
    dir: *const u16,
    out: *mut u16,
) -> Handle {
    if file.is_null() || out.is_null() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let mut path = [0u16; 260];
    let n = unsafe {
        crate::full_path::SearchPathW(
            dir,
            file,
            ptr::null(),
            260,
            path.as_mut_ptr(),
            ptr::null_mut(),
        )
    } as usize;
    if n == 0 {
        return 2;
    }
    if n >= 260 {
        unsafe { SetLastError(206) };
        return 0;
    }
    if n < 4
        || !path[n - 4..n]
            .iter()
            .zip(b".exe")
            .all(|(&c, b)| c < 128 && (c as u8).eq_ignore_ascii_case(b))
    {
        unsafe { SetLastError(1155) };
        return 31;
    }
    unsafe { ptr::copy_nonoverlapping(path.as_ptr(), out, n + 1) };
    33
}
// SHELLEXECUTEINFOA shares the W layout. Only capture active string fields.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ShellExecuteExA(info: *mut ExecuteInfo) -> i32 {
    if info.is_null() || unsafe { (*info).size } as usize != size_of::<ExecuteInfo>() {
        unsafe { SetLastError(87) };
        return 0;
    }
    unsafe {
        let i = &*info;
        let (Ok(verb), Ok(file), Ok(parameters), Ok(directory)) = (
            ansi::wide(i.verb.cast()),
            ansi::wide(i.file.cast()),
            ansi::wide(i.parameters.cast()),
            ansi::wide(i.directory.cast()),
        ) else {
            SetLastError(206);
            return 0;
        };
        if i.mask & 1 != 0 {
            SetLastError(50);
            return 0;
        }
        let mut w: ExecuteInfo = core::mem::zeroed();
        w.size = i.size;
        w.mask = i.mask;
        w.window = i.window;
        w.verb = ansi::optional(&verb);
        w.file = ansi::optional(&file);
        w.parameters = ansi::optional(&parameters);
        w.directory = ansi::optional(&directory);
        w.show = i.show;
        let ok = ShellExecuteExW(&mut w);
        (*info).process = w.process;
        (*info).instance = w.instance;
        ok
    }
}

#[repr(C)]
#[cfg_attr(target_pointer_width = "32", repr(packed))]
pub struct FileInfoA {
    icon: Handle,
    index: i32,
    attributes: u32,
    display: [u8; 260],
    kind: [u8; 80],
}
const _: () = {
    assert!(core::mem::offset_of!(FileInfoA, display) == size_of::<Handle>() + 8);
    assert!(
        size_of::<FileInfoA>()
            == if cfg!(target_pointer_width = "64") {
                360
            } else {
                352
            }
    );
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetFileInfoA(
    path: *const u8,
    attrs: u32,
    info: *mut FileInfoA,
    size: u32,
    flags: u32,
) -> usize {
    if path.is_null() || info.is_null() || (size as usize) < size_of::<FileInfoA>() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let system_index = flags & 0x4000 != 0;
    if flags & !0x4711 != 0 || system_index && flags & 1 == 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let Ok(wide) = (unsafe { ansi::wide(path) }) else {
        unsafe { SetLastError(206) };
        return 0;
    };
    let mut result = FileInfoW {
        icon: 0,
        index: 0,
        attributes: 0,
        display: [0; 260],
        kind: [0; 80],
    };
    unsafe {
        let status = SHGetFileInfoW(wide.as_ptr(), attrs, &mut result, size_of::<FileInfoW>() as u32, flags);
        if status == 0 {
            return 0;
        }
        if flags & 0x100 != 0 {
            (*info).icon = result.icon;
        }
        if flags & 0x4100 != 0 {
            (*info).index = result.index;
        }
        if flags & 0x200 != 0 {
            let display = result.display;
            let n = display.iter().position(|&x| x == 0).unwrap();
            ansi::copy(&display[..n], (&raw mut (*info).display).cast(), 260);
        }
        if flags & 0x400 != 0 {
            let kind = result.kind;
            let n = kind.iter().position(|&x| x == 0).unwrap();
            ansi::copy(&kind[..n], (&raw mut (*info).kind).cast(), 80);
        }
        status
    }
}

#[repr(C)]
#[cfg_attr(target_pointer_width = "32", repr(packed))]
pub struct FileInfoW {
    icon: Handle,
    index: i32,
    attributes: u32,
    display: [u16; 260],
    kind: [u16; 80],
}
const _: () = {
    assert!(core::mem::offset_of!(FileInfoW, display) == size_of::<Handle>() + 8);
    assert!(size_of::<FileInfoW>() == if size_of::<Handle>() == 8 { 696 } else { 692 });
};
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetFileInfoW(
    path: *const u16,
    attrs: u32,
    info: *mut FileInfoW,
    size: u32,
    flags: u32,
) -> usize {
    if path.is_null() || info.is_null() || (size as usize) < size_of::<FileInfoW>() {
        unsafe { SetLastError(87) };
        return 0;
    }
    let system_index = flags & 0x4000 != 0;
    if flags & !0x4711 != 0 || system_index && flags & 1 == 0 {
        unsafe { SetLastError(50) };
        return 0;
    }
    let Some(name) = (unsafe { process::units(path, 32767) }) else {
        unsafe { SetLastError(206) };
        return 0;
    };
    let attrs = if flags & 16 != 0 {
        attrs
    } else {
        unsafe { files::GetFileAttributesW(path) }
    };
    if attrs == u32::MAX {
        return 0;
    }
    let leaf = name.rsplit(|c| matches!(c, 47 | 92)).next().unwrap_or(name);
    unsafe {
        if flags & 0x200 != 0 {
            if leaf.len() >= 260 {
                SetLastError(206);
                return 0;
            }
            let display = (&raw mut (*info).display).cast::<u16>();
            ptr::copy_nonoverlapping(leaf.as_ptr(), display, leaf.len());
            display.add(leaf.len()).write(0);
        }
        if flags & 0x400 != 0 {
            let kind: &[u8] = if attrs & 16 != 0 {
                b"File folder\0".as_slice()
            } else if leaf.len() >= 4
                && leaf[leaf.len() - 4..]
                    .iter()
                    .zip(b".exe")
                    .all(|(&c, b)| c < 128 && (c as u8).eq_ignore_ascii_case(b))
            {
                b"Application\0"
            } else {
                b"File\0"
            };
            let dest = (&raw mut (*info).kind).cast::<u16>();
            for (i, &c) in kind.iter().enumerate() {
                dest.add(i).write(u16::from(c));
            }
        }
        if system_index {
            let list = imagelist::system::handle();
            let index = if attrs & 16 != 0 {
                1
            } else if leaf.len() >= 4 && leaf[leaf.len() - 4..].iter().zip(b".exe")
                .all(|(&c,b)| c < 128 && (c as u8).eq_ignore_ascii_case(b)) {
                2
            } else {
                0
            };
            (*info).index = index;
            if flags & 0x100 != 0 {
                let icon = imagelist::ImageList_GetIcon(list, index, 1);
                if icon == 0 { return 0; }
                (*info).icon = icon;
            }
            return list;
        }
        if flags & 0x100 != 0 {
            let mut h = if flags & 16 == 0 && attrs & 16 == 0 {
                extract::ExtractIconW(0, path, 0)
            } else {
                0
            };
            if h == 0 {
                let shared = LoadIconW(0, 32512usize as _);
                let Some(pixels) = icon::pixels(shared) else {
                    return 0;
                };
                h = icon::insert(pixels);
                if h == 0 {
                    return 0;
                }
            }
            (*info).icon = h;
            (*info).index = 0
        }
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHGetFileInfo(
    path: *const u8,
    attrs: u32,
    info: *mut FileInfoA,
    size: u32,
    flags: u32,
) -> usize {
    unsafe { SHGetFileInfoA(path, attrs, info, size, flags) }
}
