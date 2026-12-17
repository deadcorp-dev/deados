//! System, display and interactive graphics diagnostics.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
mod batch;
mod display;
mod graphics;
mod system;

use alloc::string::String;
use core::ptr::{null, null_mut};
use win32::{comctl32::*, runtime::wide, *};

const TABS: i32 = 10;
const REFRESH: u16 = 11;
const FIRST: u16 = 12;
const SECOND: u16 = 13;
const BOTH: u16 = 14;
const ALL: u16 = 15;
const BENCHMARK: u16 = 16;
const SAVE: u16 = 17;
const BENCHMARK_TAB: isize = 2 + (graphics::APIS.len() / 2) as isize;
#[derive(Default)]
struct Results {
    checks: [graphics::Report; graphics::APIS.len()],
    benchmarks: [graphics::Report; graphics::APIS.len()],
}
const WM_NOTIFY: u32 = 0x4e;
const UNKNOWN: &str = "Not reported";

struct Page {
    groups: [&'static str; 2],
    rows: [(&'static str, String); 10],
}

fn selected_tab(window: Handle) -> isize {
    unsafe { SendMessageW(GetDlgItem(window, TABS), TCM_GETCURSEL, 0, 0) }
}

fn refresh(window: Handle, results: &Results) {
    let control = |id| unsafe { GetDlgItem(window, id) };
    let selected = selected_tab(window);
    let page = match selected {
        0 => system::page(),
        1 => display::page(),
        BENCHMARK_TAB => graphics::benchmark_page(&results.benchmarks),
        2..BENCHMARK_TAB => {
            let first = (selected as usize - 2) * 2;
            for (i, id) in [FIRST, SECOND].into_iter().enumerate() {
                gui::set_text(control(id.into()), graphics::APIS[first + i].button());
            }
            graphics::page(&results.checks, first)
        }
        _ => return,
    };
    for id in REFRESH..=SAVE {
        let visible = match id {
            REFRESH => selected <= 1,
            BENCHMARK => selected == BENCHMARK_TAB,
            SAVE => selected <= 1 || selected == BENCHMARK_TAB,
            _ => (2..BENCHMARK_TAB).contains(&selected),
        };
        unsafe { ShowWindow(control(id.into()), if visible { 5 } else { 0 }) };
    }
    for (i, title) in page.groups.iter().enumerate() {
        gui::set_text(control(20 + i as i32), title);
    }
    for (i, (name, value)) in page.rows.iter().enumerate() {
        gui::set_text(control(100 + i as i32), name);
        gui::set_text(
            control(200 + i as i32),
            if value.is_empty() { UNKNOWN } else { value },
        );
    }
}

unsafe extern "system" fn dialog(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        // DWLP_USER points into start's stack for the lifetime of the modal dialog.
        let results = GetWindowLongPtrW(window, 16) as *mut Results;
        match msg {
            WM_INITDIALOG => {
                SetWindowLongPtrW(window, 16, lp);
                gui::program_icon(window, &program::DISPLAY);
                let tabs = GetDlgItem(window, TABS);
                for (i, title) in [
                    "System",
                    "Display",
                    "3D Tests",
                    "D3D 10",
                    "D3D 11",
                    "Indexed / GL 2",
                    "GL 3.x",
                    "Benchmark",
                ]
                .into_iter()
                .enumerate()
                {
                    let mut label = wide(title);
                    let item = TabItem {
                        mask: TCIF_TEXT,
                        state: 0,
                        state_mask: 0,
                        text: label.as_mut_ptr(),
                        text_max: 0,
                        image: -1,
                        parameter: 0,
                    };
                    if SendMessageW(tabs, TCM_INSERTITEMW, i, (&raw const item) as isize) < 0 {
                        EndDialog(window, -1);
                        return 1;
                    }
                }
                refresh(window, &*(lp as *const Results));
                1
            }
            WM_NOTIFY
                if !results.is_null()
                    && wp == TABS as usize
                    && lp != 0
                    && (*(lp as *const NotifyHeader)).code == TCN_SELCHANGE =>
            {
                refresh(window, &*results);
                1
            }
            WM_COMMAND if !results.is_null() && wp as u16 == REFRESH => {
                refresh(window, &*results);
                1
            }
            WM_COMMAND if !results.is_null() && wp as u16 == SAVE => {
                graphics::save(window, &*results);
                1
            }
            WM_COMMAND if !results.is_null() && (FIRST..=BENCHMARK).contains(&(wp as u16)) => {
                let tab = selected_tab(window);
                let benchmark = wp as u16 == BENCHMARK;
                if !(2..=BENCHMARK_TAB).contains(&tab) || benchmark != (tab == BENCHMARK_TAB) {
                    return 0;
                }
                let first = (tab as usize - 2) * 2;
                let range = match wp as u16 {
                    FIRST => first..first + 1,
                    SECOND => first + 1..first + 2,
                    BOTH => first..first + 2,
                    ALL | BENCHMARK => 0..graphics::APIS.len(),
                    _ => return 0,
                };
                // Clear every selected result before starting so cancellation
                // never pairs a partial test with an old success.
                let output = if benchmark {
                    &raw mut (*results).benchmarks
                } else {
                    &raw mut (*results).checks
                };
                for i in range.clone() {
                    (*output)[i] = Default::default();
                }
                refresh(window, &*results);
                for i in range {
                    let report = graphics::run(window, graphics::APIS[i], benchmark);
                    let stopped = report.stopped();
                    (*output)[i] = report;
                    refresh(window, &*results);
                    if stopped {
                        break;
                    }
                }
                1
            }
            WM_CLOSE | WM_COMMAND if msg == WM_CLOSE || matches!(wp as u16, 1 | 2) => {
                EndDialog(window, 0);
                1
            }
            WM_DESTROY => {
                gui::release_caption_icon(window);
                0
            }
            _ => 0,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut results: Results = Default::default();
    unsafe {
        let args = command::command_tail(command::command_line());
        if !args.is_empty() {
            ExitProcess(batch::run(args, &mut results));
        }
        if InitCommonControlsEx(&InitCommonControls {
            size: size_of::<InitCommonControls>() as u32,
            classes: ICC_TAB_CLASSES,
        }) == 0
        {
            ExitProcess(1);
        }
        let result = DialogBoxParamW(
            GetModuleHandleW(null()),
            100usize as *const u16,
            null_mut(),
            Some(dialog),
            (&raw mut results) as isize,
        );
        ExitProcess(u32::from(result < 0));
    }
}
