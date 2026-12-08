#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use Key::*;
use core::ptr::null_mut;
use deados_calc::{Calculator, Key, Op};
use win32::{gui, *};

// MSVC emits this marker for floating-point code even without a CRT.
#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;

const WIDTH: i32 = 254;
const HEIGHT: i32 = 207;
const KEYS: [(&str, Key); 27] = [
    ("Back", Backspace),
    ("CE", ClearEntry),
    ("C", Clear),
    ("MC", MemoryClear),
    ("7", Digit(7)),
    ("8", Digit(8)),
    ("9", Digit(9)),
    ("/", Binary(Op::Divide)),
    ("Sqrt", Root),
    ("MR", MemoryRecall),
    ("4", Digit(4)),
    ("5", Digit(5)),
    ("6", Digit(6)),
    ("*", Binary(Op::Multiply)),
    ("%", Percent),
    ("MS", MemoryStore),
    ("1", Digit(1)),
    ("2", Digit(2)),
    ("3", Digit(3)),
    ("-", Binary(Op::Subtract)),
    ("1/x", Reciprocal),
    ("M+", MemoryAdd),
    ("0", Digit(0)),
    ("+/-", Negate),
    (".", Decimal),
    ("+", Binary(Op::Add)),
    ("=", Equals),
];
struct State {
    calculator: Calculator,
    display: Handle,
    memory: Handle,
}
static mut STATE: Option<State> = None;
static PROCEDURE: WindowProc = procedure;

