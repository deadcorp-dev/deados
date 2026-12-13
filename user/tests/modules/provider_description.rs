//! Window station security and thread description output ownership.
use super::{CloseHandle, H, record};
use core::ptr::null_mut;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetProcessWindowStation() -> H;
}
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ConvertStringSidToSidW(s: *const u16, out: *mut H) -> i32;
    fn ConvertSidToStringSidW(sid: H, out: *mut *mut u16) -> i32;
    fn ConvertSidToStringSidA(sid: H, out: *mut *mut u8) -> i32;
    fn SetEntriesInAclW(n: u32, entry: *const u64, old: H, new: *mut H) -> u32;
    fn MapGenericMask(mask: *mut u32, rights: *const u32);
    fn IsValidSecurityDescriptor(sd: H) -> i32;
    fn GetSecurityDescriptorControl(sd: H, c: *mut u16, r: *mut u32) -> i32;
    fn GetSecurityDescriptorGroup(sd: H, sid: *mut H, d: *mut i32) -> i32;
    fn GetSecurityDescriptorOwner(sd: H, sid: *mut H, d: *mut i32) -> i32;
    fn GetSecurityDescriptorSacl(sd: H, p: *mut i32, acl: *mut H, d: *mut i32) -> i32;
    fn IsValidSid(sid: H) -> i32;
    fn EqualSid(a: H, b: H) -> i32;
    fn GetLengthSid(sid: H) -> u32;
    fn GetSidSubAuthorityCount(sid: H) -> *mut u8;
    fn GetSidSubAuthority(sid: H, i: u32) -> *mut u32;
    fn IsValidAcl(acl: H) -> i32;
    fn GetAce(acl: H, i: u32, entry: *mut H) -> i32;
    fn GetNamedSecurityInfoW(
        name: *const u16,
        kind: u32,
        flags: u32,
        owner: *mut H,
        group: *mut H,
        acl: *mut H,
        sacl: *mut H,
        sd: *mut H,
    ) -> u32;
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
    fn GetSecurityDescriptorDacl(
        sd: *const u64,
        present: *mut i32,
        acl: *mut H,
        defaulted: *mut i32,
    ) -> i32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn OpenThread(rights: u32, inherit: i32, id: u32) -> H;
    fn LocalFree(h: H) -> H;
    fn SetThreadDescription(h: H, s: *const u16) -> i32;
    fn GetThreadDescription(h: H, s: *mut *mut u16) -> i32;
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
        let mut path = [0u16; 520];
        let length = super::GetModuleFileNameW(0, path.as_mut_ptr(), 519) as usize;
        let (mut file, mut sid, mut acl) = (0, 0, H::MAX);
        let result = GetNamedSecurityInfoW(
            path.as_ptr(),
            1,
            5,
            &mut sid,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut file,
        );
        check!(
            "file.sd",
            result == 0 && file != 0 && IsValidSecurityDescriptor(file) != 0
        );
        let (mut p, mut d, mut entry) = (0, 0, 0);
        check!(
            "file.owner",
            result == 0
                && sid != 0
                && IsValidSid(sid) != 0
                && GetSecurityDescriptorOwner(file, &mut entry, &mut d) != 0
                && entry == sid
        );
        check!(
            "file.acl",
            result == 0
                && GetSecurityDescriptorDacl(file as *const u64, &mut p, &mut entry, &mut d) != 0
                && p != 0
                && entry == acl
        );
        check!("file.sd.free", file != 0 && LocalFree(file) == 0);
        path[length] = b'~' as u16;
        file = 0;
        check!(
            "file.sd.missing",
            GetNamedSecurityInfoW(
                path.as_ptr(),
                1,
                5,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut file,
            ) == 2
        );
        let station = GetProcessWindowStation();
        let (mut sd, mut owner, mut group, mut dacl) = (0, 0, 0, 0);
        check!(
            "station.bad",
            GetSecurityInfo(
                0,
                7,
                4,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut sd
            ) == 6
        );
        check!(
            "station.query",
            GetSecurityInfo(
                station,
                7,
                7,
                &mut owner,
                &mut group,
                &mut dacl,
                null_mut(),
                &mut sd
            ) == 0
                && sd != 0
        );
        if sd != 0 {
            let at = |i: usize| sd + (sd as *const u32).add(i).read_unaligned() as usize;
            check!(
                "station.relative",
                (sd as *const u16).add(1).read() & 0x8004 == 0x8004
                    && owner == at(1)
                    && owner > sd
                    && group == at(2)
                    && group > sd
                    && dacl == at(4)
                    && dacl > sd
            );
            let (mut present, mut acl, mut defaulted) = (0, 0, 0);
            check!(
                "station.acl",
                GetSecurityDescriptorDacl(sd as *const u64, &mut present, &mut acl, &mut defaulted)
                    != 0
                    && present != 0
                    && acl == dacl
            );
            let (mut control, mut revision, mut part) = (0, 0, 0);
            check!(
                "station.valid",
                IsValidSecurityDescriptor(sd) != 0 && IsValidAcl(acl) != 0
            );
            check!(
                "station.control",
                GetSecurityDescriptorControl(sd, &mut control, &mut revision) != 0
                    && control & 0x8004 == 0x8004
                    && revision == 1
            );
            check!(
                "station.owner",
                GetSecurityDescriptorOwner(sd, &mut part, &mut defaulted) != 0
                    && part == owner
                    && IsValidSid(owner) != 0
            );
            check!(
                "station.group",
                GetSecurityDescriptorGroup(sd, &mut part, &mut defaulted) != 0
                    && part == group
                    && IsValidSid(group) != 0
            );
            part = 123;
            check!(
                "station.sacl",
                GetSecurityDescriptorSacl(sd, &mut present, &mut part, &mut defaulted) != 0
                    && present == 0
                    && part == 123
                    && defaulted == 0
            );
            check!(
                "station.ace",
                GetAce(acl, 0, &mut part) != 0 && part == acl + 8
            );
            check!(
                "station.ace.range",
                GetAce(acl, 65536, &mut part) == 0
                    && super::GetLastError() == 87
                    && part == acl + 8
            );
            check!("station.free", LocalFree(sd) == 0);
        }
        let sid = [0x101u32, 0x5000000, 18];
        let copied = sid;
        let p = sid.as_ptr() as H;
        let mut bad_sid = sid;
        bad_sid[0] = 0x1001;
        check!("sid.bad", IsValidSid(bad_sid.as_ptr() as H) == 0);
        check!(
            "sid.valid",
            IsValidSid(p) != 0 && GetLengthSid(p) == 12 && EqualSid(p, copied.as_ptr() as H) != 0
        );
        check!(
            "sid.count",
            GetSidSubAuthorityCount(p) as H == p + 1 && *GetSidSubAuthorityCount(p) == 1
        );
        check!(
            "sid.part",
            GetSidSubAuthority(p, 0) as H == p + 8 && *GetSidSubAuthority(p, 0) == 18
        );
        let short_ace = [0x000c0002u32, 1, 0x00040000];
        check!("acl.bad", IsValidAcl(short_ace.as_ptr() as H) == 0);
        let mut wrong = [0u64; 5];
        wrong[0] = 2;
        let (mut control, mut revision) = (11, 33);
        check!(
            "sd.bad",
            IsValidSecurityDescriptor(wrong.as_ptr() as H) == 0
                && GetSecurityDescriptorControl(wrong.as_ptr() as H, &mut control, &mut revision)
                    == 0
                && super::GetLastError() == 1305
                && control == 11
                && revision == 2
        );
        let mut converted = 24;
        check!(
            "sid.malformed",
            ConvertStringSidToSidW(super::w(b"S-1-5-\0").as_ptr(), &mut converted) == 0
                && converted == 24
                && super::GetLastError() == 1337
        );
        let mut mask = 0xb0000100;
        MapGenericMask(&mut mask, [1, 2, 4, 8].as_ptr());
        check!("acl.mask", mask == 0x10d);
        let mut new = 123;
        check!(
            "acl.empty",
            SetEntriesInAclW(0, core::ptr::null(), 0, &mut new) == 0 && new == 0
        );
        let entry = [4u64 | (1 << 32), 0, 0, 0, 0, p as u64];
        check!(
            "acl.make",
            SetEntriesInAclW(1, entry.as_ptr(), 0, &mut new) == 0 && new != 0
        );
        if new != 0 {
            let mut first = 0;
            check!(
                "acl.entry",
                IsValidAcl(new) != 0
                    && GetAce(new, 0, &mut first) != 0
                    && first == new + 8
                    && *((first + 4) as *const u32) == 4
                    && EqualSid(first + 8, p) != 0
            );
            let world=[1u8,1,0,0,0,0,0,1,0,0,0,0];
            let grant=[2u64|(1<<32),0,0,0,0,world.as_ptr() as u64];
            let revoke=[4u64<<32,0,0,0,0,p as u64];
            let mut merged=0;
            check!("acl.batch",SetEntriesInAclW(2,[entry,grant].as_ptr().cast(),0,&mut merged)==0 && merged!=0);
            if merged!=0 {
                let mut second=0;
                check!("acl.batch-valid",IsValidAcl(merged)!=0 &&
                    GetAce(merged,0,&mut first)!=0 && GetAce(merged,1,&mut second)!=0);
                if first!=0 && second!=0 {
                    record("acl.batch-first",*((first+4) as *const u32));
                    record("acl.batch-second",*((second+4) as *const u32));
                }
                LocalFree(merged);
            }
            merged=0;
            check!("acl.replace",SetEntriesInAclW(2,[revoke,grant].as_ptr().cast(),new,&mut merged)==0 && merged!=0);
            if merged!=0 {
                check!("acl.replace-valid",IsValidAcl(merged)!=0 && *((merged+4) as *const u16)==1 &&
                    GetAce(merged,0,&mut first)!=0 && EqualSid(first+8,world.as_ptr() as H)!=0);
                record("acl.replace-length",*((merged+2) as *const u16) as u32);
                LocalFree(merged);
            }
            merged=0;
            check!("acl.revoke-new",SetEntriesInAclW(2,[revoke,grant].as_ptr().cast(),0,&mut merged)==0 && merged!=0);
            if merged!=0 {
                check!("acl.revoke-one",IsValidAcl(merged)!=0 && *((merged+4) as *const u16)==1 &&
                    GetAce(merged,0,&mut first)!=0 && EqualSid(first+8,world.as_ptr() as H)!=0);
                LocalFree(merged);
            }
            check!("acl.immutable",GetAce(new,0,&mut first)!=0 && EqualSid(first+8,p)!=0);
            check!("acl.release", LocalFree(new) == 0);
        }
        converted = 0;
        check!(
            "sid.parse",
            ConvertStringSidToSidW(
                super::w(b"S-1-0x123456789abc-0x20\0").as_ptr(),
                &mut converted
            ) != 0
                && converted != 0
        );
        if converted != 0 {
            let expected = b"S-1-0x123456789ABC-32\0";
            let mut wide = null_mut();
            let mut ansi = null_mut();
            check!(
                "sid.wide",
                ConvertSidToStringSidW(converted, &mut wide) != 0 && !wide.is_null()
            );
            check!(
                "sid.ansi",
                ConvertSidToStringSidA(converted, &mut ansi) != 0 && !ansi.is_null()
            );
            check!("sid.release", LocalFree(converted) == 0);
            if !wide.is_null() {
                check!(
                    "sid.wide.copy",
                    core::slice::from_raw_parts(wide, expected.len()) == super::w(expected)
                );
                check!("sid.wide.free", LocalFree(wide as H) == 0);
            }
            if !ansi.is_null() {
                check!(
                    "sid.ansi.copy",
                    core::slice::from_raw_parts(ansi, expected.len()) == expected
                );
                check!("sid.ansi.free", LocalFree(ansi as H) == 0);
            }
        }
        let current = H::MAX - 1;
        let mut old = null_mut();
        let mut copy = null_mut();
        let name = [0x41u16, 0x3b1, 0x42, 0];
        let ok = 0x10000000;
        check!(
            "description.original",
            GetThreadDescription(current, &mut old) == ok && !old.is_null()
        );
        check!(
            "description.set",
            SetThreadDescription(current, name.as_ptr()) == ok
        );
        let query = OpenThread(0x800, 0, GetCurrentThreadId());
        check!(
            "description.right",
            query != 0 && SetThreadDescription(query, [0].as_ptr()) as u32 == 0xd0000022
        );
        check!(
            "description.copy",
            GetThreadDescription(query, &mut copy) == ok && !copy.is_null()
        );
        check!(
            "description.clear",
            SetThreadDescription(current, [0].as_ptr()) == ok
        );
        if !copy.is_null() {
            check!(
                "description.retained",
                core::slice::from_raw_parts(copy, name.len()) == name
            );
            check!("description.free", LocalFree(copy as H) == 0);
        }
        check!("description.close", CloseHandle(query) != 0);
        if !old.is_null() {
            check!(
                "description.restore",
                SetThreadDescription(current, old) == ok && LocalFree(old as H) == 0
            );
        }
        let mut bad = 1 as *mut u16;
        check!(
            "description.bad",
            GetThreadDescription(0, &mut bad) as u32 == 0xd0000008 && bad.is_null()
        );
    }
    failures
}
