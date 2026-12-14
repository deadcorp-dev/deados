//! User-mode exception records, contexts and dispatcher frames.
//!
//! A synchronous fault or a raise service becomes an EXCEPTION_RECORD and a
//! CONTEXT on the thread's own stack, and the thread resumes at ntdll's
//! KiUserExceptionDispatcher, which searches frame-based (x86) or table-based
//! (x64) handlers in user mode. NtContinue and NtRaiseException complete it.
//!
//! Layouts are the public winnt.h CONTEXT and EXCEPTION_RECORD for AMD64 and
//! i386. The frames follow the Windows kernel-to-ntdll handoff: on x64 RSP
//! addresses the CONTEXT and the record follows at +0x4F0; on x86 the stack
//! holds the record and context pointers, followed by both structures.

/// KGDT64 user selectors (RPL 3): 64-bit code, 32-bit code, data, 32-bit TEB.
pub const USER_CODE: u64 = 0x33;
pub const COMPAT_CODE: u64 = 0x23;
pub const USER_DATA: u64 = 0x2b;
pub const COMPAT_TEB: u64 = 0x53;

pub const STATUS_ACCESS_VIOLATION: u32 = 0xc000_0005;
pub const STATUS_IN_PAGE_ERROR: u32 = 0xc000_0006;
pub const STATUS_INVALID_PARAMETER: u32 = 0xc000_000d;
pub const STATUS_STACK_BUFFER_OVERRUN: u32 = 0xc000_0409;
/// __fastfail: the NT fast-fail vector terminates without exception dispatch.
pub const FAST_FAIL_VECTOR: u64 = 0x29;
pub const MAXIMUM_PARAMETERS: usize = 15;
/// EFLAGS a thread may set through a context: the arithmetic flags, TF, DF,
/// OF, AC and ID. IF is forced on; IOPL, NT, RF and VM are never accepted.
pub const USER_FLAGS: u64 = 0x0000_0000_0024_0dd5;

