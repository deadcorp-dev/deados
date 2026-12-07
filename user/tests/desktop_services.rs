//! Native/guest probe for the public read-only PnP, tree and console APIs.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec;
use core::ptr::{null, null_mut};
use win32::{cfgmgr32::*, comctl32::*, runtime::wide, *};
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn devices() {
    unsafe {
        let mut size = 0;
        require(
            CM_Get_Device_ID_List_SizeW(&mut size, null(), CM_GETIDLIST_FILTER_PRESENT) == 0
                && size > 1,
            10,
        );
        let mut ids = vec![0u16; size as usize];
        require(
            CM_Get_Device_ID_ListW(null(), ids.as_mut_ptr(), size, CM_GETIDLIST_FILTER_PRESENT)
                == 0,
            11,
        );
        require(ids.contains(&0) && ids[0] != 0, 12);
        let mut node = 0;
        require(CM_Locate_DevNodeW(&mut node, ids.as_ptr(), 0) == 0, 13);
        let (mut status, mut problem) = (0, 0);
        require(
            CM_Get_DevNode_Status(&mut status, &mut problem, node, 0) == 0,
            14,
        );
        let (mut bytes, mut kind) = (0, 0);
        require(
            CM_Get_DevNode_Registry_PropertyW(
                node,
                CM_DRP_DEVICEDESC,
                &mut kind,
                null_mut(),
                &mut bytes,
                0,
            ) == CR_BUFFER_SMALL
                && bytes >= 2
                && bytes % 2 == 0,
            15,
        );
        let mut text = vec![0u16; bytes as usize / 2];
        require(
            CM_Get_DevNode_Registry_PropertyW(
                node,
                CM_DRP_DEVICEDESC,
                &mut kind,
                text.as_mut_ptr().cast(),
                &mut bytes,
                0,
            ) == 0
                && kind == 1
                && text[0] != 0,
            16,
        );
        require(
            CM_Locate_DevNodeW(&mut node, wide("DEADOS\\NO-SUCH-DEVICE\\99").as_ptr(), 0)
                == CR_NO_SUCH_DEVNODE,
            17,
        );
    }
}
unsafe extern "system" fn parent(w: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe { DefWindowProcW(w, msg, wp, lp) }
}
unsafe fn tree() {
    unsafe {
        require(
            InitCommonControlsEx(&InitCommonControls {
                size: 8,
                classes: ICC_TREEVIEW_CLASSES,
            }) != 0,
            20,
        );
        let class = wide("DeadOS.TreeProbe");
        let instance = GetModuleHandleW(null());
        require(
            RegisterClassExW(&WindowClass {
                size: size_of::<WindowClass>() as u32,
                style: 0,
                procedure: Some(parent),
                class_extra: 0,
                window_extra: 0,
                instance,
                icon: null_mut(),
                cursor: null_mut(),
                background: GetSysColorBrush(15),
                menu_name: null(),
                class_name: class.as_ptr(),
                small_icon: null_mut(),
            }) != 0,
            21,
        );
        let root = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("Tree probe").as_ptr(),
            0x00cf0000,
            10,
            10,
            300,
            220,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!root.is_null(), 22);
        let tree = CreateWindowExW(
            0x200,
            wide("SysTreeView32").as_ptr(),
            null(),
            0x50000027,
            0,
            0,
            240,
            180,
            root,
            1usize as Handle,
            instance,
            null(),
        );
        require(!tree.is_null(), 23);
        let insert = |parent: Handle, label: &str, value: isize| {
            let mut label = wide(label);
            let mut entry: TreeInsert = core::mem::zeroed();
            entry.parent = parent;
            entry.after = TVI_LAST as Handle;
            entry.item.mask = TVIF_TEXT | TVIF_PARAM;
            entry.item.text = label.as_mut_ptr();
            entry.item.parameter = value;
            SendMessageW(tree, TVM_INSERTITEMW, 0, (&raw const entry) as isize) as Handle
        };
        let a = insert(TVI_ROOT as Handle, "Root", 11);
        let b = insert(a, "Child", 22);
        require(
            !a.is_null() && !b.is_null() && SendMessageW(tree, TVM_GETCOUNT, 0, 0) == 2,
            24,
        );
        require(
            SendMessageW(tree, TVM_GETNEXTITEM, TVGN_ROOT, 0) == a as isize
                && SendMessageW(tree, TVM_GETNEXTITEM, TVGN_CHILD, a as isize) == b as isize,
            25,
        );
        require(
            SendMessageW(tree, TVM_EXPAND, TVE_EXPAND, a as isize) != 0,
            26,
        );
        require(
            SendMessageW(tree, TVM_SELECTITEM, TVGN_CARET, b as isize) != 0
                && SendMessageW(tree, TVM_GETNEXTITEM, TVGN_CARET, 0) == b as isize,
            27,
        );
        let mut output = [0u16; 32];
        let mut item: TreeItem = core::mem::zeroed();
        item.mask = TVIF_TEXT | TVIF_PARAM;
        item.item = b;
        item.text = output.as_mut_ptr();
        item.text_max = 32;
        require(
            SendMessageW(tree, TVM_GETITEMW, 0, (&raw mut item) as isize) != 0
                && item.parameter == 22
                && output[..6] == wide("Child")[..],
            28,
        );
        require(
            SendMessageW(tree, TVM_DELETEITEM, 0, a as isize) != 0
                && SendMessageW(tree, TVM_GETCOUNT, 0, 0) == 0,
            29,
        );
        require(DestroyWindow(root) != 0, 30);
    }
}
unsafe fn console() {
    unsafe {
        require(AllocConsole() != 0, 40);
        let input = GetStdHandle(-10i32 as u32);
        let output = GetStdHandle(-11i32 as u32);
        require(
            !input.is_null() && !output.is_null() && input as isize != -1 && output as isize != -1,
            41,
        );
        let mut mode = 0;
        require(GetConsoleMode(input, &mut mode) != 0 && mode & 7 == 7, 42);
        require(GetConsoleMode(output, &mut mode) != 0 && mode & 3 == 3, 43);
        let mut info = ConsoleScreenBufferInfo::default();
        require(
            GetConsoleScreenBufferInfo(output, (&raw mut info).cast()) != 0
                && info.size.x >= 3
                && info.size.y >= 1,
            44,
        );
        require(SetConsoleCursorPosition(output, 0) != 0, 45);
        let mut actual = 0;
        let text = wide("ABC");
        require(
            WriteConsoleW(output, text.as_ptr(), 3, &mut actual, null_mut()) != 0 && actual == 3,
            46,
        );
        require(
            GetConsoleScreenBufferInfo(output, (&raw mut info).cast()) != 0
                && info.cursor.x == 3
                && info.cursor.y == 0,
            47,
        );
        require(
            FillConsoleOutputCharacterW(output, 32, 3, 0, &mut actual) != 0 && actual == 3,
            48,
        );
        require(
            FillConsoleOutputAttribute(output, 7, 3, 0, &mut actual) != 0 && actual == 3,
            49,
        );
        require(SetConsoleCursorPosition(output, 0) != 0, 50);
        require(FreeConsole() != 0, 51);
        require(
            WriteConsoleW(output, text.as_ptr(), 3, &mut actual, null_mut()) == 0,
            52,
        );
    }
}
unsafe fn directory() {
    unsafe {
        require(SetCurrentDirectoryW(wide("C:\\Windows").as_ptr()) != 0, 60);
        let mut buf = [0u16; 260];
        let n = GetCurrentDirectoryW(260, buf.as_mut_ptr());
        require(n == 10 && buf[..11] == wide("C:\\Windows")[..], 61);
        require(
            SetCurrentDirectoryW(wide("C:\\DeadOS-Does-Not-Exist-3924").as_ptr()) == 0,
            62,
        );
        require(
            GetCurrentDirectoryW(260, buf.as_mut_ptr()) == 10
                && buf[..11] == wide("C:\\Windows")[..],
            63,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        devices();
        tree();
        console();
        directory();
        ExitProcess(0)
    }
}
