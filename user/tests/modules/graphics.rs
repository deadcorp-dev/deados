//! Public GDI32 thunk probe for both native Windows and DeadOS. Run with
//! redirected stdout on Windows, or collect debug strings from the guest.
//! The optional "b" argument also exercises the DeadOS private driver ABI.
#![no_std]
#![no_main]
#[path = "graphics/basic_render.rs"]
mod basic_render;
use core::{ffi::c_void, mem::zeroed, ptr::null_mut};
use deados_bindings::{
    ExitProcess, GetCommandLineW, GetStdHandle, OutputDebugStringA, WriteFile, d3dkmt::*,
};

fn record(name: &str, value: i32) -> i32 {
    let mut line = [0; 96];
    let len = name.len();
    line[..len].copy_from_slice(name.as_bytes());
    line[len] = b'=';
    for i in 0..8 {
        line[len + 1 + i] = b"0123456789abcdef"[((value as u32 >> (28 - 4 * i)) & 15) as usize];
    }
    line[len + 9] = b'\n';
    unsafe {
        OutputDebugStringA(line.as_ptr());
        let file = GetStdHandle(-11i32 as u32);
        if !file.is_null() && file as usize != usize::MAX {
            let mut written = 0;
            WriteFile(
                file,
                line.as_ptr().cast(),
                (len + 10) as u32,
                &mut written,
                null_mut(),
            );
        }
    }
    value
}

fn check(name: &str, status: i32) {
    if record(name, status) != 0 {
        unsafe { ExitProcess(2) }
    }
}

#[inline(never)]
unsafe fn device(adapter: u32, basic: bool) {
    unsafe {
        let mut d: CreateDevice = zeroed();
        d.adapter.handle = adapter;
        if record("device", D3DKMTCreateDevice(&mut d)) != 0 {
            if basic {
                ExitProcess(3)
            }
            return;
        }
        let mut c: CreateContext = zeroed();
        c.device = d.device;
        c.affinity = 1;
        let created = record("context", D3DKMTCreateContext(&mut c)) == 0;
        let mut f: CreateSynchronizationObject2 = zeroed();
        f.device = d.device;
        f.info.kind = 3;
        let fence = record("fence", D3DKMTCreateSynchronizationObject2(&mut f)) == 0;
        if basic && !(created && fence) {
            ExitProcess(4)
        }
        if created && fence {
            let mut signal: SignalSynchronizationObject2 = zeroed();
            signal.context = c.context;
            signal.count = 1;
            signal.objects[0] = f.object;
            signal.data[0] = 5;
            if record("signal", D3DKMTSignalSynchronizationObject2(&signal)) == 0 {
                let mut wait: WaitForSynchronizationObject2 = zeroed();
                wait.context = c.context;
                wait.count = 1;
                wait.objects[0] = f.object;
                wait.data[0] = 5;
                check("wait", D3DKMTWaitForSynchronizationObject2(&wait));
            } else if basic {
                ExitProcess(5);
            }
        }

        if basic {
            basic_render::run(&c)
        }
        if fence {
            check(
                "destroy_fence",
                D3DKMTDestroySynchronizationObject(&DestroySynchronizationObject {
                    object: f.object,
                }),
            );
        }
        if created {
            check(
                "destroy_context",
                D3DKMTDestroyContext(&DestroyContext { context: c.context }),
            );
        }
        let destroy = DestroyDevice { device: d.device };
        check("destroy_device", D3DKMTDestroyDevice(&destroy));
        record("stale_device", D3DKMTDestroyDevice(&destroy));
        if basic {
            basic_render::abandon(adapter)
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn start() -> ! {
    unsafe {
        let mut p = GetCommandLineW();
        let mut basic = false;
        while *p != 0 {
            if *p == 32 && *p.add(1) == 98 && *p.add(2) == 0 {
                basic = true
            }
            p = p.add(1);
        }
        let mut size = EnumAdapters2::default();
        record("count_query", D3DKMTEnumAdapters2(&raw mut size));
        record("count", size.count as i32);
        let mut empty = AdapterInfo::default();
        let mut tiny = EnumAdapters2 {
            count: 0,
            adapters: &raw mut empty,
        };
        let result = record("zero_capacity", D3DKMTEnumAdapters2(&raw mut tiny));
        record("capacity_out", tiny.count as i32);
        if result == 0 && empty.adapter != 0 {
            D3DKMTCloseAdapter(&CloseAdapter {
                adapter: empty.adapter,
            });
        }
        let mut bad: CreateDevice = zeroed();
        record("invalid_device", D3DKMTCreateDevice(&mut bad));
        record(
            "invalid_close",
            D3DKMTCloseAdapter(&CloseAdapter { adapter: 0 }),
        );
        let mut adapters = EnumAdapters::default();
        check("enum", D3DKMTEnumAdapters(&raw mut adapters));
        record("enum_count", adapters.count as i32);
        let mut tested = false;
        for info in &adapters.adapters[..adapters.count as usize] {
            let mut bits = 0u32;
            let q = QueryAdapterInfo {
                adapter: info.adapter,
                kind: 15,
                data: (&raw mut bits).cast(),
                size: 4,
            };
            check("type_query", D3DKMTQueryAdapterInfo(&q));
            record("type", bits as i32);
            record("sources", info.sources as i32);
            let mut again = OpenAdapterFromLuid {
                luid: info.luid,
                adapter: 0,
            };
            check("reopen", D3DKMTOpenAdapterFromLuid(&raw mut again));
            check(
                "close_reopen",
                D3DKMTCloseAdapter(&CloseAdapter {
                    adapter: again.adapter,
                }),
            );
            if bits & 1 != 0 && (!basic || bits & 7 == 5) {
                device(info.adapter, basic);
                tested = true;
            }
            check(
                "close",
                D3DKMTCloseAdapter(&CloseAdapter {
                    adapter: info.adapter,
                }),
            );
        }
        if basic && !tested {
            ExitProcess(6)
        }
        ExitProcess(0)
    }
}
#[unsafe(no_mangle)]
unsafe extern "C" fn memcpy(
    output: *mut c_void,
    input: *const c_void,
    count: usize,
) -> *mut c_void {
    let dest = output.cast::<u8>();
    let source = input.cast::<u8>();
    for index in 0..count {
        unsafe {
            dest.add(index)
                .write_volatile(source.add(index).read_volatile())
        };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memset(output: *mut c_void, value: i32, count: usize) -> *mut c_void {
    let dest = output.cast::<u8>();
    for index in 0..count {
        unsafe { dest.add(index).write_volatile(value as u8) };
    }
    output
}

#[unsafe(no_mangle)]
unsafe extern "C" fn memcmp(left: *const c_void, right: *const c_void, count: usize) -> i32 {
    let left = left.cast::<u8>();
    let right = right.cast::<u8>();
    for index in 0..count {
        let left = unsafe { left.add(index).read_volatile() };
        let right = unsafe { right.add(index).read_volatile() };
        if left != right {
            return i32::from(left) - i32::from(right);
        }
    }
    0
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    unsafe { ExitProcess(255) }
}
