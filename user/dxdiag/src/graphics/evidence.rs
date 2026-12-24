//! dxdiag runs one test at a time. Sample process-local counters before and
//! after that test, without resetting another renderer's counters or reading logs.
use alloc::{format, string::String};
use win32::{GetModuleHandleW, GetProcAddress, runtime::wide};

type Counter = unsafe extern "system" fn(u32) -> u64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Activity {
    mode: u64,
    pub valid: u64,
    pub rejected: u64,
    pub presents: u64,
    batches: [u64; 2],
    // Retained surfaces use a different transport on both Intel and VirGL.
    frames: [u64; 4],
}

impl Activity {
    pub fn snapshot() -> Option<Self> {
        // The runtime is already loaded by the process's static imports.
        // An older build can still run the tests without this private export.
        unsafe {
            let library = GetModuleHandleW(wide("deados_runtime.dll").as_ptr());
            if library.is_null() {
                return None;
            }
            let ptr = GetProcAddress(library, c"DeadosGraphicsCounter".as_ptr().cast());
            if ptr.is_null() {
                return None;
            }
            let counter = core::mem::transmute::<*const core::ffi::c_void, Counter>(ptr);
            let mode = counter(0);
            (mode <= 2).then(|| Self {
                mode,
                valid: counter(1),
                rejected: counter(2),
                presents: counter(5),
                // Older runtimes return MAX for unknown indices.
                batches: [counter(3), counter(4)],
                frames: [counter(6), counter(7), counter(8), counter(9)],
            })
        }
    }

    pub fn since(self) -> Option<Self> {
        let end = Self::snapshot()?;
        if end.mode != self.mode {
            return None;
        }
        let [valid, rejected] = [
            end.batches[0].checked_sub(self.batches[0])?,
            end.batches[1].checked_sub(self.batches[1])?,
        ];
        let presents = end.presents.checked_sub(self.presents)?;
        let mut frames = [0; 4];
        for (i, value) in frames.iter_mut().enumerate() {
            *value = end.frames[i].checked_sub(self.frames[i])?;
        }
        if frames != [0; 4] {
            // Do not label a mixed interval as a single device path.
            if self.reference()
                || self.frames.contains(&u64::MAX)
                || (valid, rejected, presents) != (0, 0, 0)
                || (self.valid, self.rejected) != (end.valid, end.rejected)
            {
                return None;
            }
            let [_, valid, presents, rejected] = frames;
            return Some(Self {
                mode: 4,
                frames,
                valid,
                presents,
                rejected,
                batches: end.batches,
            });
        }
        if valid != 0 || rejected != 0 || presents != 0 {
            // A VirGL readback is a batch. Never fold Intel tiles into that count.
            if self.mode != 0 || self.batches.contains(&u64::MAX) {
                return None;
            }
            return Some(Self {
                mode: 3,
                frames,
                presents,
                valid,
                rejected,
                batches: end.batches,
            });
        }
        Some(Self {
            frames,
            batches: end.batches,
            mode: self.mode,
            presents,
            valid: end.valid.checked_sub(self.valid)?,
            rejected: end.rejected.checked_sub(self.rejected)?,
        })
    }

    pub fn software(self) -> bool {
        self.mode == 0
    }

    pub fn virgl(self) -> bool {
        self.mode == 3
    }

    pub fn frame_submits(self) -> Option<u64> {
        (self.mode == 4).then_some(self.frames[0])
    }

    pub fn reference(self) -> bool {
        self.mode == 2
    }

    pub fn status(self, rejected: u64) -> &'static str {
        if self.software() {
            return "Software";
        }
        if self.reference() {
            return "CPU reference";
        }
        if let Some(submits) = self.frame_submits() {
            return match (submits, rejected) {
                (0, _) => "No device frame submissions",
                (_, 0) => "Device frames",
                _ => "Device frames with rejections",
            };
        }
        if self.virgl() {
            if self.presents != 0 {
                return if rejected != 0 {
                    "Mixed VirGL and fallback"
                } else if self.valid == 0 {
                    "VirGL presents"
                } else {
                    "VirGL presents and readbacks"
                };
            }
            return match (self.valid, rejected) {
                (0, _) => "VirGL fallback",
                (_, 0) => "VirGL readbacks",
                _ => "Mixed VirGL and fallback",
            };
        }
        match (self.valid, rejected) {
            (0, 0) => "No GPU requests",
            (0, _) => "Software fallback",
            (_, 0) => "GPU readbacks",
            _ => "Mixed GPU and fallback",
        }
    }

    pub fn label(self) -> String {
        match (self.mode, self.valid, self.rejected) {
            (0, ..) => "Software renderer".into(),
            (2, ..) => "CPU reference".into(),
            (4, n, r) => format!(
                "Device frames: {} submits, {n} readbacks, {} presents, {r} rejected",
                self.frames[0], self.presents
            ),
            (3, n, r) if self.presents != 0 => format!(
                "VirGL: {} presents, {n} readbacks, {r} rejected",
                self.presents
            ),
            (3, n, r) => format!("VirGL: {n} batches, {r} rejected"),
            (_, 0, 0) => "No GPU requests".into(),
            (_, 0, n) => format!("Software fallback ({n} rejected)"),
            (_, n, 0) => format!("Intel Gen6 ({n} readbacks)"),
            (_, n, r) => format!("Gen6: {n} readbacks, {r} rejected"),
        }
    }
}
