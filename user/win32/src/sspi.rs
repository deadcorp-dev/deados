//! SSPI dispatch, Windows SDK sspi.h. Version 1 ends at
//! DecryptMessage. The local package catalogue is currently empty.
//! No credential, context, message protection or trust is issued here.
use core::{ffi::c_void, mem::offset_of, ptr};

type P = *mut c_void;
type Status = i32;
const INVALID: Status = 0x8009035du32 as i32;
const NO_PACKAGE: Status = 0x80090305u32 as i32;
const BAD_HANDLE: Status = 0x80090301u32 as i32;
const UNSUPPORTED: Status = 0x80090302u32 as i32;

#[repr(C)]
pub struct SecurityFunctionTable<T> {
    version: u32,
    enumerate: unsafe extern "system" fn(*mut u32, *mut P) -> Status,
    query_credentials: extern "system" fn(P, u32, P) -> Status,
    acquire: extern "system" fn(P, P, u32, P, P, usize, P, P, P) -> Status,
    free_credentials: extern "system" fn(P) -> Status,
    reserved2: usize,
    initialize: extern "system" fn(P, P, P, u32, u32, u32, P, u32, P, P, P, P) -> Status,
    accept: extern "system" fn(P, P, P, u32, u32, P, P, P, P) -> Status,
    complete: extern "system" fn(P, P) -> Status,
    delete: extern "system" fn(P) -> Status,
    apply: extern "system" fn(P, P) -> Status,
    query_context: extern "system" fn(P, u32, P) -> Status,
    impersonate: extern "system" fn(P) -> Status,
    revert: extern "system" fn(P) -> Status,
    sign: extern "system" fn(P, u32, P, u32) -> Status,
    verify: extern "system" fn(P, P, u32, P) -> Status,
    free_buffer: extern "system" fn(P) -> Status,
    query_package: unsafe extern "system" fn(*const T, *mut P) -> Status,
    reserved3: usize,
    reserved4: usize,
    export: extern "system" fn(P, u32, P, P) -> Status,
    import: extern "system" fn(P, P, P, P) -> Status,
    add: extern "system" fn(P, P, P, u32, P, usize, P, P) -> Status,
    reserved8: usize,
    query_token: extern "system" fn(P, P) -> Status,
    encrypt: extern "system" fn(P, u32, P, u32) -> Status,
    decrypt: extern "system" fn(P, P, u32, P) -> Status,
    // Preserve the full SDK layout. No later version is advertised.
    later: [usize; 5],
}

type SecurityFunctionTableA = SecurityFunctionTable<u8>;
const _: () = {
    const WORD: usize = size_of::<usize>();
    assert!(size_of::<SecurityFunctionTableA>() == 32 * WORD);
    assert!(size_of::<SecurityFunctionTable<u16>>() == 32 * WORD);
    assert!(offset_of!(SecurityFunctionTableA, enumerate) == WORD);
    assert!(offset_of!(SecurityFunctionTableA, query_package) == 17 * WORD);
    assert!(offset_of!(SecurityFunctionTableA, decrypt) == 26 * WORD);
};

unsafe extern "system" fn enumerate(count: *mut u32, packages: *mut P) -> Status {
    if count.is_null() || packages.is_null() {
        return INVALID;
    }
    unsafe {
        count.write(0);
        packages.write(ptr::null_mut());
    }
    0
}

unsafe extern "system" fn query_package(name: *const u8, out: *mut P) -> Status {
    if name.is_null() || out.is_null() {
        return INVALID;
    }
    NO_PACKAGE
}