unsafe fn state() -> &'static mut State {
    unsafe { (*(&raw mut STATE)).as_mut().unwrap() }
}
unsafe fn update() {
    unsafe {
        let s = state();
        let value = if !s.calculator.error
            && !s.calculator.display.contains('.')
            && !s.calculator.display.contains('e')
        {
            alloc::format!("{}.", s.calculator.display)
        } else {
            s.calculator.display.clone()
        };
        gui::set_text(s.display, &value);
        gui::set_text(s.memory, if s.calculator.memory == 0.0 { "" } else { "M" });
    }
}
unsafe fn press(window: Handle, key: Key) {
    unsafe {
        state().calculator.press(key);
        update();
        SetFocus(window);
    }
}
unsafe fn copy_paste(window: Handle, copy: bool) {
    // Use the shared EDIT control's clipboard support rather than duplicate
    // clipboard ownership inside Calculator.
    unsafe {
        let display = state().display;
        if copy {
            SendMessageW(display, 0xb1, 0, -1);
            SendMessageW(display, 0x301, 0, 0);
            SendMessageW(display, 0xb1, usize::MAX, 0);
        } else {
            SendMessageW(display, 0xcf, 0, 0);
            gui::set_text(display, "");
            SendMessageW(display, 0x302, 0, 0);
            let text = gui::text(display);
            SendMessageW(display, 0xcf, 1, 0);
            if !text.is_empty() && !state().calculator.paste(&text) {
                gui::alert(
                    window,
                    "Calculator",
                    "The clipboard does not contain a finite number.",
                    MB_ICONWARNING,
                );
            }
            update();
        }
        SetFocus(window);
    }
}
unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        match msg {
            WM_COMMAND => {
                let id = wp as u16 as usize;
                match id {
                    100..=126 => press(window, KEYS[id - 100].1),
                    204 => press(window, MemorySubtract),
                    205 => {}
                    200 => copy_paste(window, true),
                    201 => copy_paste(window, false),
                    202 => {
                        DestroyWindow(window);
                    }
                    203 => {
                        gui::alert(
                            window,
                            "About Calculator",
                            "DeadOS Calculator\nStandard arithmetic, memory and keyboard entry.",
                            0,
                        );
                    }
                    _ => {}
                }
                0
            }
            0x2b if lp != 0 => {
                let item = &*(lp as *const DrawItem);
                if item.control_type != 4 || !(100..=126).contains(&item.control_id) {
                    return 0;
                }
                let (label, key) = KEYS[(item.control_id - 100) as usize];
                let red = matches!(
                    key,
                    Backspace
                        | ClearEntry
                        | Clear
                        | MemoryClear
                        | MemoryRecall
                        | MemoryStore
                        | MemoryAdd
                        | Binary(_)
                        | Equals
                );
                gui::owner_button_text(item, label, if red { 0x000000e0 } else { 0x00d00000 });
                1
            }
            WM_CTLCOLORSTATIC => {
                if lp as Handle == state().memory {
                    SetBkColor(wp as Handle, GetSysColor(15));
                    return GetSysColorBrush(15) as isize;
                }
                GetSysColorBrush(5) as isize
            }
            WM_DESTROY => {
                gui::release_caption_icon(window);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}
fn key(message: &Message, window: Handle) -> bool {
    let k = match message.message {
        WM_KEYDOWN => match message.wparam {
            8 => Some(Backspace),
            27 => Some(Clear),
            13 => Some(Equals),
            46 => Some(ClearEntry),
            67 | 86 if unsafe { GetKeyState(17) } < 0 => {
                unsafe { copy_paste(window, message.wparam == 67) };
                return true;
            }
            _ => None,
        },
        WM_CHAR => match message.wparam {
            48..=57 => Some(Digit((message.wparam - 48) as u8)),
            46 => Some(Decimal),
            43 => Some(Binary(Op::Add)),
            45 => Some(Binary(Op::Subtract)),
            42 => Some(Binary(Op::Multiply)),
            47 => Some(Binary(Op::Divide)),
            61 => Some(Equals),
            37 => Some(Percent),
            _ => None,
        },
        _ => None,
    };
    if let Some(k) = k {
        unsafe { press(window, k) };
        true
    } else {
        false
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        STATE = Some(State {
            calculator: Calculator::new(),
            display: null_mut(),
            memory: null_mut(),
        });
        let window = gui::Window {
            class: "DeadOS_Calc",
            title: "Calculator",
            procedure: &PROCEDURE,
            width: WIDTH,
            height: HEIGHT + 20,
            style: WS_MINIMIZEBOX,
            background: 15,
        }
        .create();
        gui::caption_icon(
            window,
            &[
                "................",
                "..ddddddddddd...",
                "..dllllllllld...",
                "..dlbbbbbbbld...",
                "..dlbbbbbbbld...",
                "..dllllllllld...",
                "..dssdssdssd....",
                "..dssdssdssd....",
                "..dllllllllld...",
                "..dssdssdssd....",
                "..dssdssdssd....",
                "..dllllllllld...",
                "..dssdssdssd....",
                "..dssdssdssd....",
                "..ddddddddddd...",
                "................",
            ],
            &[
                (b'd', 0x33333b),
                (b'l', 0xb9c3ce),
                (b'b', 0x53704a),
                (b's', 0x6d7992),
            ],
        );
        if !gui::menu_bar(
            window,
            &[
                (
                    "&Edit",
                    &[
                        (200, "&Copy\tCtrl+C"),
                        (201, "&Paste\tCtrl+V"),
                        (0, ""),
                        (204, "&Memory subtract"),
                        (0, ""),
                        (202, "E&xit"),
                    ],
                ),
                ("&View", &[(205, "&Standard"), (206, "Sc&ientific")]),
                ("&Help", &[(203, "&About Calculator")]),
            ],
        ) {
            ExitProcess(3);
        }
        CheckMenuItem(GetMenu(window), 205, 8);
        EnableMenuItem(GetMenu(window), 206, 1);
        let display = gui::control(
            window,
            "Edit",
            "0.",
            50,
            gui::rect(8, 2, WIDTH - 16, 22),
            0x800 | 2 | 0x80,
            WS_EX_CLIENTEDGE,
        );
        let memory = gui::control(
            window,
            "Static",
            "",
            51,
            gui::rect(12, 38, 27, 26),
            1,
            WS_EX_CLIENTEDGE,
        );
        if display.is_null() || memory.is_null() {
            ExitProcess(4);
        }
        state().display = display;
        state().memory = memory;
        // Backspace, CE and C occupy the upper row; regular arithmetic
        // keys retain the same widths, with a separate memory column.
        for (i, (label, _)) in KEYS.iter().enumerate() {
            let area = if i < 3 {
                gui::rect(54 + i as i32 * 65, 36, 63, 29)
            } else {
                let j = i - 3;
                let col = j % 6;
                let row = j / 6;
                gui::rect(
                    if col == 0 {
                        8
                    } else {
                        54 + (col as i32 - 1) * 39
                    },
                    72 + row as i32 * 33,
                    36,
                    29,
                )
            };
            if gui::control(
                window,
                "Button",
                label,
                (100 + i) as u16,
                area,
                0xb | WS_TABSTOP,
                0,
            )
            .is_null()
            {
                ExitProcess(5);
            }
        }
        SetFocus(window);
        gui::run_loop(window, |m| key(m, window), false)
    }
}
