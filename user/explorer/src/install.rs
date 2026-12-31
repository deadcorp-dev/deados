//! Live desktop setup. The kernel owns the media, targets and copy cursor.
use alloc::{format, string::String, vec::Vec};
use core::{
    cell::Cell,
    ptr::{null, null_mut, read_volatile},
};
use deados_abi::{self as abi, InstallTarget};
use win32::{runtime::wide, *};

const DISK: i32 = 101;
const FORMAT: i32 = 103;
const INSTALL: i32 = 107;
const ERASE: i32 = 108;
static mut OPEN: bool = false;
static PROCEDURE: DialogProc = dialog;
static CONFIRM: DialogProc = confirm;

struct Setup {
    disks: Vec<InstallTarget>,
    active: Cell<Option<InstallTarget>>,
    finished: Cell<bool>,
}

fn label(disk: InstallTarget) -> String {
    let bus = match disk.transport {
        abi::INSTALL_ATA => "ATA",
        abi::INSTALL_AHCI => "SATA",
        abi::INSTALL_VIRTIO => "VirtIO",
        _ => "Unknown",
    };
    format!(
        "Disk {}  -  {}  -  {} MiB",
        disk.slot,
        bus,
        disk.sectors / 2048
    )
}

fn service(operation: usize, target: &mut InstallTarget) -> usize {
    unsafe {
        shell32::SHDesktopService(
            shell32::HOST_INSTALL,
            operation,
            (target as *mut _) as isize,
        )
    }
}

unsafe fn text(w: Handle, id: i32, value: &str) {
    unsafe {
        SetWindowTextW(GetDlgItem(w, id), wide(value).as_ptr());
    }
}

unsafe fn status(w: Handle, heading: &str, first: &str, second: &str) {
    unsafe {
        text(w, 104, heading);
        text(w, 105, first);
        text(w, 106, second);
    }
}

unsafe extern "system" fn confirm(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                SetWindowTextW(GetDlgItem(w, 101), lp as *const u16);
                SetFocus(GetDlgItem(w, IDCANCEL as i32));
                0
            }
            WM_COMMAND
                if wp == ERASE as usize && lp == GetDlgItem(w, ERASE) as isize && lp != 0 =>
            {
                EndDialog(w, 1);
                1
            }
            WM_CLOSE | WM_COMMAND if msg == WM_CLOSE || wp as u16 == IDCANCEL => {
                EndDialog(w, 0);
                1
            }
            _ => 0,
        }
    }
}

unsafe fn selection(w: Handle, setup: &Setup) -> Option<InstallTarget> {
    unsafe {
        let disk = SendMessageW(GetDlgItem(w, DISK), CB_GETCURSEL, 0, 0);
        let mut target = *setup.disks.get(disk as usize)?;
        target.fat_bits = match SendMessageW(GetDlgItem(w, FORMAT), CB_GETCURSEL, 0, 0) {
            0 => 32,
            1 => 16,
            _ => return None,
        };
        Some(target)
    }
}

unsafe fn finish(w: Handle, setup: &Setup, success: bool) {
    unsafe {
        KillTimer(w, 1);
        setup.active.set(None);
        setup.finished.set(true);
        if success {
            status(
                w,
                "Installation complete",
                "DeadOS was installed and verified.",
                "Remove the installation media and restart the computer.",
            );
        } else {
            status(
                w,
                "Installation failed",
                "Could not write or verify the system disk.",
                "The disk may be incomplete. Check it before retrying.",
            );
        }
        let close = IDCANCEL as i32;
        text(w, close, "Close");
        EnableWindow(GetDlgItem(w, close), 1);
        SetFocus(GetDlgItem(w, close));
    }
}

