//! Authored metadata, stack and register tests of public AMD64 unwind APIs.
#![no_std]
#![no_main]
use core::{ffi::c_void, ptr, slice};
#[path = "../../bindings/src/exception.rs"]
#[allow(dead_code)]
mod types;
use types::{Context, NonvolatileContextPointers, RuntimeFunction};
core::arch::global_asm!(include_str!("../../win32/src/stack.S"));
core::arch::global_asm!(include_str!("unwind_capture.S"));
#[link(name = "api-ms-win-core-rtlsupport-l1-1-0", kind = "raw-dylib")]
unsafe extern "system" {
    #[allow(dead_code)] // referenced by CaptureProbe's authored assembly
    fn RtlCaptureContext(context: *mut Context);
    fn RtlLookupFunctionEntry(
        pc: u64,
        base: *mut u64,
        history: *mut c_void,
    ) -> *mut RuntimeFunction;
    fn RtlVirtualUnwind(
        kind: u32,
        base: u64,
        pc: u64,
        function: *const RuntimeFunction,
        context: *mut Context,
        data: *mut *mut c_void,
        frame: *mut u64,
        pointers: *mut NonvolatileContextPointers,
    ) -> *mut c_void;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn ExitProcess(code: u32) -> !;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut c_void;
    fn HeapFree(heap: usize, flags: u32, address: *mut c_void) -> i32;
    fn GetModuleHandleW(name: *const u16) -> usize;
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> *const c_void;
    fn FreeLibrary(module: usize) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, output: *mut u16, capacity: u32) -> u32;
}
unsafe extern "system" {
    fn CaptureProbe(output: *mut Capture);
    static CaptureProbeBody: u8;
    static CaptureProbeEnd: u8;
}
#[repr(C, align(16))]
struct Capture {
    context: Context,
    stack: u64,
    pc: u64,
    flags: u64,
}
unsafe fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) };
    }
}
unsafe fn capture_and_lookup() {
    unsafe {
        let mut output: Capture = core::mem::zeroed();
        CaptureProbe(&mut output);
        let context = &output.context;
        require(
            context.flags & 0x10000b == 0x10000b
                && context.gpr[4] == output.stack
                && context.rip == output.pc,
            1900,
        );
        require(context.eflags & 0xcd5 == output.flags as u32 & 0xcd5, 1901);
        require(
            context.mxcsr == 0x3f80
                && u16::from_le_bytes(context.float[..2].try_into().unwrap()) == 0x77f,
            1902,
        );
        for index in [0, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15] {
            require(
                context.gpr[index] == 0x7777000000000000 + index as u64,
                1903,
            );
        }
        require(
            context.gpr[1] == (&output.context as *const Context) as u64,
            1904,
        );
        for register in 0..16 {
            let at = 160 + register * 16;
            let expected = 0x1122334455667700 + register as u64;
            require(
                u64::from_le_bytes(context.float[at..at + 8].try_into().unwrap()) == expected
                    && u64::from_le_bytes(context.float[at + 8..at + 16].try_into().unwrap())
                        == expected,
                1905,
            );
        }
        let mut base = 0;
        let pc = (&raw const CaptureProbeBody) as u64;
        let function = RtlLookupFunctionEntry(pc, &mut base, ptr::null_mut());
        require(
            !function.is_null() && base == GetModuleHandleW(ptr::null()) as u64,
            1906,
        );
        require(
            base + u64::from((*function).begin) <= pc && base + u64::from((*function).end) > pc,
            1907,
        );
        require(
            RtlLookupFunctionEntry(
                base + u64::from((*function).begin),
                &mut base,
                ptr::null_mut(),
            ) == function,
            1908,
        );
        require(
            RtlLookupFunctionEntry(
                (&raw const CaptureProbeEnd) as u64,
                &mut base,
                ptr::null_mut(),
            ) != function,
            1909,
        );
        require(
            RtlLookupFunctionEntry(1, &mut base, ptr::null_mut()).is_null(),
            1910,
        );
        let name = [
            117, 110, 119, 105, 110, 100, 95, 102, 105, 120, 116, 117, 114, 101, 46, 100, 108, 108,
            0,
        ];
        let module = LoadLibraryExW(name.as_ptr(), 0, 0);
        require(module != 0, 1911);
        let target = GetProcAddress(module, c"UnwindTarget".as_ptr().cast());
        require(!target.is_null(), 1912);
        require(
            !RtlLookupFunctionEntry(target as u64, &mut base, ptr::null_mut()).is_null()
                && base == module as u64,
            1913,
        );
        require(FreeLibrary(module) != 0, 1914);
        require(
            RtlLookupFunctionEntry(target as u64, &mut base, ptr::null_mut()).is_null(),
            1915,
        );
    }
}
struct Walk {
    data: *mut c_void,
    frame: u64,
    handler: *mut c_void,
    pointers: NonvolatileContextPointers,
}
unsafe fn walk(
    image: *mut u8,
    stack: *mut u8,
    metadata: &[u8],
    offset: u32,
    kind: u32,
    context: &mut Context,
) -> Walk {
    unsafe {
        ptr::copy_nonoverlapping(metadata.as_ptr(), image.add(0x200), metadata.len());
        let entry = RuntimeFunction {
            begin: 0x100,
            end: 0x180,
            unwind: 0x200,
        };
        let mut result: Walk = core::mem::zeroed();
        context.rip = image as u64 + u64::from(offset);
        if context.gpr[4] == 0 {
            context.gpr[4] = stack as u64;
        }
        result.handler = RtlVirtualUnwind(
            kind,
            image as u64,
            context.rip,
            &entry,
            context,
            &mut result.data,
            &mut result.frame,
            &mut result.pointers,
        );
        result
    }
}
unsafe fn put(stack: *mut u8, offset: usize, value: u64) {
    unsafe { stack.add(offset).cast::<u64>().write_unaligned(value) };
}
unsafe fn frames(image: *mut u8, stack: *mut u8) {
    unsafe {
        // Partial prolog: only effects whose code offsets have completed apply.
        for (offset, active, span) in [
            (0x100, 0, 0),
            (0x101, 1, 8),
            (0x104, 1, 8),
            (0x105, 2, 40),
            (0x140, 2, 40),
        ] {
            let mut context: Context = core::mem::zeroed();
            let metadata = [1, 5, 2, 0, 5, 0x32, 1, 0x30]; // allocate 32; push RBX
            put(stack, span - if active > 0 { 8 } else { 0 }, 0x1234);
            put(stack, span, 0xabcdef);
            let result = walk(image, stack, &metadata, offset, 0, &mut context);
            require(
                context.gpr[4] == stack as u64 + span as u64 + 8 && context.rip == 0xabcdef,
                1920,
            );
            require(
                result.frame == stack as u64 && result.handler.is_null(),
                1921,
            );
            if active > 0 {
                require(
                    context.gpr[3] == 0x1234
                        && result.pointers.integer[3] == stack.add(span - 8).cast(),
                    1922,
                );
            }
        }
        // SAVE offsets use the fixed frame base even after an allocation unwind.
        let mut context: Context = core::mem::zeroed();
        put(stack, 8, 0x1111);
        put(stack, 40, 0x3333);
        put(stack, 48, 0x2222);
        let result = walk(
            image,
            stack,
            &[1, 8, 3, 0, 8, 0x42, 4, 0x34, 1, 0, 0, 0],
            0x140,
            0,
            &mut context,
        );
        require(
            context.gpr[3] == 0x1111
                && context.rip == 0x3333
                && context.gpr[4] == stack as u64 + 48,
            1923,
        );
        require(result.pointers.integer[3] == stack.add(8).cast(), 1924);
        // Both long allocation encodings, including an actual >512 KiB frame.
        for (metadata, allocation) in [
            (&[1, 7, 2, 0, 7, 1, 0, 1][..], 2048usize),
            (&[1, 7, 3, 0, 7, 0x11, 0, 0, 8, 0, 0, 0][..], 524288),
        ] {
            let mut context: Context = core::mem::zeroed();
            put(stack, allocation, 0x4444);
            walk(image, stack, metadata, 0x140, 0, &mut context);
            require(
                context.rip == 0x4444 && context.gpr[4] == stack as u64 + allocation as u64 + 8,
                1925,
            );
        }
        // Frame-register establishment after a dynamic RSP adjustment.
        let mut context: Context = core::mem::zeroed();
        context.gpr[4] = stack as u64 - 64;
        context.gpr[5] = stack as u64 + 32;
        put(stack, 48, 0x5555);
        put(stack, 40, 0xaaaa);
        put(stack, 16, 0x6666);
        let result = walk(
            image,
            stack,
            &[1, 12, 5, 0x25, 12, 0x34, 2, 0, 8, 3, 5, 0x42, 1, 0x50, 0, 0],
            0x140,
            0,
            &mut context,
        );
        require(
            result.frame == stack as u64
                && context.gpr[3] == 0x6666
                && context.gpr[5] == 0xaaaa
                && context.rip == 0x5555
                && context.gpr[4] == stack as u64 + 56,
            1926,
        );
        // Near and far saved XMM/GPR locations expose actual save pointers.
        let mut context: Context = core::mem::zeroed();
        put(stack, 32, 0x7777);
        put(stack, 40, 0x8888);
        put(stack, 700000, 0x9999);
        put(stack, 700008, 0xaaaa);
        put(stack, 24, 0xbbbb);
        put(stack, 600000, 0xcccc);
        put(stack, 64, 0xdddd);
        let metadata = [
            1, 24, 11, 0, 24, 0xc5, 0xc0, 0x27, 9, 0, 20, 0x79, 0x60, 0xae, 10, 0, 16, 0x68, 2, 0,
            12, 0x34, 3, 0, 4, 0x72, 0, 0,
        ];
        let result = walk(image, stack, &metadata, 0x140, 0, &mut context);
        require(
            context.gpr[12] == 0xcccc && context.gpr[3] == 0xbbbb && context.rip == 0xdddd,
            1927,
        );
        require(
            result.pointers.integer[12].is_null()
                && result.pointers.integer[3] == stack.add(24).cast()
                && result.pointers.float[6] == stack.add(32)
                && result.pointers.float[7] == stack.add(700000),
            1928,
        );
        require(
            context.float[160 + 6 * 16..176 + 6 * 16]
                == [0x77, 0x77, 0, 0, 0, 0, 0, 0, 0x88, 0x88, 0, 0, 0, 0, 0, 0],
            1929,
        );
        require(
            context.float[160 + 7 * 16..176 + 7 * 16]
                == [0x99, 0x99, 0, 0, 0, 0, 0, 0, 0xaa, 0xaa, 0, 0, 0, 0, 0, 0],
            1930,
        );
        // Machine frames restore RIP/RSP; other control fields are retained.
        for error in [false, true] {
            let mut context: Context = core::mem::zeroed();
            context.eflags = 0x202;
            context.segments[0] = 0x23;
            let at = if error { 8 } else { 0 };
            put(stack, at, 0x12345);
            put(stack, at + 8, 0x73);
            put(stack, at + 16, 0x246);
            put(stack, at + 24, stack as u64 + 200);
            put(stack, at + 32, 0x7b);
            walk(
                image,
                stack,
                &[1, 1, 1, 0, 1, if error { 0x1a } else { 0x0a }, 0, 0],
                0x140,
                0,
                &mut context,
            );
            require(
                context.rip == 0x12345
                    && context.gpr[4] == stack as u64 + 200
                    && context.eflags == 0x202
                    && context.segments[0] == 0x23,
                1931,
            );
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn start() -> ! {
    unsafe {
        capture_and_lookup();
        let heap = GetProcessHeap();
        let image = HeapAlloc(heap, 8, 4096).cast::<u8>();
        let allocation = HeapAlloc(heap, 8, 1_100_000).cast::<u8>();
        require(!image.is_null() && !allocation.is_null(), 1940);
        for byte in slice::from_raw_parts_mut(image, 4096) {
            *byte = 0x90;
        }
        let key = [
            68, 69, 65, 68, 79, 83, 95, 85, 78, 87, 73, 78, 68, 95, 66, 65, 68, 0,
        ];
        let mut mode = [0u16; 2];
        if GetEnvironmentVariableW(key.as_ptr(), mode.as_mut_ptr(), 2) == 1 && mode[0] == 49 {
            let mut context: Context = core::mem::zeroed();
            walk(
                image,
                allocation.add(128),
                &[1, 2, 1, 0, 2, 6, 0, 0],
                0x140,
                0,
                &mut context,
            );
            ExitProcess(1942); // malformed metadata must not report a successful walk
        }
        frames(image, allocation.add(128));
        handlers_and_chains(image, allocation.add(128));
        epilogs(image, allocation.add(128));
        require(
            HeapFree(heap, 0, allocation.cast()) != 0 && HeapFree(heap, 0, image.cast()) != 0,
            1941,
        );
        ExitProcess(0);
    }
}
unsafe fn handlers_and_chains(image: *mut u8, stack: *mut u8) {
    unsafe {
        let metadata = [9, 4, 1, 0, 4, 2, 0, 0, 0x50, 3, 0, 0, 0xad, 0xde, 0, 0];
        for (pc, kind, allocation, has_handler) in [
            (0x102, 1, 0, false),
            (0x104, 1, 8, true),
            (0x140, 1, 8, true),
            (0x140, 2, 8, false),
            (0x140, 0, 8, false),
        ] {
            let mut context: Context = core::mem::zeroed();
            put(stack, allocation, 0x1234);
            let result = walk(image, stack, &metadata, pc, kind, &mut context);
            require(
                context.rip == 0x1234 && context.gpr[4] == stack as u64 + allocation as u64 + 8,
                1950,
            );
            require((!result.handler.is_null()) == has_handler, 1951);
            if has_handler {
                require(
                    result.handler == image.add(0x350).cast()
                        && result.data == image.add(0x20c).cast()
                        && result.data.cast::<u32>().read_unaligned() == 0xdead,
                    1952,
                );
            }
        }
        // Child saves plus primary allocation and handler; then another chained level.
        let primary = [9, 4, 1, 0, 4, 0x12, 0, 0, 0x50, 3, 0, 0, 0x0d, 0xd0, 0, 0];
        ptr::copy_nonoverlapping(primary.as_ptr(), image.add(0x280), primary.len());
        for double in [false, true] {
            if double {
                let middle = [33, 0, 0, 0, 0x80, 0, 0, 0, 0xa0, 0, 0, 0, 0x80, 2, 0, 0];
                ptr::copy_nonoverlapping(middle.as_ptr(), image.add(0x240), middle.len());
            }
            let child = [
                33,
                4,
                2,
                0,
                4,
                0x34,
                1,
                0,
                0x80,
                0,
                0,
                0,
                0xa0,
                0,
                0,
                0,
                if double { 0x40 } else { 0x80 },
                2,
                0,
                0,
            ];
            let mut context: Context = core::mem::zeroed();
            put(stack, 8, 0x5555);
            put(stack, 16, 0xaaaa);
            let result = walk(image, stack, &child, 0x140, 1, &mut context);
            require(
                context.gpr[3] == 0x5555
                    && context.gpr[4] == stack as u64 + 24
                    && context.rip == 0xaaaa,
                1953,
            );
            require(
                result.handler == image.add(0x350).cast()
                    && result.data == image.add(0x28c).cast()
                    && result.data.cast::<u32>().read_unaligned() == 0xd00d,
                1954,
            );
        }
    }
}
unsafe fn epilogs(image: *mut u8, stack: *mut u8) {
    unsafe {
        // Handler metadata distinguishes genuine epilog recognition from a
        // coincidentally identical full metadata unwind through body code.
        let metadata = [9, 8, 2, 0, 8, 0x32, 4, 0x30, 0x50, 3, 0, 0, 0, 0, 0, 0];
        for (code, tail) in [
            (&[0x48, 0x83, 0xc4, 32, 0x5b, 0xc3][..], true),
            (&[0x48, 0x83, 0xc4, 32, 0x5b, 0xc2, 16, 0][..], true),
            (&[0x48, 0x83, 0xc4, 32, 0x5b, 0xf3, 0xc3][..], true),
            (&[0x48, 0x83, 0xc4, 32, 0x5b, 0xe9, 0, 1, 0, 0][..], true),
            (&[0x48, 0x83, 0xc4, 32, 0x5b, 0xeb, 0x7f][..], true),
            (
                &[0x48, 0x83, 0xc4, 32, 0x5b, 0xff, 0x25, 0, 0, 0, 0][..],
                true,
            ),
            (&[0x48, 0x83, 0xc4, 32, 0x5b, 0x48, 0xff, 0xe0][..], true),
            (&[0x48, 0x83, 0xc4, 32, 0x5b, 0xeb, 2][..], false),
            (&[0x48, 0x83, 0xc4, 32, 0xb8, 0, 0, 0, 0, 0xc3][..], false),
        ] {
            for byte in slice::from_raw_parts_mut(image.add(0x100), 0x80) {
                *byte = 0x90;
            }
            ptr::copy_nonoverlapping(code.as_ptr(), image.add(0x140), code.len());
            let mut context: Context = core::mem::zeroed();
            put(stack, 32, 0xaaaa);
            put(stack, 40, 0xbbbb);
            let result = walk(image, stack, &metadata, 0x140, 1, &mut context);
            require(
                context.rip == 0xbbbb
                    && context.gpr[4] == stack as u64 + 48
                    && context.gpr[3] == 0xaaaa,
                1960,
            );
            require(
                result.handler.is_null() == tail
                    && result.pointers.integer[3] == stack.add(32).cast(),
                1961,
            );
        }
        // Starting after each already-executed epilog instruction.
        let code = [0x48, 0x83, 0xc4, 32, 0x5b, 0xf3, 0xc3];
        ptr::copy_nonoverlapping(code.as_ptr(), image.add(0x140), code.len());
        for (pc, initial_stack, already_popped) in
            [(0x144, 32, false), (0x145, 40, true), (0x146, 40, true)]
        {
            let mut context: Context = core::mem::zeroed();
            context.gpr[4] = stack as u64 + initial_stack;
            if already_popped {
                context.gpr[3] = 0xaaaa;
            }
            put(stack, 32, 0xaaaa);
            put(stack, 40, 0xbbbb);
            let result = walk(image, stack, &metadata, pc, 1, &mut context);
            require(
                context.rip == 0xbbbb
                    && context.gpr[4] == stack as u64 + 48
                    && context.gpr[3] == 0xaaaa
                    && result.handler.is_null(),
                1962,
            );
        }
        // LEA from a frame register and a high-register pop encoding.
        let code = [0x48, 0x8d, 0x65, 16, 0x5d, 0xc3];
        ptr::copy_nonoverlapping(code.as_ptr(), image.add(0x140), code.len());
        let mut context: Context = core::mem::zeroed();
        context.gpr[4] = stack as u64 - 64;
        context.gpr[5] = stack as u64 + 32;
        put(stack, 48, 0x5555);
        put(stack, 56, 0x6666);
        let result = walk(
            image,
            stack,
            &[1, 12, 3, 0x25, 12, 3, 8, 0x52, 1, 0x50, 0, 0],
            0x140,
            0,
            &mut context,
        );
        require(
            context.gpr[5] == 0x5555
                && context.rip == 0x6666
                && context.gpr[4] == stack as u64 + 64
                && result.handler.is_null(),
            1963,
        );
        let code = [0x41, 0x5c, 0xc3];
        ptr::copy_nonoverlapping(code.as_ptr(), image.add(0x140), code.len());
        let mut context: Context = core::mem::zeroed();
        put(stack, 0, 0x7777);
        put(stack, 8, 0x8888);
        let result = walk(
            image,
            stack,
            &[1, 2, 1, 0, 2, 0xc0, 0, 0],
            0x140,
            0,
            &mut context,
        );
        require(
            context.gpr[12] == 0x7777
                && context.rip == 0x8888
                && context.gpr[4] == stack as u64 + 16
                && result.handler.is_null(),
            1964,
        );
        // Full-width ADD immediate with a real large stack frame.
        let code = [0x48, 0x81, 0xc4, 0, 8, 0, 0, 0xc3];
        ptr::copy_nonoverlapping(code.as_ptr(), image.add(0x140), code.len());
        let mut context: Context = core::mem::zeroed();
        put(stack, 2048, 0x9999);
        walk(
            image,
            stack,
            &[1, 7, 2, 0, 7, 1, 0, 1],
            0x140,
            0,
            &mut context,
        );
        require(
            context.rip == 0x9999 && context.gpr[4] == stack as u64 + 2056,
            1965,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memset(dst: *mut c_void, value: i32, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe { dst.cast::<u8>().add(i).write_volatile(value as u8) };
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcpy(dst: *mut c_void, src: *const c_void, count: usize) -> *mut c_void {
    for i in 0..count {
        unsafe {
            dst.cast::<u8>()
                .add(i)
                .write_volatile(src.cast::<u8>().add(i).read_volatile())
        };
    }
    dst
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, count: usize) -> i32 {
    for i in 0..count {
        let a = unsafe { a.cast::<u8>().add(i).read_volatile() };
        let b = unsafe { b.cast::<u8>().add(i).read_volatile() };
        if a != b {
            return i32::from(a) - i32::from(b);
        }
    }
    0
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe { ExitProcess(1999) }
}
