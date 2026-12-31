//! The shell's branded power-action dialog. Only actions supported by the
//! current single-session system are offered, and none run until confirmed.
use branding::{RED, WORDMARK, desktop};
use core::ptr::{null, null_mut};
use win32::dialog::{Buffer, Font, Item};
use win32::runtime::wide;
use win32::*;

const ACTION: u16 = 100;
const DESCRIPTION: u16 = 101;
const WIDTH: i16 = 302;
const HEIGHT: i16 = 136;
// Read the callback from data to retain a normal PE base relocation.
static PROCEDURE: DialogProc = dialog;

struct PowerAction {
    name: &'static str,
    description: &'static str,
    native: Option<u32>,
}
const ACTIONS: [PowerAction; 3] = [
    PowerAction {
        name: "Shut down",
        description: "Shuts down DeadOS and turns off the computer.",
        native: Some(SHUTDOWN_POWER_OFF),
    },
    PowerAction {
        name: "Restart",
        description: "Reboots the computer and starts DeadOS again.",
        native: Some(SHUTDOWN_REBOOT),
    },
    PowerAction {
        name: "Sleep",
        description: "Pauses apps. Press the power button to wake.",
        native: None,
    },
];

unsafe fn selection(window: Handle) -> Option<usize> {
    let combo = unsafe { GetDlgItem(window, i32::from(ACTION)) };
    if combo.is_null() {
        return None;
    }
    let index = unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) };
    usize::try_from(index).ok().filter(|&i| i < ACTIONS.len())
}

unsafe fn describe(window: Handle) {
    unsafe {
        let choice = selection(window);
        let description = choice.map_or("Choose a power action.", |i| ACTIONS[i].description);
        SetWindowTextW(
            GetDlgItem(window, i32::from(DESCRIPTION)),
            wide(description).as_ptr(),
        );
        EnableWindow(
            GetDlgItem(window, i32::from(IDOK)),
            i32::from(choice.is_some()),
        );
    }
}

fn blit(dc: Handle, x: i32, y: i32, width: usize, height: usize, pixels: &[u32]) {
    let info = BitmapInfoHeader::top_down_32(width as i32, height as i32);
    unsafe {
        SetDIBitsToDevice(
            dc,
            x,
            y,
            width as u32,
            height as u32,
            0,
            0,
            0,
            height as u32,
            pixels.as_ptr().cast(),
            (&raw const info).cast(),
            DIB_RGB_COLORS,
        );
    }
}

unsafe fn paint(window: Handle) {
    unsafe {
        let mut ps = PaintStruct::new();
        let dc = BeginPaint(window, &mut ps);
        if dc.is_null() {
            return;
        }
        let mut client = Rect::default();
        GetClientRect(window, &mut client);
        let face = GetSysColor(COLOR_BTNFACE);
        let mut mark = alloc::vec![0; WORDMARK.width * WORDMARK.height];
        WORDMARK.tint(face, RED, &mut mark);
        blit(
            dc,
            (client.right - WORDMARK.width as i32) / 2,
            12,
            WORDMARK.width,
            WORDMARK.height,
            &mark,
        );
        let mut icon = [0u32; 32 * 32];
        desktop::render(desktop::Icon::Computer, face, &mut icon);
        blit(dc, 20, 84, 32, 32, &icon);
        EndPaint(window, &ps);
    }
}

