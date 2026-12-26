//! The first native RISC-V program. scripts/verify_riscv.py builds it, with
//! riscv64_library.rs and riscv64_ntdll.rs, and runs it. It exits with 1234, or
//! with the number of the step that failed. An argument selects a fault.
#![no_std]
#![no_main]
use core::{
    arch::asm,
    ffi::c_void,
    hint::black_box,
    ptr::{null_mut, with_exposed_provenance},
    slice,
};

unsafe extern "C" {
    fn DeadosDebugString(text: *const u8, length: usize, width: usize) -> i32;
    fn DeadosUnknownService() -> i32;
    fn NtTerminateProcess(process: *mut c_void, status: i32) -> i32;
    fn Weigh(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64, i: u64, j: u64)
    -> u64;
    fn Mix(scale: f64, count: u32, offset: f32) -> f64;
    fn Apply(callback: extern "C" fn(u64) -> u64, value: u64) -> u64;
    /// Imported by number
    fn Name(index: usize, length: *mut usize) -> *const u8;
    fn Count() -> u64;
    /// The library forwards this to ntdll.
    fn Pause() -> i32;
}

const SUCCESS: i32 = 1234;
static OPERATIONS: [fn(u64) -> u64; 3] = [double, square, negate];
static CONSTANT: u64 = 5;
static mut ZEROED: [u64; 1000] = [0; 1000];

fn double(value: u64) -> u64 {
    value * 2
}
fn square(value: u64) -> u64 {
    value * value
}
fn negate(value: u64) -> u64 {
    value.wrapping_neg()
}
extern "C" fn next(value: u64) -> u64 {
    value * 10 + 1
}

/// Read a field of the TEB.
fn teb(offset: usize) -> usize {
    let value;
    // SAFETY: tp holds the address of the TEB, which is always mapped.
    unsafe {
        asm!("add {0}, tp, {0}", "ld {0}, 0({0})", inout(reg) offset => value,
            options(nostack, readonly))
    };
    value
}

/// Read a field at an address that the system has provided.
fn field<T: Copy>(address: usize) -> T {
    // SAFETY: the callers use documented fields of the TEB, the PEB, the
    // process parameters and the shared data.
    unsafe { with_exposed_provenance::<T>(address).read() }
}

fn command_line() -> &'static [u16] {
    let parameters: usize = field(teb(0x60) + 0x20);
    let bytes: u16 = field(parameters + 0x70);
    let text = with_exposed_provenance(field(parameters + 0x78));
    // SAFETY: the system keeps this string.
    unsafe { slice::from_raw_parts(text, usize::from(bytes) / 2) }
}

/// Use more of the stack than was mapped at the start.
#[inline(never)]
fn deep(level: usize) -> usize {
    let block = black_box([level as u8; 8192]);
    let below = if level == 0 { 0 } else { deep(level - 1) };
    below + usize::from(block[level])
}

/// The compiler can use floating-point or vector registers.
#[inline(never)]
fn dot(left: &[f64], right: &[f64]) -> f64 {
    let mut lanes = [0.0; 4];
    for (left, right) in left.chunks_exact(4).zip(right.chunks_exact(4)) {
        for lane in 0..4 {
            lanes[lane] += left[lane] * right[lane];
        }
    }
    lanes.iter().sum()
}

/// Whether all floating-point and vector registers are zero, as they are before
/// a program uses them. Otherwise it could see what another one has left.
#[inline(always)]
fn clean() -> bool {
    let value: u64;
    // SAFETY: only changes the registers named here.
    unsafe {
        asm!(
            "vsetvli {value}, zero, e64, m1, ta, ma",
            ".irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31",
            "vredor.vs v0, v\\n, v0",
            ".endr",
            "vmv.x.s {value}, v0",
            ".irp n, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31",
            "fmv.x.d {next}, f\\n",
            "or {value}, {value}, {next}",
            ".endr",
            value = out(reg) value,
            next = out(reg) _,
            out("v0") _,
            options(nomem, nostack),
        )
    };
    value == 0
}

fn vectors() -> bool {
    let count: usize;
    let sum: u64;
    // SAFETY: vector registers only.
    unsafe {
        asm!("vsetivli {count}, 16, e8, m1, ta, ma", "vid.v v8", "vmv.v.i v9, 0",
            "vredsum.vs v9, v8, v9", "vmv.x.s {sum}, v9", count = out(reg) count,
            sum = out(reg) sum, out("v8") _, out("v9") _, options(nomem, nostack))
    };
    (count, sum) == (16, 120)
}

