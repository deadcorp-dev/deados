//! Translation between the DOS drive namespace and the mounted file namespace.
//! This is spelling only: the runtime storage owner admits mounted drives.
use super::foreign::{MOUNT_PREFIX, VOLUME_SLOTS};

pub const BOOT_PREFIX: [u16; 18] = deados_abi::ascii_wide("\\Device\\BootVolume");

fn letter(unit: u16) -> Option<u16> {
    let unit = u8::try_from(unit).ok()?.to_ascii_uppercase();
    let external = unit
        .checked_sub(b'D')
        .is_some_and(|i| usize::from(i) < VOLUME_SLOTS);
    (unit == b'C' || external).then_some(u16::from(unit))
}

pub fn dos_to_native(path: &[u16], output: &mut [u16]) -> Result<usize, u32> {
    if path.len() < 3 || path[1..3] != [58, 92] {
        return Err(3);
    }
    let drive = letter(path[0]).ok_or(3u32)?;
    let prefix: &[u16] = if drive == 67 {
        &BOOT_PREFIX
    } else {
        &MOUNT_PREFIX
    };
    let prefix_len = prefix.len() + if drive == 67 { 0 } else { 2 };
    let length = prefix_len.checked_add(path.len() - 2).ok_or(206u32)?;
    if length > output.len() {
        return Err(206);
    }
    output[..prefix.len()].copy_from_slice(prefix);
    if drive != 67 {
        output[prefix.len()..prefix_len].copy_from_slice(&[92, drive]);
    }
    output[prefix_len..length].copy_from_slice(&path[2..]);
    Ok(length)
}

/// Convert a canonical native name, including a mounted volume root itself.
pub fn native_to_dos(path: &[u16], output: &mut [u16]) -> Result<usize, u32> {
    let (drive, rest) = if let Some(rest) = path.strip_prefix(&MOUNT_PREFIX)
        && rest.len() >= 2
        && rest[0] == 92
        && rest.get(2).is_none_or(|c| *c == 92)
        && let Some(drive) = letter(rest[1]).filter(|c| *c != 67)
    {
        (drive, &rest[2..])
    } else if let Some(rest) = path.strip_prefix(&BOOT_PREFIX) {
        (67, rest)
    } else {
        return Err(3);
    };
    if !rest.is_empty() && rest[0] != 92 {
        return Err(3);
    }
    let length = 2 + rest.len().max(1);
    if length > output.len() {
        return Err(206);
    }
    output[..2].copy_from_slice(&[drive, 58]);
    if rest.is_empty() {
        output[2] = 92;
    } else {
        output[2..length].copy_from_slice(rest);
    }
    Ok(length)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn mounted_drive_names_round_trip_without_internal_mount_prefix() {
        for drive in b'C'..=b'K' {
            let mut input = wide("C:\\Programs\\Example.exe");
            input[0] = u16::from(drive.to_ascii_lowercase());
            let mut native = [0; 512];
            let n = dos_to_native(&input, &mut native).unwrap();
            let mut dos = [0; 512];
            let m = native_to_dos(&native[..n], &mut dos).unwrap();
            input[0] = u16::from(drive);
            assert_eq!(&dos[..m], input);
            let n = dos_to_native(&input[..3], &mut native).unwrap();
            let m = native_to_dos(&native[..n - 1], &mut dos).unwrap();
            assert_eq!(&dos[..m], &input[..3]);
        }
    }

    #[test]
    fn rejects_unsupported_drives_and_insufficient_buffers() {
        assert_eq!(dos_to_native(&wide("L:\\file.exe"), &mut [0; 512]), Err(3));
        assert_eq!(dos_to_native(&wide("D:file.exe"), &mut [0; 512]), Err(3));
        assert_eq!(dos_to_native(&wide("D:\\file.exe"), &mut [0; 4]), Err(206));
        assert_eq!(
            native_to_dos(&wide("\\Device\\BootVolumeOther\\foo"), &mut [0; 512]),
            Err(3)
        );
        assert_eq!(
            native_to_dos(
                &wide("\\Device\\BootVolume\\Volumes\\Dog\\foo"),
                &mut [0; 512]
            ),
            Ok(18)
        );
    }
}
