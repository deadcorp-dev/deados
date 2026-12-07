//! Optional helpers for shell32.dll files, folders and registered URL schemes.
use crate::{command::terminated, runtime::Library, *};
use core::ptr::{null, null_mut};

pub use deados_bindings::shell32::*;

pub fn open(window: Handle, target: &[u16], arguments: &[u16]) -> Result<(), u32> {
    let dll = Library::system("shell32.dll").ok_or(126u32)?;
    let entry = dll.symbol(c"ShellExecuteExW");
    if entry.is_null() {
        return Err(127);
    }
    let execute: unsafe extern "system" fn(*mut ExecuteInfo) -> i32 =
        unsafe { core::mem::transmute(entry) };
    let path = terminated(target);
    let arguments = terminated(arguments);
    let mut info = ExecuteInfo {
        size: size_of::<ExecuteInfo>() as u32,
        mask: 0x100 | 0x400, // NOASYNC | FLAG_NO_UI
        window,
        verb: null(),
        file: path.as_ptr(),
        parameters: arguments.as_ptr(),
        directory: null(),
        show: 1,
        instance: null_mut(),
        id_list: null_mut(),
        class: null(),
        class_key: null_mut(),
        hot_key: 0,
        icon: null_mut(),
        process: null_mut(),
    };
    if unsafe { execute(&mut info) } != 0 {
        Ok(())
    } else {
        Err(unsafe { GetLastError() })
    }
}
