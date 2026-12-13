pub mod display;

/// Canonical drive-qualified DOS paths, including dot components. Mount
/// admission is a separate concern owned by the kernel.
pub fn absolute(input: &[u16], directory: &[u16], output: &mut [u16]) -> Result<usize, u32> {
    resolve(input, directory, output, false)
}

/// `absolute` with the Windows full-path treatment of trailing dots and
/// spaces, as file system calls resolve a name: the final component loses all
/// of them, and an earlier component loses one trailing dot unless another dot
/// precedes it. A final component left empty names its directory.
pub fn full_name(input: &[u16], directory: &[u16], output: &mut [u16]) -> Result<usize, u32> {
    resolve(input, directory, output, true)
}

fn resolve(input: &[u16], directory: &[u16], output: &mut [u16], trim: bool) -> Result<usize, u32> {
    if output.len() < 3 {
        return Err(206);
    }
    let input = if input.starts_with(&[92, 92, 63, 92]) {
        &input[4..]
    } else {
        input
    };
    if input.is_empty() || input.contains(&0) || input.contains(&34) {
        return Err(123);
    }
    let mut raw = [0; 1024];
    let count;
    let qualified = input.get(1) == Some(&58);
    if qualified && input.get(2).is_some_and(|&unit| matches!(unit, 92 | 47)) {
        if !drive(input[0]) {
            return Err(3);
        }
        if input.len() > raw.len() {
            return Err(206);
        }
        raw[..input.len()].copy_from_slice(input);
        count = input.len();
    } else if matches!(input[0], 92 | 47) {
        if input.len() > 1 && matches!(input[1], 92 | 47) {
            return Err(3);
        }
        if input.len() + 2 > raw.len() {
            return Err(206);
        }
        if directory.len() < 3 || !drive(directory[0]) || directory[1] != 58 {
            return Err(3);
        }
        raw[..2].copy_from_slice(&[directory[0], 58]);
        raw[2..2 + input.len()].copy_from_slice(input);
        count = input.len() + 2;
    } else {
        // No saved per-drive directory is available for other drives.
        // Match Windows' root fallback in that case.
        let root = [input[0], 58, 92];
        let mut directory = directory;
        let input = if qualified {
            if !drive(input[0])
                || directory.len() < 3
                || !drive(directory[0])
            {
                return Err(3);
            }
            if !(input[0] as u8).eq_ignore_ascii_case(&(directory[0] as u8)) {
                directory = &root;
            }
            &input[2..]
        } else {
            input
        };
        if directory.len() + input.len() + 1 > raw.len() {
            return Err(206);
        }
        raw[..directory.len()].copy_from_slice(directory);
        let mut at = directory.len();
        if raw[..at].last() != Some(&92) {
            raw[at] = 92;
            at += 1;
        }
        raw[at..at + input.len()].copy_from_slice(input);
        count = at + input.len();
    }
    if count < 3 || !drive(raw[0]) || raw[1] != 58 || !matches!(raw[2], 92 | 47) {
        return Err(3);
    }
    let letter = u16::from((raw[0] as u8).to_ascii_uppercase());
    output[..3].copy_from_slice(&[letter, 58, 92]);
    let mut at = 3;
    let mut components = raw[3..count].split(|u| matches!(*u, 92 | 47)).peekable();
    while let Some(mut component) = components.next() {
        if component.is_empty() || component == [46] {
            continue;
        }
        if component == [46, 46] {
            if at > 3 {
                at = output[..at - 1].iter().rposition(|u| *u == 92).unwrap_or(2) + 1;
            }
            continue;
        }
        if trim && components.peek().is_none() {
            let end = component.iter().rposition(|u| !matches!(*u, 32 | 46));
            component = &component[..end.map_or(0, |index| index + 1)];
            if component.is_empty() {
                continue;
            }
        } else if trim && component.len() > 1 && component.ends_with(&[46]) {
            let stem = &component[..component.len() - 1];
            if !stem.ends_with(&[46]) {
                component = stem;
            }
        }
        if component
            .iter()
            .any(|u| matches!(*u, 58 | 42 | 63 | 60 | 62 | 124))
        {
            return Err(123);
        }
        if at + component.len() + 1 > output.len() {
            return Err(206);
        }
        output[at..at + component.len()].copy_from_slice(component);
        at += component.len();
        output[at] = 92;
        at += 1;
    }
    if at > 3 {
        at -= 1;
    }
    Ok(at)
}
fn drive(unit: u16) -> bool {
    (65..=90).contains(&unit) || (97..=122).contains(&unit)
}
#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    #[test]
    fn resolves_relative_rooted_and_dot_components_with_explicit_capacity() {
        let directory: std::vec::Vec<_> = "C:\\Windows\\System32".encode_utf16().collect();
        let mut out = [0; 512];
        for (input, expected) in [
            ("c:", "C:\\Windows\\System32"),
            ("C:..\\Fonts", "C:\\Windows\\Fonts"),
            ("c:relative", "C:\\Windows\\System32\\relative"),
            ("../Fonts/tahoma.ttf", "C:\\Windows\\Fonts\\tahoma.ttf"),
            ("\\Windows\\..\\Windows\\System32", "C:\\Windows\\System32"),
            ("c:\\..\\Windows", "C:\\Windows"),
        ] {
            let input: std::vec::Vec<_> = input.encode_utf16().collect();
            let length = absolute(&input, &directory, &mut out).unwrap();
            assert!(out[..length].iter().copied().eq(expected.encode_utf16()));
        }
        assert_eq!(absolute(&[68, 58], &directory, &mut out), Ok(3));
        assert_eq!(&out[..3], &[68, 58, 92]);
        assert_eq!(absolute(&[68, 58, 65], &directory, &mut out), Ok(4));
        assert_eq!(&out[..4], &[68, 58, 92, 65]);
        assert_eq!(absolute(&[65], &directory, &mut []), Err(206));
        assert_eq!(absolute(&[65], &[], &mut out), Err(3));
        assert_eq!(absolute(&[68, 58, 92, 65], &directory, &mut out), Ok(4));
        assert_eq!(&out[..4], &[68, 58, 92, 65]);
        assert_eq!(absolute(&[92, 65], &[101, 58, 92, 66], &mut out), Ok(4));
        assert_eq!(&out[..4], &[69, 58, 92, 65]);
    }

    #[test]
    fn full_names_trim_trailing_dots_and_spaces_as_windows_does() {
        let directory: std::vec::Vec<_> = "C:\\Work".encode_utf16().collect();
        let mut out = [0; 512];
        for (input, expected) in [
            ("C:\\a. ", "C:\\a"),
            ("C:\\a . .", "C:\\a"),
            ("C:\\a.\\b", "C:\\a\\b"),
            ("C:\\a. \\b", "C:\\a. \\b"),
            ("C:\\a \\b", "C:\\a \\b"),
            ("C:\\a..\\b", "C:\\a..\\b"),
            ("C:\\a\\...\\b", "C:\\a\\...\\b"),
            ("C:\\a\\ .\\b", "C:\\a\\ \\b"),
            ("C:\\a\\b. \\", "C:\\a\\b. "),
            ("C:\\a\\b.\\", "C:\\a\\b"),
            ("C:\\a\\...", "C:\\a"),
            ("C:\\a\\.. ", "C:\\a"),
            ("C:\\a\\. ", "C:\\a"),
            ("C:\\a\\ ", "C:\\a"),
            ("trail ", "C:\\Work\\trail"),
            ("C:\\.. ", "C:\\"),
        ] {
            let units: std::vec::Vec<_> = input.encode_utf16().collect();
            let length = full_name(&units, &directory, &mut out).unwrap();
            let actual = std::string::String::from_utf16(&out[..length]).unwrap();
            assert_eq!(actual, expected, "{input}");
        }
        let units: std::vec::Vec<_> = "C:\\a. ".encode_utf16().collect();
        let length = absolute(&units, &directory, &mut out).unwrap();
        assert_eq!(
            std::string::String::from_utf16(&out[..length]).unwrap(),
            "C:\\a. "
        );
    }
}
