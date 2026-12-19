//! Retained device frames (deados_abi::graphics::frame). A window drawable
//! with a device records filled triangles and clears instead of
//! rasterizing them. Its CPU planes then lag behind until a read, an
//! unsupported operation or a present brings them back.
//!
//! One process-wide stream carries the commands of every drawable, so a
//! texture's device copy can always be released after the last recorded
//! draw that samples it. WGL serializes all callers; the flag only keeps
//! independent users of the library, such as tests, apart.
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};
use deados_abi::graphics::frame as f;

/// Kernel transport supplied by the platform layer. Every entry reports
/// failure rather than inventing a result.
pub struct FrameApi {
    /// Width and height. Returns a surface handle.
    pub create_surface: fn(u32, u32) -> Option<u32>,
    pub release_surface: fn(u32),
    /// Width, height and level count. Returns a texture handle.
    pub create_texture: fn(u32, u32, u32) -> Option<u32>,
    /// Handle, level and every RGBA8 texel of that level in GL row order.
    pub upload_texture: fn(u32, u32, &[[u8; 4]]) -> bool,
    pub release_texture: fn(u32),
    pub submit: fn(u32, &[u32]) -> bool,
    /// Surface, plane and the whole plane, top row first.
    pub read: fn(u32, u32, &mut [u8]) -> bool,
    pub write: fn(u32, u32, &[u8]) -> bool,
    /// Surface and window: copy the color straight to the window's client.
    pub present: fn(u32, u32) -> Present,
}

/// What a direct present did. After Busy the caller reads the color and
/// presents it itself; Unsupported will not change for this process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Present {
    Shown,
    Busy,
    Unsupported,
}

/// Process totals since start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub presents: u64,
    /// Presents the device showed without a read.
    pub direct: u64,
    pub submits: u64,
    pub triangles: u64,
    pub clears: u64,
    pub reads: u64,
    pub promotions: u64,
    pub demotions: u64,
    pub textures: u64,
    pub failed: bool,
}

pub(crate) const TRIANGLE: usize = 3 * f::VERTEX_WORDS;
pub(crate) type StateWords = [u32; f::STATE_WORDS];

struct Recorder {
    api: Option<&'static FrameApi>,
    failed: bool,
    target: u32,
    stream: Vec<u32>,
    /// Header index of the TRIANGLES command that can still grow.
    open: Option<usize>,
    /// The last STATE of this stream. A new stream must repeat it.
    state: Option<StateWords>,
    /// Texture handles that the pending stream may still sample.
    retired: Vec<u32>,
    stats: FrameStats,
}

struct Global(AtomicBool, UnsafeCell<Recorder>);

// SAFETY: the flag gives one caller at a time exclusive access.
unsafe impl Sync for Global {}

static RECORDER: Global = Global(
    AtomicBool::new(false),
    UnsafeCell::new(Recorder {
        api: None,
        failed: false,
        target: 0,
        stream: Vec::new(),
        open: None,
        state: None,
        retired: Vec::new(),
        stats: FrameStats {
            presents: 0,
            direct: 0,
            submits: 0,
            triangles: 0,
            clears: 0,
            reads: 0,
            promotions: 0,
            demotions: 0,
            textures: 0,
            failed: false,
        },
    }),
);

fn with<T>(f: impl FnOnce(&mut Recorder) -> T) -> T {
    while RECORDER
        .0
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    // SAFETY: exclusive while the flag is held. No callee takes it again:
    // transport functions never call back into the library.
    let value = f(unsafe { &mut *RECORDER.1.get() });
    RECORDER.0.store(false, Ordering::Release);
    value
}

impl Recorder {
    fn reset(&mut self) {
        self.stream.clear();
        self.open = None;
        self.state = None;
    }

    fn release_retired(&mut self) {
        if let Some(api) = self.api {
            for handle in self.retired.drain(..) {
                (api.release_texture)(handle);
            }
        }
    }

    /// Submit, then release textures that only this stream could sample.
    /// After a failure every drawable falls back to the CPU for good.
    fn flush(&mut self) -> bool {
        let Some(api) = self.api else {
            return false;
        };
        let ok =
            !self.failed && (self.stream.is_empty() || (api.submit)(self.target, &self.stream));
        if !self.stream.is_empty() {
            self.stats.submits += 1;
        }
        self.reset();
        self.release_retired();
        if !ok {
            self.failed = true;
            self.stats.failed = true;
        }
        ok
    }

    /// Make room for one command group on target.
    fn room(&mut self, target: u32, words: usize) -> bool {
        if self.failed || self.api.is_none() {
            return false;
        }
        if (self.target != target || self.stream.len() + words > f::MAX_WORDS)
            && !self.stream.is_empty()
            && !self.flush()
        {
            return false;
        }
        self.target = target;
        let spare = f::MAX_WORDS - self.stream.len();
        self.stream.capacity() - self.stream.len() >= words
            || self.stream.try_reserve_exact(spare).is_ok()
    }

