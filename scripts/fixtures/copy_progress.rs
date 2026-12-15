//! Run beside a private two-MiB SOURCE.BIN. All destinations are exclusive.
#![no_std]
#![no_main]
use core::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use deados_bindings::*;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(99) }
}
fn check(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

struct Report {
    action: u32,
    calls: u32,
    last: i64,
}
const LENGTH: i64 = 2 * 1024 * 1024;

unsafe extern "system" fn progress(
    size: i64,
    done: i64,
    stream_size: i64,
    stream_done: i64,
    number: u32,
    reason: u32,
    source: Handle,
    destination: Handle,
    context: *mut c_void,
) -> u32 {
    check(
        !context.is_null() && !source.is_null() && !destination.is_null(),
        2,
    );
    let r = unsafe { &mut *context.cast::<Report>() };
    check(
        size == LENGTH && stream_size == size && done == stream_done && number == 1,
        3,
    );
    check(done >= r.last && done <= size, 4);
    r.calls += 1;
    r.last = done;
    if r.calls == 1 {
        check(reason == CALLBACK_STREAM_SWITCH && done == 0, 5);
    } else {
        check(reason == CALLBACK_CHUNK_FINISHED, 6);
    }
    if done == 0 && r.action != PROGRESS_QUIET {
        PROGRESS_CONTINUE
    } else {
        r.action
    }
}

fn path(leaf: &str) -> [u16; 260] {
    let mut name = [0; 260];
    let len = unsafe { GetModuleFileNameW(null_mut(), name.as_mut_ptr(), 260) } as usize;
    check(len > 0 && len < 260, 7);
    let at = name.iter().rposition(|&ch| ch == 92).map_or(0, |i| i + 1);
    check(at > 0 && at + leaf.len() < 260, 8);
    for (out, ch) in name.iter_mut().skip(at).zip(leaf.encode_utf16().chain([0])) {
        *out = ch;
    }
    name
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let source = path("SOURCE.BIN");
        for (action, leaf) in [
            (PROGRESS_CONTINUE, "DONE.BIN"),
            (PROGRESS_CANCEL, "CANCEL.BIN"),
            (PROGRESS_STOP, "STOP.BIN"),
            (PROGRESS_QUIET, "QUIET.BIN"),
        ] {
            let code = 10 + action * 10;
            let target = path(leaf);
            let mut r = Report {
                action,
                calls: 0,
                last: 0,
            };
            let ok = CopyFileExW(
                source.as_ptr(),
                target.as_ptr(),
                Some(progress),
                (&raw mut r).cast(),
                null(),
                COPY_FILE_FAIL_IF_EXISTS,
            );
            let error = GetLastError();
            check(r.calls > 0, code);
            match action {
                PROGRESS_QUIET => check(ok != 0 && r.calls == 1, code + 1),
                PROGRESS_CONTINUE => check(ok != 0 && r.last == LENGTH, code + 1),
                _ => {
                    check(ok == 0 && error == 1235 && r.last > 0, code + 1);
                    if action == PROGRESS_CANCEL {
                        check(GetFileAttributesW(target.as_ptr()) == u32::MAX, code + 2);
                    }
                }
            }
        }
        let cancel = 1;
        let target = path("FLAG.BIN");
        check(
            CopyFileExW(
                source.as_ptr(),
                target.as_ptr(),
                None,
                null_mut(),
                &cancel,
                COPY_FILE_FAIL_IF_EXISTS,
            ) == 0
                && GetLastError() == 1235,
            50,
        );
        check(GetFileAttributesW(target.as_ptr()) == u32::MAX, 51);
        // Check the documented Stop disposition separately, after all other cases.
        check(
            GetFileAttributesW(path("STOP.BIN").as_ptr()) != u32::MAX,
            32,
        );
        ExitProcess(0)
    }
}
