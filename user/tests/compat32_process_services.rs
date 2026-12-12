//! Same native client on NT 10 and DeadOS for ordinary 32-bit process
//! creation. The argument names a directory holding the PE32 fixtures
//! compat32-startup-probe.exe, compat32-fault.exe and compat32-spin.exe
//! (user/tests/modules). Exit 0 passes. A failure exits with the step in
//! bits 24..31 and the child's exit code (low 24 bits) or, with bit 23
//! set, the CreateProcessW error. Steps: 1 startup probe, 2 access
//! violation, 3 two spinners on the highest processor, 4 on processor 0.
//! Build the fixtures with rustc for i686-pc-windows-msvc using rust-lld,
//! -C panic=abort, -C lto=fat, /nodefaultlib, /subsystem:windows and /entry:start.
//! For the low fixed-base regression, build the startup probe with
//! --cfg fixed_image and /base:0x400000 /fixed /dynamicbase:no /largeaddressaware:no.
//! On DeadOS, also build compat32_ntdll.rs and compat32_kernel32.rs as
//! cdylibs with /noentry into \Windows\SysWOW64, and keep the fixtures out
//! of System32 (no WoW64 file-system redirection).
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use win32::{command, *};

fn fail(step: u32, detail: u32) -> ! {
    unsafe { ExitProcess(step << 24 | detail & 0x00ff_ffff) }
}

fn join(directory: &[u16], leaf: &str) -> Vec<u16> {
    let mut path = directory.to_vec();
    if path.last() != Some(&92) {
        path.push(92);
    }
    path.extend(leaf.encode_utf16());
    path.push(0);
    path
}

unsafe fn spawn(step: u32, exe: &[u16], command: Option<&[u16]>, environment: Option<&[u16]>) -> Handle {
    unsafe {
        let mut line = command.map(<[u16]>::to_vec);
        let mut information = ProcessInformation::new();
        if CreateProcessW(
            exe.as_ptr(),
            line.as_mut().map_or(null_mut(), |line| line.as_mut_ptr()),
            null(),
            null(),
            0,
            if environment.is_some() { 0x400 } else { 0 },
            environment.map_or(null(), |block| block.as_ptr().cast()),
            null(),
            &StartupInfo::new(),
            &mut information,
        ) == 0
        {
            fail(step, 0x80_0000 | GetLastError());
        }
        if CloseHandle(information.thread) == 0 {
            fail(step, 0x7f_0001);
        }
        information.process
    }
}

unsafe fn finish(step: u32, process: Handle) -> u32 {
    unsafe {
        if WaitForSingleObject(process, 120_000) != 0 {
            fail(step, 0x7f_0002);
        }
        let mut status = 0;
        if GetExitCodeProcess(process, &mut status) == 0 || CloseHandle(process) == 0 {
            fail(step, 0x7f_0003);
        }
        status
    }
}

fn build_number() -> u16 {
    // PEB.OSBuildNumber (x64 offset 0x120), read through TEB.ProcessEnvironmentBlock.
    let peb: usize;
    unsafe {
        core::arch::asm!("mov {}, gs:[0x60]", out(reg) peb, options(nostack, readonly, preserves_flags));
        ((peb + 0x120) as *const u16).read()
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        SetErrorMode(0x8003);
    }
    let (directory, _) = command::argument(command::command_tail(command::command_line()));
    if directory.is_empty() {
        fail(0, 1);
    }
    unsafe {
        let probe = join(&directory, "compat32-startup-probe.exe");
        let mut line: Vec<u16> = Vec::new();
        line.push(34);
        line.extend_from_slice(&probe[..probe.len() - 1]);
        line.push(34);
        line.extend(" -compat32-startup".encode_utf16());
        line.push(0);
        let mut environment: Vec<u16> = Vec::new();
        environment.extend("DEADOS_COMPAT32=probe".encode_utf16());
        environment.push(0);
        environment.extend("DEADOS_COMPAT32_BUILD=".encode_utf16());
        let mut digits = [0u16; 5];
        let mut build = build_number();
        let mut count = 0;
        loop {
            digits[count] = 48 + build % 10;
            build /= 10;
            count += 1;
            if build == 0 {
                break;
            }
        }
        environment.extend(digits[..count].iter().rev());
        environment.extend([0, 0]);
        let status = finish(1, spawn(1, &probe, Some(&line), Some(&environment)));
        if status != 42 {
            fail(1, status);
        }

        let status = finish(2, spawn(2, &join(&directory, "compat32-fault.exe"), None, None));
        if status != 0xc000_0005 {
            fail(2, status);
        }

        let spin = join(&directory, "compat32-spin.exe");
        let (mut process_mask, mut system_mask) = (0usize, 0usize);
        if GetProcessAffinityMask(GetCurrentProcess(), &mut process_mask, &mut system_mask) == 0
            || system_mask == 0
        {
            fail(3, 0x7f_0004);
        }
        let highest = usize::BITS - 1 - system_mask.leading_zeros();
        for (step, cpu) in [(3, highest), (4, 0)] {
            // Children inherit the process affinity at creation.
            if SetProcessAffinityMask(GetCurrentProcess(), 1 << cpu) == 0 {
                fail(step, 0x7f_0005);
            }
            let first = spawn(step, &spin, None, None);
            let second = spawn(step, &spin, None, None);
            if SetProcessAffinityMask(GetCurrentProcess(), process_mask) == 0 {
                fail(step, 0x7f_0006);
            }
            for process in [first, second] {
                let status = finish(step, process);
                if status != 42 {
                    fail(step, status);
                }
            }
        }
        ExitProcess(0)
    }
}
