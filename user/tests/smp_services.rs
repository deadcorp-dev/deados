//! Ordinary PE contract probe. The same binary runs on Windows and DeadOS.
//! Pass the expected active processor count and a new disposable file path.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec;
use core::ptr::{null, null_mut};
use win32::ntdll::{
    NtQuerySystemInformation, ProcessorPerformanceInformation,
    SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION as CLASS,
};
use win32::{command, *};

fn require(valid: bool, failure: u32) {
    if !valid {
        unsafe { ExitProcess(failure) }
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let tail = command::command_tail(command::command_line());
    let (digits, next) = command::argument(tail);
    let expected = digits
        .iter()
        .try_fold(0u32, |n, &c| {
            let d = u32::from(c)
                .checked_sub(u32::from(b'0'))
                .filter(|d| *d < 10)?;
            n.checked_mul(10)?.checked_add(d)
        })
        .unwrap_or(0);
    let (path, _) = command::argument(&tail[next..]);
    require(expected > 0 && !path.is_empty(), 10);
    let path = command::terminated(&path);
    unsafe {
        let groups = GetActiveProcessorGroupCount();
        require(groups > 0, 11);
        let group = GetActiveProcessorCount(0);
        require(group > 0 && GetActiveProcessorCount(0xffff) == expected, 12);
        if groups == 1 {
            require(group == expected, 13);
        }
        SetLastError(0x4321);
        require(
            GetActiveProcessorCount(0xfffe) == 0 && GetLastError() == 87,
            14,
        );
        let mut returned = 0xaaaaaaaau32;
        require(
            NtQuerySystemInformation(CLASS, null_mut(), 0, &mut returned) as u32 == 0xc0000004
                && returned == group * 48,
            26,
        );
        let mut rows = vec![ProcessorPerformanceInformation::default(); group as usize + 1];
        let output = rows.as_mut_ptr().cast();
        require(
            NtQuerySystemInformation(CLASS, output, 47, &mut returned) as u32 == 0xc0000004
                && returned == group * 48,
            27,
        );
        require(
            NtQuerySystemInformation(CLASS, output, 48, &mut returned) == 0 && returned == 48,
            28,
        );
        returned = 0xaaaaaaaa;
        require(
            NtQuerySystemInformation(CLASS, null_mut(), 48, &mut returned) as u32 == 0xc0000005
                && returned == 0xaaaaaaaa,
            29,
        );
        require(
            NtQuerySystemInformation(CLASS, output.cast::<u8>().add(1).cast(), 48, &mut returned)
                as u32
                == 0x80000002
                && returned == 0xaaaaaaaa,
            30,
        );
        require(
            NtQuerySystemInformation(CLASS, output, (group + 1) * 48, &mut returned) == 0
                && returned == group * 48,
            31,
        );
        let prior = rows.clone();
        let mut times = [FileTime::default(); 3];
        require(
            GetSystemTimes(&mut times[0], &mut times[1], &mut times[2]) != 0,
            15,
        );
        let before = times.map(|t| t.ticks());
        let mut hz = 0i64;
        let mut begin = 0i64;
        let mut end = 0i64;
        require(
            QueryPerformanceFrequency(&mut hz) != 0
                && hz > 0
                && QueryPerformanceCounter(&mut begin) != 0,
            16,
        );
        Sleep(300);
        require(QueryPerformanceCounter(&mut end) != 0 && end > begin, 17);
        require(
            GetSystemTimes(&mut times[0], &mut times[1], &mut times[2]) != 0,
            18,
        );
        let after = times.map(|t| t.ticks());
        require(
            after[1] >= after[0] && after.iter().zip(before).all(|(a, b)| *a >= b),
            19,
        );
        // System times are sums of CPU time, not merely wall time. On hosts
        // with multiple groups Windows measures the primary group's CPUs.
        let total = (after[1] - before[1]) + (after[2] - before[2]);
        let expected_ticks =
            ((end - begin) as u128 * 10_000_000 * u128::from(group) / hz as u128) as u64;
        require(
            total >= expected_ticks / 2 && total <= expected_ticks.saturating_mul(2),
            20,
        );
        require(
            NtQuerySystemInformation(CLASS, rows.as_mut_ptr().cast(), group * 48, &mut returned)
                == 0
                && returned == group * 48,
            32,
        );
        for (a, b) in rows[..group as usize].iter().zip(prior) {
            require(
                a.kernel_time >= a.idle_time
                    && a.idle_time >= b.idle_time
                    && a.kernel_time >= b.kernel_time
                    && a.user_time >= b.user_time
                    && a.kernel_time + a.user_time > b.kernel_time + b.user_time,
                33,
            );
        }

        // A real 256 KiB write goes through the production scoped CPU-worker
        // staging path. Check the entire file, flush, and delete only the
        // CREATE_NEW test file we actually own.
        let file = CreateFileW(path.as_ptr(), 0xc0000000, 0, null(), 1, 0x80, null_mut());
        require(!file.is_null() && file as usize != usize::MAX, 21);
        let mut data = vec![0u8; 256 * 1024];
        for (i, b) in data.iter_mut().enumerate() {
            *b = (i % 251) as u8;
        }
        let mut n = 0;
        require(
            WriteFile(
                file,
                data.as_ptr().cast(),
                data.len() as u32,
                &mut n,
                null_mut(),
            ) != 0
                && n as usize == data.len(),
            22,
        );
        require(
            FlushFileBuffers(file) != 0 && SetFilePointerEx(file, 0, null_mut(), 0) != 0,
            23,
        );
        let mut block = [0u8; 4096];
        for chunk in data.chunks(block.len()) {
            require(
                ReadFile(
                    file,
                    block.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &mut n,
                    null_mut(),
                ) != 0
                    && n as usize == chunk.len()
                    && chunk == &block[..chunk.len()],
                24,
            );
        }
        require(
            CloseHandle(file) != 0 && DeleteFileW(path.as_ptr()) != 0,
            25,
        );
        ExitProcess(0);
    }
}
