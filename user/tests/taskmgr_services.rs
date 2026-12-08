//! Focused, ordinary Windows PE test for Task Manager's system APIs.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use core::ptr::{null, null_mut};
use win32::{
    runtime::{OwnedHandle, string, wide},
    *,
};
fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}
unsafe fn entry() -> ProcessEntry {
    let mut result: ProcessEntry = unsafe { core::mem::zeroed() };
    result.size = size_of::<ProcessEntry>() as u32;
    result
}
unsafe fn has(snapshot: Handle, pid: u32) -> bool {
    unsafe {
        let mut row = entry();
        let mut found = false;
        let mut next = Process32FirstW(snapshot, &mut row);
        while next != 0 {
            if row.pid == pid {
                found = true;
                require(row.threads > 0 && row.image[0] != 0, 14);
            }
            next = Process32NextW(snapshot, &mut row);
        }
        require(GetLastError() == 18, 15);
        found
    }
}
static mut CHANGE_NOTICES: u32 = 0;
static mut RIGHT_SUBITEM: i32 = -1;
unsafe extern "system" fn controls_proc(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    unsafe {
        if msg == 0x4e && lp != 0 {
            let header = &*(lp as *const win32::comctl32::NotifyHeader);
            if header.code == (-5i32) as u32 {
                RIGHT_SUBITEM = (*(lp as *const win32::comctl32::ListActivation))
                    .notification
                    .subitem;
                return 1;
            }
        }
        if msg == 0x4e
            && lp != 0
            && (*(lp as *const win32::comctl32::NotifyHeader)).code
                == win32::comctl32::LVN_ITEMCHANGED
        {
            CHANGE_NOTICES += 1;
            return 0;
        }
        DefWindowProcW(window, msg, wp, lp)
    }
}
unsafe fn controls() {
    use win32::comctl32::*;
    unsafe {
        require(
            InitCommonControlsEx(&InitCommonControls {
                size: 8,
                classes: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES,
            }) != 0,
            60,
        );
        let name = wide("DeadOS.ReportProbe");
        let instance = GetModuleHandleW(null());
        let class = WindowClass {
            size: size_of::<WindowClass>() as u32,
            style: 0,
            procedure: Some(controls_proc),
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: null_mut(),
            cursor: null_mut(),
            background: GetSysColorBrush(15),
            menu_name: null(),
            class_name: name.as_ptr(),
            small_icon: null_mut(),
        };
        require(RegisterClassExW(&class) != 0, 61);
        let root = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("Report probe").as_ptr(),
            0x00cf0000,
            30,
            30,
            320,
            240,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        require(!root.is_null(), 62);
        let mut prior = Rect::default();
        require(GetClientRect(root, &mut prior) != 0, 63);
        let menu = CreateMenu();
        let popup = CreatePopupMenu();
        require(!menu.is_null() && !popup.is_null(), 64);
        require(
            AppendMenuW(popup, 0, 77, wide("Do it").as_ptr()) != 0
                && AppendMenuW(menu, 0x10, popup as usize, wide("&File").as_ptr()) != 0,
            65,
        );
        require(
            SetMenu(root, menu) != 0 && GetMenu(root) == menu && DrawMenuBar(root) != 0,
            66,
        );
        let mut after = Rect::default();
        require(
            GetClientRect(root, &mut after) != 0 && prior.bottom > after.bottom,
            67,
        );
        let list = CreateWindowExW(
            0x200,
            wide("SysListView32").as_ptr(),
            null(),
            0x5001000d,
            5,
            5,
            250,
            130,
            root,
            8usize as Handle,
            instance,
            null(),
        );
        require(!list.is_null(), 68);
        let mut col: ListColumn = core::mem::zeroed();
        let mut label = wide("Image");
        col.mask = LVCF_FMT | LVCF_WIDTH | LVCF_TEXT | LVCF_SUBITEM;
        col.width = 105;
        col.text = label.as_mut_ptr();
        require(
            SendMessageW(list, LVM_INSERTCOLUMNW, 0, (&raw const col) as isize) == 0,
            69,
        );
        col.subitem = 1;
        col.format = 1;
        col.width = 50;
        let mut label = wide("PID");
        col.text = label.as_mut_ptr();
        require(
            SendMessageW(list, LVM_INSERTCOLUMNW, 1, (&raw const col) as isize) == 1,
            70,
        );
        require(
            SendMessageW(list, LVM_GETCOLUMNWIDTH, 0, 0) == 105
                && SendMessageW(list, LVM_SETCOLUMNWIDTH, 1, 85) != 0
                && SendMessageW(list, LVM_GETCOLUMNWIDTH, 1, 0) == 85,
            71,
        );
        let mut item: ListItem = core::mem::zeroed();
        let mut label = wide("test.exe");
        item.mask = LVIF_TEXT | LVIF_PARAM;
        item.text = label.as_mut_ptr();
        item.parameter = 42;
        require(
            SendMessageW(list, LVM_INSERTITEMW, 0, (&raw const item) as isize) == 0,
            72,
        );
        item.subitem = 1;
        let mut number = wide("42");
        item.text = number.as_mut_ptr();
        require(
            SendMessageW(list, LVM_SETITEMTEXTW, 0, (&raw const item) as isize) != 0,
            73,
        );
        let mut out = [0u16; 16];
        item.text = out.as_mut_ptr();
        item.text_max = 16;
        require(
            SendMessageW(list, LVM_GETITEMTEXTW, 0, (&raw mut item) as isize) == 2
                && string(&out) == "42",
            74,
        );
        item.mask = LVIF_PARAM;
        item.subitem = 0;
        item.parameter = 0;
        require(
            SendMessageW(list, LVM_GETITEMW, 0, (&raw mut item) as isize) != 0
                && item.parameter == 42,
            75,
        );
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            LVS_EX_FULLROWSELECT as usize,
            LVS_EX_FULLROWSELECT as isize,
        );
        require(
            SendMessageW(list, LVM_GETEXTENDEDLISTVIEWSTYLE, 0, 0) == LVS_EX_FULLROWSELECT as isize,
            76,
        );
        item.state = LVIS_SELECTED | LVIS_FOCUSED;
        item.state_mask = item.state;
        require(
            SendMessageW(list, LVM_SETITEMSTATE, 0, (&raw const item) as isize) != 0
                && SendMessageW(list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED) == 0
                && SendMessageW(list, LVM_GETSELECTEDCOUNT, 0, 0) == 1
                && CHANGE_NOTICES > 0,
            77,
        );
        // Click the interior of the PID column (not the header divider).
        let point = (24 << 16) | 132;
        require(PostMessageW(list, 0x205, 0, point) != 0, 82);
        SendMessageW(list, 0x204, 2, point);
        let timer = SetTimer(root, 1, 500, None);
        require(timer != 0, 83);
        while RIGHT_SUBITEM == -1 {
            let mut message = Message::new();
            require(GetMessageW(&mut message, null_mut(), 0, 0) > 0, 84);
            if message.message == 0x113 && message.window == root {
                break;
            }
            DispatchMessageW(&message);
        }
        KillTimer(root, timer);
        require(RIGHT_SUBITEM == 1, 85);
        require(
            SendMessageW(list, LVM_DELETEITEM, 0, 0) != 0
                && SendMessageW(list, LVM_GETITEMCOUNT, 0, 0) == 0,
            78,
        );
        require(
            SetMenu(root, null_mut()) != 0 && GetMenu(root).is_null() && IsMenu(menu) != 0,
            79,
        );
        require(
            GetClientRect(root, &mut after) != 0 && prior.bottom == after.bottom,
            80,
        );
        require(
            SetMenu(root, menu) != 0
                && DestroyWindow(root) != 0
                && IsMenu(menu) == 0
                && IsMenu(popup) == 0,
            81,
        );
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let line = string(win32::runtime::units(GetCommandLineW()));
        if line.ends_with(" --child") {
            Sleep(1500);
            ExitProcess(37);
        }
        let pid = GetCurrentProcessId();
        for _ in 0..24 {
            let snap = CreateToolhelp32Snapshot(2, 0);
            require(snap as usize != usize::MAX, 10);
            let mut invalid = entry();
            invalid.size = 0;
            require(Process32FirstW(snap, &mut invalid) == 0, 11);
            require(has(snap, pid), 12);
            require(CloseHandle(snap) != 0, 13);
            let mut row = entry();
            require(Process32FirstW(snap, &mut row) == 0, 16);
        }
        let mut path = [0u16; 512];
        require(
            GetModuleFileNameW(null_mut(), path.as_mut_ptr(), 512) > 0,
            20,
        );
        let mut command = wide(&alloc::format!("\"{}\" --child", string(&path)));
        let startup = StartupInfo::new();
        let mut child = ProcessInformation::new();
        require(
            CreateProcessW(
                path.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                0,
                null(),
                null(),
                &startup,
                &mut child,
            ) != 0,
            21,
        );
        let snap = OwnedHandle::new(CreateToolhelp32Snapshot(2, 0)).unwrap();
        require(has(snap.raw(), child.process_id), 22);
        let open = OwnedHandle::new(OpenProcess(0x1000, 0, child.process_id)).unwrap();
        let (mut created, mut exited, mut kernel, mut user) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        require(
            GetProcessTimes(
                open.raw(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            ) != 0
                && created.ticks() > 0,
            40,
        );
        let birth = created.ticks();
        let mut resident: ProcessMemory = core::mem::zeroed();
        require(
            K32GetProcessMemoryInfo(open.raw(), &mut resident, size_of::<ProcessMemory>() as u32)
                != 0
                && resident.size == size_of::<ProcessMemory>() as u32
                && resident.working_set > 0
                && resident.peak_working_set >= resident.working_set,
            41,
        );
        require(WaitForSingleObject(child.process, 5000) == 0, 23);
        let mut code = 0;
        require(
            GetExitCodeProcess(open.raw(), &mut code) != 0 && code == 37,
            24,
        );
        require(
            GetProcessTimes(
                open.raw(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            ) != 0
                && created.ticks() == birth
                && exited.ticks() >= birth,
            42,
        );
        require(has(snap.raw(), child.process_id), 25);
        require(
            CloseHandle(child.thread) != 0 && CloseHandle(child.process) != 0,
            26,
        );
        drop(open);
        drop(snap);
        let next = OwnedHandle::new(CreateToolhelp32Snapshot(2, 0)).unwrap();
        require(!has(next.raw(), child.process_id), 27);
        require(OpenProcess(1, 0, 0).is_null() && GetLastError() == 87, 28);
        drop(next);
        let (mut a, mut b, mut c) = (
            FileTime::default(),
            FileTime::default(),
            FileTime::default(),
        );
        require(
            GetSystemTimes(&mut a, &mut b, &mut c) != 0 && b.ticks() >= a.ticks(),
            30,
        );
        let before = [a.ticks(), b.ticks(), c.ticks()];
        Sleep(200);
        require(
            GetSystemTimes(&mut a, &mut b, &mut c) != 0
                && a.ticks() >= before[0]
                && b.ticks() >= before[1]
                && c.ticks() >= before[2]
                && b.ticks() + c.ticks() > before[1] + before[2],
            31,
        );
        let mut memory: MemoryStatus = core::mem::zeroed();
        require(GlobalMemoryStatusEx(&mut memory) == 0, 32);
        memory.size = size_of::<MemoryStatus>() as u32;
        require(
            GlobalMemoryStatusEx(&mut memory) != 0
                && memory.total_physical >= memory.available_physical
                && memory.total_physical > 0
                && memory.load <= 100
                && memory.total_virtual >= memory.available_virtual
                && memory.total_pagefile >= memory.available_pagefile,
            33,
        );
        let mut perf = PerformanceInformation::default();
        require(K32GetPerformanceInfo(&mut perf, 0) == 0, 43);
        require(
            K32GetPerformanceInfo(&mut perf, size_of::<PerformanceInformation>() as u32) != 0
                && perf.size == size_of::<PerformanceInformation>() as u32
                && perf.commit_peak >= perf.commit_total
                && perf.commit_limit >= perf.commit_total
                && perf.physical_total >= perf.physical_available
                && perf.page_size == 4096
                && perf.thread_count >= perf.process_count
                && perf.process_count > 0,
            44,
        );
        let old_peak = perf.commit_peak;
        let myself = OpenProcess(0x1000, 0, pid);
        require(!myself.is_null(), 45);
        require(
            K32GetPerformanceInfo(&mut perf, size_of::<PerformanceInformation>() as u32) != 0
                && perf.handle_count > 0,
            51,
        );
        require(K32GetProcessMemoryInfo(myself, &mut resident, 0) == 0, 46);
        require(
            GetProcessTimes(myself, &mut created, &mut exited, &mut kernel, &mut user) != 0,
            47,
        );
        let prior = kernel.ticks() + user.ticks();
        let start = GetTickCount64();
        while GetTickCount64() - start < 100 {
            core::hint::spin_loop();
        }
        require(
            GetProcessTimes(myself, &mut created, &mut exited, &mut kernel, &mut user) != 0
                && kernel.ticks() + user.ticks() > prior,
            48,
        );
        require(CloseHandle(myself) != 0, 49);
        require(
            K32GetPerformanceInfo(&mut perf, size_of::<PerformanceInformation>() as u32) != 0
                && perf.commit_peak >= old_peak,
            50,
        );
        controls();
        ExitProcess(0);
    }
}