unsafe extern "system" fn dialog(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == WM_INITDIALOG {
            let setup = &*(lp as *const Setup);
            SetWindowLongPtrW(w, 16, lp);
            let add = |id, name: &str| {
                SendMessageW(
                    GetDlgItem(w, id),
                    CB_ADDSTRING,
                    0,
                    wide(name).as_ptr() as isize,
                )
            };
            for (index, disk) in setup.disks.iter().enumerate() {
                if add(DISK, &label(*disk)) != index as isize {
                    EndDialog(w, -1);
                    return 1;
                }
            }
            if add(FORMAT, "FAT32 (recommended)") != 0 || add(FORMAT, "FAT16 (legacy BIOS)") != 1 {
                EndDialog(w, -1);
                return 1;
            }
            SendMessageW(GetDlgItem(w, FORMAT), CB_SETCURSEL, 0, 0);
            if setup.disks.is_empty() {
                status(
                    w,
                    "No eligible disk",
                    "Connect a writable fixed disk of at least 65 MiB.",
                    "Restart from the installation media to scan again.",
                );
                EnableWindow(GetDlgItem(w, DISK), 0);
                EnableWindow(GetDlgItem(w, FORMAT), 0);
                text(w, IDCANCEL as i32, "Close");
            }
            return 1;
        }
        let Some(setup) = (GetWindowLongPtrW(w, 16) as *const Setup).as_ref() else {
            return 0;
        };
        match msg {
            WM_CLOSE | WM_COMMAND if msg == WM_CLOSE || wp as u16 == IDCANCEL => {
                if setup.active.get().is_none() {
                    EndDialog(w, 0);
                }
                1
            }
            WM_COMMAND if setup.active.get().is_none() && !setup.finished.get() => {
                let id = wp as u16 as i32;
                let selected = selection(w, setup);
                if matches!(id, DISK | FORMAT) && (wp >> 16) as u16 == CBN_SELCHANGE {
                    if let Some(target) = selected {
                        let layout = match abi::install_store(target.sectors) {
                            Some(store) => format!(
                                "64 MiB system + DOSFS ({} entries, {} MiB per file).",
                                store.files, store.file_mib
                            ),
                            None => "64 MiB system only. No persistent user storage.".into(),
                        };
                        text(w, 106, &layout);
                    }
                    EnableWindow(GetDlgItem(w, INSTALL), selected.is_some() as i32);
                    return 1;
                }
                if id != INSTALL || wp >> 16 != 0 {
                    return 0;
                }
                let Some(mut target) = selected else { return 1 };
                let summary = wide(&format!("{}  -  FAT{}", label(target), target.fat_bits));
                if DialogBoxParamW(
                    GetModuleHandleW(null()),
                    204usize as *const u16,
                    w,
                    Some(read_volatile(&CONFIRM)),
                    summary.as_ptr() as isize,
                ) != 1
                {
                    return 1;
                }
                for id in [DISK, FORMAT, INSTALL, IDCANCEL as i32] {
                    EnableWindow(GetDlgItem(w, id), 0);
                }
                if SetTimer(w, 1, 16, None) == 0 || service(2, &mut target) != 1 {
                    KillTimer(w, 1);
                    status(
                        w,
                        "Installation could not start",
                        "The disk may be busy, unavailable or changed.",
                        "Close open files and retry. Restart to rescan disks.",
                    );
                    for id in [DISK, FORMAT, INSTALL, IDCANCEL as i32] {
                        EnableWindow(GetDlgItem(w, id), 1);
                    }
                    SetFocus(GetDlgItem(w, IDCANCEL as i32));
                } else {
                    setup.active.set(Some(target));
                    status(
                        w,
                        "Installing DeadOS",
                        "Preparing the system disk...",
                        "Keep the computer turned on until setup finishes.",
                    );
                }
                1
            }
            WM_TIMER if wp == 1 => {
                let Some(mut target) = setup.active.get() else {
                    return 1;
                };
                match service(3, &mut target) {
                    result @ 1..=100 => {
                        let action = if result <= 50 {
                            "Copying system files"
                        } else {
                            "Verifying system files"
                        };
                        text(w, 105, &format!("{action}...  {}%", result - 1));
                    }
                    result => finish(w, setup, result == 101),
                }
                1
            }
            WM_DESTROY => {
                KillTimer(w, 1);
                SetWindowLongPtrW(w, 16, 0);
                0
            }
            _ => 0,
        }
    }
}

pub unsafe fn open() {
    unsafe {
        if OPEN {
            return;
        }
        OPEN = true;
        let mut disks = Vec::new();
        for slot in 0..abi::INSTALL_TARGETS as u32 {
            let mut disk = InstallTarget {
                slot,
                ..InstallTarget::default()
            };
            if service(1, &mut disk) == 1 {
                disks.push(disk);
            }
        }
        let setup = Setup {
            disks,
            active: Cell::new(None),
            finished: Cell::new(false),
        };
        if DialogBoxParamW(
            GetModuleHandleW(null()),
            203usize as *const u16,
            null_mut(),
            Some(read_volatile(&PROCEDURE)),
            (&raw const setup) as isize,
        ) < 0
        {
            MessageBoxW(
                null_mut(),
                wide("Could not open setup.").as_ptr(),
                wide("Install DeadOS").as_ptr(),
                0x10,
            );
        }
        OPEN = false;
    }
}
