//! Public self-signed RSA test certificate. No private key is retained.
//! The fixture has CN=DeadOS-Test, DNS=probe.invalid, key usage A0 and
//! TLS server/client EKUs. Compare explicit timestamps, never wall time.
use super::{H, record, w};
use core::ptr::{null, null_mut};
const DER: &[u8] = include_bytes!("provider_test.der");
#[repr(C)]
struct Context {
    encoding: u32,
    data: *const u8,
    len: u32,
    info: *const u8,
    store: H,
}
type Cert = *const Context;
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LocalFree(h: H) -> H;
    fn CreateEventW(attr: H, manual: i32, set: i32, name: H) -> H;
}
#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptAcquireContextW(out: *mut H, container: H, provider: H, kind: u32, flags: u32) -> i32;
    fn CryptReleaseContext(provider: H, flags: u32) -> i32;
}
#[link(name = "crypt32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CryptProtectData(
        input: *const H,
        description: *const u16,
        extra: *const H,
        reserved: H,
        prompt: H,
        flags: u32,
        out: *mut H,
    ) -> i32;
    fn CryptUnprotectData(
        input: *const H,
        description: *mut H,
        extra: *const H,
        reserved: H,
        prompt: H,
        flags: u32,
        out: *mut H,
    ) -> i32;
    fn CryptProtectMemory(data: *mut u8, len: u32, scope: u32) -> i32;
    fn CryptUnprotectMemory(data: *mut u8, len: u32, scope: u32) -> i32;
    fn CryptVerifyCertificateSignatureEx(
        provider: H,
        encoding: u32,
        kind: u32,
        subject: H,
        key_kind: u32,
        issuer: H,
        flags: u32,
        extra: H,
    ) -> i32;
    fn CryptAcquireCertificatePrivateKey(
        ctx: Cert,
        flags: u32,
        params: H,
        out: *mut H,
        spec: *mut u32,
        free: *mut i32,
    ) -> i32;
    fn CertSetCertificateContextProperty(ctx: Cert, id: u32, flags: u32, data: H) -> i32;
    fn CryptQueryObject(
        kind: u32,
        object: *const H,
        content: u32,
        formats: u32,
        flags: u32,
        encoding: *mut u32,
        detected: *mut u32,
        format: *mut u32,
        store: *mut H,
        msg: *mut H,
        context: *mut Cert,
    ) -> i32;
    fn CryptMsgGetParam(h: H, kind: u32, index: u32, out: *mut u8, len: *mut u32) -> i32;
    fn CryptMsgClose(h: H) -> i32;
    fn CertFindChainInStore(
        store: H,
        encoding: u32,
        flags: u32,
        kind: u32,
        param: *const H,
        prev: *const u32,
    ) -> *const u32;
    fn CertFreeCertificateChain(chain: *const u32);
    fn CertOpenSystemStoreW(provider: H, name: *const u16) -> H;
    fn CertAddStoreToCollection(collection: H, sibling: H, flags: u32, priority: u32) -> i32;
    fn CertControlStore(store: H, flags: u32, op: u32, param: *const H) -> i32;
    fn CertAddCertificateContextToStore(h: H, ctx: Cert, disposition: u32, out: *mut Cert) -> i32;
    fn CertEnumCertificatesInStore(store: H, prev: Cert) -> Cert;
    fn CertOpenStore(provider: H, encoding: u32, crypt: H, flags: u32, param: H) -> H;
    fn CertCloseStore(store: H, flags: u32) -> i32;
    fn CertAddEncodedCertificateToStore(
        store: H,
        encoding: u32,
        bytes: *const u8,
        len: u32,
        disposition: u32,
        out: *mut Cert,
    ) -> i32;
    fn CertFreeCertificateContext(ctx: Cert) -> i32;
    fn CertVerifyTimeValidity(t: *const u64, info: *const u8) -> i32;
    fn CertCompareCertificateName(encoding: u32, a: *const u8, b: *const u8) -> i32;
    fn CertGetNameStringW(
        ctx: Cert,
        kind: u32,
        flags: u32,
        param: H,
        out: *mut u16,
        len: u32,
    ) -> u32;
    fn CertGetIntendedKeyUsage(encoding: u32, info: *const u8, out: *mut u8, len: u32) -> i32;
    fn CertGetEnhancedKeyUsage(ctx: Cert, flags: u32, out: *mut H, len: *mut u32) -> i32;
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
        let mut blocks = [42u8; 32];
        check!(
            "memory-length",
            CryptProtectMemory(blocks.as_mut_ptr(), 15, 0) == 0
        );
        for scope in 0..=2 {
            check!(
                "memory-protect",
                CryptProtectMemory(blocks.as_mut_ptr(), 32, scope) != 0
                    && blocks.iter().any(|b| *b != 42)
            );
            check!(
                "memory-unprotect",
                CryptUnprotectMemory(blocks.as_mut_ptr(), 32, scope) != 0
                    && blocks.iter().all(|b| *b == 42)
            );
        }
        let input = [17usize, blocks.as_ptr() as H];
        let extra = [3usize, b"abc".as_ptr() as H];
        let wrong = [3usize, b"def".as_ptr() as H];
        let mut encrypted = [0usize; 2];
        let mut decoded = [0usize; 2];
        let mut desc = 0;
        check!(
            "data-protect",
            CryptProtectData(
                input.as_ptr(),
                w(b"Probe\0").as_ptr(),
                extra.as_ptr(),
                0,
                0,
                1,
                encrypted.as_mut_ptr()
            ) != 0
                && encrypted[0] > 17
                && encrypted[1] != 0
        );
        if encrypted[1] != 0 {
            check!(
                "data-entropy",
                CryptUnprotectData(
                    encrypted.as_ptr(),
                    null_mut(),
                    wrong.as_ptr(),
                    0,
                    0,
                    1,
                    decoded.as_mut_ptr()
                ) == 0
            );
            check!(
                "data-unprotect",
                CryptUnprotectData(
                    encrypted.as_ptr(),
                    &mut desc,
                    extra.as_ptr(),
                    0,
                    0,
                    1,
                    decoded.as_mut_ptr()
                ) != 0
                    && decoded[0] as u32 == 17
                    && decoded[1] != 0
                    && (0..17).all(|i| *(decoded[1] as *const u8).add(i) == 42)
                    && desc != 0
                    && w(b"Probe\0")
                        .iter()
                        .enumerate()
                        .all(|(i, c)| *(desc as *const u16).add(i) == *c)
            );
            check!(
                "data-free",
                LocalFree(desc) == 0 && LocalFree(decoded[1]) == 0
            );
            *(encrypted[1] as *mut u8).add(encrypted[0] as u32 as usize - 1) ^= 1;
            check!(
                "data-tamper",
                CryptUnprotectData(
                    encrypted.as_ptr(),
                    null_mut(),
                    extra.as_ptr(),
                    0,
                    0,
                    1,
                    decoded.as_mut_ptr()
                ) == 0
            );
            check!("data-close", LocalFree(encrypted[1]) == 0);
        }
        let store = CertOpenStore(2, 0, 0, 0, 0);
        let mut ctx = null();
        check!(
            "cert-open",
            store != 0
                && CertAddEncodedCertificateToStore(
                    store,
                    1,
                    DER.as_ptr(),
                    DER.len() as u32,
                    4,
                    &mut ctx
                ) != 0
                && !ctx.is_null()
        );
        if ctx.is_null() {
            CertCloseStore(store, 0);
            return failures;
        }
        let info = (*ctx).info;
        // CERT_INFO offsets for the AMD64 comparison binary.
        let before = info.add(64).cast::<u64>().read_unaligned();
        let after = info.add(72).cast::<u64>().read_unaligned();
        check!(
            "cert-times",
            CertVerifyTimeValidity(&(before - 1), info) == -1
                && CertVerifyTimeValidity(&before, info) == 0
                && CertVerifyTimeValidity(&after, info) == 0
                && CertVerifyTimeValidity(&(after + 1), info) == 1
        );
        check!(
            "cert-same-name",
            CertCompareCertificateName(1, info.add(48), info.add(80)) != 0
        );
        let mut name = [0u16; 64];
        check!(
            "cert-simple",
            CertGetNameStringW(ctx, 4, 0, 0, null_mut(), 0) == 12
                && CertGetNameStringW(ctx, 4, 0, 0, name.as_mut_ptr(), 64) == 12
                && name.iter().zip(w(b"DeadOS-Test\0")).all(|(a, b)| *a == b)
        );
        check!(
            "cert-dns",
            CertGetNameStringW(ctx, 6, 0, 0, name.as_mut_ptr(), 64) == 14
                && name.iter().zip(w(b"probe.invalid\0")).all(|(a, b)| *a == b)
        );
        let mut key = [0xff; 2];
        check!(
            "cert-usage",
            CertGetIntendedKeyUsage(1, info, key.as_mut_ptr(), 2) != 0 && key == [0xa0, 0]
        );
        let mut eku = [0usize; 32];
        let mut len = 0;
        check!(
            "cert-eku-size",
            CertGetEnhancedKeyUsage(ctx, 0, null_mut(), &mut len) != 0 && len > 32 && len <= 256
        );
        check!(
            "cert-eku",
            CertGetEnhancedKeyUsage(ctx, 0, eku.as_mut_ptr(), &mut len) != 0
                && eku[0] as u32 == 2
                && eku[1] != 0
                && [1, 2].iter().enumerate().all(|(i, k)| {
                    let p = *((eku[1] as *const *const u8).add(i));
                    !p.is_null()
                        && b"1.3.6.1.5.5.7.3."
                            .iter()
                            .enumerate()
                            .all(|(j, b)| p.add(j).read_volatile() == *b)
                        && p.add(16).read_volatile() == 48 + *k
                        && p.add(17).read_volatile() == 0
                })
        );
        check!(
            "cert-verify",
            CryptVerifyCertificateSignatureEx(0, 1, 2, ctx as H, 2, ctx as H, 0, 0) != 0
        );
        let mut changed = *include_bytes!("provider_test.der");
        changed[DER.len() - 1] ^= 1;
        let blob = [DER.len(), changed.as_ptr() as H];
        check!(
            "cert-reject",
            CryptVerifyCertificateSignatureEx(0, 1, 1, blob.as_ptr() as H, 2, ctx as H, 0, 0) == 0
        );
        let mut provider = 0;
        let mut borrowed = 0;
        let mut spec = 0;
        let mut free = 1;
        check!(
            "cert-no-key",
            CryptAcquireCertificatePrivateKey(ctx, 65, 0, &mut borrowed, &mut spec, &mut free) == 0
        );
        record("cert-key-error", super::GetLastError());
        // Test the lifetime of a borrowed verification context. No signing
        // key is generated, imported or required for this property test.
        check!(
            "cert-provider",
            CryptAcquireContextW(&mut provider, 0, 0, 24, 0xf0000000) != 0
        );
        let cached = [24, provider, 2];
        check!(
            "cert-cache",
            CertSetCertificateContextProperty(ctx, 5, 1, cached.as_ptr() as H) != 0
        );
        check!(
            "cert-borrow",
            CryptAcquireCertificatePrivateKey(ctx, 65, 0, &mut borrowed, &mut spec, &mut free) != 0
                && borrowed == provider
                && spec == 2
                && free == 0
        );
        check!(
            "cert-detach",
            CertSetCertificateContextProperty(ctx, 5, 1, 0) != 0
                && CryptReleaseContext(provider, 0) != 0
        );
        let find = [56usize, 0, 0, 1, info.add(48) as H, 0, 0];
        let first = CertFindChainInStore(store, 1, 0x4004, 1, find.as_ptr(), null());
        check!(
            "chain-untrusted",
            !first.is_null() && *first.add(3) == 1 && *first.add(1) & 0x20 != 0
        );
        if !first.is_null() {
            check!(
                "chain-end",
                CertFindChainInStore(store, 1, 0x4004, 1, find.as_ptr(), first).is_null()
            );
        }
        let second = CertFindChainInStore(store, 1, 0x4004, 1, find.as_ptr(), null());
        check!("chain-retake", !second.is_null());
        if !second.is_null() {
            CertFreeCertificateChain(second)
        }
        let der = [DER.len(), DER.as_ptr() as H];
        let mut found = null();
        let mut format = 0;
        let mut tag = 0;
        let mut encoding = 0;
        check!(
            "cert-query",
            CryptQueryObject(
                2,
                der.as_ptr(),
                2,
                2,
                0,
                &mut encoding,
                &mut tag,
                &mut format,
                null_mut(),
                null_mut(),
                &mut found
            ) != 0
                && encoding & 1 == 1
                && tag == 1
                && format == 1
                && !found.is_null()
                && (*found).len as usize == DER.len()
                && CertFreeCertificateContext(found) != 0
        );
        // RFC 5652 SignedData with one certificate and no signers.
        let mut cms = [0u8; 888];
        let head = [
            0x30, 0x82, 0x03, 0x74, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07,
            0x02, 0xa0, 0x82, 0x03, 0x65, 0x30, 0x82, 0x03, 0x61, 0x02, 0x01, 0x01, 0x31, 0x00,
            0x30, 0x0b, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x01, 0xa0,
            0x82, 0x03, 0x49,
        ];
        cms[..45].copy_from_slice(&head);
        cms[45..886].copy_from_slice(DER);
        cms[886] = 0x31;
        let blob = [cms.len(), cms.as_ptr() as H];
        let mut certificates = 0;
        let mut message = 0;
        check!(
            "msg-query",
            CryptQueryObject(
                2,
                blob.as_ptr(),
                256,
                2,
                0,
                &mut encoding,
                &mut tag,
                &mut format,
                &mut certificates,
                &mut message,
                null_mut()
            ) != 0
                && tag == 8
                && format == 1
                && message != 0
                && certificates != 0
        );
        if message != 0 {
            let found = CertEnumCertificatesInStore(certificates, null());
            check!(
                "msg-store",
                !found.is_null()
                    && (*found).len as usize == DER.len()
                    && CertFreeCertificateContext(found) != 0
                    && CertCloseStore(certificates, 0) != 0
            );
            let mut n = 0u32;
            let mut len = 4;
            check!(
                "msg-count",
                CryptMsgGetParam(message, 11, 0, (&raw mut n).cast(), &mut len) != 0
                    && n == 1
                    && len == 4
            );
            check!(
                "msg-size",
                CryptMsgGetParam(message, 12, 0, null_mut(), &mut len) != 0
                    && len as usize == DER.len()
            );
            check!(
                "msg-cert",
                CryptMsgGetParam(message, 12, 0, cms.as_mut_ptr(), &mut len) != 0
                    && cms.iter().zip(DER).all(|(a, b)| a == b)
            );
            check!("msg-close", CryptMsgClose(message) != 0);
        }
        let root = CertOpenSystemStoreW(0, w(b"ROOT\0").as_ptr());
        let notify = CreateEventW(0, 1, 0, 0);
        record(
            "cert-root-notify",
            CertControlStore(root, 0, 2, &notify) as u32,
        );
        record(
            "cert-root-cancel",
            CertControlStore(root, 0, 5, &notify) as u32,
        );
        super::CloseHandle(notify);
        check!("cert-system", root != 0 && CertCloseStore(root, 0) != 0);
        let collection = CertOpenStore(11, 0, 0, 0, 0);
        let sibling = CertOpenStore(2, 0, 0, 0, 0);
        check!(
            "cert-collection",
            collection != 0
                && sibling != 0
                && CertAddStoreToCollection(collection, sibling, 1, 1) != 0
        );
        let event = CreateEventW(0, 1, 0, 0);
        let subscribed = CertControlStore(sibling, 0, 2, &event);
        record("cert-subscribe-error", super::GetLastError());
        record("cert-subscribe", subscribed as u32);
        check!(
            "cert-copy",
            CertAddCertificateContextToStore(collection, ctx, 4, null_mut()) != 0
        );
        record("cert-change", super::WaitForSingleObject(event, 100));
        record(
            "cert-cancel",
            CertControlStore(sibling, 0, 5, &event) as u32,
        );
        check!(
            "cert-sibling",
            super::CloseHandle(event) != 0 && CertCloseStore(sibling, 0) != 0
        );
        let found = CertEnumCertificatesInStore(collection, null());
        check!(
            "cert-retained",
            !found.is_null()
                && (*found).len == DER.len() as u32
                && CertEnumCertificatesInStore(collection, found).is_null()
        );
        check!("cert-collection-close", CertCloseStore(collection, 0) != 0);
        check!(
            "cert-close",
            CertFreeCertificateContext(ctx) != 0 && CertCloseStore(store, 2) != 0
        );
    }
    failures
}
