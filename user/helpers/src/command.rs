//! Shared Unicode command-line and process launching support.
use alloc::{vec, vec::Vec};
use core::ptr::{null, null_mut};

use crate::{
    runtime::{OwnedHandle, units},
    *,
};

pub fn command_line() -> &'static [u16] {
    unsafe { units(GetCommandLineW()) }
}

/// Return the first Windows argument and the offset of the rest of the line.
pub fn argument(line: &[u16]) -> (Vec<u16>, usize) {
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    let mut index = skip_spaces(line);
    let mut value = Vec::new();
    let mut quoted = false;
    while index < line.len() {
        if space(line[index]) && !quoted {
            break;
        }
        let start = index;
        while line.get(index) == Some(&SLASH) {
            index += 1;
        }
        let slashes = index - start;
        if line.get(index) == Some(&QUOTE) {
            value.extend(core::iter::repeat_n(SLASH, slashes / 2));
            if slashes % 2 == 1 || (quoted && line.get(index + 1) == Some(&QUOTE)) {
                value.push(QUOTE);
                if slashes % 2 == 0 {
                    index += 1;
                }
            } else {
                quoted = !quoted;
            }
            index += 1;
        } else {
            value.extend_from_slice(&line[start..index]);
            if let Some(&unit) = line.get(index).filter(|&&unit| quoted || !space(unit)) {
                value.push(unit);
                index += 1;
            }
        }
    }
    index += skip_spaces(&line[index..]);
    (value, index)
}

pub fn space(unit: u16) -> bool {
    unit == u16::from(b' ') || unit == u16::from(b'\t')
}

pub fn skip_spaces(line: &[u16]) -> usize {
    line.iter().take_while(|&&unit| space(unit)).count()
}

pub fn command_tail(line: &[u16]) -> &[u16] {
    let (_, start) = argument(line);
    &line[start..]
}

pub fn terminated(line: &[u16]) -> Vec<u16> {
    line.iter().copied().chain([0]).collect()
}

pub fn expand_environment(line: &[u16]) -> Vec<u16> {
    let input = terminated(line);
    let needed = unsafe { ExpandEnvironmentStringsW(input.as_ptr(), null_mut(), 0) };
    if needed > 32_768 || needed == 0 {
        return line.to_vec();
    }
    let mut expanded = vec![0; needed as usize];
    let actual =
        unsafe { ExpandEnvironmentStringsW(input.as_ptr(), expanded.as_mut_ptr(), needed) };
    if actual == 0 || actual > needed {
        return line.to_vec();
    }
    expanded.truncate(actual as usize - 1);
    expanded
}

/// Start an executable and return an owned process handle.
pub fn spawn(
    application: Option<&[u16]>,
    line: &[u16],
    flags: u32,
    stdio: Option<[Handle; 3]>,
) -> Result<OwnedHandle, u32> {
    spawn_with_id(application, line, flags, stdio).map(|(process, _)| process)
}

/// Keep the PID from CreateProcessW for callers tracking console membership.
pub fn spawn_with_id(
    application: Option<&[u16]>,
    line: &[u16],
    flags: u32,
    stdio: Option<[Handle; 3]>,
) -> Result<(OwnedHandle, u32), u32> {
    let executable = application.map(terminated);
    let mut command = terminated(line);
    let mut startup = StartupInfo::new();
    if let Some([input, output, error]) = stdio {
        startup.flags = 0x100; // STARTF_USESTDHANDLES
        startup.standard_input = input;
        startup.standard_output = output;
        startup.standard_error = error;
    }
    let mut child = ProcessInformation::new();
    let success = unsafe {
        CreateProcessW(
            executable.as_ref().map_or(null(), |path| path.as_ptr()),
            command.as_mut_ptr(),
            null(),
            null(),
            i32::from(stdio.is_some()),
            flags,
            null(),
            null(),
            &startup,
            &mut child,
        )
    };
    if success == 0 {
        return Err(unsafe { GetLastError() });
    }
    unsafe { CloseHandle(child.thread) };
    let process = unsafe { OwnedHandle::new(child.process) }.ok_or(6u32)?;
    Ok((process, child.process_id))
}
