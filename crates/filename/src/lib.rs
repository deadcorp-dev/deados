//! Bounded NT filename expressions shared by filesystem and client dialogs.
#![no_std]
#![forbid(unsafe_code)]
pub mod path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]

pub struct Expression;
pub fn from_win32(pattern: &[u16], output: &mut [u16; 128]) -> Result<usize, Expression> {
    let pattern = if pattern == [42, 46, 42] {
        &[42][..]
    } else {
        pattern
    };
    if pattern.len() > 128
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
    let mut expression = [0; 128];
    from_win32(pattern, &mut expression).is_ok_and(|n| matches(&expression[..n], name))
}
#[cfg(test)]
mod tests {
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
        assert!(super::from_win32(&[65; 129], &mut [0; 128]).is_err());
    }
}
// Finite-state evaluation of the NT filename-expression grammar. Catalog
// basenames and this filesystem's folding policy are explicitly ASCII.
pub fn matches(pattern: &[u16], name: &[u16]) -> bool {
    if pattern.len() > 128 {
        return false;
    }
    let mut states = [false; 129];
    states[0] = true;
    let last_dot = name.iter().rposition(|&u| u == 46);
    for position in 0..=name.len() {
        let mut next = [false; 129];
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
fn upper(unit: u16) -> u16 {
    if (97..=122).contains(&unit) {
        unit - 32
    } else {
        unit
    }
}
