//! Primary token queries and restricted derivatives. The kernel checks the process and grants
//! a retained token handle. Win32 pointer fields point into caller storage.
use crate::{Handle, SetLastError, arch, ntdll::native, snapshot::call};
use core::{
    ffi::c_void,
    mem::{offset_of, size_of},
    ptr,
};
use deados_abi::PrimaryTokenInfo;
#[repr(C)]
pub struct SidAttributes {
    sid: *mut u8,
    attributes: u32,
}
const _: () = {
    assert!(size_of::<SidAttributes>() == 2 * size_of::<usize>());
    assert!(offset_of!(SidAttributes, attributes) == size_of::<usize>());
};
fn fail(e: u32) -> i32 {
    unsafe { SetLastError(e) };
    0
}
fn result(status: i32) -> i32 {
    if status < 0 {
        fail(crate::files::status_error(status))
    } else {
        1
    }
}

native! { 0x133;
pub unsafe extern "system" fn NtOpenProcessToken(
    process: Handle,
    desired: u32,
    token: *mut Handle,
) -> i32 {
    unsafe { crate::ntdll::invoke(SERVICE, arch::signed(process), desired as u64, token as u64, 0, 0, 0) }
}
}
native! { 0x30;
pub unsafe extern "system" fn NtOpenProcessTokenEx(
    process: Handle,
    desired: u32,
    attributes: u32,
    token: *mut Handle,
) -> i32 {
    unsafe {
        crate::ntdll::invoke(
            SERVICE,
            arch::signed(process),
            desired as u64,
            attributes as u64,
            token as u64,
            0,
            0,
        )
    }
}
}
native! { 0x24;
pub unsafe extern "system" fn NtOpenThreadToken(
    thread: Handle,
    desired: u32,
    as_self: u8,
    token: *mut Handle,
) -> i32 {
    unsafe {
        crate::ntdll::invoke(
            SERVICE,
            arch::signed(thread),
            desired as u64,
            as_self as u64,
            token as u64,
            0,
            0,
        )
    }
}
}
native! { 0x2f;
pub unsafe extern "system" fn NtOpenThreadTokenEx(
    thread: Handle,
    desired: u32,
    as_self: u8,
    attributes: u32,
    token: *mut Handle,
) -> i32 {
    unsafe {
        crate::ntdll::invoke(
            SERVICE,
            arch::signed(thread),
            desired as u64,
            as_self as u64,
            attributes as u64,
            token as u64,
            0,
        )
    }
}
}
native! { 0x0d;
pub unsafe extern "system" fn NtSetInformationThread(
    thread: Handle,
    class: u32,
    information: *const c_void,
    length: u32,
) -> i32 {
    unsafe {
        crate::ntdll::invoke(
            SERVICE,
            arch::signed(thread),
            class as u64,
            information as u64,
            length as u64,
            0,
            0,
        )
    }
}
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetThreadToken(thread: *const Handle, token: Handle) -> i32 {
    let h = if thread.is_null() {
        Handle::MAX - 1
    } else {
        unsafe { thread.read_unaligned() }
    };
    const THREAD_IMPERSONATION_TOKEN: u32 = 5;
    result(unsafe {
        NtSetInformationThread(
            h,
            THREAD_IMPERSONATION_TOKEN,
            (&raw const token).cast(),
            size_of::<Handle>() as u32,
        )
    })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RevertToSelf() -> i32 {
    unsafe { SetThreadToken(ptr::null(), 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenThreadToken(
    thread: Handle,
    desired: u32,
    as_self: i32,
    token: *mut Handle,
) -> i32 {
    result(unsafe { NtOpenThreadToken(thread, desired, u8::from(as_self != 0), token) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn OpenProcessToken(
    process: Handle,
    desired: u32,
    token: *mut Handle,
) -> i32 {
    result(unsafe { NtOpenProcessToken(process, desired, token) })
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetTokenInformation(
    token: Handle,
    class: u32,
    buffer: *mut c_void,
    len: u32,
    returned: *mut u32,
) -> i32 {
    if returned.is_null() {
        return fail(998);
    }
    let mut info = PrimaryTokenInfo {
        sid: [0; 68],
        session: 0,
    };
    let mut sid = match call(24, token as u64, (&raw mut info) as u64, 0) {
        Ok(n) if (8..=68).contains(&n) => n as usize,
        Ok(_) => return fail(1337),
        Err(e) => return fail(e),
    };
    if class == 25 {
        let level = match call(36, token as u64, 0, 4) {
            Ok(level) => level,
            Err(e) => return fail(e),
        };
        info.sid[..8].copy_from_slice(&[1, 1, 0, 0, 0, 0, 0, 16]);
        info.sid[8..12].copy_from_slice(&level.to_le_bytes());
        sid = 12;
    }
    let kind = if matches!(class, 8 | 9) {
        match call(42, token as u64, 0, 0) {
            Ok(0) if class == 9 => return fail(87),
            Ok(n) => n,
            Err(e) => return fail(e),
        }
    } else {
        0
    };
    let mut dacl = [0u8; 1024];
    let acl_size = if class == 6 {
        match call(38, token as u64, (&raw mut dacl) as u64, 0) {
            Ok(n) if n <= 1024 => n as usize,
            Ok(_) => return fail(1336),
            Err(e) => return fail(e),
        }
    } else {
        0
    };
    let mut privileges = [0u64; 2];
    if class == 3 {
        if let Err(e) = call(36, token as u64, (&raw mut privileges) as u64, 2) {
            return fail(e);
        }
    }
    let mut list = deados_abi::TokenGroupList {
        count: 0,
        flags: 0,
        attributes: [0; 16],
        sids: [[0; 68]; 16],
    };
    if matches!(class, 1 | 2 | 11 | 21 | 28 | 40) {
        if let Err(e) = call(
            36,
            token as u64,
            (&raw mut list) as u64,
            match class {
                11 | 40 => 1,
                28 => 3,
                _ => 0,
            },
        ) {
            return fail(e);
        }
    }
    // TokenUser, TokenType, TokenSessionId, TokenElevationType,
    // TokenElevation, TokenHasRestrictions, TokenUIAccess,
    // TokenIsAppContainer and TokenAppContainerSid.
    let bytes = match class {
        1 | 25 => size_of::<SidAttributes>() + sid,
        4 | 5 => size_of::<usize>() + sid,
        2 | 11 | 28 => {
            size_of::<usize>()
                + size_of::<SidAttributes>() * list.count as usize
                + list.sids[..list.count as usize]
                    .iter()
                    .map(|s| 8 + 4 * usize::from(s[1]))
                    .sum::<usize>()
        }
        3 => 4 + 12 * privileges[0].count_ones().max(1) as usize,
        6 => size_of::<usize>() + acl_size,
        8 | 9 | 12 | 18 | 20 | 26 | 29 | 40 => 4,
        10 => size_of::<deados_abi::TokenStatistics>(),
        21 => 1,
        31 => size_of::<usize>(),
        _ => return fail(50),
    };
    unsafe { returned.write_unaligned(bytes as u32) }
    if len < bytes as u32 {
        return fail(if class == 20 { 24 } else { 122 });
    }
    if buffer.is_null() {
        return fail(998);
    }
    unsafe {
        match class {
            // The desktop's LocalSystem token uses its own SID as
            // default owner and primary group, including on derivatives.
            // Both records contain one pointer into the caller's buffer.
            4 | 5 => {
                let target = buffer.cast::<*mut u8>();
                let data = target.add(1).cast::<u8>();
                ptr::copy_nonoverlapping(info.sid.as_ptr(), data, sid);
                target.write_unaligned(data);
            }
            1 | 25 => {
                let data = buffer.cast::<u8>().add(size_of::<SidAttributes>());
                ptr::copy_nonoverlapping(info.sid.as_ptr(), data, sid);
                buffer
                    .cast::<SidAttributes>()
                    .write_unaligned(SidAttributes {
                        sid: data,
                        attributes: if class == 25 {
                            0x60
                        } else if list.flags & 2 != 0 {
                            16
                        } else {
                            0
                        },
                    });
            }
            2 | 11 | 28 => {
                buffer.cast::<u32>().write_unaligned(list.count);
                let items = buffer
                    .cast::<u8>()
                    .add(size_of::<usize>())
                    .cast::<SidAttributes>();
                let mut data = items.add(list.count as usize).cast::<u8>();
                for i in 0..list.count as usize {
                    let n = 8 + 4 * usize::from(list.sids[i][1]);
                    ptr::copy_nonoverlapping(list.sids[i].as_ptr(), data, n);
                    items.add(i).write_unaligned(SidAttributes {
                        sid: data,
                        attributes: list.attributes[i],
                    });
                    data = data.add(n);
                }
            }
            3 => {
                let [mut assigned, enabled] = privileges;
                let output = buffer.cast::<u32>();
                output.write_unaligned(assigned.count_ones());
                let mut entries = output.add(1).cast::<[u32; 3]>();
                while assigned != 0 {
                    let luid = assigned.trailing_zeros();
                    let active = enabled & (1u64 << luid) != 0;
                    let default_enabled = u32::from(luid == 23);
                    entries.write_unaligned([
                        luid,
                        0,
                        default_enabled | if active { 2 } else { 0 },
                    ]);
                    entries = entries.add(1);
                    assigned &= assigned - 1;
                }
            }
            6 => {
                let target = buffer.cast::<*mut u8>();
                let value = if acl_size == 0 {
                    ptr::null_mut()
                } else {
                    let data = target.add(1).cast::<u8>();
                    ptr::copy_nonoverlapping(dacl.as_ptr(), data, acl_size);
                    data
                };
                target.write_unaligned(value);
            }
            8 => buffer
                .cast::<u32>()
                .write_unaligned(if kind == 0 { 1 } else { 2 }),
            9 => buffer.cast::<u32>().write_unaligned(kind - 1),
            10 => {
                let mut stats = deados_abi::TokenStatistics::default();
                if let Err(e) = call(47, token as u64, (&raw mut stats) as u64, 0) {
                    return fail(e);
                }
                buffer
                    .cast::<deados_abi::TokenStatistics>()
                    .write_unaligned(stats);
            }
            18 => buffer.cast::<u32>().write_unaligned(1),
            12 => buffer.cast::<u32>().write_unaligned(info.session),
            // The desktop primary token is unsplit, with no linked token,
            // UIAccess grant or AppContainer identity.
            20 => buffer.cast::<u32>().write_unaligned(u32::from(
                info.sid[..sid] == [1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0],
            )),
            21 => buffer.cast::<u8>().write((list.flags & 1) as u8),
            40 => buffer
                .cast::<u32>()
                .write_unaligned(u32::from(list.count != 0)),
            26 | 29 => buffer.cast::<u32>().write_unaligned(0),
            31 => buffer.cast::<usize>().write_unaligned(0),
            _ => unreachable!(),
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CheckTokenMembership(
    token: Handle,
    sid: *const u8,
    member: *mut i32,
) -> i32 {
    if member.is_null() {
        return fail(998);
    }
    unsafe { member.write(0) };
    match call(33, arch::signed(token), sid as u64, 0) {
        Ok(value) => {
            unsafe { member.write(value as i32) };
            1
        }
        Err(e) => fail(e),
    }
}

pub(crate) fn current_user() -> Result<PrimaryTokenInfo, u32> {
    let mut token = 0;
    let status = unsafe { NtOpenProcessToken(Handle::MAX, 8, &mut token) };
    if status < 0 {
        return Err(crate::files::status_error(status));
    }
    let mut info = PrimaryTokenInfo {
        sid: [0; 68],
        session: 0,
    };
    let result = call(24, token as u64, (&raw mut info) as u64, 0);
    unsafe { crate::CloseHandle(token) };
    match result? {
        8..=68 => Ok(info),
        _ => Err(1337),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetTokenInformation(
    token: Handle,
    class: u32,
    buffer: *const c_void,
    len: u32,
) -> i32 {
    if class == 25 {
        if len < size_of::<SidAttributes>() as u32 {
            return fail(24);
        }
        if buffer.is_null() {
            return fail(998);
        }
        let label = unsafe { buffer.cast::<SidAttributes>().read_unaligned() };
        if label.attributes & !0x60 != 0 {
            return fail(87);
        }
        if label.sid.is_null()
            || unsafe { label.sid.cast::<[u8; 8]>().read_unaligned() } != [1, 1, 0, 0, 0, 0, 0, 16]
        {
            return fail(1337);
        }
        let level = unsafe { label.sid.add(8).cast::<u32>().read_unaligned() };
        return match call(40, token as u64, u64::from(level), 0) {
            Ok(_) => 1,
            Err(e) => fail(e),
        };
    }
    if class != 6 {
        return fail(50);
    }
    if len < size_of::<usize>() as u32 {
        return fail(24);
    }
    if buffer.is_null() {
        return fail(998);
    }
    let acl = unsafe { buffer.cast::<*const u8>().read_unaligned() };
    let size = if acl.is_null() {
        0
    } else {
        unsafe { acl.add(2).cast::<u16>().read_unaligned() }
    };
    match call(39, token as u64, acl as u64, u64::from(size)) {
        Ok(_) => 1,
        Err(e) => fail(e),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DuplicateTokenEx(
    source: Handle,
    desired: u32,
    attributes: *const c_void,
    level: u32,
    kind: u32,
    result: *mut Handle,
) -> i32 {
    if result.is_null() {
        return fail(998);
    }
    if !attributes.is_null() {
        return fail(50);
    }
    let code = match kind {
        1 => 0,
        2 if level <= 3 => level + 1,
        _ => return fail(87),
    };
    match call(41, source as u64, u64::from(desired), u64::from(code)) {
        Ok(h) => {
            unsafe { result.write(h as Handle) };
            1
        }
        Err(e) => fail(e),
    }
}

unsafe fn capture_sids(
    input: *const SidAttributes,
    output: &mut [[u8; 68]],
    restrict: bool,
) -> Result<(), u32> {
    if !output.is_empty() && input.is_null() {
        return Err(87);
    }
    for (i, dest) in output.iter_mut().enumerate() {
        let item = unsafe { input.add(i).read_unaligned() };
        if item.sid.is_null() {
            return Err(1337);
        }
        if restrict && item.attributes != 0 {
            return Err(87);
        }
        let n = 8 + 4 * usize::from(unsafe { *item.sid.add(1) });
        if n > 68 {
            return Err(1337);
        }
        unsafe { ptr::copy_nonoverlapping(item.sid, dest.as_mut_ptr(), n) }
    }
    Ok(())
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CreateRestrictedToken(
    source: Handle,
    flags: u32,
    disable: u32,
    disabled: *const SidAttributes,
    delete: u32,
    privileges: *const [u32; 3],
    restrict: u32,
    restricting: *const SidAttributes,
    result: *mut Handle,
) -> i32 {
    if result.is_null() {
        return fail(998);
    }
    if flags & !1 != 0 || disable > 17 || restrict > 8 {
        return fail(50);
    }
    let mut request = deados_abi::TokenFilter {
        remove_privileges: 0,
        disable,
        restrict,
        disabled: [[0; 68]; 17],
        restricting: [[0; 68]; 8],
        reserved: 0,
    };
    if flags & 1 != 0 {
        // DISABLE_MAX_PRIVILEGE preserves SeChangeNotifyPrivilege.
        request.remove_privileges = !(1u64 << 23);
    } else {
        if delete > 64 || (delete != 0 && privileges.is_null()) {
            return fail(87);
        }
        for i in 0..delete as usize {
            let [low, high, _] = unsafe { privileges.add(i).read_unaligned() };
            if low < 64 && high == 0 {
                request.remove_privileges |= 1u64 << low;
            }
        }
    }
    if let Err(e) = unsafe {
        capture_sids(disabled, &mut request.disabled[..disable as usize], false).and_then(|_| {
            capture_sids(
                restricting,
                &mut request.restricting[..restrict as usize],
                true,
            )
        })
    } {
        return fail(e);
    }
    match call(35, source as u64, (&raw const request) as u64, 0) {
        Ok(h) => {
            unsafe { result.write(h as Handle) };
            1
        }
        Err(e) => fail(e),
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AdjustTokenPrivileges(
    token: Handle,
    disable: i32,
    state: *const u32,
    _length: u32,
    previous: *mut c_void,
    _returned: *mut u32,
) -> i32 {
    if disable != 0 || !previous.is_null() {
        return fail(50);
    }
    if state.is_null() {
        return fail(87);
    }
    let count = unsafe { state.read_unaligned() } as usize;
    if count > 64 {
        return fail(87);
    }
    let mut mask = 0u64;
    let mut absent = false;
    for i in 0..count {
        let [low, high, attributes] =
            unsafe { state.add(1).cast::<[u32; 3]>().add(i).read_unaligned() };
        if attributes & 4 == 0 {
            return fail(50);
        }
        if high == 0 && low < 64 {
            mask |= 1u64 << low;
        } else {
            absent = true;
        }
    }
    match call(37, token as u64, mask, 0) {
        Ok(all) => {
            unsafe { SetLastError(if all == 0 || absent { 1300 } else { 0 }) };
            1
        }
        Err(e) => fail(e),
    }
}

// Local privilege identifiers observed on AMD64 Windows 26100. Resolving
// a name is independent of whether the current token holds the privilege.
const PRIVILEGE_NAMES: &[&str] = &[
    "SeCreateTokenPrivilege",
    "SeAssignPrimaryTokenPrivilege",
    "SeLockMemoryPrivilege",
    "SeIncreaseQuotaPrivilege",
    "SeMachineAccountPrivilege",
    "SeTcbPrivilege",
    "SeSecurityPrivilege",
    "SeTakeOwnershipPrivilege",
    "SeLoadDriverPrivilege",
    "SeSystemProfilePrivilege",
    "SeSystemtimePrivilege",
    "SeProfileSingleProcessPrivilege",
    "SeIncreaseBasePriorityPrivilege",
    "SeCreatePagefilePrivilege",
    "SeCreatePermanentPrivilege",
    "SeBackupPrivilege",
    "SeRestorePrivilege",
    "SeShutdownPrivilege",
    "SeDebugPrivilege",
    "SeAuditPrivilege",
    "SeSystemEnvironmentPrivilege",
    "SeChangeNotifyPrivilege",
    "SeRemoteShutdownPrivilege",
    "SeUndockPrivilege",
    "SeSyncAgentPrivilege",
    "SeEnableDelegationPrivilege",
    "SeManageVolumePrivilege",
    "SeImpersonatePrivilege",
    "SeCreateGlobalPrivilege",
    "SeTrustedCredManAccessPrivilege",
    "SeRelabelPrivilege",
    "SeIncreaseWorkingSetPrivilege",
    "SeTimeZonePrivilege",
    "SeCreateSymbolicLinkPrivilege",
    "SeDelegateSessionUserImpersonatePrivilege",
];

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LookupPrivilegeValueW(
    system: *const u16,
    name: *const u16,
    luid: *mut [u32; 2],
) -> i32 {
    if !system.is_null() && unsafe { system.read() } != 0 {
        return fail(50);
    }
    if name.is_null() || luid.is_null() {
        return fail(87);
    }
    let Some(text) = (unsafe { crate::process::units(name, 255) }) else {
        return fail(1313);
    };
    let Some(index) = PRIVILEGE_NAMES.iter().position(|candidate| {
        candidate.len() == text.len() && candidate.bytes().zip(text).all(|(byte, &unit)| {
            u8::try_from(unit).is_ok_and(|c| byte.eq_ignore_ascii_case(&c))
        })
    }) else {
        return fail(1313);
    };
    unsafe { luid.write([index as u32 + 2, 0]) };
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImpersonateAnonymousToken(_thread: Handle) -> i32 {
    // No thread impersonation token can be installed on this runtime.
    fail(50)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn ImpersonateSelf(level: u32) -> i32 {
    if level > 3 {
        return fail(87);
    }
    let (mut primary, mut copy) = (0, 0);
    unsafe {
        if OpenProcessToken(Handle::MAX, 2, &mut primary) == 0 {
            return 0;
        }
        let mut ok = DuplicateTokenEx(primary, 12, ptr::null(), level, 2, &mut copy);
        if ok != 0 {
            ok = SetThreadToken(ptr::null(), copy)
        }
        let error = crate::GetLastError();
        if copy != 0 {
            crate::CloseHandle(copy);
        }
        crate::CloseHandle(primary);
        if ok == 0 {
            SetLastError(error)
        }
        ok
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AccessCheck(
    sd: *const u8,
    token: Handle,
    desired: u32,
    mapping: *const u32,
    privileges: *mut u32,
    bytes: *mut u32,
    granted: *mut u32,
    status: *mut i32,
) -> i32 {
    use crate::access::{GetSecurityDescriptorDacl, query::*};
    if sd.is_null() || mapping.is_null() || bytes.is_null() || granted.is_null() || status.is_null()
    {
        return fail(87);
    }
    if desired & 0xf0000000 != 0 {
        return fail(1360);
    }
    let (mut kind, mut returned) = (0u32, 0);
    unsafe {
        if GetTokenInformation(token, 8, (&raw mut kind).cast(), 4, &mut returned) == 0 {
            return 0;
        }
        if kind != 2 {
            return fail(1309);
        }
        let (mut principal, mut present, mut defaulted, mut acl) = (0, 0, 0, 0);
        if IsValidSecurityDescriptor(sd) == 0
            || GetSecurityDescriptorOwner(sd, &mut principal, &mut defaulted) == 0
            || principal == 0
            || GetSecurityDescriptorGroup(sd, &mut principal, &mut defaulted) == 0
            || principal == 0
            || GetSecurityDescriptorDacl(sd, &mut present, &mut acl, &mut defaulted) == 0
        {
            return fail(1338);
        }
        // Only explicit object rights with a null or absent DACL. Do not
        // approximate ACE evaluation, maximum access or privilege checks.
        if (present != 0 && acl != 0) || desired == 0 || desired & !0x001fffff != 0 {
            return fail(50);
        }
        if bytes.read() < 8 || privileges.is_null() {
            bytes.write(8);
            return fail(122);
        }
        privileges.write(0);
        privileges.add(1).write(0);
        bytes.write(8);
        granted.write(desired);
        status.write(1);
        1
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DuplicateToken(
    source: Handle,
    level: u32,
    result: *mut Handle,
) -> i32 {
    // TOKEN_IMPERSONATE | TOKEN_QUERY, TokenImpersonation.
    unsafe { DuplicateTokenEx(source, 12, ptr::null(), level, 2, result) }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AppPolicyGetProcessTerminationMethod(
    token: Handle,
    method: *mut i32,
) -> i32 {
    if token == 0 || method.is_null() {
        return 87;
    }
    // GetCurrentProcessToken() returns the pseudo-handle -4. Other
    // handles must refer to a token with query access.
    if token != Handle::MAX - 3
        && let Err(error) = call(42, token as u64, 0, 0)
    {
        return error as i32;
    }
    // Only unpackaged desktop processes are available.
    unsafe { method.write(0) } // AppPolicyProcessTerminationMethod_ExitProcess
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AllocateLocallyUniqueId(out: *mut u64) -> i32 {
    if out.is_null() {
        return fail(998);
    }
    call(50, out as u64, 0, 0).map_or_else(fail, |_| 1)
}
