//! Hidden report control probe. Each assertion returns a distinct exit code.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use deados_bindings::{comctl32::*, *};

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}

fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

fn name(s: &str) -> [u16; 20] {
    let mut buffer = [0; 20];
    for (out, c) in buffer.iter_mut().zip(s.encode_utf16()) {
        *out = c;
    }
    buffer
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        check(
            InitCommonControlsEx(&InitCommonControls {
                size: 8,
                classes: ICC_LISTVIEW_CLASSES,
            }) != 0,
            1,
        );
        let instance = GetModuleHandleW(null());
        let root = CreateWindowExW(
            0,
            name("Static").as_ptr(),
            null(),
            WS_POPUP,
            0,
            0,
            240,
            160,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        check(!root.is_null(), 2);
        for (code, style) in [(10, 1), (30, 5)] {
            let list = CreateWindowExW(
                0,
                name("SysListView32").as_ptr(),
                null(),
                WS_CHILD | style,
                0,
                0,
                200,
                120,
                root,
                null_mut(),
                instance,
                null(),
            );
            check(!list.is_null(), code);
            let send = |msg, index, lp| SendMessageW(list, msg, index, lp);
            let mut column: ListColumn = core::mem::zeroed();
            column.mask = LVCF_WIDTH;
            column.width = 80;
            for i in 0..2 {
                check(
                    send(LVM_INSERTCOLUMNW, i, (&raw const column) as isize) == i as isize,
                    code + 15,
                );
            }
            let mut item: ListItem = core::mem::zeroed();
            item.mask = LVIF_PARAM;
            for i in 0..4 {
                item.item = i;
                item.parameter = i as isize;
                check(
                    send(LVM_INSERTITEMW, 0, (&raw const item) as isize) == i as isize,
                    code + 1,
                );
            }
            let mut hit: ListHitTest = core::mem::zeroed();
            hit.group = 123;
            hit.point = Point { x: 110, y: 25 };
            check(
                send(LVM_SUBITEMHITTEST, 0, (&raw mut hit) as isize) == 0
                    && hit.item == 0
                    && hit.subitem == 1
                    && hit.flags == LVHT_ONITEMLABEL
                    && hit.group == 123,
                code + 16,
            );
            for (x, y) in [(12, 4), (12, 111), (-1, 25), (178, 25)] {
                hit.point = Point { x, y };
                check(
                    send(LVM_SUBITEMHITTEST, 0, (&raw mut hit) as isize) == -1 && hit.item == -1,
                    code + 17,
                );
            }
            item.state_mask = LVIS_SELECTED | LVIS_FOCUSED;
            item.state = item.state_mask;
            for i in [1, 3] {
                check(
                    send(LVM_SETITEMSTATE, i, (&raw const item) as isize) != 0,
                    code + 2,
                );
            }
            let multi = style == 1;
            check(
                send(LVM_GETSELECTEDCOUNT, 0, 0) == if multi { 2 } else { 1 },
                code + 3,
            );
            check(
                send(LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED) == if multi { 1 } else { 3 },
                code + 4,
            );
            check(send(LVM_GETNEXTITEM, 1, LVNI_SELECTED) == 3, code + 5);
            check(send(LVM_GETITEMSTATE, 3, 3) == 3, code + 6);
            item.state_mask = LVIS_DROPHILITED;
            item.state = LVIS_DROPHILITED;
            check(
                send(LVM_SETITEMSTATE, 0, (&raw const item) as isize) != 0
                    && send(LVM_GETITEMSTATE, 0, 11) == 8
                    && send(LVM_GETITEMSTATE, 3, 11) == 3,
                code + 18,
            );
            item.state = 0;
            check(
                send(LVM_SETITEMSTATE, 0, (&raw const item) as isize) != 0
                    && send(LVM_GETITEMSTATE, 0, 11) == 0,
                code + 19,
            );
            item.state = LVIS_SELECTED;
            check(send(LVM_DELETEITEM, 0, 0) != 0, code + 7);
            check(send(LVM_GETITEMSTATE, 2, 3) == 3, code + 8);
            item.state_mask = LVIS_SELECTED;
            if multi {
                check(
                    send(LVM_SETITEMSTATE, usize::MAX, (&raw const item) as isize) != 0,
                    code + 9,
                );
                check(send(LVM_GETSELECTEDCOUNT, 0, 0) == 3, code + 10);
            }
            item.state = 0;
            check(
                send(LVM_SETITEMSTATE, usize::MAX, (&raw const item) as isize) != 0,
                code + 11,
            );
            check(send(LVM_GETSELECTEDCOUNT, 0, 0) == 0, code + 12);
            check(send(LVM_GETITEMSTATE, 2, 3) == 1, code + 13);
            check(DestroyWindow(list) != 0, code + 14);
        }
        check(DestroyWindow(root) != 0, 3);
        ExitProcess(0)
    }
}
