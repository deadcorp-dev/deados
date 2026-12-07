//! Explorer supplies menu content and actions; USER owns menu interaction.
use core::ptr;
use win32::*;

static mut ROOT: Handle = ptr::null_mut();
static mut TOP: i32 = 0;

pub fn create(instance: Handle, taskbar_top: i32) -> bool {
    unsafe {
        ROOT = LoadMenuW(instance, 100usize as *const u16);
        TOP = taskbar_top;
        !ROOT.is_null()
    }
}

pub fn show(owner: Handle) {
    unsafe {
        let popup = GetSubMenu(ROOT, 0);
        if popup.is_null() {
            return;
        }
        match TrackPopupMenu(popup, 0x100 | 0x20, 0, TOP, 0, owner, ptr::null()) {
            1 => crate::launch("run.exe"),
            2 => crate::shutdown::ask(),
            3 => crate::launch("taskmgr.exe"),
            4 => crate::launch("winver.exe"),
            _ => {}
        }
    }
}

pub fn destroy() {
    unsafe {
        if !ROOT.is_null() {
            DestroyMenu(ROOT);
            ROOT = ptr::null_mut();
        }
    }
}

pub fn show_context(owner: Handle, x: i32) {
    unsafe {
        let popup = GetSubMenu(ROOT, 1);
        if !popup.is_null()
            && TrackPopupMenu(popup, 0x100 | 0x20, x, TOP, 0, owner, ptr::null()) == 3
        {
            crate::launch("taskmgr.exe");
        }
    }
}
