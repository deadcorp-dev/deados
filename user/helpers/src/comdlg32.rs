//! Optional comdlg32.dll file-picker helper with a native path-entry fallback.
use crate::{
    dialog::{Buffer, Font, Item},
    gui,
    runtime::wide,
    *,
};
use alloc::{vec, vec::Vec};
use core::ptr::{null, null_mut};

use deados_bindings::comdlg32::OpenFileName;

pub fn pick(
    window: Handle,
    title: &str,
    filter: &str,
    initial: &[u16],
    save: bool,
    extension: &str,
) -> Option<Vec<u16>> {
    let title = wide(title);
    let filter = wide(filter);
    let extension_text = extension;
    let extension = wide(extension_text);
    let mut buffer = vec![0u16; 32_768];
    let length = initial.len().min(buffer.len() - 1);
    buffer[..length].copy_from_slice(&initial[..length]);
    if let Some(dll) = crate::runtime::Library::system("comdlg32.dll") {
        let entry = dll.symbol(if save {
            c"GetSaveFileNameW"
        } else {
            c"GetOpenFileNameW"
        });
        let error = dll.symbol(c"CommDlgExtendedError");
        if !entry.is_null() && !error.is_null() {
            let choose: unsafe extern "system" fn(*mut OpenFileName) -> i32 =
                unsafe { core::mem::transmute(entry) };
            let last_error: unsafe extern "system" fn() -> u32 =
                unsafe { core::mem::transmute(error) };
            let mut dialog = OpenFileName {
                size: size_of::<OpenFileName>() as u32,
                window,
                instance: null_mut(),
                filter: filter.as_ptr(),
                custom_filter: null_mut(),
                custom_filter_size: 0,
                filter_index: 1,
                file: buffer.as_mut_ptr(),
                max_file: buffer.len() as u32,
                file_title: null_mut(),
                max_file_title: 0,
                directory: null(),
                title: title.as_ptr(),
                flags: 0x80000 | 0x800 | 0x8 | if save { 2 } else { 0x1000 },
                file_offset: 0,
                extension_offset: 0,
                default_extension: extension.as_ptr(),
                parameter: 0,
                hook: None,
                template_name: null(),
                reserved: null_mut(),
                reserved_flags: 0,
                extended_flags: 0,
            };
            if unsafe { choose(&mut dialog) } != 0 {
                buffer.truncate(buffer.iter().position(|&unit| unit == 0)?);
                return Some(buffer);
            }
            if unsafe { last_error() } == 0 {
                return None;
            }
        }
    }
    let mut path = initial.to_vec();
    let template = Buffer::new();
    let mut writer = unsafe { template.writer() };
    let font = wide("MS Shell Dlg");
    writer.dialog(
        WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME | DS_CENTER | DS_SHELLFONT,
        4,
        [0, 0, 240, 65],
        &title[..title.len() - 1],
        &Font {
            points: 9,
            weight: 400,
            italic: 0,
            charset: 1,
            face: &font[..font.len() - 1],
        },
    );
    let label = crate::text::wide::<10>("File path:");
    let okay = crate::text::wide::<2>("OK");
    let cancel = crate::text::wide::<6>("Cancel");
    for (class, id, x, y, cx, cy, extra, text) in [
        (STATIC, 0, 8, 8, 220, 10, 0, label.as_slice()),
        (
            EDIT,
            100,
            8,
            20,
            224,
            13,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL,
            &[],
        ),
        (
            BUTTON,
            IDOK,
            126,
            43,
            50,
            14,
            WS_TABSTOP | BS_DEFPUSHBUTTON,
            &okay,
        ),
        (BUTTON, IDCANCEL, 182, 43, 50, 14, WS_TABSTOP, &cancel),
    ] {
        writer.item(&Item {
            class,
            id,
            x,
            y,
            cx,
            cy,
            text,
            style: WS_CHILD | WS_VISIBLE | extra,
        });
    }
    let template = writer.finish();
    loop {
        let result = unsafe {
            DialogBoxIndirectParamW(
                GetModuleHandleW(null()),
                template,
                window,
                Some(core::ptr::read_volatile(&PROCEDURE)),
                (&mut path as *mut Vec<u16>) as isize,
            )
        };
        if result != 1 || path.is_empty() {
            return None;
        }
        if !save {
            return Some(path);
        }
        let leaf = path
            .iter()
            .rposition(|&unit| matches!(unit, 47 | 92 | 58))
            .map_or(0, |index| index + 1);
        if !extension_text.is_empty() && !path[leaf..].contains(&(b'.' as u16)) {
            path.push(b'.' as u16);
            path.extend(extension_text.encode_utf16());
        }
        let attributes = crate::files::attributes(&path);
        if attributes == crate::files::INVALID_ATTRIBUTES
            || gui::alert(
                window,
                "Save file",
                "Replace the existing file?",
                MB_YESNO | MB_ICONWARNING | 0x100,
            ) == IDYES
        {
            return Some(path);
        }
    }
}

static PROCEDURE: DialogProc = path_dialog;

unsafe extern "system" fn path_dialog(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    const DWLP_USER: i32 = 16;
    match message {
        WM_INITDIALOG => {
            let path = unsafe { &*(lparam as *const Vec<u16>) };
            unsafe {
                SetWindowLongPtrW(window, DWLP_USER, lparam);
                let edit = GetDlgItem(window, 100);
                SetWindowTextW(edit, crate::command::terminated(path).as_ptr());
                SendMessageW(edit, EM_SETSEL, 0, -1);
            }
            1
        }
        WM_COMMAND if wparam as u16 == IDOK => {
            let path = unsafe { &mut *(GetWindowLongPtrW(window, DWLP_USER) as *mut Vec<u16>) };
            *path = gui::text_units(unsafe { GetDlgItem(window, 100) });
            unsafe { EndDialog(window, 1) };
            1
        }
        WM_CLOSE => {
            unsafe { EndDialog(window, 0) };
            1
        }
        WM_COMMAND if wparam as u16 == IDCANCEL => {
            unsafe { EndDialog(window, 0) };
            1
        }
        _ => 0,
    }
}
