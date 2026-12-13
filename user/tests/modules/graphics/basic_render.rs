//! Guest-only exercise of BasicRender private data and command encoding.
use super::*;
use deados_bindings::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetDC, GetModuleHandleW, GetPixel, Rect,
    RegisterClassW, ReleaseDC, ShowWindow, Sleep, WndClassW,
};

unsafe fn allocate(device: u32) -> u32 {
    unsafe {
        let mut desc = [u32::from_le_bytes(*b"BR01"), 64, 64, 252, 0, 4096];
        let mut info: AllocationInfo = zeroed();
        info.private = desc.as_mut_ptr().cast();
        info.private_size = 24;
        let mut a: CreateAllocation = zeroed();
        a.device = device;
        a.count = 1;
        a.info = &raw mut info;
        let invalid = record("invalid_pitch", D3DKMTCreateAllocation(&mut a));
        if invalid as u32 != 0xc000000d || info.allocation != 0 {
            ExitProcess(7)
        }
        desc[3] = 272;
        info.private = desc.as_mut_ptr().cast();
        check("allocate", D3DKMTCreateAllocation(&mut a));
        info.allocation
    }
}

unsafe fn submit(c: &CreateContext, words: &[u32]) {
    unsafe {
        if c.commands.is_null() || (c.command_size as usize) < core::mem::size_of_val(words) {
            ExitProcess(8)
        }
        words
            .as_ptr()
            .copy_to_nonoverlapping(c.commands.cast(), words.len());
        let mut r: Render = zeroed();
        r.context = c.context;
        r.length = core::mem::size_of_val(words) as u32;
        check("render", D3DKMTRender(&mut r));
        record("queued", r.queued as i32);
    }
}

#[inline(never)]
pub(super) unsafe fn run(c: &CreateContext) {
    unsafe {
        // The array cannot overwrite its own count or pointer. The
        // backing is large enough for either layout on both machines.
        let mut storage = [0u64; 16];
        let request = storage.as_mut_ptr().cast::<EnumAdapters2>();
        request.write(EnumAdapters2 {
            count: 3,
            adapters: storage.as_mut_ptr().cast(),
        });
        if record("overlap", D3DKMTEnumAdapters2(request)) as u32 != 0xc000000d {
            ExitProcess(14)
        }
        let mut input: CreateAllocation = zeroed();
        input.device = c.device;
        input.count = 1;
        if record("null_info", D3DKMTCreateAllocation(&mut input)) as u32 != 0xc000000d {
            ExitProcess(15)
        }
        let mut r: Render = zeroed();
        r.context = c.context;
        r.length = 53;
        if record("bad_length", D3DKMTRender(&mut r)) as u32 != 0xc000000d {
            ExitProcess(16)
        }
        let a = allocate(c.device);
        let b = allocate(c.device);
        submit(c, &[1, a, 0x186cbb, 0, 0, 64, 64]);
        submit(c, &[1, a, 0xe29d25, 16, 16, 48, 48]);
        submit(c, &[2, a, b, 0, 0, 0, 0, 64, 64, 0, 0, 64, 64]);
        let name = [66u16, 97, 115, 105, 99, 82, 101, 110, 100, 101, 114, 0];
        let instance = GetModuleHandleW(core::ptr::null());
        let class = WndClassW {
            class_name: name.as_ptr(),
            procedure: Some(DefWindowProcW),
            instance,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            ExitProcess(9)
        }
        let hwnd = CreateWindowExW(
            0,
            name.as_ptr(),
            name.as_ptr(),
            0x00cf0000,
            150,
            140,
            270,
            300,
            null_mut(),
            null_mut(),
            instance,
            core::ptr::null(),
        );
        if hwnd.is_null() {
            ExitProcess(10)
        }
        ShowWindow(hwnd, 5);
        let mut p: Present = zeroed();
        p.context = c.context;
        p.window = hwnd;
        p.source = b;
        p.flags = 0xc1;
        p.src = Rect {
            left: 0,
            top: 0,
            right: 64,
            bottom: 64,
        };
        p.dst = Rect {
            left: 0,
            top: 0,
            right: 256,
            bottom: 256,
        };
        p.sub_count = 1;
        let region = p.src;
        p.sub_rects = &region;
        check("present", D3DKMTPresent(&mut p));
        let dc = GetDC(hwnd);
        let blue = record("outer_pixel", GetPixel(dc, 5, 5) as i32);
        let amber = record("inner_pixel", GetPixel(dc, 100, 100) as i32);
        ReleaseDC(hwnd, dc);
        Sleep(1800);
        DestroyWindow(hwnd);
        if blue != 0xbb6c18 || amber != 0x259de2 {
            ExitProcess(11)
        }
        if D3DKMTPresent(&mut p) >= 0 {
            ExitProcess(12)
        }
        for id in [a, b] {
            let close = DestroyAllocation {
                device: c.device,
                resource: 0,
                allocations: &id,
                count: 1,
            };
            check("release", D3DKMTDestroyAllocation(&close));
            if D3DKMTDestroyAllocation(&close) >= 0 {
                ExitProcess(13)
            }
        }
    }
}

/// Leave a wait and a pinned submission queued for process rundown.
pub(super) unsafe fn abandon(adapter: u32) {
    unsafe {
        let mut d: CreateDevice = zeroed();
        d.adapter.handle = adapter;
        check("second_device", D3DKMTCreateDevice(&mut d));
        let mut c: CreateContext = zeroed();
        c.device = d.device;
        c.affinity = 1;
        check("second_context", D3DKMTCreateContext(&mut c));
        let a = allocate(d.device);
        let mut f: CreateSynchronizationObject2 = zeroed();
        f.device = d.device;
        f.info.kind = 3;
        check("second_fence", D3DKMTCreateSynchronizationObject2(&mut f));
        let mut w: WaitForSynchronizationObject2 = zeroed();
        w.context = c.context;
        w.count = 1;
        w.objects[0] = f.object;
        w.data[0] = 1;
        check("park", D3DKMTWaitForSynchronizationObject2(&w));
        submit(&c, &[1, a, 0x123456, 0, 0, 64, 64]);
    }
}
