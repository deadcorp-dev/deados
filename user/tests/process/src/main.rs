//! This separately loaded child observes its own real startup bytes and IDs.
#![no_std]
#![no_main]
use core::slice;
use deados_win32::*;
macro_rules! w {
    ($text:literal) => {
        wide::<{ $text.len() }>($text)
    };
}
#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let command = GetCommandLineW();
        let mut length = 0;
        while *command.add(length) != 0 {
            length += 1;
        }
        let command = slice::from_raw_parts(command, length);
        let mut token = [0; 512];
        let mut at = 0;
        let (_, used) = deados_parameters::command::argument(command, &mut token).unwrap();
        at += used;
        let (units, used) =
            deados_parameters::command::argument(&command[at..], &mut token).unwrap();
        at += used;
        if token[..units]
            .iter()
            .copied()
            .eq("--association".encode_utf16())
        {
            let (units, used) =
                deados_parameters::command::argument(&command[at..], &mut token).unwrap();
            at += used;
            let name = w!("DEADOS_ASSOC_TARGET\0");
            let mut expected = [0; 512];
            let count = GetEnvironmentVariableW(name.as_ptr(), expected.as_mut_ptr(), 512) as usize;
            if count != units || token[..units] != expected[..count] {
                ExitProcess(210);
            }
            let (units, used) =
                deados_parameters::command::argument(&command[at..], &mut token).unwrap();
            at += used;
            if token[..units] != [47, 120] {
                ExitProcess(211);
            }
            let (units, used) =
                deados_parameters::command::argument(&command[at..], &mut token).unwrap();
            at += used;
            if !token[..units]
                .iter()
                .copied()
                .eq("two words".encode_utf16())
                || !deados_parameters::command::trim(&command[at..]).is_empty()
            {
                ExitProcess(212);
            }
            if GetCurrentProcessId() == 8 || GetCurrentThreadId() == 0 {
                ExitProcess(213);
            }
            let directory_name = w!("DEADOS_ASSOC_DIR\0");
            let expected_count =
                GetEnvironmentVariableW(directory_name.as_ptr(), expected.as_mut_ptr(), 512)
                    as usize;
            let count = GetCurrentDirectoryW(512, token.as_mut_ptr()) as usize;
            if count != expected_count || token[..count] != expected[..expected_count] {
                ExitProcess(214);
            }
            let mut information = [0u64; 6];
            let mut bytes = 0;
            if ntdll::NtQueryInformationProcess(
                usize::MAX,
                0,
                information.as_mut_ptr().cast(),
                48,
                &mut bytes,
            ) != 0
                || bytes != 48
                || information[5] != 8
            {
                ExitProcess(215);
            }
            ExitProcess(0);
        }
        const INHERITED: &str = "\"custom argv zero\" --startup-child \"two words\"";
        const CUSTOM: &str = "\"custom argv zero\" --custom";
        let custom = command.iter().copied().eq(CUSTOM.encode_utf16());
        if !custom && !command.iter().copied().eq(INHERITED.encode_utf16()) {
            ExitProcess(201);
        }
        let mut information = [0u64; 6];
        let mut bytes = 0;
        if ntdll::NtQueryInformationProcess(
            usize::MAX,
            0,
            information.as_mut_ptr().cast(),
            48,
            &mut bytes,
        ) != 0
            || bytes != 48
            || information[4] as u32 != GetCurrentProcessId()
            || information[5] != 8
            || GetCurrentThreadId() == 0
        {
            ExitProcess(202);
        }
        let name = w!("DEADOS_TEST\0");
        let mut value = [0u16; 64];
        let count = GetEnvironmentVariableW(name.as_ptr(), value.as_mut_ptr(), 64);
        let expected = if custom {
            "custom value"
        } else {
            "child value"
        };
        if !value[..count as usize]
            .iter()
            .copied()
            .eq(expected.encode_utf16())
        {
            ExitProcess(203);
        }
        let mut directory = [0; 260];
        let count = GetCurrentDirectoryW(260, directory.as_mut_ptr());
        if !directory[..count as usize]
            .iter()
            .copied()
            .eq("C:\\Windows".encode_utf16())
        {
            ExitProcess(204);
        }
        let private = w!("child private\0");
        if SetEnvironmentVariableW(name.as_ptr(), private.as_ptr()) == 0 {
            ExitProcess(205);
        }
        SetLastError(0x13572468);
        if GetLastError() != 0x13572468 {
            ExitProcess(206);
        }
        // A wait on the current live process with a zero timeout must time out.
        if WaitForSingleObject(usize::MAX, 0) != 0x102 {
            ExitProcess(207);
        }
        if WaitForSingleObject(usize::MAX, 2) != 0x102 {
            ExitProcess(208);
        }
        ExitProcess(0);
    }
}
