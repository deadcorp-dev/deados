//! Shutdown requests shared by the taskbar and Task Manager. After a disk
//! failure, changes to open files may stay impossible to save until the next
//! start. Only the user can decide to lose them.
use crate::shell_ui::terminated;
use crate::*;
use deados_bindings::ntdll::{SE_SHUTDOWN_PRIVILEGE, SHUTDOWN_REBOOT};

const CONTINUE: u16 = 6;
const CANCEL: (u16, &str) = (2, "Cancel");
const SHUT_DOWN: &[(u16, &str)] = &[(CONTINUE, "&Shut down anyway"), CANCEL];
const RESTART: &[(u16, &str)] = &[(CONTINUE, "&Restart anyway"), CANCEL];

/// Returns only if the shutdown was refused: whether unsaved changes to open
/// files caused it.
fn attempt(action: u32, discard: bool) -> bool {
    let mut previous = 0;
    unsafe {
        if RtlAdjustPrivilege(SE_SHUTDOWN_PRIVILEGE, 1, 0, &mut previous) < 0 {
            return false;
        }
        let unsaved = native(
            abi::SHELL_HOST,
            abi::SHELL_SHUTDOWN,
            action.into(),
            discard.into(),
        ) == 1;
        let mut ignored = 0;
        RtlAdjustPrivilege(SE_SHUTDOWN_PRIVILEGE, previous, 0, &mut ignored);
        unsaved
    }
}

/// Returns whether the user chose to keep the session running. False means
/// that the request failed.
pub(crate) fn request(action: u32, owner: Handle) -> bool {
    if !attempt(action, false) {
        return false;
    }
    let (verb, buttons) = if action == SHUTDOWN_REBOOT {
        ("restart", RESTART)
    } else {
        ("shut down", SHUT_DOWN)
    };
    let text = alloc::format!(
        "Changes to some open files could not be saved to disk.\n\nIf you {verb} now, those changes will be lost."
    );
    const MB_ICONWARNING: u32 = 0x30;
    const MB_DEFBUTTON2: u32 = 0x100;
    let answer = unsafe {
        messagebox::present(
            owner,
            terminated(text.encode_utf16().collect()).as_ptr(),
            wide::<17>("Shut Down DeadOS\0").as_ptr(),
            MB_ICONWARNING | MB_DEFBUTTON2,
            buttons,
            76,
        )
    };
    match answer {
        Ok(answer) if answer == i32::from(CONTINUE) => {
            attempt(action, true);
            false
        }
        Ok(_) => true,
        Err(_) => false,
    }
}
