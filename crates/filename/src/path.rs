/// Canonical drive-qualified DOS paths, including dot components. Mount
/// admission is a separate concern owned by the kernel.
pub fn absolute(input: &[u16], directory: &[u16], output: &mut [u16]) -> Result<usize, u32> {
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
    if input.len() >= 2 && input[1] == 58 {
        if input.len() < 3 || !drive(input[0]) || !matches!(input[2], 92 | 47) {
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
    output[..3].copy_from_slice(&[(raw[0] as u8).to_ascii_uppercase() as u16, 58, 92]);
    let mut at = 3;
    for component in raw[3..count].split(|u| matches!(*u, 92 | 47)) {
        if component.is_empty() || component == [46] {
            continue;
        }
        if component == [46, 46] {
            if at > 3 {
                at = output[..at - 1].iter().rposition(|u| *u == 92).unwrap_or(2) + 1;
            }
            continue;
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
            ("../Fonts/tahoma.ttf", "C:\\Windows\\Fonts\\tahoma.ttf"),
            ("\\Windows\\..\\Windows\\System32", "C:\\Windows\\System32"),
            ("c:\\..\\Windows", "C:\\Windows"),
        ] {
            let input: std::vec::Vec<_> = input.encode_utf16().collect();
            let length = absolute(&input, &directory, &mut out).unwrap();
            assert!(out[..length].iter().copied().eq(expected.encode_utf16()));
        }
        assert_eq!(absolute(&[65], &directory, &mut []), Err(206));
        assert_eq!(absolute(&[65], &[], &mut out), Err(3));
        assert_eq!(absolute(&[68, 58, 92, 65], &directory, &mut out), Ok(4));
        assert_eq!(&out[..4], &[68, 58, 92, 65]);
        assert_eq!(absolute(&[92, 65], &[101, 58, 92, 66], &mut out), Ok(4));
        assert_eq!(&out[..4], &[69, 58, 92, 65]);
    }
}
