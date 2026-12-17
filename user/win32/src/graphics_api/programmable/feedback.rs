//! GL 3.0 transform feedback through WGL.
use super::*;

pub(super) unsafe extern "system" fn glTransformFeedbackVaryings(
    program: u32,
    count: i32,
    names: *const *const u8,
    mode: u32,
) {
    if count > 0 && names.is_null() {
        return invalid();
    }
    // SAFETY: the caller supplies count pointers to terminated identifiers.
    // The program copies each string before returning.
    run(|p| {
        p.feedback_varyings(program, count, mode, |i| unsafe {
            identifier(names.add(i).read_unaligned())
        })
    })
}

pub(super) unsafe extern "system" fn glGetTransformFeedbackVarying(
    program: u32,
    index: u32,
    capacity: i32,
    length: *mut i32,
    size: *mut i32,
    ty: *mut u32,
    name: *mut u8,
) {
    run(|p| {
        let (key, n, t) = p.feedback_varying(program, index)?;
        // SAFETY: optional outputs each hold one integer. write checks
        // the name capacity and accepts a null length pointer.
        unsafe {
            write(key.as_bytes(), capacity, length, name)?;
            if !size.is_null() {
                size.write_unaligned(n);
            }
            if !ty.is_null() {
                ty.write_unaligned(t);
            }
        }
        Ok(())
    })
}

pub(super) unsafe extern "system" fn glBeginTransformFeedback(mode: u32) {
    current(|c, _| c.begin_feedback(mode))
}

pub(super) unsafe extern "system" fn glEndTransformFeedback() {
    current(|c, _| c.end_feedback())
}
