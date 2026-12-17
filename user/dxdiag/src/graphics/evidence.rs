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
            })
        }
    }

    pub fn since(self) -> Option<Self> {
        let end = Self::snapshot()?;
        if end.mode != self.mode {
            return None;
        }
        Some(Self {
            mode: self.mode,
            valid: end.valid.checked_sub(self.valid)?,
            rejected: end.rejected.checked_sub(self.rejected)?,
        })
    }

    pub fn software(self) -> bool {
        self.mode == 0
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
            (_, 0, 0) => "No GPU requests".into(),
            (_, 0, n) => format!("Software fallback ({n} rejected)"),
            (_, n, 0) => format!("Intel Gen6 ({n} readbacks)"),
            (_, n, r) => format!("Gen6: {n} readbacks, {r} rejected"),
        }
    }
}