/// User register state in AMD64 CONTEXT integer order: Rax, Rcx, Rdx, Rbx,
/// Rsp, Rbp, Rsi, Rdi, R8..R15. A 32-bit thread uses the low halves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registers {
    pub gpr: [u64; 16],
    pub rip: u64,
    pub flags: u64,
    pub cs: u64,
    pub ss: u64,
    pub fx: [u8; 512],
}
pub const RSP: usize = 4;
impl Registers {
    pub fn compat(&self) -> bool {
        self.cs == COMPAT_CODE
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub code: u32,
    pub flags: u32,
    pub nested: u64,
    pub address: u64,
    pub count: u32,
    pub information: [u64; MAXIMUM_PARAMETERS],
}
impl Record {
    pub fn new(code: u32, address: u64, information: &[u64]) -> Self {
        let mut record = Self {
            code,
            flags: 0,
            nested: 0,
            address,
            count: information.len() as u32,
            information: [0; MAXIMUM_PARAMETERS],
        };
        record.information[..information.len()].copy_from_slice(information);
        record
    }
}

/// AMD64 CONTEXT: P1Home..P6Home, flags, MXCSR, selectors, EFLAGS, debug
/// registers, Rax..R15, Rip, the FXSAVE image and vector state.
pub mod amd64 {
    pub const SIZE: usize = 0x4d0;
    pub const FLAGS: usize = 0x30;
    pub const MXCSR: usize = 0x34;
    pub const SEGMENTS: usize = 0x38; // Cs Ds Es Fs Gs Ss, 16 bits each
    pub const EFLAGS: usize = 0x44;
    pub const RAX: usize = 0x78;
    pub const RIP: usize = 0xf8;
    pub const FLOATING: usize = 0x100;
    pub const MACHINE: u32 = 0x0010_0000;
    pub const RECORD_SIZE: usize = 0x98;
    /// Dispatcher frame: CONTEXT at RSP, record at RSP+0x4F0, then the
    /// machine frame (Rip, Cs, EFlags, Rsp, Ss) for stack walkers.
    pub const RECORD_OFFSET: u64 = deados_abi::NATIVE_EXCEPTION_RECORD_OFFSET;
    pub const MACHINE_FRAME: u64 = deados_abi::NATIVE_EXCEPTION_MACHINE_FRAME_OFFSET;
    pub const FRAME_SIZE: u64 = MACHINE_FRAME + 0x30;
}
/// i386 CONTEXT: flags, debug registers, FLOATING_SAVE_AREA, segments,
/// integer and control registers, then the FXSAVE ExtendedRegisters image.
pub mod i386 {
    pub const SIZE: usize = 0x2cc;
    pub const FLAGS: usize = 0x00;
    pub const FLOATING: usize = 0x1c;
    pub const SEG_GS: usize = 0x8c; // Gs Fs Es Ds, 32 bits each
    pub const EDI: usize = 0x9c; // Edi Esi Ebx Edx Ecx Eax
    pub const EBP: usize = 0xb4;
    pub const EIP: usize = 0xb8;
    pub const SEG_CS: usize = 0xbc;
    pub const EFLAGS: usize = 0xc0;
    pub const ESP: usize = 0xc4;
    pub const SEG_SS: usize = 0xc8;
    pub const EXTENDED: usize = 0xcc;
    pub const MACHINE: u32 = 0x0001_0000;
    pub const EXTENDED_REGISTERS: u32 = 0x20;
    pub const RECORD_SIZE: usize = 0x50;
}
const CONTROL: u32 = 1;
const INTEGER: u32 = 2;
const SEGMENTS: u32 = 4;
const FLOATING_POINT: u32 = 8;
/// i386 CONTEXT integer order (Edi Esi Ebx Edx Ecx Eax) in `Registers::gpr`.
const I386_INTEGER: [usize; 6] = [7, 6, 3, 2, 1, 0];

fn put<const N: usize>(bytes: &mut [u8], offset: usize, value: [u8; N]) {
    bytes[offset..offset + N].copy_from_slice(&value);
}
fn get<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    bytes[offset..offset + N].try_into().unwrap()
}
fn get16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(get(bytes, offset))
}
fn get32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(get(bytes, offset))
}
fn get64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(get(bytes, offset))
}

pub fn native_context(registers: &Registers) -> [u8; amd64::SIZE] {
    let mut bytes = [0u8; amd64::SIZE];
    let flags = amd64::MACHINE | CONTROL | INTEGER | SEGMENTS | FLOATING_POINT;
    put(&mut bytes, amd64::FLAGS, flags.to_le_bytes());
    put(&mut bytes, amd64::MXCSR, get::<4>(&registers.fx, 24));
    let selectors = [registers.cs, USER_DATA, USER_DATA, USER_DATA, USER_DATA, registers.ss];
    for (index, selector) in selectors.iter().enumerate() {
        put(&mut bytes, amd64::SEGMENTS + index * 2, (*selector as u16).to_le_bytes());
    }
    put(&mut bytes, amd64::EFLAGS, (registers.flags as u32).to_le_bytes());
    for (index, value) in registers.gpr.iter().enumerate() {
        put(&mut bytes, amd64::RAX + index * 8, value.to_le_bytes());
    }
    put(&mut bytes, amd64::RIP, registers.rip.to_le_bytes());
    bytes[amd64::FLOATING..amd64::FLOATING + 512].copy_from_slice(&registers.fx);
    bytes
}

