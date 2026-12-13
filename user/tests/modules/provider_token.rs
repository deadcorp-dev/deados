//! Query rights, size negotiation, interior pointers and handle lifetime.
//! Account SIDs and token elevation differ between the host and guest.
use super::{CloseHandle, DuplicateHandle, GetLastError, H, record};
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetThreadToken(thread: *const H, token: H) -> i32;
    fn OpenThreadToken(thread: H, access: u32, as_self: i32, token: *mut H) -> i32;
    fn RevertToSelf() -> i32;
    fn CheckTokenMembership(token: H, sid: H, member: *mut i32) -> i32;
    fn DuplicateTokenEx(
        token: H,
        access: u32,
        attributes: H,
        level: u32,
        kind: u32,
        result: *mut H,
    ) -> i32;
    fn AdjustTokenPrivileges(
        token: H,
        disable: i32,
        state: *const u32,
        len: u32,
        previous: H,
        size: H,
    ) -> i32;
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
    fn OpenProcessToken(h: H, access: u32, out: *mut H) -> i32;
    fn SetTokenInformation(token: H, class: u32, data: H, n: u32) -> i32;
    fn GetTokenInformation(token: H, class: u32, data: H, n: u32, len: *mut u32) -> i32;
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
        let mut token = 0;
        let mut n;
        let mut needed = 0u32;
        check!(
            "token.self-all",
            OpenProcessToken(H::MAX, 0xf01ff, &mut token) != 0 && token != 0
        );
        let mut stats = [0u64; 7];
        let mut again = [0u64; 7];
        let out = stats.as_mut_ptr() as H;
        let other = again.as_mut_ptr() as H;
        check!(
            "stats.size",
            GetTokenInformation(token, 10, 0, 0, &mut needed) == 0
                && GetLastError() == 122
                && needed == 56
        );
        check!(
            "stats.read",
            GetTokenInformation(token, 10, out, 56, &mut needed) != 0
                && needed == 56
                && stats[0] != 0
                && stats[1] != 0
                && stats[3] as u32 == 1
                && stats[4] as u32 >= (stats[4] >> 32) as u32
                && stats[6] != 0
        );
        check!(
            "stats.stable",
            GetTokenInformation(token, 10, other, 56, &mut needed) != 0 && again == stats
        );
        let mut privs = [0u32; 193];
        check!(
            "token.privilege-size",
            GetTokenInformation(token, 3, 0, 0, &mut needed) == 0
                && GetLastError() == 122
                && needed >= 4
                && needed <= 772
                && (needed - 4) % 12 == 0
        );
        check!(
            "token.privileges",
            GetTokenInformation(token, 3, privs.as_mut_ptr() as H, 772, &mut needed) != 0
                && needed == 4 + 12 * privs[0]
        );
        n = 0;
        check!("stats.privileges", stats[5] >> 32 == u64::from(privs[0]));
        let mut kind = 0u32;
        check!(
            "token.self-kind",
            GetTokenInformation(token, 8, (&raw mut kind) as H, 4, &mut n) != 0
                && kind == 1
                && n == 4
        );
        let world = [1u8, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        let restriction = [world.as_ptr() as H, 0];
        let mut restricted = 0;
        check!(
            "token.restrict",
            CreateRestrictedToken(
                token,
                1,
                0,
                0,
                0,
                0,
                1,
                restriction.as_ptr() as H,
                &mut restricted
            ) != 0
                && restricted != 0
        );
        let mut logon = [0usize; 16];
        let logon_data = logon.as_mut_ptr() as H;
        check!(
            "token.logon-size",
            GetTokenInformation(token, 28, 0, 0, &mut n) == 0 && GetLastError() == 122
        );
        record("token.logon-needed", n);
        check!(
            "token.logon",
            GetTokenInformation(token, 28, logon_data, 128, &mut n) != 0
                && logon[0] as u32 == 1
                && logon[1] == logon_data + 24
                && logon[3] == 0x0500000000000301
                && logon[4] as u32 == 5
        );
        record("token.logon-flags", logon[2] as u32);
        record("token.logon-written", n);
        let mut inherited = [0usize; 16];
        check!(
            "token.logon-filtered",
            GetTokenInformation(restricted, 28, inherited.as_mut_ptr() as H, 128, &mut n) != 0
                && inherited[0] as u32 == 1
                && inherited[3..5] == logon[3..5]
                && inherited[5] as u32 == logon[5] as u32
        );
        record("token.logon-filtered-flags", inherited[2] as u32);
        let logon_entry = [logon[1], 0];
        let mut denied = 0;
        check!(
            "token.logon-disable",
            CreateRestrictedToken(
                token,
                1,
                1,
                logon_entry.as_ptr() as H,
                0,
                0,
                0,
                0,
                &mut denied
            ) != 0
        );
        inherited.fill(0);
        record(
            "token.logon-denied-query",
            GetTokenInformation(denied, 28, inherited.as_mut_ptr() as H, 128, &mut n) as u32,
        );
        record("token.logon-denied-flags", inherited[2] as u32);
        let mut local = 0;
        check!(
            "thread-token.reduced",
            DuplicateTokenEx(denied, 0, 0, 2, 2, &mut local) != 0
        );
        let mut member = 1;
        let assigned = SetThreadToken(core::ptr::null(), local) != 0;
        let success = CheckTokenMembership(0, logon[1], &mut member);
        let last = GetLastError();
        let reverted = RevertToSelf() != 0;
        check!("thread-token.changed", assigned && reverted);
        record("thread-token.disabled", member as u32);
        record(
            "thread-token.disabled-error",
            if success != 0 { 0 } else { last },
        );
        check!("thread-token.drop", CloseHandle(local) != 0);
        check!("token.logon-close", CloseHandle(denied) != 0);
        let mut label = [0usize; 8];
        let dest = label.as_mut_ptr() as H;
        check!(
            "token.integrity-size",
            GetTokenInformation(token, 25, 0, 0, &mut n) == 0 && GetLastError() == 122
        );
        record("token.integrity-needed", n);
        check!(
            "token.integrity",
            GetTokenInformation(token, 25, dest, 64, &mut n) != 0
                && label[0] == dest + 16
                && label[2] == 0x1000000000000101
        );
        record("token.integrity-attrs", label[1] as u32);
        let source_level = label[3] as u32;
        let low = [0x101u32, 0x10000000, 0x1000];
        let set = [low.as_ptr() as H, 0x20];
        check!(
            "token.label-lower",
            SetTokenInformation(restricted, 25, set.as_ptr() as H, 28) != 0
        );
        check!(
            "token.label-read",
            GetTokenInformation(restricted, 25, dest, 64, &mut n) != 0
                && label[0] == dest + 16
                && label[2] == 0x1000000000000101
                && label[3] as u32 == 0x1000
        );
        record("token.label-attrs", label[1] as u32);
        check!(
            "token.label-source",
            GetTokenInformation(token, 25, dest, 64, &mut n) != 0
                && label[3] as u32 == source_level
        );
        let mut imp = 0;
        check!(
            "token.duplicate",
            DuplicateTokenEx(restricted, 0, 0, 2, 2, &mut imp) != 0 && imp != 0
        );
        check!(
            "stats.impersonation",
            GetTokenInformation(imp, 10, other, 56, &mut n) != 0
                && again[0] != stats[0]
                && again[1] == stats[1]
                && again[3] == (2u64 << 32) | 2
        );
        check!(
            "token.duplicate-kind",
            GetTokenInformation(imp, 8, (&raw mut kind) as H, 4, &mut n) != 0 && kind == 2
        );
        check!(
            "token.duplicate-level",
            GetTokenInformation(imp, 9, (&raw mut kind) as H, 4, &mut n) != 0 && kind == 2
        );
        check!(
            "token.duplicate-label",
            GetTokenInformation(imp, 25, dest, 64, &mut n) != 0 && label[3] as u32 == 0x1000
        );
        let mut original = [0usize; 128];
        let mut current = [0usize; 128];
        let mut old_len = 0;
        check!(
            "token.dacl-size",
            GetTokenInformation(token, 6, 0, 0, &mut old_len) == 0
                && GetLastError() == 122
                && (8..=1024).contains(&old_len)
        );
        check!(
            "token.dacl-read",
            GetTokenInformation(token, 6, original.as_mut_ptr() as H, 1024, &mut old_len) != 0
                && (original[0] == 0 && old_len == 8
                    || original[0] == original.as_ptr() as H + 8 && old_len >= 16)
        );
        let mut empty = [0x00080002u32, 0];
        let mut ptr = empty.as_ptr() as H;
        check!(
            "token.dacl-set",
            SetTokenInformation(restricted, 6, (&raw mut ptr) as H, 8) != 0
        );
        empty.as_mut_ptr().write_volatile(0);
        let output = current.as_mut_ptr() as H;
        check!(
            "token.dacl-copy",
            GetTokenInformation(restricted, 6, output, 1024, &mut n) != 0
                && n == 16
                && current[0] == output + 8
                && current[1] == 0x00080002
        );
        current.fill(0);
        check!(
            "token.dacl-isolation",
            GetTokenInformation(token, 6, output, 1024, &mut n) != 0
                && n == old_len
                && original[1..] == current[1..]
        );
        ptr = 0;
        check!(
            "token.dacl-clear",
            SetTokenInformation(restricted, 6, (&raw mut ptr) as H, 8) != 0
        );
        check!(
            "token.dacl-absent",
            GetTokenInformation(restricted, 6, output, 1024, &mut n) != 0
                && n == 8
                && current[0] == 0
        );
        let mut auth = 0;
        check!(
            "token.identification",
            DuplicateTokenEx(token, 8, 0, 1, 2, &mut auth) != 0
        );
        let mut present = 0;
        check!(
            "token.identification-member",
            CheckTokenMembership(auth, logon[1], &mut present) != 0 && present == 1
        );
        let mut refused = 0;
        check!(
            "token.identification-query-only",
            DuplicateTokenEx(auth, 0, 0, 1, 2, &mut refused) == 0 && GetLastError() == 5
        );
        check!("token.identification-close", CloseHandle(auth) != 0);
        check!("token.self-release", CloseHandle(token) != 0);
        let mut entries = [0usize; 32];
        let data = entries.as_mut_ptr() as H;
        check!(
            "token.restrict-size",
            GetTokenInformation(restricted, 11, 0, 0, &mut n) == 0
                && GetLastError() == 122
                && (36..=256).contains(&n)
        );
        check!(
            "token.restrict-sids",
            GetTokenInformation(restricted, 11, data, 256, &mut n) != 0
                && entries[0] as u32 == 1
                && entries[1] >= data + 24
                && entries[1] + 12 <= data + n as H
                && core::slice::from_raw_parts(entries[1] as *const u8, 12) == world
        );
        record("token.restrict-attrs", entries[2] as u32);
        let mut yes = 0u32;
        check!(
            "token.restrict-flag",
            GetTokenInformation(restricted, 21, (&raw mut yes) as H, 4, &mut n) != 0 && yes != 0
        );
        yes = 0;
        check!(
            "token.restrict-list",
            GetTokenInformation(restricted, 40, (&raw mut yes) as H, 4, &mut n) != 0 && yes != 0
        );
        check!(
            "token.privilege-filter",
            GetTokenInformation(restricted, 3, privs.as_mut_ptr() as H, 772, &mut needed) != 0
                && needed == 4 + 12 * privs[0]
                && (0..privs[0] as usize)
                    .all(|i| privs[1 + i * 3] == 23 || privs[3 + i * 3] & 2 == 0)
        );
        // Change only the disposable, filtered copy and remove its final privilege.
        record("token.filtered-count", privs[0]);
        record("token.filtered-luid", privs[1]);
        record("token.filtered-attrs", privs[3]);
        check!(
            "stats.filtered",
            GetTokenInformation(restricted, 10, out, 56, &mut n) != 0
                && stats[0] != again[0]
                && stats[1] == again[1]
                && stats[5] >> 32 == 1
        );
        let remove = [1u32, 23, 0, 4];
        check!(
            "token.remove",
            AdjustTokenPrivileges(restricted, 0, remove.as_ptr(), 16, 0, 0) != 0
                && GetLastError() == 0
        );
        check!(
            "stats.after",
            GetTokenInformation(restricted, 10, other, 56, &mut n) != 0
        );
        record("stats.same-id", u32::from(stats[0] == again[0]));
        record("stats.modified", u32::from(stats[6] != again[6]));
        record("stats.remaining", (again[5] >> 32) as u32);
        check!(
            "token.remove-again",
            AdjustTokenPrivileges(restricted, 0, remove.as_ptr(), 16, 0, 0) != 0
                && GetLastError() == 1300
        );
        check!(
            "token.empty",
            GetTokenInformation(restricted, 3, privs.as_mut_ptr() as H, 772, &mut needed) != 0
                && privs[0] == 0
        );
        record("token.empty-length", needed);
        check!("token.restrict-close", CloseHandle(restricted) != 0);
        check!(
            "token.duplicate-isolated",
            GetTokenInformation(imp, 3, privs.as_mut_ptr() as H, 772, &mut needed) != 0
                && privs[0] == 1
                && privs[1] == 23
        );
        let mut found = 0;
        check!(
            "token.duplicate-restricted-member",
            CheckTokenMembership(imp, logon[1], &mut found) != 0
        );
        record("token.duplicate-restricted-found", found as u32);
        let mut opened = 0;
        let thread = H::MAX - 1;
        let none = core::ptr::null();
        check!(
            "thread-token.initial",
            OpenThreadToken(thread, 8, 1, &mut opened) == 0 && GetLastError() == 1008
        );
        // Only impersonate the reduced local copy in this test thread.
        let assigned = SetThreadToken(none, imp) != 0;
        check!("token.duplicate-close", CloseHandle(imp) != 0);
        let queried = assigned && OpenThreadToken(thread, 8, 1, &mut opened) != 0;
        let mut direct = 0;
        let direct_open = OpenThreadToken(thread, 8, 0, &mut direct);
        let direct_error = GetLastError();
        let mut active = 1;
        let membership = assigned && CheckTokenMembership(0, logon[1], &mut active) != 0;
        let last = GetLastError();
        let reverted = RevertToSelf() != 0;
        record("thread-token.direct", direct_open as u32);
        if direct_open != 0 {
            CloseHandle(direct);
        }
        record(
            "thread-token.direct-error",
            if direct_open == 0 { direct_error } else { 0 },
        );
        check!("thread-token.assign", assigned);
        check!("thread-token.open", queried);
        record("thread-token.success", membership as u32);
        record("thread-token.member", active as u32);
        record("thread-token.error", if membership { 0 } else { last });
        check!(
            "thread-token.revert",
            reverted && CheckTokenMembership(0, logon[1], &mut active) != 0 && active == 1
        );
        check!(
            "thread-token.retained",
            queried
                && GetTokenInformation(opened, 8, (&raw mut kind) as H, 4, &mut n) != 0
                && kind == 2
                && CloseHandle(opened) != 0
        );
        check!(
            "thread-token.none",
            OpenThreadToken(thread, 8, 0, &mut opened) == 0 && GetLastError() == 1008
        );
        check!("thread-token.clear", SetThreadToken(&thread, 0) != 0);
        check!(
            "token.restrict-stale",
            GetTokenInformation(restricted, 11, 0, 0, &mut n) == 0 && GetLastError() == 6
        );
        token = 0;
        check!(
            "token.source",
            OpenProcessToken(H::MAX, 0x10, &mut token) != 0 && token != 0
        );
        check!(
            "token.source-denied",
            GetTokenInformation(token, 8, (&raw mut kind) as H, 4, &mut n) == 0
                && GetLastError() == 5
        );
        restricted = 0;
        check!(
            "token.restrict-denied",
            CreateRestrictedToken(token, 1, 0, 0, 0, 0, 0, 0, &mut restricted) == 0
                && GetLastError() == 5
        );
        check!(
            "token.duplicate-denied",
            DuplicateTokenEx(token, 0, 0, 2, 2, &mut imp) == 0 && GetLastError() == 5
        );
        check!("token.source-release", CloseHandle(token) != 0);
        token = 0;
        n = 77;
        check!(
            "token.read-control",
            OpenProcessToken(H::MAX, 0x20000, &mut token) != 0 && token != 0
        );
        check!(
            "token.denied",
            GetTokenInformation(token, 1, 0, 0, &mut n) == 0 && GetLastError() == 5 && n == 77
        );
        if token != 0 {
            CloseHandle(token);
        }
        token = 0;
        check!(
            "token.open",
            OpenProcessToken(H::MAX, 8, &mut token) != 0 && token != 0
        );
        if token == 0 {
            return failures;
        }
        let mut copy = 0;
        check!(
            "token.copy",
            DuplicateHandle(H::MAX, token, H::MAX, &mut copy, 0, 0, 2) != 0 && copy != 0
        );
        check!("token.close", CloseHandle(token) != 0);
        check!(
            "token.closed",
            GetTokenInformation(token, 1, 0, 0, &mut n) == 0 && GetLastError() == 6
        );
        check!(
            "token.size",
            GetTokenInformation(copy, 1, 0, 0, &mut n) == 0
                && GetLastError() == 122
                && (24..=84).contains(&n)
        );
        let mut data = [0usize; 12];
        let dest = data.as_mut_ptr() as H;
        check!(
            "token.user",
            GetTokenInformation(copy, 1, dest, 96, &mut n) != 0
                && data[0] == dest + 16
                && data[1] as u32 == 0
                && data[2] & 255 == 1
                && n == 24 + 4 * ((data[2] >> 8) & 255) as u32
        );
        let mut member = 0;
        check!(
            "member.self",
            CheckTokenMembership(0, data[0], &mut member) != 0 && member == 1
        );
        member = 0;
        check!(
            "member.primary",
            CheckTokenMembership(copy, data[0], &mut member) == 0
                && GetLastError() == 1309
                && member == 0
        );
        check!(
            "member.closed",
            CheckTokenMembership(token, data[0], &mut member) == 0
                && GetLastError() == 6
                && member == 0
        );
        member = 1;
        check!(
            "member.invalid",
            CheckTokenMembership(0, [0u32; 3].as_ptr() as H, &mut member) == 0
                && GetLastError() == 1337
                && member == 0
        );
        let nobody = [0x101u32, 0, 0];
        member = 1;
        check!(
            "member.absent",
            CheckTokenMembership(0, nobody.as_ptr() as H, &mut member) != 0 && member == 0
        );
        for (class, value, label) in [
            (8, 1, "token.primary"),
            (26, 0, "token.ui"),
            (29, 0, "token.container"),
        ] {
            data[0] = 0;
            check!(
                label,
                GetTokenInformation(copy, class, dest, 4, &mut n) != 0
                    && n == 4
                    && data[0] == value
            );
        }
        check!(
            "token.elevation-size",
            GetTokenInformation(copy, 20, 0, 0, &mut n) == 0 && n == 4 && GetLastError() == 24
        );
        check!(
            "token.elevation",
            GetTokenInformation(copy, 20, dest, 4, &mut n) != 0 && n == 4 && data[0] <= 1
        );
        check!("token.release", CloseHandle(copy) != 0);
    }
    failures
}
