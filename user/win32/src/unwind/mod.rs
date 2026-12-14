//! AMD64 context capture, mapped-image lookup and real version-1 virtual unwind.
//! Contracts: public Win32 CONTEXT/RUNTIME_FUNCTION and x64 unwind documentation.
use crate::modules;
use core::{ffi::c_void, ptr, slice};
use deados_bindings::{Context, NonvolatileContextPointers, RuntimeFunction};
use deados_pe::unwind::{Entry, Info, Operation, Tail};
const RSP: usize = 4;
mod dispatch;
mod dynamic;
pub use dispatch::{RtlRestoreContext, RtlUnwindEx};
#[unsafe(naked)]
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlCaptureContext(_: *mut Context) {
    core::arch::naked_asm!(include_str!("capture.S"));
}
fn invalid() -> ! {
    // This profile has no user exception-raising dispatcher yet. Unsupported
    // or malformed unwind metadata fails explicitly, never as a successful walk.
    unsafe {
        crate::ntdll::NtTerminateProcess(usize::MAX, 0xc00000ffu32 as i32);
    }
    loop {
        core::hint::spin_loop();
    }
}
fn add(base: u64, offset: u64) -> u64 {
    base.checked_add(offset).unwrap_or_else(|| invalid())
}
unsafe fn bytes<'a>(base: u64, rva: u32, length: usize) -> &'a [u8] {
    let address = add(base, u64::from(rva));
    add(address, length as u64);
    // Like the public API, caller-supplied virtual images and metadata must be
    // readable for the call. They need not be statically registered modules.
    unsafe { slice::from_raw_parts(address as *const u8, length) }
}
unsafe fn info<'a>(base: u64, rva: u32) -> Info<'a> {
    if rva & 3 != 0 {
        invalid();
    }
    let count = Info::bytes_needed(unsafe { bytes(base, rva, 4) }).unwrap_or_else(|_| invalid());
    Info::parse(unsafe { bytes(base, rva, count) }).unwrap_or_else(|_| invalid())
}
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlLookupFunctionEntry(
    pc: u64,
    image_base: *mut u64,
    _history: *mut c_void,
) -> *mut RuntimeFunction {
    let base = modules::request(deados_abi::ModuleRequest {
        operation: 11,
        name: pc,
        ..deados_abi::ModuleRequest::default()
    })
    .unwrap_or_else(|_| invalid()) as u64;
    if base == 0 {
        if let Some((origin, function)) = dynamic::find(pc) {
            if !image_base.is_null() {
                unsafe { image_base.write(origin) };
            }
            return function;
        }
        return ptr::null_mut();
    }
    if !image_base.is_null() {
        unsafe { image_base.write(base) };
    }
    let Some(directory) = modules::directory(base as usize, 3).unwrap_or_else(|_| invalid()) else {
        return ptr::null_mut();
    };
    let table =
        unsafe { modules::mapped_bytes(base as usize, directory.rva, directory.bytes as usize) }
            .unwrap_or_else(|| invalid());
    match deados_pe::unwind::find_mapped(table, (pc - base) as u32).unwrap_or_else(|_| invalid()) {
        Some((index, _)) => {
            add(add(base, u64::from(directory.rva)), index as u64 * 12) as *mut RuntimeFunction
        }
        None => ptr::null_mut(),
    }
}
unsafe fn integer(
    context: &mut Context,
    pointers: *mut NonvolatileContextPointers,
    register: u8,
    address: u64,
) {
    let register = usize::from(register);
    context.gpr[register] = unsafe { (address as *const u64).read_unaligned() };
    if !pointers.is_null() {
        unsafe { (*pointers).integer[register] = address as *mut u64 };
    }
}
unsafe fn xmm(
    context: &mut Context,
    pointers: *mut NonvolatileContextPointers,
    register: u8,
    address: u64,
) {
    let at = 160 + usize::from(register) * 16;
    let value = unsafe { (address as *const [u8; 16]).read_unaligned() };
    context.float[at..at + 16].copy_from_slice(&value);
    if !pointers.is_null() {
        unsafe { (*pointers).float[usize::from(register)] = address as *mut u8 };
    }
}
struct Epilog {
    stack: u64,
    pops: [u8; 16],
    count: usize,
}
fn signed(base: u64, displacement: i64) -> u64 {
    base.checked_add_signed(displacement)
        .unwrap_or_else(|| invalid())
}
fn u32_at(code: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(code.get(at..at + 4)?.try_into().ok()?))
}
fn epilog(
    code: &[u8],
    context: &Context,
    frame_register: u8,
    pc: u64,
    begin: u64,
    end: u64,
) -> Option<Epilog> {
    let mut result = Epilog {
        stack: context.gpr[RSP],
        pops: [0; 16],
        count: 0,
    };
    let mut at = 0;
    if code.get(..3) == Some(&[0x48, 0x83, 0xc4]) {
        result.stack = signed(result.stack, i64::from(*code.get(3)? as i8));
        at = 4;
    } else if code.get(..3) == Some(&[0x48, 0x81, 0xc4]) {
        result.stack = signed(result.stack, i64::from(u32_at(code, 3)? as i32));
        at = 7;
    } else if code.first().is_some_and(|rex| rex & 0xfc == 0x48) && code.get(1) == Some(&0x8d) {
        let rex = code[0];
        let modrm = *code.get(2)?;
        let mode = modrm >> 6;
        if modrm & 0x38 != 0x20 || !matches!(mode, 1 | 2) {
            return None;
        }
        let mut register = (modrm & 7) | ((rex & 1) << 3);
        at = 3;
        if modrm & 7 == 4 {
            let sib = *code.get(at)?;
            at += 1;
            if sib & 0x38 != 0x20 || rex & 2 != 0 {
                return None;
            }
            register = (sib & 7) | ((rex & 1) << 3);
        }
        if frame_register == 0 || register != frame_register {
            return None;
        }
        let displacement = if mode == 1 {
            let v = i64::from(*code.get(at)? as i8);
            at += 1;
            v
        } else {
            let v = i64::from(u32_at(code, at)? as i32);
            at += 4;
            v
        };
        result.stack = signed(context.gpr[usize::from(register)], displacement);
    }
    loop {
        let mut rex = 0;
        if code.get(at).is_some_and(|byte| byte & 0xf0 == 0x40) {
            rex = code[at];
            at += 1;
        }
        let byte = *code.get(at)?;
        if (0x58..=0x5f).contains(&byte) {
            if result.count == 16 {
                return None;
            }
            let register = (byte - 0x58) | ((rex & 1) << 3);
            if register == 4 {
                return None;
            }
            result.pops[result.count] = register;
            result.count += 1;
            at += 1;
            continue;
        }
        match byte {
            0xc3 => return Some(result),
            0xc2 => {
                // Native x64 virtual unwind recognizes RET imm16 but advances
                // past the return address only, unlike executing that RET.
                code.get(at + 1..at + 3)?;
                return Some(result);
            }
            0xf3 if rex == 0 && code.get(at + 1) == Some(&0xc3) => return Some(result),
            0xe9 | 0xeb if rex == 0 => {
                let (length, offset) = if byte == 0xe9 {
                    (5, i64::from(u32_at(code, at + 1)? as i32))
                } else {
                    (2, i64::from(*code.get(at + 1)? as i8))
                };
                let target = signed(add(pc, (at + length) as u64), offset);
                return (target < begin || target >= end).then_some(result);
            }
            0xff => {
                let modrm = *code.get(at + 1)?;
                if modrm & 0x38 != 0x20 {
                    return None;
                }
                if modrm >> 6 == 3 {
                    return (rex & 8 != 0).then_some(result);
                }
                if modrm >> 6 != 0 {
                    return None;
                }
                let mut length = 2;
                if modrm & 7 == 5 {
                    length += 4;
                }
                if modrm & 7 == 4 {
                    let sib = *code.get(at + 2)?;
                    length += 1;
                    if sib & 7 == 5 {
                        length += 4;
                    }
                }
                code.get(at..at + length)?;
                return Some(result);
            }
            _ => return None,
        }
    }
}
/// Walk a genuine x64 frame. No application-name or import-success special case.
#[cfg_attr(feature = "exports", unsafe(no_mangle))]
pub unsafe extern "system" fn RtlVirtualUnwind(
    handler_type: u32,
    image_base: u64,
    pc: u64,
    function: *const RuntimeFunction,
    context: *mut Context,
    handler_data: *mut *mut c_void,
    establisher: *mut u64,
    pointers: *mut NonvolatileContextPointers,
) -> *mut c_void {
    if context.is_null() || function.is_null() || establisher.is_null() || handler_type & !7 != 0 {
        invalid();
    }
    let context = unsafe { &mut *context };
    let raw = unsafe { function.read_unaligned() };
    let mut entry = Entry {
        begin: raw.begin,
        end: raw.end,
        unwind: raw.unwind,
    };
    if entry.begin >= entry.end
        || pc < add(image_base, u64::from(entry.begin))
        || pc >= add(image_base, u64::from(entry.end))
    {
        invalid();
    }
    let first = unsafe { info(image_base, entry.unwind) };
    let offset = (pc - image_base - u64::from(entry.begin)) as u32;
    let frame_set = offset >= u32::from(first.prolog)
        || first.codes().any(|code| {
            code.is_ok_and(|code| {
                code.operation == Operation::SetFrame && u32::from(code.offset) <= offset
            })
        });
    let frame = if first.frame_register != 0 && frame_set {
        context.gpr[usize::from(first.frame_register)]
            .checked_sub(u64::from(first.frame_offset) * 16)
            .unwrap_or_else(|| invalid())
    } else {
        context.gpr[RSP]
    };
    unsafe { establisher.write(frame) };
    if offset >= u32::from(first.prolog) {
        let remaining = (add(image_base, u64::from(entry.end)) - pc).min(256) as usize;
        let code = unsafe { slice::from_raw_parts(pc as *const u8, remaining) };
        if let Some(plan) = epilog(
            code,
            context,
            first.frame_register,
            pc,
            add(image_base, u64::from(entry.begin)),
            add(image_base, u64::from(entry.end)),
        ) {
            context.gpr[RSP] = plan.stack;
            for &register in &plan.pops[..plan.count] {
                unsafe { integer(context, pointers, register, context.gpr[RSP]) };
                context.gpr[RSP] = add(context.gpr[RSP], 8);
            }
            context.rip = unsafe { (context.gpr[RSP] as *const u64).read_unaligned() };
            context.gpr[RSP] = add(context.gpr[RSP], 8);
            return ptr::null_mut();
        }
    }
    let mut machine_frame = false;
    for depth in 0..32 {
        let current = unsafe { info(image_base, entry.unwind) };
        if current.frame_register != first.frame_register
            || current.frame_offset != first.frame_offset
        {
            invalid();
        }
        for code in current.codes() {
            let code = code.unwrap_or_else(|_| invalid());
            if depth == 0 && u32::from(code.offset) > offset {
                continue;
            }
            match code.operation {
                Operation::Push(register) => {
                    if register == 4 {
                        invalid();
                    }
                    unsafe { integer(context, pointers, register, context.gpr[RSP]) };
                    context.gpr[RSP] = add(context.gpr[RSP], 8);
                }
                Operation::Allocate(bytes) => {
                    context.gpr[RSP] = add(context.gpr[RSP], u64::from(bytes))
                }
                Operation::SetFrame => context.gpr[RSP] = frame,
                Operation::Save { register, offset } => unsafe {
                    integer(context, pointers, register, add(frame, u64::from(offset)))
                },
                Operation::SaveFar { register, offset } => unsafe {
                    // The native x64 API restores this register but leaves its
                    // optional pointer slot untouched for the FAR encoding.
                    integer(
                        context,
                        ptr::null_mut(),
                        register,
                        add(frame, u64::from(offset)),
                    )
                },
                Operation::SaveXmm { register, offset } => unsafe {
                    xmm(context, pointers, register, add(frame, u64::from(offset)))
                },
                Operation::MachineFrame { error_code } => {
                    let address = add(context.gpr[RSP], if error_code { 8 } else { 0 });
                    context.rip = unsafe { (address as *const u64).read_unaligned() };
                    context.gpr[RSP] = unsafe { (add(address, 24) as *const u64).read_unaligned() };
                    machine_frame = true;
                }
                // Version-2 epilogue locations; the epilogue check above
                // recognizes epilogues from their instructions.
                Operation::Epilog => {}
            }
        }
        if let Tail::Chain(parent) = current.tail {
            entry = parent;
            continue;
        }
        if !machine_frame {
            context.rip = unsafe { (context.gpr[RSP] as *const u64).read_unaligned() };
            context.gpr[RSP] = add(context.gpr[RSP], 8);
        }
        if offset >= u32::from(first.prolog) && u32::from(current.flags) & handler_type != 0 {
            if let Tail::Handler(handler) = current.tail {
                if !handler_data.is_null() {
                    unsafe {
                        handler_data.write(add(
                            add(image_base, u64::from(entry.unwind)),
                            current.tail_offset as u64 + 4,
                        ) as *mut c_void)
                    };
                }
                return add(image_base, u64::from(handler)) as *mut c_void;
            }
        }
        return ptr::null_mut();
    }
    invalid()
}
