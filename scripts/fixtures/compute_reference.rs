//! Windows SDK WARP reference for the same public D3D11 calls as DevLink.
extern crate alloc;
extern crate self as win32;
pub type Handle = *mut core::ffi::c_void;
#[path = "../../user/triangle/src/compute_cases.rs"]
mod compute_cases;
#[path = "../../user/triangle/src/compute_compare.rs"]
mod compute_compare;

fn main() -> Result<(), String> {
    compute_compare::compare(true, |case| {
        println!("{} matched", case.name());
        assert!(case.requests() > 0);
        Ok(())
    })
}
