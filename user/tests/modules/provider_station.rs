//! The test process temporarily selects a noninteractive station. It never
//! changes the input desktop or publishes data to the clipboard.
use super::{GetLastError, H, record, w};
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateRestrictedToken(
        token: H,
        flags: u32,
        disable: u32,
        disabled: H,
        delete: u32,
        privileges: H,
        restrict: u32,
        restricting: H,
        result: *mut H,
    ) -> i32;
    fn DuplicateTokenEx(
        token: H,
        access: u32,
        attributes: H,
        level: u32,
        kind: u32,
        result: *mut H,
    ) -> i32;
    fn SetThreadToken(thread: *const H, token: H) -> i32;
    fn OpenThreadToken(thread: H, access: u32, as_self: i32, token: *mut H) -> i32;
    fn RevertToSelf() -> i32;
    fn SetTokenInformation(token: H, class: u32, data: H, n: u32) -> i32;
    fn OpenProcessToken(h: H, access: u32, out: *mut H) -> i32;
    fn GetTokenInformation(token: H, class: u32, data: H, n: u32, len: *mut u32) -> i32;
    fn CreateProcessAsUserW(
        token: H,
        app: *const u16,
        cmd: *mut u16,
        pa: H,
        ta: H,
        inherit: i32,
        flags: u32,
        env: H,
        dir: H,
        start: *const H,
        child: *mut H,
    ) -> i32;
    fn SetSecurityInfo(h: H, kind: u32, flags: u32, owner: H, group: H, acl: H, sacl: H) -> u32;
    fn GetSecurityInfo(
        h: H,
        kind: u32,
        flags: u32,
        owner: *mut H,
        group: *mut H,
        acl: *mut H,
        sacl: *mut H,
        sd: *mut H,
    ) -> u32;
}
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetProcessWindowStation() -> H;
    fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, sa: H) -> H;
    fn SetProcessWindowStation(station: H) -> i32;
    fn CloseWindowStation(station: H) -> i32;
    fn GetThreadDesktop(tid: u32) -> H;
    fn CreateDesktopW(name: *const u16, device: H, mode: H, flags: u32, access: u32, sa: H) -> H;
    fn CloseDesktop(desktop: H) -> i32;
    fn GetUserObjectInformationW(h: H, index: u32, p: *mut u16, len: u32, needed: *mut u32) -> i32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> H;
    fn ResumeThread(h: H) -> u32;
    fn GetExitCodeProcess(h: H, code: *mut u32) -> i32;
    fn LocalFree(h: H) -> H;
    fn SetLastError(code: u32);
    fn GetCurrentThreadId() -> u32;
    fn GlobalAddAtomW(name: *const u16) -> u16;
    fn GlobalFindAtomW(name: *const u16) -> u16;
    fn GlobalDeleteAtom(atom: u16) -> u16;
}
pub unsafe fn child() -> u32 {
    unsafe {
        let mut token = 0;
        if OpenProcessToken(H::MAX, 8, &mut token) == 0 {
            return GetLastError();
        }
        let mut n = 0;
        let mut restricted = 0u32;
        let ok = GetTokenInformation(token, 21, (&raw mut restricted) as H, 4, &mut n) != 0
            && restricted == 1;
        super::CloseHandle(token);
        if !ok {
            return 2;
        }
        if OpenThreadToken(H::MAX - 1, 8, 1, &mut token) == 0 {
            return 6;
        }
        let mut level = 0u32;
        let ok = GetTokenInformation(token, 9, (&raw mut level) as H, 4, &mut n) != 0 && level == 2;
        super::CloseHandle(token);
        if !ok || RevertToSelf() == 0 {
            return 7;
        }
        if OpenThreadToken(H::MAX - 1, 8, 0, &mut token) != 0 || GetLastError() != 1008 {
            return 8;
        }
        let d = GetThreadDesktop(GetCurrentThreadId());
        let mut data = [0u16; 128];
        let name = w(b"DeadOSProbeDesktop\0");
        if GetUserObjectInformationW(d, 2, data.as_mut_ptr(), 256, &mut n) == 0
            || data[..name.len()] != name
        {
            return 3;
        }
        0
    }
}
pub unsafe fn test() -> u32 {
    let mut failures = 0;
    macro_rules! check {
        ($label:expr,$value:expr) => {{
            let ok = $value;
            record($label, ok as u32);
            failures += u32::from(!ok);
        }};
    }
    unsafe {
        let tid = GetCurrentThreadId();
        let initial = GetProcessWindowStation();
        let desktop = GetThreadDesktop(tid);
        check!(
            "user.initial",
            initial != 0 && desktop != 0 && initial != desktop
        );
        SetLastError(179);
        check!(
            "user.missing",
            GetThreadDesktop(0) == 0 && GetLastError() == 179
        );
        let private = CreateWindowStationW(core::ptr::null(), 0, 0x10000000, 0);
        check!("user.create", private != 0 && private != initial);
        if private == 0 {
            return failures;
        }
        let duplicate = CreateWindowStationW(core::ptr::null(), 1, 0x10000000, 0);
        check!("user.collision", duplicate == 0 && GetLastError() == 183);
        if duplicate != 0 {
            CloseWindowStation(duplicate);
        }
        let limited = CreateWindowStationW(core::ptr::null(), 0, 2, 0);
        let mut sd = 0;
        let null = core::ptr::null_mut();
        check!(
            "user.read.denied",
            limited != 0 && GetSecurityInfo(limited, 7, 4, null, null, null, null, &mut sd) == 5
        );
        if limited != 0 {
            CloseWindowStation(limited);
        }
        let mut needed = 0;
        let mut data = [0u16; 128];
        check!(
            "user.hidden",
            GetUserObjectInformationW(private, 1, data.as_mut_ptr(), 256, &mut needed) != 0
                && needed == 12
                && data[4] & 1 == 0
        );
        check!(
            "user.station.type",
            GetUserObjectInformationW(private, 3, data.as_mut_ptr(), 256, &mut needed) != 0
                && needed == 28
                && data[..14] == w(b"WindowStation\0")
        );
        let atom = w(b"DeadOS.Atom.Station.PrivateTest.17\0");
        let id = GlobalAddAtomW(atom.as_ptr());
        let selected = SetProcessWindowStation(private) != 0;
        check!(
            "user.switch",
            selected && GetProcessWindowStation() == private
        );
        let mut d = 0;
        let name = w(b"DeadOSProbeDesktop\0");
        if selected {
            check!(
                "user.atom.retained",
                id != 0 && GlobalFindAtomW(atom.as_ptr()) == id
            );
            d = CreateDesktopW(name.as_ptr(), 0, 0, 0, 0x10000000, 0);
            check!(
                "user.desktop",
                d != 0 && d != desktop && GetThreadDesktop(tid) == desktop
            );
            check!(
                "user.restore",
                SetProcessWindowStation(initial) != 0 && GetProcessWindowStation() == initial
            );
        }
        check!(
            "user.atom.restored",
            id != 0 && GlobalFindAtomW(atom.as_ptr()) == id
        );
        if id != 0 {
            GlobalDeleteAtom(id);
        }
        if d != 0
            && GetUserObjectInformationW(private, 2, data.as_mut_ptr(), 192, &mut needed) != 0
            && (4..=192).contains(&needed)
        {
            let at = needed as usize / 2;
            data[at - 1] = 92;
            data[at..at + name.len()].copy_from_slice(&name);
            for deny in [false, true] {
                let mut start = [0usize; 13];
                start[0] = 104;
                start[2] = data.as_ptr() as H;
                let mut path = [0u16; 520];
                let mut cmd = w(b"ct.exe r\0");
                let mut token = 0;
                let mut derived = 0;
                let mut child = [0usize; 3];
                check!(
                    "spawn.subject",
                    OpenProcessToken(H::MAX, 0xf01ff, &mut token) != 0
                        && CreateRestrictedToken(token, 1, 0, 0, 0, 0, 0, 0, &mut derived) != 0
                );
                // The new object can have a DACL denying subsequent opens
                // while the creator's initial handle remains usable.
                let empty = [0x00080002u32, 0];
                let acl = empty.as_ptr() as H;
                if deny {
                    check!(
                        "spawn.dacl",
                        derived != 0
                            && SetTokenInformation(derived, 6, (&raw const acl) as H, 8) != 0
                    );
                }
                check!(
                    "spawn.private",
                    derived != 0
                        && super::GetModuleFileNameW(0, path.as_mut_ptr(), 520) != 0
                        && CreateProcessAsUserW(
                            derived,
                            path.as_ptr(),
                            cmd.as_mut_ptr(),
                            0,
                            0,
                            0,
                            12,
                            0,
                            0,
                            start.as_ptr(),
                            child.as_mut_ptr()
                        ) != 0
                );
                if child[0] == 0 {
                    record("spawn.error", GetLastError())
                }
                if child[0] != 0 && !deny {
                    let mut imp = 0;
                    let mut opened = 0;
                    check!(
                        "spawn.impersonate",
                        DuplicateTokenEx(derived, 0, 0, 2, 2, &mut imp) != 0
                            && SetThreadToken(&child[1], imp) != 0
                            && super::CloseHandle(imp) != 0
                    );
                    check!(
                        "spawn.query",
                        OpenThreadToken(child[1], 8, 1, &mut opened) != 0
                            && super::CloseHandle(opened) != 0
                    );
                }
                check!(
                    "spawn.release",
                    super::CloseHandle(derived) != 0 && super::CloseHandle(token) != 0
                );
                if child[0] != 0 {
                    let reopened = OpenProcess(0x20, 0, child[2] as u32);
                    check!(
                        "spawn.reopen",
                        if deny {
                            reopened == 0 && GetLastError() == 5
                        } else {
                            reopened != 0
                        }
                    );
                    if reopened != 0 {
                        super::CloseHandle(reopened);
                    }
                    let mut status = 99;
                    check!(
                        "spawn.resume",
                        ResumeThread(child[1]) == 1
                            && super::WaitForSingleObject(child[0], 5000) == 0
                            && GetExitCodeProcess(child[0], &mut status) != 0
                    );
                    record("spawn.result", status);
                    check!(
                        "spawn.close",
                        super::CloseHandle(child[1]) != 0 && super::CloseHandle(child[0]) != 0
                    );
                }
            }
        } else {
            check!("spawn.station", false);
        }
        check!("user.station.close", CloseWindowStation(private) != 0);
        check!(
            "user.station.stale",
            CloseWindowStation(private) == 0 && GetLastError() == 6
        );
        if d != 0 {
            check!(
                "user.desktop.name",
                GetUserObjectInformationW(d, 2, data.as_mut_ptr(), 256, &mut needed) != 0
                    && needed as usize == name.len() * 2
                    && data[..name.len()] == name
            );
            // This desktop is private to the test station and never receives input.
            let label = [0x001c0002u32, 1, 0x00140011, 0, 0x101, 0x10000000, 0x1000];
            check!(
                "desktop.set.label",
                SetSecurityInfo(d, 7, 16, 0, 0, 0, label.as_ptr() as H) == 0
            );
            let mut sacl = 0;
            sd = 0;
            check!(
                "desktop.get.label",
                GetSecurityInfo(d, 7, 16, null, null, null, &mut sacl, &mut sd) == 0
                    && sacl != 0
                    && *(sacl as *const u16).add(2) == 1
                    && core::slice::from_raw_parts((sacl as *const u32).add(2), 5) == &label[2..]
            );
            check!("desktop.free.label", sd != 0 && LocalFree(sd) == 0);
            let empty = [0x00080002u32, 0];
            check!(
                "desktop.set.acl",
                SetSecurityInfo(d, 7, 4, 0, 0, empty.as_ptr() as H, 0) == 0
            );
            let mut acl = 0;
            sd = 0;
            check!(
                "desktop.get.acl",
                GetSecurityInfo(d, 7, 4, null, null, &mut acl, null, &mut sd) == 0
                    && acl != 0
                    && *(acl as *const u8) == 2
                    && *(acl as *const u16).add(2) == 0
            );
            check!("desktop.free.acl", sd != 0 && LocalFree(sd) == 0);
            check!("user.desktop.close", CloseDesktop(d) != 0);
            check!(
                "user.desktop.stale",
                CloseDesktop(d) == 0 && GetLastError() == 6
            );
        }
    }
    failures
}