/// x87 tag of one register from its 80-bit contents (Intel SDM vol. 1, 8.1.7).
fn x87_tag(register: &[u8]) -> u16 {
    let significand = get64(register, 0);
    let exponent = get16(register, 8) & 0x7fff;
    match exponent {
        0x7fff => 2,
        0 if significand == 0 => 1,
        0 => 2,
        _ if significand >> 63 == 0 => 2,
        _ => 0,
    }
}
/// FXSAVE x87 state to the legacy FLOATING_SAVE_AREA (FSAVE format).
fn fsave_from_fxsave(fx: &[u8; 512], area: &mut [u8]) {
    let status = get16(fx, 2);
    let top = usize::from((status >> 11) & 7);
    let mut tags = 0u16;
    for physical in 0..8 {
        let tag = if fx[4] & (1 << physical) == 0 {
            3
        } else {
            let stack = (physical + 8 - top) & 7;
            x87_tag(&fx[32 + stack * 16..42 + stack * 16])
        };
        tags |= tag << (physical * 2);
    }
    let opcode = u32::from(get16(fx, 6) & 0x7ff);
    put(area, 0, u32::from(get16(fx, 0)).to_le_bytes());
    put(area, 4, u32::from(status).to_le_bytes());
    put(area, 8, (0xffff_0000 | u32::from(tags)).to_le_bytes());
    put(area, 12, get::<4>(fx, 8)); // instruction offset
    put(area, 16, (u32::from(get16(fx, 12)) | (opcode << 16)).to_le_bytes());
    put(area, 20, get::<4>(fx, 16)); // data offset
    put(area, 24, u32::from(get16(fx, 20)).to_le_bytes());
    for stack in 0..8 {
        area[28 + stack * 10..38 + stack * 10].copy_from_slice(&fx[32 + stack * 16..42 + stack * 16]);
    }
}
/// FLOATING_SAVE_AREA x87 state into an FXSAVE image; SSE state is kept.
fn fxsave_from_fsave(area: &[u8], fx: &mut [u8; 512]) {
    let tags = get32(area, 8);
    let mut abridged = 0u8;
    for physical in 0..8 {
        if (tags >> (physical * 2)) & 3 != 3 {
            abridged |= 1 << physical;
        }
    }
    put(fx, 0, get::<2>(area, 0));
    put(fx, 2, get::<2>(area, 4));
    fx[4] = abridged;
    fx[5] = 0;
    put(fx, 6, (((get32(area, 16) >> 16) & 0x7ff) as u16).to_le_bytes());
    put(fx, 8, u64::from(get32(area, 12)).to_le_bytes());
    put(fx, 16, u64::from(get32(area, 20)).to_le_bytes());
    for stack in 0..8 {
        let slot = 32 + stack * 16;
        fx[slot..slot + 10].copy_from_slice(&area[28 + stack * 10..38 + stack * 10]);
        fx[slot + 10..slot + 16].fill(0);
    }
}

pub fn compat_context(registers: &Registers) -> [u8; i386::SIZE] {
    let mut bytes = [0u8; i386::SIZE];
    let flags = i386::MACHINE | CONTROL | INTEGER | SEGMENTS | FLOATING_POINT | i386::EXTENDED_REGISTERS;
    put(&mut bytes, i386::FLAGS, flags.to_le_bytes());
    fsave_from_fxsave(&registers.fx, &mut bytes[i386::FLOATING..i386::FLOATING + 112]);
    for (index, selector) in [USER_DATA, COMPAT_TEB, USER_DATA, USER_DATA].iter().enumerate() {
        put(&mut bytes, i386::SEG_GS + index * 4, (*selector as u32).to_le_bytes());
    }
    for (index, register) in I386_INTEGER.iter().enumerate() {
        put(&mut bytes, i386::EDI + index * 4, (registers.gpr[*register] as u32).to_le_bytes());
    }
    put(&mut bytes, i386::EBP, (registers.gpr[5] as u32).to_le_bytes());
    put(&mut bytes, i386::EIP, (registers.rip as u32).to_le_bytes());
    put(&mut bytes, i386::SEG_CS, (registers.cs as u32).to_le_bytes());
    put(&mut bytes, i386::EFLAGS, (registers.flags as u32).to_le_bytes());
    put(&mut bytes, i386::ESP, (registers.gpr[RSP] as u32).to_le_bytes());
    put(&mut bytes, i386::SEG_SS, (registers.ss as u32).to_le_bytes());
    bytes[i386::EXTENDED..i386::EXTENDED + 512].copy_from_slice(&registers.fx);
    bytes
}

