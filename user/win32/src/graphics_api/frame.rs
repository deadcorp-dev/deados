//! Kernel transport for softgl's retained device frames. The kernel owns
//! the device objects and validates every handle and stream.
use deados_abi::graphics::frame as op;
use deados_softgl::{FrameApi, Present};

pub(super) fn available() -> bool {
    !cfg!(any(
        feature = "reference-coverage",
        feature = "gen6-coverage"
    )) && crate::d3dkmt::call(op::LIMITS, &[]) == Ok(op::MAX_SIDE)
}

fn pointer<T>(p: *const T) -> [u32; 2] {
    let p = p as u64;
    [p as u32, (p >> 32) as u32]
}

fn handle(code: u64, words: &[u32]) -> Option<u32> {
    crate::d3dkmt::call(code, words).ok().filter(|&h| h != 0)
}

fn plane(code: u64, surface: u32, plane: u32, at: *const u8, bytes: usize) -> bool {
    let [lo, hi] = pointer(at);
    let Ok(n) = u32::try_from(bytes) else {
        return false;
    };
    crate::d3dkmt::call(code, &[surface, plane, lo, hi, n]) == Ok(n)
}

pub(super) static API: FrameApi = FrameApi {
    create_surface: |w, h| handle(op::CREATE_SURFACE, &[w, h]),
    release_surface: |s| {
        let _ = crate::d3dkmt::call(op::RELEASE_SURFACE, &[s]);
    },
    create_texture: |w, h, levels| handle(op::CREATE_TEXTURE, &[w, h, levels]),
    upload_texture: |t, level, pixels| {
        let [lo, hi] = pointer(pixels.as_ptr());
        crate::d3dkmt::call(op::UPLOAD_TEXTURE, &[t, level, lo, hi]).is_ok()
    },
    release_texture: |t| {
        let _ = crate::d3dkmt::call(op::RELEASE_TEXTURE, &[t]);
    },
    submit: |s, words| {
        let [lo, hi] = pointer(words.as_ptr());
        crate::d3dkmt::call(op::SUBMIT, &[s, lo, hi, words.len() as u32]).is_ok()
    },
    read: |s, p, bytes| plane(op::READ, s, p, bytes.as_ptr(), bytes.len()),
    write: |s, p, bytes| plane(op::WRITE, s, p, bytes.as_ptr(), bytes.len()),
    present: |s, window| match crate::d3dkmt::call(op::PRESENT, &[s, window]) {
        Ok(_) => Present::Shown,
        // STATUS_NOT_SUPPORTED: this display never presents frames.
        Err(status) if status as u32 == 0xc000_00bb => Present::Unsupported,
        Err(_) => Present::Busy,
    },
};
