//! Win32 ACL, absolute security descriptor and trustee construction.
//! These functions manipulate caller-owned records. Enforcement belongs to
//! the object manager, and a descriptor is never an authorization result.
#[path = "access_builder.rs"]
mod builder;
#[path = "access_query.rs"]
pub(crate) mod query;
use core::{
    mem::{offset_of, size_of},
    ptr,
};
#[repr(C)]
pub struct Descriptor {
    revision: u8,
    reserved: u8,
    control: u16,
    owner: usize,
    group: usize,
    sacl: usize,
    dacl: usize,
}
#[repr(C)]
pub struct Trustee {
    multiple: usize,
    operation: u32,
    form: u32,
    kind: u32,
    name: usize,
}
#[repr(C)]
pub struct ExplicitAccess {
    permissions: u32,
    mode: u32,
    inheritance: u32,
    trustee: Trustee,
}
const _: () = {
    let wide = size_of::<usize>() == 8;
    assert!(size_of::<Descriptor>() == if wide { 40 } else { 20 });
    assert!(offset_of!(Descriptor, dacl) == if wide { 32 } else { 16 });
    assert!(size_of::<Trustee>() == if wide { 32 } else { 20 });
    assert!(offset_of!(Trustee, name) == if wide { 24 } else { 16 });
    assert!(offset_of!(ExplicitAccess, trustee) == if wide { 16 } else { 12 });
    assert!(size_of::<ExplicitAccess>() == if wide { 48 } else { 32 });
};
fn fail(e: u32) -> i32 {
    unsafe { crate::SetLastError(e) };
    0
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeAcl(acl: *mut u8, len: u32, revision: u32) -> i32 {
    if len < 8 {
        return fail(122);
    }
    if acl.is_null() || len > 65532 || !(2..=4).contains(&revision) {
        return fail(87);
    }
    // Build 26100 rounds down the available space and leaves the tail intact.
    let size = (len as u16 & !3).to_le_bytes();
    unsafe {
        acl.cast::<[u8; 8]>()
            .write([revision as u8, 0, size[0], size[1], 0, 0, 0, 0])
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeSecurityDescriptor(
    sd: *mut Descriptor,
    revision: u32,
) -> i32 {
    if revision != 1 {
        return fail(1305);
    }
    if sd.is_null() {
        return fail(87);
    }
    unsafe {
        ptr::write_bytes(sd, 0, 1);
        (*sd).revision = 1;
    }
    1
}
const PRESENT: u16 = 4;
const DEFAULTED: u16 = 8;
const RELATIVE: u16 = 0x8000;

/// The dispatcher currently represents only default ownership and a null
/// DACL. Check the header before accessing the absolute pointer fields.
/// A non-null empty ACL is restrictive and must never pass this test.
pub(crate) unsafe fn explicit_null_dacl(sd: *const Descriptor) -> bool {
    unsafe {
        (*sd).revision == 1
            && (*sd).control == PRESENT
            && (*sd).owner == 0
            && (*sd).group == 0
            && (*sd).dacl == 0
    }
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetSecurityDescriptorDacl(
    sd: *mut Descriptor,
    present: i32,
    acl: usize,
    defaulted: i32,
) -> i32 {
    if sd.is_null() {
        return fail(87);
    }
    unsafe {
        if sd.cast::<u8>().read() != 1 {
            return fail(1305);
        }
        if sd.cast::<u16>().add(1).read() & RELATIVE != 0 {
            return fail(1338);
        }
        if present != 0 {
            (*sd).dacl = acl;
            (*sd).control =
                ((*sd).control & !DEFAULTED) | PRESENT | if defaulted != 0 { DEFAULTED } else { 0 };
        } else {
            (*sd).control &= !PRESENT;
        }
    }
    1
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn GetSecurityDescriptorDacl(
    sd: *const u8,
    present: *mut i32,
    acl: *mut usize,
    defaulted: *mut i32,
) -> i32 {
    unsafe { query::acl(sd, 3, present, acl, defaulted) }
}

unsafe fn trustee(t: *mut Trustee, name: usize, form: u32) {
    unsafe {
        (*t).multiple = 0;
        (*t).operation = 0;
        (*t).form = form;
        (*t).kind = 0;
        (*t).name = name;
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BuildTrusteeWithSidW(t: *mut Trustee, sid: usize) {
    unsafe { trustee(t, sid, 0) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn BuildExplicitAccessWithNameW(
    out: *mut ExplicitAccess,
    name: usize,
    permissions: u32,
    mode: u32,
    inheritance: u32,
) {
    unsafe {
        (*out).permissions = permissions;
        (*out).mode = mode;
        (*out).inheritance = inheritance;
        trustee(&raw mut (*out).trustee, name, 1);
    }
}

unsafe fn set_principal(sd: *mut Descriptor, sid: usize, defaulted: i32, owner: bool) -> i32 {
    if sd.is_null() {
        return fail(87);
    }
    unsafe {
        if sd.cast::<u8>().read() != 1 {
            return fail(1305);
        }
        if sd.cast::<u16>().add(1).read() & RELATIVE != 0 {
            return fail(1338);
        }
        let flag = if owner {
            (*sd).owner = sid;
            1
        } else {
            (*sd).group = sid;
            2
        };
        (*sd).control = ((*sd).control & !flag) | if defaulted != 0 { flag } else { 0 };
    }
    1
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetSecurityDescriptorOwner(
    sd: *mut Descriptor,
    owner: usize,
    defaulted: i32,
) -> i32 {
    unsafe { set_principal(sd, owner, defaulted, true) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn SetSecurityDescriptorGroup(
    sd: *mut Descriptor,
    group: usize,
    defaulted: i32,
) -> i32 {
    unsafe { set_principal(sd, group, defaulted, false) }
}