/// Apply the parts of a caller's AMD64 CONTEXT selected by its flags.
/// Selectors stay those of the thread's own mode.
pub fn apply_native(bytes: &[u8], registers: &mut Registers) -> Result<(), u32> {
    let flags = get32(bytes, amd64::FLAGS);
    if flags & amd64::MACHINE == 0 {
        return Err(STATUS_INVALID_PARAMETER);
    }
    if flags & CONTROL != 0 {
        registers.rip = get64(bytes, amd64::RIP);
        registers.gpr[RSP] = get64(bytes, amd64::RAX + RSP * 8);
        registers.flags = u64::from(get32(bytes, amd64::EFLAGS));
    }
    if flags & INTEGER != 0 {
        for index in (0..16).filter(|index| *index != RSP) {
            registers.gpr[index] = get64(bytes, amd64::RAX + index * 8);
        }
    }
    if flags & FLOATING_POINT != 0 {
        registers.fx.copy_from_slice(&bytes[amd64::FLOATING..amd64::FLOATING + 512]);
    }
    registers.cs = USER_CODE;
    Ok(())
}
/// Apply the parts of a caller's i386 CONTEXT selected by its flags.
pub fn apply_compat(bytes: &[u8], registers: &mut Registers) -> Result<(), u32> {
    let flags = get32(bytes, i386::FLAGS);
    if flags & i386::MACHINE == 0 {
        return Err(STATUS_INVALID_PARAMETER);
    }
    if flags & CONTROL != 0 {
        registers.gpr[5] = u64::from(get32(bytes, i386::EBP));
        registers.rip = u64::from(get32(bytes, i386::EIP));
        registers.flags = u64::from(get32(bytes, i386::EFLAGS));
        registers.gpr[RSP] = u64::from(get32(bytes, i386::ESP));
    }
    if flags & INTEGER != 0 {
        for (index, register) in I386_INTEGER.iter().enumerate() {
            registers.gpr[*register] = u64::from(get32(bytes, i386::EDI + index * 4));
        }
    }
    if flags & i386::EXTENDED_REGISTERS != 0 {
        registers.fx.copy_from_slice(&bytes[i386::EXTENDED..i386::EXTENDED + 512]);
    } else if flags & FLOATING_POINT != 0 {
        fxsave_from_fsave(&bytes[i386::FLOATING..i386::FLOATING + 112], &mut registers.fx);
    }
    registers.cs = COMPAT_CODE;
    Ok(())
}
/// Keep resumable user state only: user selectors, user flags with IF set,
/// architecturally valid MXCSR bits, and a user-range RIP and RSP.
pub fn sanitize(registers: &mut Registers, end: u64) -> Result<(), u32> {
    registers.ss = USER_DATA;
    registers.flags = (registers.flags & USER_FLAGS) | 0x202;
    let mxcsr = get32(&registers.fx, 24) & 0xffff;
    put(&mut registers.fx, 24, mxcsr.to_le_bytes());
    if registers.rip >= end || registers.gpr[RSP] > end {
        return Err(STATUS_ACCESS_VIOLATION);
    }
    Ok(())
}