fn fault(name: &[u16]) {
    let is = |other: &str| other.encode_utf16().eq(name.iter().copied());
    // SAFETY: none of these is allowed. Each must end the process.
    unsafe {
        if is("null") {
            black_box(null_mut::<u64>()).write_volatile(1);
        } else if is("constant") {
            (&raw const CONSTANT).cast_mut().write_volatile(1);
        } else if is("data") {
            asm!("jalr {}", in(reg) &raw const ZEROED, clobber_abi("C"));
        } else if is("kernel") {
            with_exposed_provenance::<u64>(0xffff_ffff_8000_0000).read_volatile();
        } else if is("illegal") {
            asm!("unimp");
        } else if is("breakpoint") {
            asm!("ebreak");
        }
    }
}

/// Return the first step that fails, or zero.
fn check() -> i32 {
    let mut step = 0;
    macro_rules! require {
        ($condition:expr) => {
            step += 1;
            if !$condition {
                return step;
            }
        };
    }
    // SAFETY: the declarations match riscv64_library.rs and riscv64_ntdll.rs.
    unsafe {
        // 1: calls through the import table, with arguments on the stack
        require!(Weigh(1, 2, 3, 4, 5, 6, 7, 8, 9, 10) == 385);
        require!(Mix(1.5, 4_000_000_000, -0.25) == 5_999_999_999.75);
        require!(Apply(next, 7) == 711);
        // 4: addresses in constants, here and in a DLL that had to move
        require!(
            OPERATIONS
                .iter()
                .fold(3, |value, operation| operation(value))
                == 36_u64.wrapping_neg()
        );
        let mut length = 0;
        require!(
            ["zero", "one", "two"]
                .iter()
                .enumerate()
                .all(|(index, name)| {
                    let text = Name(index, &mut length);
                    slice::from_raw_parts(text, length) == name.as_bytes()
                })
        );
        // 6: state in the DLL
        require!((Count(), Count(), Count()) == (100, 102, 104));
        require!(Pause() == 0);
        // 8: a status has its sign in the whole register
        require!(DeadosUnknownService() == 0xc000_0002_u32 as i32);
        require!(NtTerminateProcess(null_mut(), 0) == 0xc000_0008_u32 as i32);
        // 10: zeroed data
        let zeroed = &mut *(&raw mut ZEROED);
        require!(zeroed.iter().all(|&value| value == 0));
        zeroed
            .iter_mut()
            .zip(0..)
            .for_each(|(value, index)| *value = index);
        require!(black_box(&*zeroed).iter().sum::<u64>() == 499_500);
    }
    // 12: what the system tells a program about itself
    let peb = teb(0x60);
    let image: usize = field(peb + 0x10);
    let header = image + field::<u32>(image + 0x3c) as usize;
    require!(field::<u16>(image) == 0x5a4d && field::<u16>(header + 4) == 0x5064);
    let here = check as *const () as usize;
    require!((image..image + field::<u32>(header + 0x50) as usize).contains(&here));
    let local = &raw const step as usize;
    require!((teb(0x10)..teb(8)).contains(&local) && teb(0x30) != 0);
    require!(field::<u32>(0x7ffe_026c) == 10 && field::<u16>(0x7ffe_002c) == 0x5064);
    // 16: more stack than the first page
    require!(deep(60) == (0..=60).sum());
    // 17: floating-point and vector registers
    let left: [f64; 64] = core::array::from_fn(|index| index as f64 + 0.5);
    let right: [f64; 64] = core::array::from_fn(|index| 64.0 - index as f64);
    require!(dot(black_box(&left), black_box(&right)) == 44_720.0);
    require!(vectors());
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> i32 {
    const TEXT: &str = "native program\n";
    // First, before the compiler uses any of the registers
    if !clean() {
        return 96;
    }
    let line = command_line();
    let argument = line.iter().position(|&unit| unit == 32);
    if let Some(at) = argument {
        fault(&line[at + 1..]);
        return 99;
    }
    // SAFETY: the text is valid for its length.
    if unsafe { DeadosDebugString(TEXT.as_ptr(), TEXT.len(), 1) } != 0 {
        return 98;
    }
    match check() {
        0 => SUCCESS,
        step => step,
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    // SAFETY: ends this process.
    unsafe { NtTerminateProcess(null_mut::<c_void>().wrapping_byte_sub(1), 97) };
    loop {
        core::hint::spin_loop()
    }
}
