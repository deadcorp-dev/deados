//! Compare RPC UUID behavior against Windows and exercise process-heap lifetime.
#![no_std]
#![no_main]

use core::ptr::{null, null_mut};
use deados_bindings::{ExitProcess, GetCommandLineW, rpcrt4::*};

const fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut buffer = [0; N];
    let mut at = 0;
    while at < text.len() {
        buffer[at] = text.as_bytes()[at] as u16;
        at += 1;
    }
    buffer
}

const CANONICAL: [u16; 37] = wide("00112233-4455-6677-8899-aabbccddeeff");
const UPPER: [u16; 37] = wide("00112233-4455-6677-8899-AABBCCDDEEFF");
const MALFORMED: [u16; 37] = wide("00112233-4455-6677-8899-aabbccddeezz");
const BRACED: [u16; 39] = wide("{00112233-4455-6677-8899-aabbccddeeff}");
const SAMPLE: Uuid = Uuid {
    data1: 0x00112233,
    data2: 0x4455,
    data3: 0x6677,
    data4: [0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff],
};

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut uuid = Uuid::default();
        if UuidFromStringW(UPPER.as_ptr(), &mut uuid) != 0 || uuid != SAMPLE {
            ExitProcess(1);
        }
        for malformed in [MALFORMED.as_ptr(), BRACED.as_ptr()] {
            if UuidFromStringW(malformed, &mut uuid) != 1705 || uuid != SAMPLE {
                ExitProcess(2);
            }
        }
        if UuidFromStringW(null(), &mut uuid) != 0 || uuid != Uuid::default() {
            ExitProcess(3);
        }

        let mut first = null_mut();
        let mut second = null_mut();
        if UuidToStringW(&SAMPLE, &mut first) != 0
            || first.is_null()
            || UuidToStringW(&SAMPLE, &mut second) != 0
            || second.is_null()
            || first == second
        {
            ExitProcess(4);
        }
        if !CANONICAL
            .iter()
            .enumerate()
            .all(|(at, &unit)| first.add(at).read() == unit)
        {
            ExitProcess(5);
        }
        if RpcStringFreeW(&mut first) != 0
            || !first.is_null()
            || RpcStringFreeW(&mut first) != 0
            || RpcStringFreeW(null_mut()) != 87
        {
            ExitProcess(6);
        }
        if UuidFromStringW(second, &mut uuid) != 0
            || uuid != SAMPLE
            || RpcStringFreeW(&mut second) != 0
            || !second.is_null()
        {
            ExitProcess(7);
        }

        // The extra argument selects the DeadOS guest with RDRAND disabled.
        let mut at = GetCommandLineW();
        while at.read() != 0 {
            if at.read() == b' ' as u16 && at.add(1).read() == b'f' as u16 {
                ExitProcess(if UuidCreate(&mut uuid) == 1764 && uuid == SAMPLE {
                    0
                } else {
                    8
                });
            }
            at = at.add(1);
        }
        let mut previous = uuid;
        for _ in 0..64 {
            if UuidCreate(&mut uuid) != 0
                || uuid == previous
                || uuid.data3 >> 12 != 4
                || uuid.data4[0] >> 6 != 2
            {
                ExitProcess(9);
            }
            previous = uuid;
        }
        ExitProcess(0);
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