    fn set_state(&mut self, state: &StateWords) {
        if self.state.as_ref() != Some(state) {
            self.stream.push(f::STATE | (f::STATE_WORDS as u32) << 8);
            self.stream.extend_from_slice(state);
            self.state = Some(*state);
            self.open = None;
        }
    }

    fn triangle(&mut self, words: &[u32; TRIANGLE]) {
        match self.open {
            Some(at) => self.stream[at] += (TRIANGLE as u32) << 8,
            None => {
                self.open = Some(self.stream.len());
                self.stream.push(f::TRIANGLES | (TRIANGLE as u32) << 8);
            }
        }
        self.stream.extend_from_slice(words);
        self.stats.triangles += 1;
    }
}

pub(crate) fn install(api: &'static FrameApi) {
    with(|r| {
        r.api.get_or_insert(api);
    })
}

/// Append one state and its triangles to target's stream.
pub(crate) fn record(target: u32, state: &StateWords, triangles: &[[u32; TRIANGLE]]) -> bool {
    with(|r| {
        if !r.room(target, 2 + f::STATE_WORDS + TRIANGLE * triangles.len()) {
            return false;
        }
        r.set_state(state);
        for t in triangles {
            r.triangle(t);
        }
        true
    })
}

/// Clear whole planes. Buffers: 1 color, 2 depth.
pub(crate) fn clear(target: u32, buffers: u32, color: [f32; 4], depth: f64) -> bool {
    with(|r| {
        if !r.room(target, 8) {
            return false;
        }
        let depth = depth.to_bits();
        let [cr, cg, cb, ca] = color.map(f32::to_bits);
        let words = [buffers, cr, cg, cb, ca, depth as u32, (depth >> 32) as u32];
        r.stream.push(f::CLEAR | 7 << 8);
        r.stream.extend_from_slice(&words);
        r.open = None;
        r.stats.clears += 1;
        true
    })
}

/// Submit every recorded command and release textures retired meanwhile.
pub fn flush_device() -> bool {
    with(|r| r.api.is_none() || r.flush())
}

/// Drop commands for a surface that is about to be released.
pub(crate) fn discard(target: u32) {
    with(|r| {
        if r.target == target {
            r.reset();
            r.release_retired();
        }
    })
}

pub fn frame_stats() -> FrameStats {
    with(|r| r.stats)
}

pub(crate) fn count(f: impl FnOnce(&mut FrameStats)) {
    with(|r| f(&mut r.stats))
}

/// A texture's device copy. Dropping it releases the handle once no
/// recorded command can still sample it.
pub(crate) struct DeviceTexture {
    pub handle: u32,
    pub levels: u32,
}

impl Drop for DeviceTexture {
    fn drop(&mut self) {
        let handle = self.handle;
        with(|r| {
            let Some(api) = r.api else {
                return;
            };
            if r.stream.is_empty() {
                (api.release_texture)(handle);
            } else if r.retired.try_reserve(1).is_ok() {
                r.retired.push(handle);
            } else {
                r.flush();
                (api.release_texture)(handle);
            }
        })
    }
}

/// Create and fill a device texture from complete levels, largest first.
pub(crate) fn create_texture(size: [usize; 2], levels: &[&[[u8; 4]]]) -> Option<DeviceTexture> {
    let api = with(|r| r.api.filter(|_| !r.failed))?;
    let [w, h] = size.map(|n| n as u32);
    let handle = (api.create_texture)(w, h, levels.len() as u32).filter(|&h| h != 0)?;
    let texture = DeviceTexture {
        handle,
        levels: levels.len() as u32,
    };
    for (i, pixels) in levels.iter().enumerate() {
        let (lw, lh) = ((size[0] >> i).max(1), (size[1] >> i).max(1));
        if pixels.len() != lw * lh || !(api.upload_texture)(handle, i as u32, pixels) {
            return None;
        }
    }
    count(|s| s.textures += 1);
    Some(texture)
}

/// Plain values whose bytes the kernel reads and writes directly.
pub(crate) trait Plain: Copy {}
impl Plain for u32 {}
impl Plain for f32 {}

pub(crate) fn bytes<T: Plain>(v: &[T]) -> &[u8] {
    // SAFETY: u32 and f32 have no padding and any byte is initialized.
    unsafe { core::slice::from_raw_parts(v.as_ptr().cast(), core::mem::size_of_val(v)) }
}

pub(crate) fn bytes_mut<T: Plain>(v: &mut [T]) -> &mut [u8] {
    // SAFETY: as above. Every bit pattern is a valid u32 or f32.
    unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast(), core::mem::size_of_val(v)) }
}

/// Forget the transport and every recorded command between tests.
#[cfg(test)]
pub(crate) fn reset() {
    with(|r| {
        r.reset();
        r.retired.clear();
        r.api = None;
        r.failed = false;
        r.stats = FrameStats::default();
    })
}
