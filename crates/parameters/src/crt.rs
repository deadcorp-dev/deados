//! Legacy MSVCRT command parsing over counted UTF-16. The first argument and
//! doubled quotes have different rules from the shell's ordinary arguments.
use crate::command::{Capacity, space};

struct Text<'a> {
    output: &'a mut [u16],
    used: usize,
}
impl Text<'_> {
    fn push(&mut self, unit: u16) -> Result<(), Capacity> {
        *self.output.get_mut(self.used).ok_or(Capacity)? = unit;
        self.used += 1;
        Ok(())
    }
}
/// Write NUL-terminated strings and their starting offsets. Output is staging;
/// on capacity failure the caller must discard it. No initial whitespace is
/// skipped: it represents an empty argv[0] in the legacy CRT contract.
pub fn arguments(
    line: &[u16],
    output: &mut [u16],
    starts: &mut [usize],
) -> Result<usize, Capacity> {
    let mut at = 0;
    let mut text = Text { output, used: 0 };
    let mut count = 0;
    *starts.get_mut(count).ok_or(Capacity)? = 0;
    count += 1;
    let mut quoted = false;
    while let Some(&unit) = line.get(at) {
        if space(unit) && !quoted {
            break;
        }
        if unit == 34 {
            quoted = !quoted;
        } else {
            text.push(unit)?;
        }
        at += 1;
    }
    text.push(0)?;
    loop {
        while line.get(at).is_some_and(|u| space(*u)) {
            at += 1;
        }
        if at == line.len() {
            return Ok(count);
        }
        *starts.get_mut(count).ok_or(Capacity)? = text.used;
        count += 1;
        quoted = false;
        while at < line.len() && (quoted || !space(line[at])) {
            let first = at;
            while line.get(at) == Some(&92) {
                at += 1;
            }
            let slashes = at - first;
            if line.get(at) == Some(&34) {
                for _ in 0..slashes / 2 {
                    text.push(92)?;
                }
                if slashes % 2 != 0 {
                    text.push(34)?;
                } else {
                    if quoted && line.get(at + 1) == Some(&34) {
                        text.push(34)?;
                        at += 1;
                    }
                    // Legacy MSVCRT closes quote mode after a doubled quote.
                    quoted = !quoted;
                }
                at += 1;
            } else {
                for _ in 0..slashes {
                    text.push(92)?;
                }
                if let Some(&unit) = line.get(at).filter(|u| quoted || !space(**u)) {
                    text.push(unit)?;
                    at += 1;
                }
            }
        }
        text.push(0)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_program_name_and_doubled_quotes_match_native_observations() {
        for (input, expected) in [
            ("  probe.exe alpha", &["", "probe.exe", "alpha"][..]),
            ("\"\" a", &["", "a"]),
            ("pre\" two \"post tail", &["pre two post", "tail"]),
            ("\"one\\\\\\\"two\" tail", &["one\\\\\\two tail"]),
            ("probe.exe \"a\"\"b\" tail", &["probe.exe", "a\"b tail"]),
            ("probe.exe \"a\"\" b\" \"c", &["probe.exe", "a\"", "b c"]),
            (
                "probe.exe \"\" \"two words\"",
                &["probe.exe", "", "two words"],
            ),
            ("", &[""]),
        ] {
            let line: std::vec::Vec<_> = input.encode_utf16().collect();
            let mut output = [0; 128];
            let mut starts = [0; 16];
            let count = arguments(&line, &mut output, &mut starts).unwrap();
            assert_eq!(count, expected.len());
            for (i, text) in expected.iter().enumerate() {
                let begin = starts[i];
                let end = output[begin..].iter().position(|v| *v == 0).unwrap() + begin;
                assert!(
                    output[begin..end].iter().copied().eq(text.encode_utf16()),
                    "{input:?}"
                );
            }
        }
    }
    #[test]
    fn bounded_output_and_utf16_surrogates_are_preserved() {
        assert_eq!(arguments(&[65], &mut [], &mut [0; 1]), Err(Capacity));
        assert_eq!(
            arguments(&[65, 32, 66], &mut [0; 4], &mut [0; 1]),
            Err(Capacity)
        );
        let line = [65, 32, 34, 0xd801, 0xdc37, 34];
        let mut output = [0; 8];
        let mut starts = [0; 3];
        assert_eq!(arguments(&line, &mut output, &mut starts), Ok(2));
        assert_eq!(&output[starts[1]..starts[1] + 3], &[0xd801, 0xdc37, 0]);
    }
}
