//! C scope handling adapted from Wine's AMD64 __C_specific_handler.
// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright 1999, 2005, 2019, 2024 Alexandre Julliard
// Copyright 2021 Martin Storsjö
// Wine 4e9b98f157d13c5a8c86a0eeaf239e1f25553018, dlls/ntdll/unwind.c.
// Original LGPL-2.1-or-later; GPL election under section 3. See licenses/wine.
// DeadOS changes: checked table/RVA access, bounded tables, Rust callbacks;
// retain the authored AMD64 fixture's signed exception-code return value.
use core::ffi::c_void;
use deados_bindings::{Context, DispatcherContext, ExceptionPointers, ExceptionRecord, ScopeRecord};

fn invalid() -> ! {
    unsafe { crate::ExitProcess(0xc00000ff) }
}
fn address(base: u64, rva: u32) -> u64 {
    base.checked_add(u64::from(rva)).unwrap_or_else(|| invalid())
}
fn contains(base: u64, scope: &ScopeRecord, pc: u64) -> bool {
    if scope.begin >= scope.end {
        invalid();
    }
    (address(base, scope.begin)..address(base, scope.end)).contains(&pc)
}

#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn __C_specific_handler(
    record: *mut ExceptionRecord,
    frame: u64,
    context: *mut Context,
    dispatcher: *mut DispatcherContext,
) -> i32 {
    unsafe {
        if record.is_null() || context.is_null() || dispatcher.is_null() {
            invalid();
        }
        let dispatch = &mut *dispatcher;
        if dispatch.handler_data.is_null() {
            invalid();
        }
        let count = dispatch.handler_data.cast::<u32>().read_unaligned();
        if count > 256 || dispatch.scope_index > count {
            invalid();
        }
        let table = dispatch.handler_data.cast::<u8>().add(4).cast::<ScopeRecord>();
        let base = dispatch.image_base;
        let pc = dispatch.control_pc;
        if (*record).flags & (2 | 4) != 0 {
            for index in dispatch.scope_index..count {
                let scope = table.add(index as usize).read_unaligned();
                if !contains(base, &scope, pc) || scope.jump != 0 {
                    continue;
                }
                if (*record).flags & 0x20 != 0 && contains(base, &scope, dispatch.target_ip) {
                    break;
                }
                dispatch.scope_index = index + 1;
                let finally: unsafe extern "system" fn(u8, u64) =
                    core::mem::transmute(address(base, scope.handler));
                finally(1, frame);
            }
        } else {
            for index in dispatch.scope_index..count {
                let scope = table.add(index as usize).read_unaligned();
                if !contains(base, &scope, pc) || scope.jump == 0 {
                    continue;
                }
                if scope.handler != 1 {
                    let filter: unsafe extern "system" fn(*mut ExceptionPointers, u64) -> i32 =
                        core::mem::transmute(address(base, scope.handler));
                    let mut pointers = ExceptionPointers { record, context };
                    match filter(&mut pointers, frame) {
                        result if result < 0 => return 0,
                        0 => continue,
                        _ => {}
                    }
                }
                deados_bindings::RtlUnwindEx(
                    frame as *mut c_void,
                    address(base, scope.jump) as *mut c_void,
                    record,
                    (*record).code as i32 as isize as *mut c_void,
                    dispatch.context_record,
                    dispatch.history_table,
                );
            }
        }
        1 // ExceptionContinueSearch
    }
}