unsafe extern "system" fn dialog(
    window: Handle,
    message: u32,
    wparam: usize,
    _lparam: isize,
) -> isize {
    unsafe {
        match message {
            WM_INITDIALOG => {
                let combo = GetDlgItem(window, i32::from(ACTION));
                if combo.is_null() {
                    EndDialog(window, -2);
                    return 1;
                }
                for (index, action) in ACTIONS.iter().enumerate() {
                    if action.native.is_none()
                        && shell32::SHDesktopService(shell32::HOST_SLEEP, 0, 0) != 1
                    {
                        continue;
                    }
                    if SendMessageW(combo, CB_ADDSTRING, 0, wide(action.name).as_ptr() as isize)
                        != index as isize
                    {
                        EndDialog(window, -2);
                        return 1;
                    }
                }
                if SendMessageW(combo, CB_SETCURSEL, 0, 0) != 0 {
                    EndDialog(window, -2);
                    return 1;
                }
                describe(window);
                1
            }
            WM_PAINT => {
                paint(window);
                1
            }
            WM_CTLCOLORSTATIC => {
                let dc = wparam as Handle;
                SetTextColor(dc, GetSysColor(COLOR_BTNTEXT));
                SetBkColor(dc, GetSysColor(COLOR_BTNFACE));
                GetSysColorBrush(COLOR_BTNFACE) as isize
            }
            WM_COMMAND => match wparam as u16 {
                ACTION if matches!((wparam >> 16) as u16, CBN_SELCHANGE | CBN_CLOSEUP) => {
                    describe(window);
                    1
                }
                IDOK => {
                    if let Some(index) = selection(window) {
                        EndDialog(window, index as isize + 1);
                    }
                    1
                }
                IDCANCEL => {
                    EndDialog(window, 0);
                    1
                }
                IDHELP => {
                    MessageBoxW(window,
                        wide("Save your work before continuing. Choose Shut down to turn off the computer, or Restart to start DeadOS again. Sleep, when available, pauses your session in memory and still uses power. Cancel leaves the computer running.").as_ptr(),
                        wide("Shut Down DeadOS - Help").as_ptr(), 0);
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

unsafe fn sleep() -> usize {
    unsafe {
        let mut previous = 0;
        if RtlAdjustPrivilege(SE_SHUTDOWN_PRIVILEGE, 1, 0, &mut previous) < 0 {
            return 0;
        }
        let accepted = shell32::SHDesktopService(shell32::HOST_SLEEP, 1, 0);
        let mut ignored = 0;
        RtlAdjustPrivilege(SE_SHUTDOWN_PRIVILEGE, previous, 0, &mut ignored);
        accepted
    }
}

/// Ask for a choice, then perform it only after explicit confirmation.
pub fn ask() {
    // The modal message loop can dispatch another hardware press or Start
    // menu command. Keep only one confirmation dialog alive.
    use core::sync::atomic::{AtomicBool, Ordering};
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    if !ACTIVE.swap(true, Ordering::Relaxed) {
        confirm();
        ACTIVE.store(false, Ordering::Relaxed);
    }
}

fn confirm() {
    use win32::text::wide;
    const TITLE: [u16; 16] = wide("Shut Down DeadOS");
    const QUESTION: [u16; 37] = wide("&What do you want the computer to do?");
    const FACE: [u16; 12] = wide("MS Shell Dlg");
    const SAVE: [u16; 33] = wide("Save your work before continuing.");
    const OK: [u16; 2] = wide("OK");
    const CANCEL: [u16; 6] = wide("Cancel");
    const HELP: [u16; 5] = wide("&Help");
    let label = WS_CHILD | WS_VISIBLE;
    let button = label | WS_TABSTOP;
    let items = [
        Item {
            class: STATIC,
            id: 0xffff,
            style: label,
            x: 46,
            y: 49,
            cx: WIDTH - 56,
            cy: 10,
            text: &QUESTION,
        },
        Item {
            class: COMBOBOX,
            id: ACTION,
            style: button | WS_VSCROLL | CBS_DROPDOWNLIST,
            x: 46,
            y: 62,
            cx: WIDTH - 56,
            cy: 42,
            text: &[],
        },
        Item {
            class: STATIC,
            id: DESCRIPTION,
            style: label | SS_NOPREFIX,
            x: 46,
            y: 83,
            cx: WIDTH - 56,
            cy: 10,
            text: &[],
        },
        Item {
            class: STATIC,
            id: 0xffff,
            style: label | SS_NOPREFIX,
            x: 46,
            y: 93,
            cx: WIDTH - 56,
            cy: 10,
            text: &SAVE,
        },
        Item {
            class: BUTTON,
            id: IDOK,
            style: button | BS_DEFPUSHBUTTON,
            x: WIDTH - 170,
            y: HEIGHT - 23,
            cx: 50,
            cy: 14,
            text: &OK,
        },
        Item {
            class: BUTTON,
            id: IDCANCEL,
            style: button,
            x: WIDTH - 115,
            y: HEIGHT - 23,
            cx: 50,
            cy: 14,
            text: &CANCEL,
        },
        Item {
            class: BUTTON,
            id: IDHELP,
            style: button,
            x: WIDTH - 60,
            y: HEIGHT - 23,
            cx: 50,
            cy: 14,
            text: &HELP,
        },
    ];
    // The template remains alive for the entire synchronous dialog call.
    let template = Buffer::new();
    let mut writer = unsafe { template.writer() };
    writer.dialog(
        WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME | DS_3DLOOK | DS_SHELLFONT | DS_CENTER,
        items.len() as u16,
        [0, 0, WIDTH, HEIGHT],
        &TITLE,
        &Font {
            points: 8,
            weight: 400,
            italic: 0,
            charset: 1,
            face: &FACE,
        },
    );
    for item in &items {
        writer.item(item);
    }
    let answer = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(null()),
            writer.finish(),
            null_mut(),
            Some(core::ptr::read_volatile(&PROCEDURE)),
            0,
        )
    };
    if answer < 0 {
        unsafe {
            MessageBoxW(
                null_mut(),
                win32::runtime::wide("Unable to open the power action dialog.").as_ptr(),
                win32::runtime::wide("Shut Down DeadOS").as_ptr(),
                MB_ICONERROR,
            );
        }
        return;
    }
    let Some(action) = usize::try_from(answer - 1)
        .ok()
        .and_then(|i| ACTIONS.get(i))
    else {
        return;
    };
    unsafe {
        let accepted = match action.native {
            Some(action) => shell32::SHDesktopService(shell32::HOST_SHUTDOWN, action as usize, 0),
            None => sleep(),
        };
        if accepted != 1 {
            MessageBoxW(
                null_mut(),
                win32::runtime::wide("Unable to perform the requested power action.").as_ptr(),
                win32::runtime::wide("Shut Down DeadOS").as_ptr(),
                MB_ICONERROR,
            );
        }
    }
}
