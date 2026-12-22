//! Requests to the shell from control.exe and independent Explorer windows.
use win32::*;

pub const PANEL: [u16; 20] = text::wide("DeadOS.ControlPanel\0");

pub fn send(name: &[u16]) -> bool {
    const EVENT_MODIFY_STATE: u32 = 2;
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !event.is_null() {
            let sent = SetEvent(event);
            CloseHandle(event);
            if sent != 0 {
                return true;
            }
        }
        gui::alert(
            core::ptr::null_mut(),
            "Control Panel",
            "Unable to contact the desktop.",
            MB_ICONERROR,
        );
        false
    }
}
