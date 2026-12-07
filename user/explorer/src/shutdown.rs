//! "Shut Down DeadOS": what the computer should do, then doing it.
//!
//! Like Windows' Shut Down Windows dialog it asks "What do you want the
//! computer to do?", here with one button per answer. Shutting down or
//! restarting goes straight to NtShutdownSystem with the shutdown privilege
//! enabled; there is no logon session to end first.
use win32::dialog::{Buffer, Font, Item};
use win32::text::wide;
use win32::*;

const SHUT_DOWN: u16 = 100;
const RESTART: u16 = 101;
/// The dialog's size in dialog units.
const WIDTH: i16 = 220;
const HEIGHT: i16 = 64;

static TEMPLATE: Buffer = Buffer::new();
static PROCEDURE: DialogProc = dialog;

unsafe extern "system" fn dialog(window: Handle, message: u32, wparam: usize, _lparam: isize) -> isize {
    match message {
        WM_INITDIALOG => 1,
        WM_PAINT => {
            let mut paint = PaintStruct::new();
            // BeginPaint lets the dialog manager erase the background. The
            // child windows draw the question and buttons themselves.
            unsafe {
                if !BeginPaint(window, &mut paint).is_null() {
                    EndPaint(window, &paint);
                }
            }
            1
        }
        WM_CTLCOLORSTATIC => {
            let dc = wparam as Handle;
            unsafe {
                SetTextColor(dc, GetSysColor(COLOR_BTNTEXT));
                SetBkColor(dc, GetSysColor(COLOR_BTNFACE));
                GetSysColorBrush(COLOR_BTNFACE) as isize
            }
        }
        WM_COMMAND => {
            let result = match wparam as u16 {
                SHUT_DOWN => 1,
                RESTART => 2,
                IDCANCEL => 0,
                _ => return 0,
            };
            unsafe { EndDialog(window, result) };
            1
        }
        WM_CLOSE => {
            unsafe { EndDialog(window, 0) };
            1
        }
        _ => 0,
    }
}

/// Ask, and shut down or restart if that is the answer.
pub fn ask() {
    const TITLE: [u16; 16] = wide("Shut Down DeadOS");
    const QUESTION: [u16; 36] = wide("What do you want the computer to do?");
    // Match About's classic System dialog presentation explicitly.
    const FACE: [u16; 6] = wide("System");
    const SHUT: [u16; 10] = wide("&Shut down");
    const AGAIN: [u16; 8] = wide("&Restart");
    const CANCEL: [u16; 6] = wide("Cancel");
    let button = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
    let items = [
        Item { class: STATIC, id: 0xffff, style: WS_CHILD | WS_VISIBLE | SS_NOPREFIX,
            x: 10, y: 12, cx: WIDTH - 20, cy: 8, text: &QUESTION },
        Item { class: BUTTON, id: SHUT_DOWN, style: button | BS_DEFPUSHBUTTON,
            x: WIDTH - 174, y: HEIGHT - 24, cx: 50, cy: 14, text: &SHUT },
        Item { class: BUTTON, id: RESTART, style: button, x: WIDTH - 117, y: HEIGHT - 24, cx: 50, cy: 14, text: &AGAIN },
        Item { class: BUTTON, id: IDCANCEL, style: button, x: WIDTH - 60, y: HEIGHT - 24, cx: 50, cy: 14, text: &CANCEL },
    ];
    // SAFETY: explorer has one thread, and the template is built before use.
    let mut writer = unsafe { TEMPLATE.writer() };
    writer.dialog(WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME | DS_3DLOOK | DS_SHELLFONT,
        items.len() as u16, [200, 160, WIDTH, HEIGHT], &TITLE,
        &Font { points: 9, weight: 400, italic: 0, charset: 1, face: &FACE });
    for item in &items { writer.item(item); }
    let answer = unsafe {
        DialogBoxIndirectParamW(GetModuleHandleW(core::ptr::null()), writer.finish(),
            core::ptr::null_mut(), Some(core::ptr::read_volatile(&PROCEDURE)), 0)
    };
    let action = match answer {
        1 => SHUTDOWN_POWER_OFF,
        2 => SHUTDOWN_REBOOT,
        _ => return,
    };
    let mut previous = 0;
    unsafe {
        RtlAdjustPrivilege(SE_SHUTDOWN_PRIVILEGE, 1, 0, &mut previous);
        NtShutdownSystem(action);
    }
}