pub fn native_record(record: &Record) -> [u8; amd64::RECORD_SIZE] {
    let mut bytes = [0u8; amd64::RECORD_SIZE];
    put(&mut bytes, 0, record.code.to_le_bytes());
    put(&mut bytes, 4, record.flags.to_le_bytes());
    put(&mut bytes, 8, record.nested.to_le_bytes());
    put(&mut bytes, 0x10, record.address.to_le_bytes());
    put(&mut bytes, 0x18, record.count.to_le_bytes());
    for (index, value) in record.information.iter().enumerate() {
        put(&mut bytes, 0x20 + index * 8, value.to_le_bytes());
    }
    bytes
}
pub fn compat_record(record: &Record) -> [u8; i386::RECORD_SIZE] {
    let mut bytes = [0u8; i386::RECORD_SIZE];
    put(&mut bytes, 0, record.code.to_le_bytes());
    put(&mut bytes, 4, record.flags.to_le_bytes());
    put(&mut bytes, 8, (record.nested as u32).to_le_bytes());
    put(&mut bytes, 0xc, (record.address as u32).to_le_bytes());
    put(&mut bytes, 0x10, record.count.to_le_bytes());
    for (index, value) in record.information.iter().enumerate() {
        put(&mut bytes, 0x14 + index * 4, (*value as u32).to_le_bytes());
    }
    bytes
}
pub fn parse_record(bytes: &[u8], compat: bool) -> Result<Record, u32> {
    let (count_at, info_at, width) = if compat { (0x10, 0x14, 4) } else { (0x18, 0x20, 8) };
    let count = get32(bytes, count_at);
    if count as usize > MAXIMUM_PARAMETERS {
        return Err(STATUS_INVALID_PARAMETER);
    }
    let word = |offset: usize| {
        if compat {
            u64::from(get32(bytes, offset))
        } else {
            get64(bytes, offset)
        }
    };
    let mut record = Record {
        code: get32(bytes, 0),
        flags: get32(bytes, 4),
        nested: word(8),
        address: word(if compat { 0xc } else { 0x10 }),
        count,
        information: [0; MAXIMUM_PARAMETERS],
    };
    for index in 0..count as usize {
        record.information[index] = word(info_at + index * width);
    }
    Ok(record)
}

/// x87 or SSE exception code from the unmasked pending exception flags.
fn floating_code(flags: u32, stack_fault: bool) -> u32 {
    if flags & 1 != 0 {
        if stack_fault { 0xc000_0092 } else { 0xc000_0090 }
    } else if flags & 4 != 0 {
        0xc000_008e // STATUS_FLOAT_DIVIDE_BY_ZERO
    } else if flags & 2 != 0 {
        0xc000_008d // STATUS_FLOAT_DENORMAL_OPERAND
    } else if flags & 8 != 0 {
        0xc000_0091 // STATUS_FLOAT_OVERFLOW
    } else if flags & 0x10 != 0 {
        0xc000_0093 // STATUS_FLOAT_UNDERFLOW
    } else if flags & 0x20 != 0 {
        0xc000_008f // STATUS_FLOAT_INEXACT_RESULT
    } else {
        0xc000_02b5 // STATUS_FLOAT_MULTIPLE_TRAPS
    }
}

/// Instructions whose #GP(0) is a privilege check, not a bad address.
fn privileged(code: &[u8], compat: bool) -> bool {
    let prefix = |byte: u8| {
        matches!(byte, 0x26 | 0x2e | 0x36 | 0x3e | 0x64 | 0x65 | 0x66 | 0x67 | 0xf0 | 0xf2 | 0xf3)
            || (!compat && byte & 0xf0 == 0x40)
    };
    let start = code.iter().position(|byte| !prefix(*byte)).unwrap_or(code.len());
    match &code[start..] {
        // HLT, CLI, STI and port I/O.
        [0xf4 | 0xfa | 0xfb | 0xe4..=0xe7 | 0xec..=0xef | 0x6c..=0x6f, ..] => true,
        // CLTS, INVD, WBINVD, WRMSR, RDMSR, MOV to/from CR and DR.
        [0x0f, 0x06 | 0x08 | 0x09 | 0x30 | 0x32 | 0x20..=0x23, ..] => true,
        // LGDT, LIDT, LMSW, INVLPG and SWAPGS.
        [0x0f, 0x01, modrm, ..] => {
            let operation = (modrm >> 3) & 7;
            operation == 6
                || (matches!(operation, 2 | 3 | 7) && modrm >> 6 != 3)
                || *modrm == 0xf8
        }
        _ => false,
    }
}

