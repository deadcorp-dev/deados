//! Keep one immutable texture window per process. A miss still uses the
//! original inline protocol. Only repeated windows warrant a kernel loan.
use core::{
    cell::UnsafeCell,
    sync::atomic::{AtomicBool, Ordering},
};
use deados_abi::{LabRenderScene, graphics as op};

struct Cache {
    texels: [u32; 256],
    seen: bool,
    handle: u32,
    disabled: bool,
}

impl Cache {
    const fn new() -> Self {
        Self {
            texels: [0; 256],
            seen: false,
            handle: 0,
            disabled: false,
        }
    }

    fn lookup(
        &mut self,
        source: &[u32; 256],
        mut call: impl FnMut(u64, &[u32]) -> Result<u32, i32>,
    ) -> Option<u32> {
        if self.disabled {
            return None;
        }
        if !self.seen || self.texels != *source {
            if self.handle != 0 && call(op::RELEASE_TEXTURE_WINDOW, &[self.handle]).is_err() {
                self.disabled = true;
                return None;
            }
            self.handle = 0;
            self.texels = *source;
            self.seen = true;
            return None;
        }
        if self.handle == 0 {
            let ptr = source.as_ptr() as u64;
            match call(op::CREATE_TEXTURE_WINDOW, &[ptr as u32, (ptr >> 32) as u32]) {
                Ok(id) if id != 0 => self.handle = id,
                _ => {
                    // Older kernels only know inline tiles.
                    self.disabled = true;
                    return None;
                }
            }
        }
        Some(self.handle)
    }
}

struct Shared {
    busy: AtomicBool,
    cache: UnsafeCell<Cache>,
}

// SAFETY: the successful acquire is the only access to cache. Competing
// and reentrant callers use independent inline tiles and never wait.
unsafe impl Sync for Shared {}
static SHARED: Shared = Shared {
    busy: AtomicBool::new(false),
    cache: UnsafeCell::new(Cache::new()),
};

pub(super) fn submit<const N: usize>(
    source: &[u32; 256],
    tag: u64,
    frame: &mut LabRenderScene<N>,
) -> Option<u64> {
    SHARED
        .busy
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .ok()?;
    // SAFETY: hold the exclusive loan through the synchronous draw so a
    // different thread cannot release the handle between lookup and use.
    let cache = unsafe { &mut *SHARED.cache.get() };
    let result = cache.lookup(source, crate::d3dkmt::call).map(|id| {
        let ptr = frame as *mut _ as u64;
        let words = [
            tag as u32,
            (tag >> 32) as u32,
            ptr as u32,
            (ptr >> 32) as u32,
            size_of::<LabRenderScene<N>>() as u32,
            id,
        ];
        // Never retry a draw after submission. Preserve normal retirement.
        crate::d3dkmt::call(op::RENDER_TEXTURE_WINDOW, &words)
            .map(u64::from)
            .unwrap_or(u64::MAX)
    });
    SHARED.busy.store(false, Ordering::Release);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_repeated_windows_upload_and_replacement_releases() {
        let mut c = Cache::new();
        let mut source = [0; 256];
        assert_eq!(c.lookup(&source, |_, _| unreachable!()), None);
        assert_eq!(
            c.lookup(&source, |code, args| {
                assert_eq!(code, op::CREATE_TEXTURE_WINDOW);
                assert_eq!(args.len(), 2);
                Ok(17)
            }),
            Some(17)
        );
        assert_eq!(c.lookup(&source, |_, _| unreachable!()), Some(17));
        source[255] = 9;
        assert_eq!(
            c.lookup(&source, |code, args| {
                assert_eq!(code, op::RELEASE_TEXTURE_WINDOW);
                assert_eq!(args, [17]);
                Ok(0)
            }),
            None
        );
        assert_eq!(c.lookup(&source, |_, _| Err(-1)), None);
        assert_eq!(c.lookup(&source, |_, _| unreachable!()), None);
    }
}
