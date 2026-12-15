//! Bounded NT filename expressions shared by filesystem and client dialogs.
#![no_std]
#![forbid(unsafe_code)]
pub mod path;

/// One directory component, measured in UTF-16 code units.
pub const MAX_EXPRESSION: usize = 255;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Expression;
pub fn from_win32(pattern: &[u16], output: &mut [u16]) -> Result<usize, Expression> {
    let pattern = if pattern == [42, 46, 42] {
        &[42][..]
    } else {
        pattern
    };
    if pattern.len() > MAX_EXPRESSION
        || pattern.len() > output.len()
        || pattern
            .iter()
            .any(|u| matches!(*u, 0 | 92 | 47 | 58 | 60 | 62 | 34))
    {
        return Err(Expression);
    }
    for (index, unit) in pattern.iter().enumerate() {
        output[index] = match *unit {
            63 => 62,
            42 if pattern.get(index + 1) == Some(&46) => 60,
            46 if index + 1 == pattern.len()
                || pattern
                    .get(index + 1)
                    .is_some_and(|u| matches!(*u, 42 | 63)) =>
            {
                34
            }
            unit => unit,
        };
    }
    Ok(pattern.len())
}
pub fn win32_matches(pattern: &[u16], name: &[u16]) -> bool {
    let mut expression = [0; MAX_EXPRESSION];
    from_win32(pattern, &mut expression).is_ok_and(|n| matches(&expression[..n], name))
}
#[cfg(test)]
mod tests {
    #[test]
    fn component_limit_counts_utf16_units_and_bounds_translation() {
        let mut name = [97; 255];
        name[252..].copy_from_slice(&[0x00e9, 0xd83d, 0xde00]);
        let mut pattern = name;
        pattern[252] = 0x00c9;
        assert!(super::win32_matches(&pattern, &name));
        pattern[251] = 63;
        assert!(super::win32_matches(&pattern, &name));
        pattern[251] = 42;
        assert!(super::win32_matches(&pattern, &name));
        pattern[254] = 0xde01;
        assert!(!super::win32_matches(&pattern, &name));
        let mut output = [0xaaaa; 256];
        assert!(super::from_win32(&[65; 256], &mut output).is_err());
        assert!(super::from_win32(&name, &mut output[..254]).is_err());
        assert_eq!(output, [0xaaaa; 256]);
        assert_eq!(super::from_win32(&name, &mut output), Ok(255));
        assert_eq!(&output[..255], &name);
        assert_eq!(output[255], 0xaaaa);
    }

    #[test]
    fn win32_patterns_keep_extensionless_names_and_dos_optional_suffixes() {
        fn wide<const N: usize>(text: &str) -> [u16; N] {
            let mut out = [0; N];
            for (unit, byte) in out.iter_mut().zip(text.bytes()) {
                *unit = byte as u16;
            }
            out
        }
        assert!(super::win32_matches(
            &wide::<3>("*.*"),
            &wide::<7>("Windows")
        ));
        assert!(super::win32_matches(
            &wide::<5>("*.exe"),
            &wide::<10>("a.part.EXE")
        ));
        assert!(!super::win32_matches(
            &wide::<5>("*.exe"),
            &wide::<5>("x.dll")
        ));
        assert!(super::win32_matches(
            &wide::<5>("name."),
            &wide::<4>("name")
        ));
        assert!(super::win32_matches(&wide::<5>("a?.x?"), &wide::<3>("a.x")));
        assert!(super::matches(&[42, 0x394], &[0x6771, 0x3b4]));
        assert_eq!(super::upper(0xdf), 0xdf);
        assert_eq!(super::upper(0xd83d), 0xd83d);
        assert!(!super::matches(&[0xe9], &[101, 0x301]));
        assert!(super::from_win32(&[65; 129], &mut [0; 128]).is_err());
    }
}
/// Finite-state evaluation of the NT filename-expression grammar.
pub fn matches(pattern: &[u16], name: &[u16]) -> bool {
    if pattern.len() > MAX_EXPRESSION {
        return false;
    }
    // Exact path conversions can query every component of a long path.
    // They need no wildcard state or per-character expression scan.
    if !pattern.iter().any(|u| matches!(*u, 34 | 42 | 60 | 62 | 63)) {
        return pattern.len() == name.len()
            && pattern
                .iter()
                .zip(name)
                .all(|(&a, &b)| a == b || upper(a) == upper(b));
    }
    let mut states = [false; MAX_EXPRESSION + 1];
    states[0] = true;
    let last_dot = name.iter().rposition(|&u| u == 46);
    for position in 0..=name.len() {
        let mut next = [false; MAX_EXPRESSION + 1];
        for index in 0..pattern.len() {
            if !states[index] {
                continue;
            }
            let ch = name.get(position).copied();
            match pattern[index] {
                42 | 60 => {
                    states[index + 1] = true;
                    if ch.is_some() && (pattern[index] == 42 || last_dot != Some(position)) {
                        next[index] = true;
                    }
                }
                62 if ch.is_none() || ch == Some(46) => states[index + 1] = true,
                34 if ch.is_none() => states[index + 1] = true,
                63 | 62 if ch.is_some() => next[index + 1] = true,
                34 if ch == Some(46) => next[index + 1] = true,
                unit if ch.is_some_and(|ch| upper(ch) == upper(unit)) => next[index + 1] = true,
                _ => {}
            }
        }
        if position == name.len() {
            return states[pattern.len()];
        }
        states = next;
    }
    false
}
/// Locale-independent comparison key for one UTF-16 unit. Preserve
/// surrogates and mappings that would expand or change the unit count.
pub fn upper(unit: u16) -> u16 {
    if unit <= 127 {
        return (unit as u8).to_ascii_uppercase() as u16;
    }
    let Some(c) = char::from_u32(u32::from(unit)) else {
        return unit;
    };
    let mut mapped = c.to_uppercase();
    match (mapped.next(), mapped.next()) {
        (Some(c), None) if c.len_utf16() == 1 => c as u16,
        _ => unit,
    }
}