/// What the system does with a CPU fault taken in user mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Deliver this record; the context's instruction pointer becomes `rip`.
    Deliver { record: Record, rip: u64 },
    /// Terminate the process without exception dispatch.
    Terminate(u32),
}
/// The NT exception for CPU vector `vector`. `code` holds readable bytes at
/// the faulting instruction for a general-protection fault. `in_page` marks
/// a permitted access whose backing could not be read.
pub fn classify(
    vector: u8,
    error: u64,
    address: u64,
    registers: &Registers,
    code: &[u8],
    in_page: bool,
) -> Fault {
    let rip = registers.rip;
    let compat = registers.compat();
    let deliver = |record: Record| Fault::Deliver { record, rip };
    match vector {
        0 => deliver(Record::new(0xc000_0094, rip, &[])), // STATUS_INTEGER_DIVIDE_BY_ZERO
        1 => deliver(Record::new(0x8000_0004, rip, &[])), // STATUS_SINGLE_STEP
        3 => {
            // As in the NT trap handler, the record and context report the INT3.
            let rip = rip.wrapping_sub(1);
            Fault::Deliver { record: Record::new(0x8000_0003, rip, &[0]), rip }
        }
        4 => deliver(Record::new(0xc000_0095, rip, &[])), // STATUS_INTEGER_OVERFLOW
        5 => deliver(Record::new(0xc000_008c, rip, &[])), // STATUS_ARRAY_BOUNDS_EXCEEDED
        6 | 7 => deliver(Record::new(0xc000_001d, rip, &[])), // STATUS_ILLEGAL_INSTRUCTION
        13 if error == (FAST_FAIL_VECTOR << 3) | 2 => Fault::Terminate(STATUS_STACK_BUFFER_OVERRUN),
        13 if error == 0 && privileged(code, compat) => {
            deliver(Record::new(0xc000_0096, rip, &[])) // STATUS_PRIVILEGED_INSTRUCTION
        }
        // A protection fault has no faulting address; NT reports all ones.
        10..=13 => {
            let none = if compat { 0xffff_ffff } else { u64::MAX };
            deliver(Record::new(STATUS_ACCESS_VIOLATION, rip, &[0, none]))
        }
        14 => {
            let access = if error & 0x10 != 0 {
                8
            } else if error & 2 != 0 {
                1
            } else {
                0
            };
            if in_page {
                // STATUS_DEVICE_DATA_ERROR is the underlying I/O status.
                deliver(Record::new(STATUS_IN_PAGE_ERROR, rip, &[access, address, 0xc000_009c]))
            } else {
                deliver(Record::new(STATUS_ACCESS_VIOLATION, rip, &[access, address]))
            }
        }
        16 => {
            let control = u32::from(get16(&registers.fx, 0));
            let status = u32::from(get16(&registers.fx, 2));
            deliver(Record::new(floating_code(status & !control & 0x3f, status & 0x40 != 0), rip, &[]))
        }
        17 => deliver(Record::new(0x8000_0002, rip, &[])), // STATUS_DATATYPE_MISALIGNMENT
        19 => {
            let mxcsr = get32(&registers.fx, 24);
            deliver(Record::new(floating_code(mxcsr & !(mxcsr >> 7) & 0x3f, false), rip, &[]))
        }
        _ => deliver(Record::new(0xc000_0144, rip, &[])), // STATUS_UNHANDLED_EXCEPTION
    }
}

