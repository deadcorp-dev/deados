//! Process-local counts of synchronous Gen6 tiles and VirGL batches. Count at the transport
//! boundary, before the optional once-per-operation debug messages. The
//! renderers may discard a whole draw after one or more valid readbacks.
use core::sync::atomic::{AtomicU64, Ordering};

static BATCHES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(crate) fn report_batch(accepted: bool) {
    BATCHES[usize::from(!accepted)].fetch_add(1, Ordering::Relaxed);
}

static PRESENTS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn report_present() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

static VALID: AtomicU64 = AtomicU64::new(0);
static REJECTED: AtomicU64 = AtomicU64::new(0);

#[cfg(not(any(feature = "gen6-coverage", feature = "reference-coverage")))]
pub(super) fn available() -> bool {
    use deados_abi::graphics as op;
    cfg!(target_arch = "x86_64") && crate::d3dkmt::call(op::TILE_VERSION, &[]) == Ok(op::TILE_V1)
}

/// Private runtime diagnostic. No external records or caller-owned pointers.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
#[allow(non_snake_case)]
pub extern "system" fn DeadosGraphicsCounter(index: u32) -> u64 {
    match index {
        0 if cfg!(feature = "reference-coverage") => 2,
        0 if cfg!(feature = "gen6-coverage") => 1,
        #[cfg(not(any(feature = "gen6-coverage", feature = "reference-coverage")))]
        0 if available() => 1,
        0 => 0,
        1 => VALID.load(Ordering::Relaxed),
        2 => REJECTED.load(Ordering::Relaxed),
        3 | 4 => BATCHES[(index - 3) as usize].load(Ordering::Relaxed),
        5 => PRESENTS.load(Ordering::Relaxed),
        6..=9 => super::super::frame::counters::get(index - 6),
        _ => u64::MAX,
    }
}

#[cfg(all(target_arch = "x86_64", not(feature = "reference-coverage")))]
pub(super) mod hardware {
    use super::*;

    // Every early return after submission counts as a rejection, including
    // incorrect sizes, sequence numbers and malformed pixel payloads.
    #[derive(Default)]
    pub(crate) struct Request(bool);
    impl Request {
        pub(crate) fn accepted(mut self) {
            self.0 = true;
        }
    }
    impl Drop for Request {
        fn drop(&mut self) {
            let counter = if self.0 { &VALID } else { &REJECTED };
            counter.fetch_add(1, Ordering::Relaxed);
        }
    }
}
