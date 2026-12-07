//! Shared Shell resource strings and positional formatting.
use crate::*;
use alloc::vec::Vec;
use core::ptr;

pub(crate) fn terminated(mut text: Vec<u16>) -> Vec<u16> {
    text.push(0);
    text
}
pub(crate) unsafe fn resource_text(instance: Handle, id: u32) -> Result<Vec<u16>, u32> {
    let mut pointer = ptr::null::<u16>();
    let count = unsafe { LoadStringW(instance, id, (&raw mut pointer).cast(), 0) };
    if count <= 0 || pointer.is_null() {
        return Err(unsafe { GetLastError() });
    }
    Ok(unsafe { core::slice::from_raw_parts(pointer, count as usize) }.to_vec())
}
pub(crate) fn substitute(template: &[u16], values: &[&[u16]]) -> Vec<u16> {
    let mut result = Vec::new();
    let mut at = 0;
    while at < template.len() {
        if template[at] == 37 && at + 1 < template.len() {
            let next = template[at + 1];
            if (49..=57).contains(&next) {
                if let Some(value) = values.get((next - 49) as usize) {
                    result.extend_from_slice(value);
                    at += 2;
                    continue;
                }
            } else if next == 37 {
                result.push(37);
                at += 2;
                continue;
            }
        }
        result.push(template[at]);
        at += 1;
    }
    terminated(result)
}