extern "system" fn acquire(
    _: P,
    name: P,
    _: u32,
    _: P,
    _: P,
    _: usize,
    _: P,
    _: P,
    _: P,
) -> Status {
    if name.is_null() { INVALID } else { NO_PACKAGE }
}
extern "system" fn invalid(_: P) -> Status {
    BAD_HANDLE
}
extern "system" fn invalid_pair(_: P, _: P) -> Status {
    BAD_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn QueryContextAttributesW(_: P, _: u32, _: P) -> Status {
    BAD_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn InitializeSecurityContextW(
    _: P,
    _: P,
    _: P,
    _: u32,
    _: u32,
    _: u32,
    _: P,
    _: u32,
    _: P,
    _: P,
    _: P,
    _: P,
) -> Status {
    BAD_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn AcceptSecurityContext(
    _: P,
    _: P,
    _: P,
    _: u32,
    _: u32,
    _: P,
    _: P,
    _: P,
    _: P,
) -> Status {
    BAD_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn EncryptMessage(_: P, _: u32, _: P, _: u32) -> Status {
    BAD_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn DecryptMessage(_: P, _: P, _: u32, _: P) -> Status {
    BAD_HANDLE
}
extern "system" fn export(_: P, _: u32, _: P, _: P) -> Status {
    BAD_HANDLE
}
extern "system" fn import(_: P, _: P, _: P, _: P) -> Status {
    NO_PACKAGE
}
extern "system" fn add(_: P, _: P, _: P, _: u32, _: P, _: usize, _: P, _: P) -> Status {
    BAD_HANDLE
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn FreeContextBuffer(_: P) -> Status {
    UNSUPPORTED
}

const fn security_table<T>(
    query_package: unsafe extern "system" fn(*const T, *mut P) -> Status,
) -> SecurityFunctionTable<T> {
    SecurityFunctionTable {
        version: 1,
        enumerate,
        query_credentials: QueryContextAttributesW,
        acquire,
        free_credentials: invalid,
        reserved2: 0,
        initialize: InitializeSecurityContextW,
        accept: AcceptSecurityContext,
        complete: invalid_pair,
        delete: invalid,
        apply: invalid_pair,
        query_context: QueryContextAttributesW,
        impersonate: invalid,
        revert: invalid,
        sign: EncryptMessage,
        verify: DecryptMessage,
        free_buffer: FreeContextBuffer,
        query_package,
        reserved3: 0,
        reserved4: 0,
        export,
        import,
        add,
        reserved8: 0,
        query_token: invalid_pair,
        encrypt: EncryptMessage,
        decrypt: DecryptMessage,
        later: [0; 5],
    }
}

static TABLE: SecurityFunctionTableA = security_table(query_package);
static WIDE_TABLE: SecurityFunctionTable<u16> = security_table(QuerySecurityPackageInfoW);

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn InitSecurityInterfaceA() -> *const SecurityFunctionTableA {
    &TABLE
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn InitSecurityInterfaceW() -> *const SecurityFunctionTable<u16> {
    &WIDE_TABLE
}

// The wide entry uses the same empty package catalogue as the ANSI table.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AcquireCredentialsHandleW(
    _: *const u16,
    package: *const u16,
    _: u32,
    _: P,
    _: P,
    _: usize,
    _: P,
    _: P,
    _: P,
) -> Status {
    if package.is_null() {
        INVALID
    } else {
        NO_PACKAGE
    }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn FreeCredentialsHandle(handle: P) -> Status {
    invalid(handle)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn DeleteSecurityContext(handle: P) -> Status {
    invalid(handle)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn AcquireCredentialsHandleA(
    principal: P,
    name: P,
    usage: u32,
    id: P,
    auth: P,
    get: usize,
    arg: P,
    out: P,
    expires: P,
) -> Status {
    acquire(principal, name, usage, id, auth, get, arg, out, expires)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn InitializeSecurityContextA(
    cred: P,
    ctx: P,
    target: P,
    flags: u32,
    reserved: u32,
    repr: u32,
    input: P,
    reserved2: u32,
    new_ctx: P,
    out: P,
    attrs: P,
    expiry: P,
) -> Status {
    InitializeSecurityContextW(
        cred, ctx, target, flags, reserved, repr, input, reserved2, new_ctx, out, attrs, expiry,
    )
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn CompleteAuthToken(ctx: P, token: P) -> Status {
    invalid_pair(ctx, token)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn QuerySecurityPackageInfoW(name: *const u16, out: *mut P) -> Status {
    if name.is_null() || out.is_null() {
        return INVALID;
    }
    NO_PACKAGE
}
// No authentication port, package or LSA return-buffer allocator.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LsaRegisterLogonProcess(_: P, out: *mut P, _: *mut u32) -> Status {
    unsafe { LsaConnectUntrusted(out) }
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn LsaLookupAuthenticationPackage(_: P, _: P, _: *mut u32) -> Status {
    0xc0000008u32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LsaManageSidNameMapping(_: i32, _: P, out: *mut P) -> Status {
    if !out.is_null() {
        unsafe { out.write(ptr::null_mut()) };
    }
    0xc00000bbu32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LsaConnectUntrusted(out: *mut P) -> Status {
    if out.is_null() {
        return 0xc000000du32 as i32;
    }
    unsafe { out.write(ptr::null_mut()) }
    0xc00000bbu32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LsaDeregisterLogonProcess(_port: P) -> Status {
    0xc0000008u32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LsaFreeReturnBuffer(_ptr: P) -> Status {
    0xc000000du32 as i32
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn LsaLogonUser(
    _port: P,
    _origin: P,
    _kind: i32,
    _package: u32,
    _input: P,
    _length: u32,
    _groups: P,
    _source: P,
    _profile: P,
    _size: P,
    _id: P,
    _token: P,
    _quotas: P,
    _status: P,
) -> Status {
    0xc0000008u32 as i32
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn ApplyControlToken(ctx: P, token: P) -> Status {
    invalid_pair(ctx, token)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn QueryContextAttributesA(ctx: P, attribute: u32, out: P) -> Status {
    QueryContextAttributesW(ctx, attribute, out)
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub extern "system" fn SetContextAttributesA(_: P, _: u32, _: P, _: u32) -> Status {
    BAD_HANDLE
}
