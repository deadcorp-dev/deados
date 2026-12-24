//! Transform feedback capture, named objects and replay through WGL.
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

unsafe fn generate(n: i32, ids: *mut u32, create: bool) {
    if n > 0 && ids.is_null() {
        return invalid();
    }
    // SAFETY: the caller provides n writable names, one per callback.
    current(|c, _| {
        c.gen_feedback_objects(n, create, |i, name| unsafe {
            ids.add(i).write_unaligned(name)
        })
    })
}

pub(super) unsafe extern "system" fn glGenTransformFeedbacks(n: i32, ids: *mut u32) {
    unsafe { generate(n, ids, false) }
}
pub(super) unsafe extern "system" fn glCreateTransformFeedbacks(n: i32, ids: *mut u32) {
    unsafe { generate(n, ids, true) }
}
pub(super) unsafe extern "system" fn glDeleteTransformFeedbacks(n: i32, ids: *const u32) {
    if n > 0 && ids.is_null() {
        return invalid();
    }
    // SAFETY: the caller provides n readable names. Capture them before deletion.
    current(|c, _| c.delete_feedback_objects(n, |i| unsafe { ids.add(i).read_unaligned() }))
}
pub(super) unsafe extern "system" fn glBindTransformFeedback(target: u32, id: u32) {
    current(|c, _| c.bind_feedback_object(target, id))
}
pub(super) unsafe extern "system" fn glIsTransformFeedback(id: u32) -> u8 {
    current(|c, _| c.is_feedback_object(id) as u8)
}
pub(super) unsafe extern "system" fn glPauseTransformFeedback() {
    current(|c, _| c.pause_feedback())
}
pub(super) unsafe extern "system" fn glResumeTransformFeedback() {
    current(|c, _| c.resume_feedback())
}

pub(super) unsafe extern "system" fn glTransformFeedbackBufferBase(
    id: u32,
    index: u32,
    buffer: u32,
) {
    current(|c, _| c.feedback_buffer(id, index, buffer, None))
}
pub(super) unsafe extern "system" fn glTransformFeedbackBufferRange(
    id: u32,
    index: u32,
    buffer: u32,
    offset: isize,
    size: isize,
) {
    current(|c, _| c.feedback_buffer(id, index, buffer, Some((offset, size))))
}

unsafe fn feedback_value<T>(
    id: u32,
    key: u32,
    index: Option<u32>,
    out: *mut T,
    convert: impl FnOnce(i64) -> T,
) {
    if out.is_null() {
        return invalid();
    }
    current(|c, _| {
        if let Some(value) = c.feedback_query(id, key, index, size_of::<T>() == 8) {
            // SAFETY: each query writes exactly one caller-provided integer.
            unsafe { out.write_unaligned(convert(value)) }
        }
    })
}
pub(super) unsafe extern "system" fn glGetTransformFeedbackiv(id: u32, key: u32, out: *mut i32) {
    unsafe { feedback_value(id, key, None, out, |n| n as i32) }
}
pub(super) unsafe extern "system" fn glGetTransformFeedbacki_v(
    id: u32,
    key: u32,
    index: u32,
    out: *mut i32,
) {
    unsafe { feedback_value(id, key, Some(index), out, |n| n as i32) }
}
pub(super) unsafe extern "system" fn glGetTransformFeedbacki64_v(
    id: u32,
    key: u32,
    index: u32,
    out: *mut i64,
) {
    unsafe { feedback_value(id, key, Some(index), out, |n| n) }
}

pub(super) unsafe extern "system" fn glDrawTransformFeedback(mode: u32, id: u32) {
    unsafe { glDrawTransformFeedbackStreamInstanced(mode, id, 0, 1) }
}
pub(super) unsafe extern "system" fn glDrawTransformFeedbackInstanced(
    mode: u32,
    id: u32,
    instances: i32,
) {
    unsafe { glDrawTransformFeedbackStreamInstanced(mode, id, 0, instances) }
}
pub(super) unsafe extern "system" fn glDrawTransformFeedbackStream(
    mode: u32,
    id: u32,
    stream: u32,
) {
    unsafe { glDrawTransformFeedbackStreamInstanced(mode, id, stream, 1) }
}
pub(super) unsafe extern "system" fn glDrawTransformFeedbackStreamInstanced(
    mode: u32,
    id: u32,
    stream: u32,
    instances: i32,
) {
    // SAFETY: as for DrawArraysInstanced, the application owns enabled
    // client arrays and keeps them readable through the draw.
    current(|c, s| unsafe { c.draw_feedback(s, mode, id, stream, instances) })
}
