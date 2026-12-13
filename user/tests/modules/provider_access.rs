//! AMD64 caller-owned ACL, descriptor and trustee layouts.
use super::{GetLastError, H, record, w};
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        out: *mut H,
        size: *mut u32,
    ) -> i32;
    fn AddMandatoryAce(acl:*mut u64,revision:u32,flags:u32,policy:u32,sid:*const u32)->i32;
    fn InitializeAcl(a: *mut u64, n: u32, r: u32) -> i32;
    fn InitializeSecurityDescriptor(sd: *mut u64, r: u32) -> i32;
    fn SetSecurityDescriptorDacl(sd: *mut u64, p: i32, acl: H, d: i32) -> i32;
    fn GetSecurityDescriptorDacl(sd: *const u64, p: *mut i32, acl: *mut H, d: *mut i32) -> i32;
    fn BuildSecurityDescriptorW(
        owner: H,
        group: H,
        count: u32,
        entry: *const u64,
        audits: u32,
        audit: H,
        old: H,
        size: *mut u32,
        out: *mut H,
    ) -> u32;
    fn BuildExplicitAccessWithNameW(
        out: *mut u64,
        name: *const u16,
        mask: u32,
        mode: u32,
        inherit: u32,
    );
    fn BuildTrusteeWithSidW(out: *mut u64, sid: H);
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        flags: u32,
        mode: u32,
        max: u32,
        out: u32,
        input: u32,
        timeout: u32,
        security: H,
    ) -> H;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: H,
        creation: u32,
        flags: u32,
        template: H,
    ) -> H;
    fn LocalFree(h: H) -> H;
    fn CreateFileMappingW(
        file: H,
        attributes: *const H,
        protect: u32,
        hi: u32,
        lo: u32,
        name: *const u16,
    ) -> H;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> H;
    fn MapViewOfFile(mapping: H, access: u32, hi: u32, lo: u32, bytes: H) -> *mut u8;
    fn UnmapViewOfFile(address: *mut u8) -> i32;
    fn IsWow64Process2(h: H, p: *mut u16, n: *mut u16) -> i32;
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
        let mut labels=[u64::MAX;4];
        let label=labels.as_mut_ptr();
        let low=[0x101u32,0x10000000,0x1000];
        check!("mandatory.add",InitializeAcl(label,28,2)!=0 && AddMandatoryAce(label,2,3,1,low.as_ptr())!=0);
        check!("mandatory.bytes",labels[0]==0x00000001001c0002 && labels[1]==0x0000000100140311 &&
            labels[2]==0x1000000000000101 && labels[3]==0xffffffff00001000);
        let before=labels;
        check!("mandatory.short",AddMandatoryAce(label,2,0,1,low.as_ptr())==0 && labels==before);
        record("mandatory.short-error",GetLastError());
        check!("mandatory.init",InitializeAcl(label,28,2)!=0);
        record("mandatory.invalid",AddMandatoryAce(label,2,0,8,low.as_ptr()) as u32);
        record("mandatory.invalid-error",GetLastError());
        let mut path = [0u16; 520];
        let n = super::GetModuleFileNameW(0, path.as_mut_ptr(), path.len() as u32) as usize;
        let leaf = w(b"section.bin\0");
        let at = path[..n]
            .iter()
            .rposition(|&c| c == 92)
            .map_or(0, |i| i + 1);
        if at == 0 || at + leaf.len() > path.len() {
            record("large.path", 0);
            return 1;
        }
        path[at..at + leaf.len()].copy_from_slice(&leaf);
        let file = CreateFileW(path.as_ptr(), 0x80000000, 1, 0, 3, 128, 0);
        check!("large.open", file != H::MAX);
        if file != H::MAX {
            let section = CreateFileMappingW(file, core::ptr::null(), 2, 0, 0, core::ptr::null());
            check!("large.section", section != 0);
            check!("large.close.file", super::CloseHandle(file) != 0);
            if section != 0 {
                let view = MapViewOfFile(section, 4, 0, 0, 0);
                check!("large.view", !view.is_null());
                check!("large.close.mapping", super::CloseHandle(section) != 0);
                if !view.is_null() {
                    let boundary = 8 * 1024 * 1024;
                    check!(
                        "large.before",
                        view.add(boundary - 1).read_volatile() == b'A'
                    );
                    check!("large.after", view.add(boundary).read_volatile() == b'B');
                    check!(
                        "large.last",
                        view.add(9 * 1024 * 1024 + 16).read_volatile() == b'C'
                    );
                    check!("large.unmap", UnmapViewOfFile(view) != 0);
                }
            }
        }
        // A private, new sibling of this probe. Never truncate an existing path.
        let temp = w(b"cleanup.tmp\0");
        path[at..at + temp.len()].copy_from_slice(&temp);
        let file = CreateFileW(path.as_ptr(), 0x40000000, 1, 0, 1, 0x04000080, 0);
        check!("cleanup.create", file != H::MAX);
        if file != H::MAX {
            let reader = |share| CreateFileW(path.as_ptr(), 0x80000000, share, 0, 3, 128, 0);
            let mut copy = 0;
            check!(
                "cleanup.copy",
                super::DuplicateHandle(H::MAX, file, H::MAX, &mut copy, 0, 0, 2) != 0
            );
            check!("cleanup.first", super::CloseHandle(file) != 0);
            check!("cleanup.share", reader(3) == H::MAX && GetLastError() == 32);
            let second = reader(7);
            check!("cleanup.open", second != H::MAX);
            check!("cleanup.final", super::CloseHandle(copy) != 0);
            check!(
                "cleanup.pending",
                reader(7) == H::MAX && GetLastError() == 5
            );
            check!("cleanup.release", super::CloseHandle(second) != 0);
            check!("cleanup.absent", reader(7) == H::MAX && GetLastError() == 2);
        }
        let mut address = 66;
        let mut n = 77;
        let convert = ConvertStringSecurityDescriptorToSecurityDescriptorW;
        check!(
            "sddl.revision",
            convert(w(b"D:\0").as_ptr(), 2, &mut address, &mut n) == 0
                && GetLastError() == 1305
                && n == 77
                && address == 66
        );
        check!(
            "sddl.syntax",
            convert(w(b"D:(A;;oops;;;WD)\0").as_ptr(), 1, &mut address, &mut n) == 0
                && GetLastError() == 1336
                && n == 0
                && address == 66
        );
        check!(
            "sddl.sid",
            convert(w(b"D:(A;;GA;;;XXX)\0").as_ptr(), 1, &mut address, &mut n) == 0
                && GetLastError() == 1337
                && n == 0
                && address == 66
        );
        address = 0;
        let text = w(b"O:SYG:BAD:(A;;FA;;;AU)S:(ML;;NW;;;LW)\0");
        check!(
            "sddl.convert",
            convert(text.as_ptr(), 1, &mut address, &mut n) != 0
                && address != 0
                && n == 104
                && GetLastError() == 0
        );
        if address != 0 {
            let expected: [u32; 26] = [
                0x80140001, 76, 88, 20, 48, 0x1c0002, 1, 0x140011, 1, 0x101, 0x10000000, 4096,
                0x1c0002, 1, 0x140000, 0x1f01ff, 0x101, 0x05000000, 11, 0x101, 0x05000000, 18,
                0x201, 0x05000000, 32, 544,
            ];
            check!(
                "sddl.bytes",
                n == 104 && core::slice::from_raw_parts(address as *const u32, 26) == expected
            );
            let (mut p, mut acl, mut d) = (0, 0, 42);
            check!(
                "sddl.relative",
                GetSecurityDescriptorDacl(address as *const u64, &mut p, &mut acl, &mut d) != 0
                    && (p, acl, d) == (1, address + 48, 0)
            );
            check!("sddl.free", LocalFree(address) == 0);
        }
        let (mut arch, mut native) = (42, 42);
        check!(
            "machine.current",
            IsWow64Process2(H::MAX, &mut arch, &mut native) != 0 && arch == 0 && native == 0x8664
        );
        let mut acl = [u64::MAX; 2];
        let a = acl.as_mut_ptr();
        check!(
            "acl.short",
            InitializeAcl(a, 7, 2) == 0 && GetLastError() == 122 && acl[0] == u64::MAX
        );
        check!(
            "acl.revision",
            InitializeAcl(a, 8, 1) == 0 && GetLastError() == 87 && acl[0] == u64::MAX
        );
        check!(
            "acl.init",
            InitializeAcl(a, 15, 2) != 0 && acl == [0xc0002, u64::MAX]
        );
        let mut descriptor = [u64::MAX; 6];
        let sd = descriptor.as_mut_ptr();
        check!(
            "sd.revision",
            InitializeSecurityDescriptor(sd, 2) == 0 && GetLastError() == 1305
        );
        check!(
            "sd.init",
            InitializeSecurityDescriptor(sd, 1) != 0 && descriptor == [1, 0, 0, 0, 0, u64::MAX]
        );
        let (mut present, mut actual, mut defaulted) = (66, 66, 66);
        check!(
            "sd.dacl",
            SetSecurityDescriptorDacl(sd, 1, a as H, 1) != 0
                && descriptor[0] == 0xc0001
                && GetSecurityDescriptorDacl(sd, &mut present, &mut actual, &mut defaulted) != 0
                && (present, actual, defaulted) == (1, a as H, 1)
        );
        // An explicitly supplied DACL has SE_DACL_DEFAULTED clear.
        check!(
            "section.explicit",
            SetSecurityDescriptorDacl(sd, 1, a as H, 0) != 0
        );
        let mut name = w(b"Local\\DeadOSSectionProbe00000000\0");
        let pid = super::GetCurrentProcessId();
        for i in 0..8 {
            let at = name.len() - 2 - i;
            name[at] = b"0123456789abcdef"[((pid >> (4 * i)) & 15) as usize] as u16;
        }
        let attrs = [24, sd as H, 0];
        let h = CreateFileMappingW(H::MAX, attrs.as_ptr(), 4, 0, 4096, name.as_ptr());
        check!("section.create", h != 0 && GetLastError() == 0);
        let view = MapViewOfFile(h, 2, 0, 0, 4096);
        check!("section.creator", !view.is_null());
        if !view.is_null() {
            view.write_volatile(19);
            check!(
                "section.view",
                view.read_volatile() == 19 && UnmapViewOfFile(view) != 0
            );
        }
        actual = 42;
        check!(
            "sd.absent",
            SetSecurityDescriptorDacl(sd, 0, 0, 0) != 0
                && GetSecurityDescriptorDacl(sd, &mut present, &mut actual, &mut defaulted) != 0
                && (present, actual, defaulted) == (0, 42, 0)
        );
        // Removing the caller's DACL must not change the stored descriptor.
        acl[0] = 0;
        core::hint::black_box(&acl);
        let reopened = OpenFileMappingW(4, 0, name.as_ptr());
        check!("section.deny", reopened == 0 && GetLastError() == 5);
        if reopened != 0 {
            super::CloseHandle(reopened);
        }
        let duplicate = CreateFileMappingW(H::MAX, core::ptr::null(), 4, 0, 4096, name.as_ptr());
        check!("section.duplicate", duplicate == 0 && GetLastError() == 5);
        if duplicate != 0 {
            super::CloseHandle(duplicate);
        }
        let mut copy = 0;
        check!(
            "section.copy",
            super::DuplicateHandle(H::MAX, h, H::MAX, &mut copy, 0, 0, 2) != 0
                && copy != 0
                && copy != h
        );
        check!("section.close", super::CloseHandle(h) != 0);
        let mut replacement = 0;
        check!(
            "section.replace",
            super::DuplicateHandle(H::MAX, copy, H::MAX, &mut replacement, 0, 0, 3) != 0
                && replacement != 0
        );
        let alive = OpenFileMappingW(4, 0, name.as_ptr());
        check!("section.alive", alive == 0 && GetLastError() == 5);
        if alive != 0 {
            super::CloseHandle(alive);
        }
        check!("section.final", super::CloseHandle(replacement) != 0);
        let gone = OpenFileMappingW(4, 0, name.as_ptr());
        check!("section.retired", gone == 0 && GetLastError() == 2);
        if gone != 0 {
            super::CloseHandle(gone);
        }
        let mut access = [0u64; 6];
        let name = w(b"test\0");
        BuildExplicitAccessWithNameW(access.as_mut_ptr(), name.as_ptr(), 123, 5, 7);
        check!(
            "trustee.name",
            access == [123 | (5 << 32), 7, 0, 1 << 32, 0, name.as_ptr() as u64]
        );
        let mut old = 0;
        check!(
            "builder.source",
            convert(w(b"S:(ML;;NW;;;LW)\0").as_ptr(), 1, &mut old, &mut n) != 0 && n == 48
        );
        let everyone = w(b"Everyone\0");
        BuildExplicitAccessWithNameW(access.as_mut_ptr(), everyone.as_ptr(), 0x10000000, 1, 0);
        let mut built = 0;
        let build = BuildSecurityDescriptorW;
        check!(
            "builder.combine",
            build(0, 0, 1, access.as_ptr(), 0, 0, old, &mut n, &mut built) == 0
                && n == 76
                && built != 0
        );
        if old != 0 {
            check!("builder.free-source", LocalFree(old) == 0);
        }
        if built != 0 {
            let expected: [u32; 19] = [
                0x80140001, 0, 0, 20, 48, 0x1c0002, 1, 0x140011, 1, 0x101, 0x10000000, 4096,
                0x1c0002, 1, 0x140000, 0x10000000, 0x101, 0x01000000, 0,
            ];
            check!(
                "builder.combined-bytes",
                n == 76 && core::slice::from_raw_parts(built as *const u32, 19) == expected
            );
            check!("builder.free", LocalFree(built) == 0);
        }
        let current = w(b"CURRENT_USER\0");
        BuildExplicitAccessWithNameW(access.as_mut_ptr(), current.as_ptr(), 4, 2, 0);
        built = 0;
        check!(
            "builder.current",
            build(0, 0, 1, access.as_ptr(), 0, 0, 0, &mut n, &mut built) == 0
                && n >= 48
                && built != 0
        );
        if built != 0 {
            let data = core::slice::from_raw_parts(built as *const u8, n as usize);
            check!(
                "builder.current-shape",
                n >= 48
                    && data[16] == 20
                    && data[24] == 1
                    && data[32] == 4
                    && data[36] == 1
                    && n == 44 + 4 * u32::from(data[37])
            );
            check!("builder.current-free", LocalFree(built) == 0);
        }
        let mut pipe = w(b"\\\\.\\pipe\\DeadOS.acl.00000000\0");
        for i in 0..8 {
            let at = pipe.len() - 2 - i;
            pipe[at] = b"0123456789abcdef"[((pid >> (4 * i)) & 15) as usize] as u16;
        }
        let mut base = 0;
        let source = w(b"D:(A;;GR;;;SY)(A;;GR;;;AC)S:(ML;;;;;S-1-16-0)\0");
        check!(
            "pipeacl.source",
            convert(source.as_ptr(), 1, &mut base, &mut n) != 0 && n == 100
        );
        BuildExplicitAccessWithNameW(access.as_mut_ptr(), current.as_ptr(), 0x10000000, 1, 0);
        let mut merged = 0;
        check!(
            "pipeacl.merge",
            build(0, 0, 1, access.as_ptr(), 0, 0, base, &mut n, &mut merged) == 0
                && n >= 100
                && merged != 0
        );
        if base != 0 {
            LocalFree(base);
        }
        let mut empty = 0;
        check!(
            "pipeacl.empty",
            convert(w(b"D:\0").as_ptr(), 1, &mut empty, &mut n) != 0 && n == 28
        );
        for (sd, allow) in [(empty, false), (merged, true)] {
            if sd == 0 {
                continue;
            }
            let attributes = [24, sd, 0];
            let h = CreateNamedPipeW(
                pipe.as_ptr(),
                0x80003,
                6,
                2,
                512,
                512,
                0,
                attributes.as_ptr() as H,
            );
            check!(
                if allow {
                    "pipeacl.server-grant"
                } else {
                    "pipeacl.server-deny"
                },
                h != H::MAX
            );
            LocalFree(sd);
            if h != H::MAX {
                let client = CreateFileW(pipe.as_ptr(), 0xc0000000, 0, 0, 3, 0, 0);
                if allow {
                    check!("pipeacl.grant", client != H::MAX);
                } else {
                    check!("pipeacl.deny", client == H::MAX && GetLastError() == 5);
                }
                if client != H::MAX {
                    super::CloseHandle(client);
                }
                super::CloseHandle(h);
            }
        }
        // Reservations consume address ranges without committing their pages.
        let mut bases = [0usize; 300];
        let mut distinct = true;
        for i in 0..bases.len() {
            let base = super::VirtualAllocEx(H::MAX, 0, 4096, 0x2000, 4);
            distinct &= base != 0 && base & 65535 == 0 && !bases[..i].contains(&base);
            bases[i] = base;
        }
        check!("reserve.distinct", distinct);
        let mut released = 0;
        for base in bases {
            if base != 0 {
                released += u32::from(super::VirtualFreeEx(H::MAX, base, 0, 0x8000) != 0);
            }
        }
        check!("reserve.release", released == bases.len() as u32);
        // Each live view owns its backing after the last handle closes.
        const COUNT: usize = 64;
        let mut views = [core::ptr::null_mut::<u8>(); COUNT];
        let mut closed = 0;
        for (i, view) in views.iter_mut().enumerate() {
            let h = CreateFileMappingW(H::MAX, core::ptr::null(), 4, 0, 65536, core::ptr::null());
            if h != 0 {
                *view = MapViewOfFile(h, 2, 0, 0, 65536);
                closed += u32::from(super::CloseHandle(h) != 0);
                if !view.is_null() {
                    view.write_volatile(i as u8 + 1);
                }
            }
        }
        check!("section.batch", closed == COUNT as u32);
        let mut retired = 0;
        for (i, view) in views.into_iter().enumerate() {
            if !view.is_null() {
                let value = view.read_volatile();
                retired += u32::from(UnmapViewOfFile(view) != 0 && value == i as u8 + 1);
            }
        }
        check!("section.views", retired == COUNT as u32);
        // Independent views of the same range consume a single backing.
        let mut aliases = [core::ptr::null_mut::<u8>(); 120];
        let h = CreateFileMappingW(H::MAX, core::ptr::null(), 4, 0, 4096, core::ptr::null());
        if h != 0 {
            for view in &mut aliases {
                *view = MapViewOfFile(h, 2, 0, 0, 4096);
            }
            super::CloseHandle(h);
        }
        let mut shared = 0;
        if !aliases[0].is_null() {
            aliases[0].write_volatile(0xa6);
        }
        for view in aliases {
            if !view.is_null() {
                let value = view.read_volatile();
                shared += u32::from(UnmapViewOfFile(view) != 0 && value == 0xa6);
            }
        }
        check!("section.aliases", shared == aliases.len() as u32);
        // Keep a view alive after its last handle closes. Touch the final
        // page as well as the first to cover the full anonymous extent.
        let bytes = 1536 * 1024;
        let section = CreateFileMappingW(H::MAX, core::ptr::null(), 4, 0, bytes, core::ptr::null());
        let view = if section != 0 {
            let ptr = MapViewOfFile(section, 2, 0, 0, bytes as usize);
            super::CloseHandle(section);
            ptr
        } else {
            core::ptr::null_mut()
        };
        let mut valid = false;
        if !view.is_null() {
            let last = view.add(bytes as usize - 1);
            let fresh = view.read_volatile() == 0 && last.read_volatile() == 0;
            last.write_volatile(0xa5);
            valid = fresh && last.read_volatile() == 0xa5;
            valid &= UnmapViewOfFile(view) != 0;
        }
        check!("section.large", valid);
        access[0] = 123 | (5 << 32);
        access[1] = 7;
        let sid = [1u64];
        BuildTrusteeWithSidW(access.as_mut_ptr().add(2), sid.as_ptr() as H);
        check!("trustee.sid", access[2..] == [0, 0, 0, sid.as_ptr() as u64]);
    }
    failures
}
