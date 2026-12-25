//! Calls to the firmware below S-mode (RISC-V SBI specification).
use core::{
    arch::asm,
    fmt::{self, Write},
};

const BASE: u32 = 0x10;
const LEGACY_PUTCHAR: u32 = 1;
const TIME: u32 = u32::from_be_bytes(*b"TIME");
const INTERRUPT: u32 = u32::from_be_bytes(*b"\0sPI");
const HART_STATE: u32 = u32::from_be_bytes(*b"\0HSM");
const DEBUG_CONSOLE: u32 = u32::from_be_bytes(*b"DBCN");
/// Extensions the kernel can use, by the name the specification encodes.
const EXTENSIONS: [&[u8; 4]; 6] = [b"TIME", b"\0sPI", b"RFNC", b"\0HSM", b"SRST", b"DBCN"];

fn call(extension: u32, function: usize, argument: usize) -> Result<usize, isize> {
    call_with(extension, function, [argument, 0, 0])
}

fn call_with(extension: u32, function: usize, arguments: [usize; 3]) -> Result<usize, isize> {
    let error: isize;
    let value: usize;
    // SAFETY: the calls below do not let the firmware change any memory that
    // the compiler knows about. It preserves every register except a0 and a1.
    unsafe {
        asm!("ecall", inlateout("a0") arguments[0] => error,
            inlateout("a1") arguments[1] => value, in("a2") arguments[2],
            in("a6") function, in("a7") extension as usize, options(nostack));
    }
    if error == 0 { Ok(value) } else { Err(error) }
}

/// Start a hart at a physical address, with paging off, its number in a0 and
/// the argument in a1.
pub(super) fn start_hart(id: usize, entry: usize, argument: usize) -> Result<(), isize> {
    call_with(HART_STATE, 0, [id, entry, argument]).map(drop)
}

/// Interrupt the harts whose bits are set, counting from `base`.
pub(super) fn interrupt(set: usize, base: usize) -> Result<(), isize> {
    call_with(INTERRUPT, 0, [set, base, 0]).map(drop)
}

/// The firmware's own console. It works before a device tree has been read.
pub(super) struct Console;

impl Console {
    fn byte(byte: u8) -> fmt::Result {
        call(DEBUG_CONSOLE, 2, byte.into())
            .or_else(|_| call(LEGACY_PUTCHAR, 0, byte.into()))
            .map(drop)
            .map_err(|_| fmt::Error)
    }
}

impl Write for Console {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        super::serial::lines(text, Self::byte)
    }
}

/// Interrupt this hart when the time counter reaches the deadline.
pub(super) fn set_timer(deadline: u64) -> Result<(), isize> {
    call(TIME, 0, deadline as usize).map(drop)
}

/// Report what the firmware offers, since boards differ.
pub(super) fn describe(output: &mut impl Write) -> fmt::Result {
    let query = |function| call(BASE, function, 0);
    let Ok(version) = query(0) else {
        return writeln!(output, "deados: riscv64 sbi legacy");
    };
    write!(
        output,
        "deados: riscv64 sbi={}.{} implementation={} version={:#x} extensions=",
        version >> 24 & 0x7f,
        version & 0xff_ffff,
        query(1).unwrap_or(usize::MAX) as isize,
        query(2).unwrap_or(0)
    )?;
    let mut separator = "";
    for name in EXTENSIONS {
        if call(BASE, 3, u32::from_be_bytes(*name) as usize).is_ok_and(|found| found != 0) {
            let text = core::str::from_utf8(name)
                .unwrap_or("?")
                .trim_start_matches('\0');
            write!(output, "{separator}{text}")?;
            separator = ",";
        }
    }
    writeln!(output)
}
