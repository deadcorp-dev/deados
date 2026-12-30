//! Shared Run UI, adapted from the working first-party application.
//! Ordinary resource dialog/controls, common file dialog and Shell/process APIs.
use crate::shell_ui::{resource_text, substitute, terminated};
use crate::*;
use alloc::{
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::{cell::Cell, ptr};
use deados_parameters::command;

const INPUT: i32 = 100;
const BROWSE: i32 = 101;
const DESCRIPTION: i32 = 102;
const DESCRIPTION_SECOND: i32 = 103;
const MAX_HISTORY: usize = 20;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RunDialogOptions {
    pub size: u32,
    pub flags: u32,
    pub owner: Handle,
    pub icon: Handle,
    pub directory: *const u16,
    pub title: *const u16,
    pub description: *const u16,
    pub initial_command: *const u16,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<RunDialogOptions>() == 56);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<RunDialogOptions>() == 32);
struct Run {
    options: RunDialogOptions,
    instance: Handle,
    title: Vec<u16>,
    description: Option<Vec<u16>>,
    directory: Option<Vec<u16>>,
    initial: Option<Vec<u16>>,
    error: Cell<u32>,
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
fn string(text: &[u16]) -> String {
    String::from_utf16_lossy(text)
}
unsafe fn optional(pointer: *const u16, maximum: usize) -> Result<Option<Vec<u16>>, u32> {
    if pointer.is_null() {
        return Ok(None);
    }
    Ok(Some(terminated(
        unsafe { process::units(pointer, maximum) }
            .ok_or(206u32)?
            .to_vec(),
    )))
}
fn environment(name: &str) -> Option<Vec<u16>> {
    let name = wide(name);
    let required = unsafe { GetEnvironmentVariableW(name.as_ptr(), ptr::null_mut(), 0) };
    if required == 0 || required > 32768 {
        return None;
    }
    let mut value = vec![0; required as usize];
    let count = unsafe { GetEnvironmentVariableW(name.as_ptr(), value.as_mut_ptr(), required) };
    if count == 0 || count >= required {
        return None;
    }
    value.truncate(count as usize);
    Some(value)
}
fn history_path() -> Option<Vec<u16>> {
    let mut path = environment("LOCALAPPDATA")?;
    path.extend("\\DeadOS".encode_utf16());
    unsafe { CreateDirectoryW(terminated(path.clone()).as_ptr(), ptr::null()) };
    path.extend("\\run-history.txt".encode_utf16());
    Some(path)
}
fn history() -> Vec<String> {
    let Some(path) = history_path() else {
        return Vec::new();
    };
    let path = terminated(path);
    let file = unsafe { files::open(path.as_ptr(), 0x80000000, 7, ptr::null(), 3, 0x80, 0) };
    if file == usize::MAX {
        return Vec::new();
    }
    let result = (|| {
        let mut size = 0i64;
        if unsafe { GetFileSizeEx(file, &mut size) } == 0 || !(0..=256 * 1024).contains(&size) {
            return None;
        }
        let mut data = vec![0; size as usize];
        let mut at = 0;
        while at < data.len() {
            let mut count = 0;
            if unsafe {
                ReadFile(
                    file,
                    data[at..].as_mut_ptr().cast(),
                    (data.len() - at) as u32,
                    &mut count,
                    ptr::null_mut(),
                )
            } == 0
            {
                return None;
            }
            if count == 0 {
                break;
            }
            at += count as usize;
        }
        data.truncate(at);
        String::from_utf8(data).ok()
    })();
    unsafe { CloseHandle(file) };
    result.map_or_else(Vec::new, |text| {
        text.lines().take(MAX_HISTORY).map(String::from).collect()
    })
}
fn remember(line: &[u16]) {
    let Some(path) = history_path() else {
        return;
    };
    let line = string(line);
    if line.contains(['\n', '\r']) {
        return;
    }
    let mut recent = history();
    recent.retain(|entry| !entry.eq_ignore_ascii_case(&line));
    recent.insert(0, line);
    recent.truncate(MAX_HISTORY);
    let _ = file_util::replace(&path, recent.join("\n").as_bytes());
}
fn argument(line: &[u16]) -> (Vec<u16>, usize) {
    let mut value = vec![0; line.len()];
    let (length, tail) = command::argument(line, &mut value).expect("output covers input");
    value.truncate(length);
    (value, tail)
}
fn expanded(line: &[u16]) -> Vec<u16> {
    let input = terminated(line.to_vec());
    let count = unsafe { ExpandEnvironmentStringsW(input.as_ptr(), ptr::null_mut(), 0) };
    if count == 0 || count > 32768 {
        return line.to_vec();
    }
    let mut output = vec![0; count as usize];
    let actual = unsafe { ExpandEnvironmentStringsW(input.as_ptr(), output.as_mut_ptr(), count) };
    if actual == 0 || actual > count {
        return line.to_vec();
    }
    output.truncate(actual as usize - 1);
    output
}
fn attributes(path: &[u16]) -> u32 {
    unsafe { GetFileAttributesW(terminated(path.to_vec()).as_ptr()) }
}
fn current_directory() -> Option<Vec<u16>> {
    let mut output = vec![0; 512];
    let count = unsafe { GetCurrentDirectoryW(512, output.as_mut_ptr()) } as usize;
    if count == 0 || count >= 512 {
        return None;
    }
    output.truncate(count);
    Some(output)
}
fn calculated_directory(file: &[u16]) -> Option<Vec<u16>> {
    let cwd = current_directory()?;
    let mut candidates = Vec::new();
    if file.iter().any(|u| matches!(*u, 47 | 92 | 58)) {
        candidates.push(file.to_vec());
    } else {
        let mut directories = vec![cwd.clone()];
        if let Some(path) = environment("PATH") {
            directories.extend(
                path.split(|u| *u == 59)
                    .filter(|p| !p.is_empty())
                    .map(|p| p.to_vec()),
            );
        }
        for mut directory in directories {
            if !directory.last().is_some_and(|u| matches!(*u, 47 | 92)) {
                directory.push(92);
            }
            directory.extend_from_slice(file);
            candidates.push(directory);
        }
    }
    for mut candidate in candidates {
        let leaf = candidate.rsplit(|u| matches!(*u, 47 | 92)).next()?;
        if !leaf.contains(&46) {
            candidate.extend(".exe".encode_utf16());
        }
        if attributes(&candidate) == u32::MAX {
            continue;
        }
        let mut absolute = vec![0; 512];
        let count = deados_filename::path::absolute(&candidate, &cwd, &mut absolute).ok()?;
        let parent = absolute[..count].iter().rposition(|u| *u == 92)?;
        absolute.truncate(if parent == 2 { 3 } else { parent });
        return Some(terminated(absolute));
    }
    None
}
fn spawn(application: Option<&[u16]>, line: &[u16], directory: Option<&[u16]>) -> Result<(), u32> {
    let executable = application.map(|p| terminated(p.to_vec()));
    let mut command = terminated(line.to_vec());
    let startup = StartupInfo {
        size: core::mem::size_of::<StartupInfo>() as u32,
        reserved: ptr::null_mut(),
        desktop: ptr::null_mut(),
        title: ptr::null_mut(),
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        x_count: 0,
        y_count: 0,
        fill: 0,
        flags: 0,
        show: 0,
        reserved_bytes: 0,
        reserved_data: ptr::null_mut(),
        input: 0,
        output: 0,
        error: 0,
    };
    let mut child = ProcessInformation {
        process: 0,
        thread: 0,
        pid: 0,
        tid: 0,
    };
    if unsafe {
        CreateProcessW(
            executable.as_ref().map_or(ptr::null(), |p| p.as_ptr()),
            command.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            0,
            ptr::null(),
            directory.map_or(ptr::null(), |p| p.as_ptr()),
            &startup,
            &mut child,
        )
    } == 0
    {
        return Err(unsafe { GetLastError() });
    }
    unsafe {
        CloseHandle(child.thread);
        CloseHandle(child.process);
    };
    Ok(())
}
#[repr(C)]
struct Validate {
    window: Handle,
    id: usize,
    code: u32,
    file: *const u16,
    directory: *const u16,
    show: i32,
}
enum Launched {
    Yes,
    Cancelled,
    Retry,
}
fn launch(window: Handle, context: &Run, line: &[u16]) -> Result<Launched, u32> {
    let (first, tail) = argument(line);
    if first.is_empty() {
        return Err(123);
    }
    let entire = attributes(line);
    let (path, arguments) = if entire != u32::MAX {
        (line, &[][..])
    } else {
        (&first[..], &line[tail..])
    };
    let calculated = if context.options.flags & 4 != 0 && context.directory.is_none() {
        calculated_directory(path)
    } else {
        None
    };
    let directory = context.directory.as_deref().or(calculated.as_deref());
    if context.options.owner != 0 {
        let file = terminated(line.to_vec());
        let notification = Validate {
            window,
            id: 0,
            code: (-510i32) as u32,
            file: file.as_ptr(),
            directory: directory.map_or(ptr::null(), |p| p.as_ptr()),
            show: 1,
        };
        match unsafe {
            SendMessageW(
                context.options.owner,
                0x4e,
                0,
                (&raw const notification) as isize,
            )
        } {
            1 => return Ok(Launched::Cancelled),
            2 => return Ok(Launched::Retry),
            _ => {}
        }
    }
    let target = string(path);
    let extension = target
        .rsplit(['\\', '/'])
        .next()
        .and_then(|n| n.rsplit_once('.'));
    let executable = extension
        .is_none_or(|(_, ext)| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("com"));
    if executable
        && (entire == u32::MAX || entire & 0x10 == 0)
        && (!path.contains(&58) || path.get(1) == Some(&58))
    {
        let mut executable = path.to_vec();
        if path.iter().any(|u| matches!(*u, 47 | 92)) || path.get(1) == Some(&58) {
            if !target
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or("")
                .contains('.')
            {
                executable.extend(".exe".encode_utf16());
            }
        } else {
            executable.clear();
        }
        let mut quoted = vec![34];
        quoted.extend_from_slice(path);
        quoted.push(34);
        if !arguments.is_empty() {
            quoted.push(32);
            quoted.extend_from_slice(arguments);
        }
        match spawn(
            (!executable.is_empty()).then_some(&executable),
            &quoted,
            directory,
        ) {
            Ok(()) => return Ok(Launched::Yes),
            Err(code) if !matches!(code, 2 | 3 | 193 | 740) => return Err(code),
            Err(_) => {}
        }
    }
    let file = terminated(path.to_vec());
    let parameters = terminated(arguments.to_vec());
    let mut info = shell::ExecuteInfo {
        size: core::mem::size_of::<shell::ExecuteInfo>() as u32,
        mask: 0x100 | 0x400,
        window,
        verb: ptr::null(),
        file: file.as_ptr(),
        parameters: parameters.as_ptr(),
        directory: directory.map_or(ptr::null(), |p| p.as_ptr()),
        show: 1,
        instance: 0,
        id_list: ptr::null_mut(),
        class: ptr::null(),
        class_key: 0,
        hot_key: 0,
        icon: 0,
        process: 0,
    };
    if unsafe { ShellExecuteExW(&mut info) } != 0 {
        Ok(Launched::Yes)
    } else {
        Err(unsafe { GetLastError() })
    }
}
unsafe fn browse(window: Handle, context: &Run) -> Result<Option<Vec<u16>>, u32> {
    let title = terminated(unsafe { resource_text(context.instance, 302) }?);
    let filter = terminated(unsafe { resource_text(context.instance, 303) }?);
    let mut buffer = vec![0; 32768];
    let mut info = OpenFileName {
        size: core::mem::size_of::<OpenFileName>() as u32,
        window,
        instance: 0,
        filter: filter.as_ptr(),
        custom_filter: ptr::null_mut(),
        custom_filter_size: 0,
        filter_index: 1,
        file: buffer.as_mut_ptr(),
        max_file: 32768,
        file_title: ptr::null_mut(),
        max_file_title: 0,
        directory: context
            .directory
            .as_ref()
            .map_or(ptr::null(), |p| p.as_ptr()),
        title: title.as_ptr(),
        flags: 0x80000 | 0x800 | 0x8 | 0x1000,
        file_offset: 0,
        extension_offset: 0,
        default_extension: ptr::null(),
        parameter: 0,
        hook: 0,
        template_name: ptr::null(),
        reserved: ptr::null_mut(),
        reserved_flags: 0,
        extended_flags: 0,
    };
    if unsafe { GetOpenFileNameW(&mut info) } != 0 {
        buffer.truncate(buffer.iter().position(|u| *u == 0).ok_or(87u32)?);
        return Ok(Some(buffer));
    }
    let error = unsafe { CommDlgExtendedError() };
    if error == 0 { Ok(None) } else { Err(error) }
}
unsafe fn alert(window: Handle, context: &Run, line: &[u16], code: u32) {
    let number: Vec<u16> = code.to_string().encode_utf16().collect();
    let template = match unsafe { resource_text(context.instance, 301) } {
        Ok(template) => template,
        Err(error) => {
            context.error.set(error);
            unsafe { EndDialog(window, -1) };
            return;
        }
    };
    let text = substitute(&template, &[line, &number]);
    unsafe {
        MessageBoxW(window, text.as_ptr(), context.title.as_ptr(), 0x10);
    };
}
/// The classic dialog has two description lines. Measure a caller-supplied
/// description against the actual static font rather than splitting bytes.
unsafe fn describe(window: Handle, text: &[u16]) {
    unsafe {
        let first = GetDlgItem(window, DESCRIPTION);
        let second = GetDlgItem(window, DESCRIPTION_SECOND);
        let text = &text[..text.iter().position(|u| *u == 0).unwrap_or(text.len())];
        let mut rect = Rect::default();
        GetClientRect(first, &mut rect);
        let dc = GetDC(first);
        let mut end = text.len().min(511);
        if dc != 0 {
            let font = SendMessageW(first, 0x31, 0, 0) as Handle;
            let old = if font != 0 { SelectObject(dc, font) } else { 0 };
            let mut width = Size::default();
            while end > 0 {
                if GetTextExtentPoint32W(dc, text.as_ptr(), end as i32, &mut width) != 0
                    && width.width <= rect.right
                {
                    break;
                }
                end -= 1;
            }
            if old != 0 {
                SelectObject(dc, old);
            }
            ReleaseDC(first, dc);
        }
        if end < text.len() {
            if let Some(space) = text[..end]
                .iter()
                .rposition(|u| *u == 32)
                .filter(|n| *n > 0)
            {
                end = space;
            }
            if end > 0
                && end < text.len()
                && (0xd800..=0xdbff).contains(&text[end - 1])
                && (0xdc00..=0xdfff).contains(&text[end])
            {
                end -= 1;
            }
        }
        let mut rest = &text[end..];
        while rest.first() == Some(&32) {
            rest = &rest[1..];
        }
        SetWindowTextW(first, terminated(text[..end].to_vec()).as_ptr());
        SetWindowTextW(
            second,
            terminated(rest[..rest.len().min(511)].to_vec()).as_ptr(),
        );
    }
}
unsafe fn update_ok(window: Handle, input: Handle) {
    unsafe {
        EnableWindow(
            GetDlgItem(window, 1),
            i32::from(GetWindowTextLengthW(input) > 0),
        );
    }
}
unsafe fn paint_run(window: Handle) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc == 0 {
            return;
        }
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        FillRect(dc, &client, GetSysColorBrush(15));
        let mut pixels = [0u32; 28 * 28];
        deados_branding::classic::render(
            deados_branding::classic::Icon::Run,
            28,
            GetSysColor(15),
            true,
            &mut pixels,
        );
        let info = BitmapInfoHeader::top_down_32(28, 28);
        SetDIBitsToDevice(
            dc,
            11,
            17,
            28,
            28,
            0,
            0,
            0,
            28,
            pixels.as_ptr().cast(),
            (&raw const info).cast(),
            0,
        );
        EndPaint(window, &ps);
    }
}
unsafe extern "system" fn dialog(window: Handle, message: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if message == 0x110 {
            SetWindowLongPtrW(window, 16, lp);
        }
        let pointer = GetWindowLongPtrW(window, 16) as *const Run;
        if pointer.is_null() {
            return 0;
        }
        let context = &*pointer;
        let input = GetDlgItem(window, INPUT);
        match message {
            0x110 => {
                icon::builtin(window, &deados_branding::program::RUN);
                SetWindowTextW(window, context.title.as_ptr());
                if let Some(text) = &context.description {
                    describe(window, text);
                }
                if context.options.flags & 1 != 0 {
                    ShowWindow(GetDlgItem(window, BROWSE), 0);
                }
                if context.options.flags & 8 != 0 {
                    ShowWindow(GetDlgItem(window, DESCRIPTION), 0);
                    ShowWindow(GetDlgItem(window, DESCRIPTION_SECOND), 0);
                }
                SendMessageW(input, 0x141, 32000, 0);
                let recent = history();
                for entry in &recent {
                    SendMessageW(input, 0x143, 0, wide(entry).as_ptr() as isize);
                }
                if let Some(initial) = &context.initial {
                    SetWindowTextW(input, initial.as_ptr());
                } else if context.options.flags & 2 == 0 {
                    if let Some(last) = recent.first() {
                        SetWindowTextW(input, wide(last).as_ptr());
                    }
                }
                SendMessageW(input, 0x142, 0, -65536);
                update_ok(window, input);
                if context.options.owner == 0 {
                    let mut rect = Rect::default();
                    GetWindowRect(window, &mut rect);
                    let width = rect.right - rect.left;
                    let height = rect.bottom - rect.top;
                    MoveWindow(
                        window,
                        10,
                        (crate::geometry::work_height(GetSystemMetrics(1)) - height - 10).max(0),
                        width,
                        height,
                        0,
                    );
                }
                1
            }
            WM_PAINT => {
                paint_run(window);
                1
            }
            0x111 if wp as u16 == INPUT as u16 && matches!((wp >> 16) as u16, 1 | 5) => {
                update_ok(window, input);
                1
            }
            0x111 => match wp as u16 {
                1 => {
                    let length = GetWindowTextLengthW(input).max(0) as usize;
                    let mut line = vec![0; length + 1];
                    let count =
                        GetWindowTextW(input, line.as_mut_ptr(), line.len() as i32).max(0) as usize;
                    line.truncate(count);
                    let line = command::trim(&line);
                    if line.is_empty() {
                        return 1;
                    }
                    let expanded = expanded(line);
                    match launch(window, context, &expanded) {
                        Ok(Launched::Yes) => {
                            remember(line);
                            EndDialog(window, 1);
                        }
                        Ok(Launched::Cancelled) => {
                            EndDialog(window, 0);
                        }
                        Ok(Launched::Retry) => {
                            SetFocus(input);
                        }
                        Err(error) => {
                            alert(window, context, line, error);
                            SetFocus(input);
                        }
                    }
                    1
                }
                101 => {
                    match browse(window, context) {
                        Ok(Some(path)) => {
                            let mut text = vec![34];
                            text.extend(path);
                            text.extend([34, 0]);
                            SetWindowTextW(input, text.as_ptr());
                            update_ok(window, input);
                            SetFocus(input);
                        }
                        Ok(None) => {}
                        Err(error) => alert(window, context, &[], error),
                    }
                    1
                }
                2 => {
                    EndDialog(window, 0);
                    1
                }
                _ => 0,
            },
            WM_CLOSE => {
                EndDialog(window, 0);
                1
            }
            _ => 0,
        }
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SHRunDialogW(options: *const RunDialogOptions) -> isize {
    let result = (|| -> Result<isize, u32> {
        if options.is_null() {
            return Err(87);
        }
        let options = unsafe { options.read() };
        if options.size as usize != core::mem::size_of::<RunDialogOptions>() {
            return Err(87);
        }
        if options.flags & !0x2f != 0 || options.icon != 0 {
            return Err(50);
        }
        if options.owner != 0 && unsafe { window_record(options.owner) }.is_none() {
            return Err(6);
        }
        const DLL: [u16; 12] = abi::ascii_wide("shell32.dll\0");
        let instance = unsafe { GetModuleHandleW(DLL.as_ptr()) };
        if instance == 0 {
            return Err(126);
        }
        let title = match unsafe { optional(options.title, 32767) }? {
            Some(title) => title,
            None => terminated(unsafe { resource_text(instance, 300) }?),
        };
        let context = Run {
            options,
            instance,
            title,
            description: unsafe { optional(options.description, 32767) }?,
            directory: unsafe { optional(options.directory, 512) }?,
            initial: unsafe { optional(options.initial_command, 32767) }?,
            error: Cell::new(0),
        };
        let code = unsafe {
            DialogBoxParamW(
                instance,
                101usize as *const u16,
                options.owner,
                Some(dialog),
                (&raw const context) as isize,
            )
        };
        if code < 0 {
            Err(if context.error.get() != 0 {
                context.error.get()
            } else {
                unsafe { GetLastError() }
            })
        } else {
            Ok(code)
        }
    })();
    match result {
        Ok(code) => code,
        Err(error) => {
            unsafe { SetLastError(error) };
            -1
        }
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RunFileDlg(
    owner: Handle,
    icon: Handle,
    directory: *const u16,
    title: *const u16,
    description: *const u16,
    flags: u32,
) {
    let options = RunDialogOptions {
        size: core::mem::size_of::<RunDialogOptions>() as u32,
        flags,
        owner,
        icon,
        directory,
        title,
        description,
        initial_command: ptr::null(),
    };
    unsafe { SHRunDialogW(&options) };
}