/// Placement of a dispatcher frame below the interrupted stack pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The dispatcher's initial stack pointer.
    pub stack: u64,
    pub context: u64,
    pub record: u64,
    /// x64 machine frame; zero for a 32-bit thread.
    pub machine: u64,
}
pub fn frame(stack: u64, compat: bool) -> Option<Frame> {
    if compat {
        let record = stack.checked_sub(i386::RECORD_SIZE as u64)? & !3;
        let context = record.checked_sub(i386::SIZE as u64)? & !15;
        Some(Frame { stack: context.checked_sub(8)?, context, record, machine: 0 })
    } else {
        let base = stack.checked_sub(amd64::FRAME_SIZE)? & !15;
        Some(Frame {
            stack: base,
            context: base,
            record: base + amd64::RECORD_OFFSET,
            machine: base + amd64::MACHINE_FRAME,
        })
    }
}
/// The dispatcher starts with a clear direction flag and no single step.
pub fn dispatcher_flags(flags: u64) -> u64 {
    (flags & USER_FLAGS & !0x500) | 0x202
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(cs: u64) -> Registers {
        let mut fx = [0u8; 512];
        fx[..2].copy_from_slice(&0x037fu16.to_le_bytes());
        fx[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
        let mut gpr = [0u64; 16];
        for (index, value) in gpr.iter_mut().enumerate() {
            *value = index as u64 + 1;
        }
        gpr[RSP] = 0x7ff0;
        Registers { gpr, rip: 0x1400_0123, flags: 0x246, cs, ss: USER_DATA, fx }
    }

    #[test]
    fn native_context_round_trips_through_the_public_layout() {
        let registers = sample(USER_CODE);
        let bytes = native_context(&registers);
        assert_eq!(get32(&bytes, amd64::FLAGS), 0x10000f);
        assert_eq!(get32(&bytes, amd64::MXCSR), 0x1f80);
        assert_eq!(get64(&bytes, 0x78), 1); // Rax
        assert_eq!(get64(&bytes, 0x98), 0x7ff0); // Rsp
        assert_eq!(get64(&bytes, 0xf0), 16); // R15
        assert_eq!(get64(&bytes, 0xf8), 0x1400_0123); // Rip
        assert_eq!(get16(&bytes, 0x38), 0x33); // SegCs
        assert_eq!(get16(&bytes, 0x42), 0x2b); // SegSs
        let mut restored = sample(USER_CODE);
        restored.gpr = [0; 16];
        restored.fx = [0; 512];
        apply_native(&bytes, &mut restored).unwrap();
        sanitize(&mut restored, 0x7fff_ffff_0000).unwrap();
        assert_eq!(restored, registers);
    }

    #[test]
    fn compat_context_uses_the_i386_layout() {
        let registers = sample(COMPAT_CODE);
        let bytes = compat_context(&registers);
        assert_eq!(get32(&bytes, 0), 0x1002f); // control, integer, segments, x87, extended
        assert_eq!(get32(&bytes, 0xb0), 1); // Eax
        assert_eq!(get32(&bytes, 0xac), 2); // Ecx
        assert_eq!(get32(&bytes, 0x9c), 8); // Edi
        assert_eq!(get32(&bytes, 0xb4), 6); // Ebp
        assert_eq!(get32(&bytes, 0xb8), 0x1400_0123); // Eip
        assert_eq!(get32(&bytes, 0xc4), 0x7ff0); // Esp
        assert_eq!(get32(&bytes, 0xbc), 0x23); // SegCs
        assert_eq!(get32(&bytes, 0x90), 0x53); // SegFs
        assert_eq!(get32(&bytes, 0x1c), 0x37f); // FloatSave.ControlWord
        assert_eq!(get32(&bytes, 0x24), 0xffff_ffff); // every register empty
        let mut restored = sample(COMPAT_CODE);
        restored.gpr = [0; 16];
        apply_compat(&bytes, &mut restored).unwrap();
        assert_eq!(&restored.gpr[..8], &registers.gpr[..8]);
        assert_eq!((restored.rip, restored.cs), (0x1400_0123, COMPAT_CODE));
    }

    #[test]
    fn x87_tags_survive_the_legacy_area() {
        let mut fx = [0u8; 512];
        fx[2..4].copy_from_slice(&(6u16 << 11).to_le_bytes()); // TOP = 6
        fx[4] = 0b0100_0000; // physical register 6, ST0, holds 1.0
        fx[32..42].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0x80, 0xff, 0x3f]);
        let mut area = [0u8; 112];
        fsave_from_fxsave(&fx, &mut area);
        assert_eq!(get32(&area, 8) & 0xffff, 0xcfff);
        assert_eq!(&area[28..38], &fx[32..42]);
        let mut back = [0u8; 512];
        fxsave_from_fsave(&area, &mut back);
        assert_eq!(back[4], fx[4]);
        assert_eq!(&back[32..42], &fx[32..42]);
    }

    #[test]
    fn faults_classify_as_nt_exceptions() {
        let registers = sample(USER_CODE);
        let fault = |vector, error, address, code: &[u8]| classify(vector, error, address, &registers, code, false);
        let Fault::Deliver { record, rip } = fault(14, 6, 0x1234, &[]) else { panic!() };
        assert_eq!((record.code, record.count, record.information[0], record.information[1]), (0xc000_0005, 2, 1, 0x1234));
        assert_eq!(rip, registers.rip);
        let Fault::Deliver { record, rip } = fault(3, 0, 0, &[]) else { panic!() };
        assert_eq!((record.code, record.address, rip), (0x8000_0003, 0x1400_0122, 0x1400_0122));
        let Fault::Deliver { record, .. } = fault(13, 0, 0, &[0xf4]) else { panic!() };
        assert_eq!(record.code, 0xc000_0096);
        let Fault::Deliver { record, .. } = fault(13, 0, 0, &[0x48, 0x8b, 0x00]) else { panic!() };
        assert_eq!((record.code, record.information[1]), (0xc000_0005, u64::MAX));
        assert_eq!(fault(13, 0x14a, 0, &[]), Fault::Terminate(0xc000_0409));
        assert!(privileged(&[0x48, 0x0f, 0x22, 0xd8], false));
        assert!(privileged(&[0x66, 0xed], true));
        assert_eq!(floating_code(4, false), 0xc000_008e);
        assert_eq!(floating_code(1, true), 0xc000_0092);
    }

    #[test]
    fn lmsw_register_and_memory_faults_are_privileged() {
        for cs in [USER_CODE, COMPAT_CODE] {
            let registers = sample(cs);
            for instruction in [[0x0f, 0x01, 0x30], [0x0f, 0x01, 0xf0]] {
                let Fault::Deliver { record, .. } =
                    classify(13, 0, 0, &registers, &instruction, false)
                else {
                    panic!("expected a delivered exception");
                };
                assert_eq!(record.code, 0xc000_0096);
            }
        }
    }

    #[test]
    fn records_use_each_machine_layout() {
        let record = Record::new(0xc000_0005, 0x401000, &[1, 0x1234]);
        let native = native_record(&record);
        assert_eq!(get64(&native, 0x10), 0x401000);
        assert_eq!(get32(&native, 0x18), 2);
        assert_eq!(get64(&native, 0x28), 0x1234);
        let compat = compat_record(&record);
        assert_eq!(get32(&compat, 0xc), 0x401000);
        assert_eq!(get32(&compat, 0x18), 0x1234);
        assert_eq!(parse_record(&compat, true).unwrap(), record);
        assert_eq!(parse_record(&native, false).unwrap(), record);
    }

    #[test]
    fn frames_sit_below_the_interrupted_stack() {
        let native = frame(0x7ff0_1238, false).unwrap();
        assert_eq!(native.stack % 16, 0);
        assert_eq!(native.record - native.context, 0x4f0);
        assert!(native.machine + 0x28 <= 0x7ff0_1238);
        let compat = frame(0x0012_ff00, true).unwrap();
        assert_eq!(compat.record + 0x50, 0x0012_ff00);
        assert!(compat.context + 0x2cc <= compat.record);
        assert_eq!(compat.stack + 8, compat.context);
        assert_eq!(frame(0x100, false), None);
    }
}
