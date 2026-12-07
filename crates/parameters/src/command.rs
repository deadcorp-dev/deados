//! Windows argument quoting over borrowed UTF-16 and caller-owned output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capacity;
pub fn space(unit: u16) -> bool {
    matches!(unit, 32 | 9)
}
pub fn skip_spaces(line: &[u16]) -> usize {
    line.iter().take_while(|u| space(**u)).count()
}
pub fn trim(line: &[u16]) -> &[u16] {
    let start = skip_spaces(line);
    let end = line
        .iter()
        .rposition(|u| !space(*u))
        .map_or(start, |i| i + 1);
    &line[start..end]
}
pub fn argument(line: &[u16], output: &mut [u16]) -> Result<(usize, usize), Capacity> {
    let mut index = skip_spaces(line);
    let mut length = 0;
    let mut quoted = false;
    let mut push = |unit| {
        if length == output.len() {
            return Err(Capacity);
        }
        output[length] = unit;
        length += 1;
        Ok(())
    };
    while index < line.len() {
        if space(line[index]) && !quoted {
            break;
        }
        let start = index;
        while line.get(index) == Some(&92) {
            index += 1;
        }
        let slashes = index - start;
        if line.get(index) == Some(&34) {
            for _ in 0..slashes / 2 {
                push(92)?;
            }
            if slashes % 2 == 1 || (quoted && line.get(index + 1) == Some(&34)) {
                push(34)?;
                if slashes % 2 == 0 {
                    index += 1;
                }
            } else {
                quoted = !quoted;
            }
            index += 1;
        } else {
            for unit in &line[start..index] {
                push(*unit)?;
            }
            if let Some(unit) = line.get(index).filter(|unit| quoted || !space(**unit)) {
                push(*unit)?;
                index += 1;
            }
        }
    }
    Ok((length, index + skip_spaces(&line[index..])))
}
pub fn quote(
    argument: impl IntoIterator<Item = u16>,
    output: &mut [u16],
) -> Result<usize, Capacity> {
    let mut length = 0;
    let mut push = |unit| {
        if length == output.len() {
            return Err(Capacity);
        }
        output[length] = unit;
        length += 1;
        Ok(())
    };
    push(34)?;
    let mut slashes = 0;
    for unit in argument {
        if unit == 92 {
            slashes += 1;
            continue;
        }
        for _ in 0..if unit == 34 { slashes * 2 + 1 } else { slashes } {
            push(92)?;
        }
        slashes = 0;
        push(unit)?;
    }
    for _ in 0..slashes * 2 {
        push(92)?;
    }
    push(34)?;
    Ok(length)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quotes_escaped_quotes_and_arguments_preserve_utf16_boundaries() {
        let mut output = [0; 128];
        for (line, first, tail) in [
            (
                "  \"C:\\Program Files\\app.exe\"  /x",
                "C:\\Program Files\\app.exe",
                "/x",
            ),
            ("app \"two words\"", "app", "\"two words\""),
            ("a\\\"b tail", "a\"b", "tail"),
            ("\"a\"\"b\" next", "a\"b", "next"),
        ] {
            let line: std::vec::Vec<_> = line.encode_utf16().collect();
            let (n, at) = argument(&line, &mut output).unwrap();
            assert!(output[..n].iter().copied().eq(first.encode_utf16()));
            assert!(line[at..].iter().copied().eq(tail.encode_utf16()));
        }
        assert_eq!(argument(&[65, 66], &mut [0; 1]), Err(Capacity));
        assert_eq!(trim(&[9, 32, 65, 32]), &[65]);
    }
    #[test]
    fn quoting_round_trips_spaces_quotes_and_trailing_slashes() {
        let mut encoded = [0; 256];
        let mut decoded = [0; 256];
        for text in [
            "",
            "two words",
            "C:\\folder name\\",
            "quote\" followed\\",
            "日本語",
        ] {
            let count = quote(text.encode_utf16(), &mut encoded).unwrap();
            let (units, end) = argument(&encoded[..count], &mut decoded).unwrap();
            assert_eq!(end, count);
            assert!(decoded[..units].iter().copied().eq(text.encode_utf16()));
        }
        assert_eq!(quote([65], &mut [0; 2]), Err(Capacity));
    }
}
