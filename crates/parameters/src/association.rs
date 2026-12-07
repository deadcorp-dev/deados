//! Registry command templates become real, safely quoted Windows arguments.
use crate::command;
struct Substitution<'a> {
    token: &'a [u16],
    target: &'a [u16],
    at: usize,
    insert: Option<usize>,
}
impl Iterator for Substitution<'_> {
    type Item = u16;
    fn next(&mut self) -> Option<u16> {
        loop {
            if let Some(at) = self.insert {
                if let Some(unit) = self.target.get(at) {
                    self.insert = Some(at + 1);
                    return Some(*unit);
                }
                self.insert = None;
            }
            let unit = *self.token.get(self.at)?;
            self.at += 1;
            if unit == 37 {
                match self.token.get(self.at) {
                    Some(49 | 76 | 108) => {
                        self.at += 1;
                        self.insert = Some(0);
                        continue;
                    }
                    Some(37) => {
                        self.at += 1;
                    }
                    _ => {}
                }
            }
            return Some(unit);
        }
    }
}
pub fn render(
    template: &[u16],
    target: &[u16],
    parameters: &[u16],
    token: &mut [u16],
    output: &mut [u16],
) -> Result<usize, u32> {
    let mut at = 0;
    let mut written = 0;
    while !command::trim(&template[at..]).is_empty() {
        let (units, used) = command::argument(&template[at..], token).map_err(|_| 206u32)?;
        at += used;
        if token[..units] == [37, 42] {
            if parameters.is_empty() {
                continue;
            }
            let required = written + usize::from(written != 0) + parameters.len();
            if required >= output.len() {
                return Err(206);
            }
            if written != 0 {
                output[written] = 32;
                written += 1;
            }
            output[written..written + parameters.len()].copy_from_slice(parameters);
            written += parameters.len();
            continue;
        }
        if token[..units].windows(2).any(|s| s == [37, 42]) {
            return Err(50);
        }
        if written != 0 {
            if written >= output.len() {
                return Err(206);
            }
            output[written] = 32;
            written += 1;
        }
        let available = output.len().checked_sub(written + 1).ok_or(206u32)?;
        written += command::quote(
            Substitution {
                token: &token[..units],
                target,
                at: 0,
                insert: None,
            },
            &mut output[written..written + available],
        )
        .map_err(|_| 206u32)?;
    }
    if written == 0 {
        return Err(1155);
    }
    output[written] = 0;
    Ok(written)
}
#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::{string::String, vec::Vec};
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }
    #[test]
    fn substitutes_inside_one_argument_and_preserves_the_complete_argument_tail() {
        let template = wide("\"C:\\Program Files\\handler.exe\" \"--file=%1\" %*");
        let target = wide("C:\\a b\\q\"uote\\");
        let tail = wide("/x \"two words\"");
        let mut token = [0; 512];
        let mut output = [0; 1024];
        let count = render(&template, &target, &tail, &mut token, &mut output).unwrap();
        let mut at = 0;
        let mut values = Vec::new();
        while at < count {
            let (n, used) = command::argument(&output[at..count], &mut token).unwrap();
            values.push(String::from_utf16(&token[..n]).unwrap());
            at += used;
        }
        assert_eq!(
            values,
            [
                "C:\\Program Files\\handler.exe",
                "--file=C:\\a b\\q\"uote\\",
                "/x",
                "two words"
            ]
        );
    }
    #[test]
    fn long_path_placeholder_and_literal_percent_are_explicit() {
        let mut token = [0; 64];
        let mut output = [0; 128];
        let count = render(
            &wide("app %L %%"),
            &wide("a b"),
            &[],
            &mut token,
            &mut output,
        )
        .unwrap();
        assert_eq!(
            String::from_utf16(&output[..count]).unwrap(),
            "\"app\" \"a b\" \"%\""
        );
        assert_eq!(
            render(&wide("app prefix%*"), &[], &[], &mut token, &mut output),
            Err(50)
        );
    }
    #[test]
    fn empty_and_oversized_commands_return_errors() {
        assert_eq!(render(&[], &[], &[], &mut [0; 8], &mut [0; 8]), Err(1155));
        assert_eq!(
            render(
                &wide("app %1"),
                &wide("long argument"),
                &[],
                &mut [0; 8],
                &mut [0; 8]
            ),
            Err(206)
        );
    }
}
