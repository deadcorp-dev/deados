//! Tokenize without retaining pointers into the application's shader strings.
//! All token slices borrow the owned shader source only while compiling.
use alloc::vec::Vec;
type Def<'a> = (&'a str, &'a str);
type Result<T> = core::result::Result<T, &'static str>;

fn next<'a>(s: &mut &'a str) -> Option<&'a str> {
    *s = s.trim_start();
    let b = s.as_bytes();
    let first = *b.first()?;
    let mut i = 1;
    if first.is_ascii_alphabetic() || first == b'_' {
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1
        }
    } else if first == b'0' && matches!(b.get(1), Some(b'x' | b'X')) {
        i = 2;
        while i < b.len() && b[i].is_ascii_hexdigit() {
            i += 1;
        }
    } else if first.is_ascii_digit() || first == b'.' && b.get(1).is_some_and(u8::is_ascii_digit) {
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
            i += 1
        }
        if i < b.len() && matches!(b[i], b'e' | b'E') {
            i += 1;
            if i < b.len() && matches!(b[i], b'+' | b'-') {
                i += 1
            }
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1
            }
        }
        if i < b.len() && matches!(b[i], b'f' | b'F') {
            i += 1
        }
    } else if b.len() >= 2
        && matches!(
            &b[..2],
            b"&&"
                | b"||"
                | b"=="
                | b"!="
                | b">="
                | b"<="
                | b"+="
                | b"-="
                | b"*="
                | b"/="
                | b"++"
                | b"--"
        )
    {
        i = 2
    }
    if first.is_ascii_digit() && matches!(b.get(i), Some(b'u' | b'U')) {
        i += 1;
    }
    let (a, t) = s.split_at(i);
    *s = t;
    Some(a)
}
fn lookup<'a>(defs: &[Def<'a>], key: &str) -> Option<&'a str> {
    defs.iter().rev().find(|def| def.0 == key).map(|d| d.1)
}
// Layout qualifiers and preprocessor conditions both accept integer
// constants in decimal, octal and hexadecimal notation.
pub(super) fn integer(word: &str) -> Result<u32> {
    let (digits, radix) = match word.as_bytes() {
        [b'0', b'x' | b'X', ..] => (&word[2..], 16),
        [b'0', ..] => (word, 8),
        [b'1'..=b'9', ..] => (word, 10),
        _ => return Err("invalid integer"),
    };
    u32::from_str_radix(digits, radix).map_err(|_| "invalid integer")
}

// GLSL preprocessor conditions are C integer constant expressions. An
// undefined name is zero; a defined one is replaced by its value.
fn condition(mut text: &str, defs: &[Def<'_>]) -> Result<bool> {
    fn operand(s: &mut &str, defs: &[Def<'_>], depth: u8) -> Result<i32> {
        Ok(match next(s).ok_or("missing condition")? {
            "!" => i32::from(operand(s, defs, depth + 1)? == 0),
            "-" => operand(s, defs, depth + 1)?.wrapping_neg(),
            "+" => operand(s, defs, depth + 1)?,
            "~" => !operand(s, defs, depth + 1)?,
            "(" => {
                let v = parse(s, defs, 0, depth + 1)?;
                if next(s) != Some(")") {
                    return Err("unterminated condition");
                }
                v
            }
            "defined" => {
                let mut key = next(s).ok_or("missing name")?;
                if key == "(" {
                    key = next(s).ok_or("missing name")?;
                    if next(s) != Some(")") {
                        return Err("expected )");
                    }
                }
                i32::from(lookup(defs, key).is_some())
            }
            word if word.as_bytes()[0].is_ascii_digit() => integer(word)? as i32,
            name => match lookup(defs, name) {
                Some(mut value) => {
                    if depth > 40 {
                        return Err("macro condition too deep");
                    }
                    let v = parse(&mut value, defs, 0, depth + 1)?;
                    if !value.trim().is_empty() {
                        return Err("unsupported conditional expression");
                    }
                    v
                }
                None if name.as_bytes()[0].is_ascii_alphabetic() || name.starts_with('_') => 0,
                None => return Err("unsupported conditional expression"),
            },
        })
    }
    fn parse(s: &mut &str, defs: &[Def<'_>], min: u8, depth: u8) -> Result<i32> {
        if depth > 40 {
            return Err("macro condition too deep");
        }
        let mut a = operand(s, defs, depth)?;
        loop {
            let mut tail = *s;
            let Some(mut op) = next(&mut tail) else {
                break;
            };
            if matches!(op, "<" | ">") && tail.starts_with(op) {
                op = if op == "<" { "<<" } else { ">>" };
                tail = &tail[1..];
            }
            let prec = match op {
                "||" => 1,
                "&&" => 2,
                "|" => 3,
                "^" => 4,
                "&" => 5,
                "==" | "!=" => 6,
                "<" | ">" | "<=" | ">=" => 7,
                "<<" | ">>" => 8,
                "+" | "-" => 9,
                "*" | "/" | "%" => 10,
                _ => break,
            };
            if prec < min {
                break;
            }
            *s = tail;
            let b = parse(s, defs, prec + 1, depth + 1)?;
            let shift = || {
                u32::try_from(b)
                    .ok()
                    .filter(|&b| b < 32)
                    .ok_or("invalid shift")
            };
            a = match op {
                "||" => i32::from(a != 0 || b != 0),
                "&&" => i32::from(a != 0 && b != 0),
                "|" => a | b,
                "^" => a ^ b,
                "&" => a & b,
                "==" => i32::from(a == b),
                "!=" => i32::from(a != b),
                "<" => i32::from(a < b),
                ">" => i32::from(a > b),
                "<=" => i32::from(a <= b),
                ">=" => i32::from(a >= b),
                "<<" => a.wrapping_shl(shift()?),
                ">>" => a.wrapping_shr(shift()?),
                "+" => a.wrapping_add(b),
                "-" => a.wrapping_sub(b),
                "*" => a.wrapping_mul(b),
                "/" => a.checked_div(b).ok_or("division by zero")?,
                _ => a.checked_rem(b).ok_or("division by zero")?,
            };
        }
        Ok(a)
    }
    let value = parse(&mut text, defs, 0, 0)?;
    if !text.trim().is_empty() {
        return Err("unsupported conditional expression");
    }
    Ok(value != 0)
}
fn expand<'a>(word: &'a str, defs: &[Def<'a>], tokens: &mut Vec<&'a str>, depth: u8) -> Result<()> {
    if depth > 16 || tokens.len() >= 65536 {
        return Err("macro expansion limit");
    }
    if let Some(mut text) = lookup(defs, word) {
        while let Some(t) = next(&mut text) {
            expand(t, defs, tokens, depth + 1)?
        }
    } else {
        tokens.try_reserve(1).map_err(|_| "token storage")?;
        tokens.push(word);
    }
    Ok(())
}
// Expand a function macro using balanced arguments on one logical line.
// Leave the macro name itself unexpanded in its own replacement list.
struct Macro<'a> {
    name: &'a str,
    params: Vec<&'a str>,
    body: &'a str,
}
impl<'a> Macro<'a> {
    fn parse(name: &'a str, mut text: &'a str) -> Result<Self> {
        let mut params = Vec::new();
        text = &text[1..];
        loop {
            let key = next(&mut text).ok_or("unfinished macro")?;
            if key == ")" && params.is_empty() {
                break;
            }
            if params.len() >= 32 || params.contains(&key) {
                return Err("invalid macro parameters");
            }
            params.push(key);
            match next(&mut text) {
                Some(",") => {}
                Some(")") => break,
                _ => return Err("unfinished macro"),
            }
        }
        Ok(Self {
            name,
            params,
            body: text,
        })
    }
    fn apply(&self, text: &mut &'a str, defs: &[Def<'a>], tokens: &mut Vec<&'a str>) -> Result<()> {
        if next(text) != Some("(") {
            return Err("missing macro arguments");
        }
        let mut depth = 0;
        let mut values = Vec::new();
        let mut start = *text;
        loop {
            let t = next(text).ok_or("unterminated macro invocation")?;
            if depth == 0 && (t == "," || t == ")") {
                let arg = start[..start.len() - text.len() - 1].trim();
                if t != ")" || !arg.is_empty() || !self.params.is_empty() {
                    values.push(arg)
                }
                if t == ")" {
                    break;
                }
                start = *text;
            } else if t == "(" {
                depth += 1
            } else if t == ")" {
                depth -= 1
            }
        }
        if self.params.len() != values.len() {
            return Err("wrong number of macro arguments");
        }
        let mut body = self.body;
        while let Some(t) = next(&mut body) {
            if let Some(i) = self.params.iter().position(|&x| x == t) {
                let mut value = values[i];
                while let Some(v) = next(&mut value) {
                    expand(v, defs, tokens, 0)?
                }
            } else {
                expand(t, defs, tokens, 0)?
            }
        }
        Ok(())
    }
}
pub(super) struct Source<'a> {
    pub words: Vec<&'a str>,
    pub version: u16,
    pub draw_instanced: bool,
    pub draw_parameters: bool,
    pub texture_multisample: bool,
    pub explicit_locations: bool,
    pub uniform_locations: bool,
    pub binding_layout: bool,
}

pub(super) fn tokens(src: &str) -> Result<Source<'_>> {
    if src.len() > 256 * 1024 || !src.is_ascii() {
        return Err("shader must be bounded ASCII");
    }
    let mut tokens = Vec::new();
    let mut defs = Vec::new();
    let mut version = None;
    defs.push(("GL_ARB_shader_draw_parameters", "1"));
    defs.push(("GL_ARB_explicit_attrib_location", "1"));
    defs.push(("GL_ARB_explicit_uniform_location", "1"));
    defs.push(("GL_ARB_shading_language_420pack", "1"));
    let mut binding_layout = false;
    let mut explicit_locations = false;
    let mut uniform_locations = false;
    let mut draw_parameters = false;
    let mut draw_instanced = false;
    let mut texture_multisample = false;
    let mut macros: Vec<Macro> = Vec::new();
    let mut stack = Vec::new();
    let mut active = true;
    let mut block = false;
    for line in src.lines() {
        let mut text = line.trim_start();
        if !block && text.starts_with('#') {
            text = &text[1..];
            let directive = next(&mut text).unwrap_or("");
            text = text.split("//").next().unwrap_or("").trim();
            match directive {
                "if" | "ifdef" | "ifndef" => {
                    if stack.len() >= 48 {
                        return Err("too many conditionals");
                    }
                    let branch = active
                        && if directive == "if" {
                            condition(text, &defs)?
                        } else {
                            lookup(&defs, text).is_some() != (directive == "ifndef")
                        };
                    stack.push((active, branch, false));
                    active = branch
                }
                "elif" | "else" => {
                    let (parent, seen, finished) = stack.last_mut().ok_or("unmatched else")?;
                    if *finished {
                        return Err("duplicate else");
                    }
                    *finished = directive == "else";
                    active = *parent && !*seen && (*finished || condition(text, &defs)?);
                    *seen |= active;
                }
                "endif" => active = stack.pop().ok_or("unmatched endif")?.0,
                _ if !active => {}
                "define" => {
                    let name = next(&mut text).ok_or("missing macro name")?;
                    if defs.len() + macros.len() > 512 {
                        return Err("macro limit");
                    }
                    if text.starts_with('(') {
                        macros.push(Macro::parse(name, text)?)
                    } else {
                        defs.push((name, text.trim()))
                    }
                }
                "undef" => {
                    defs.retain(|d| d.0 != text);
                    macros.retain(|m| m.name != text)
                }
                "version" => {
                    let mut fields = text.split_ascii_whitespace();
                    let number = fields.next().ok_or("missing GLSL version")?;
                    let profile = fields.next();
                    if version.is_some() || !tokens.is_empty() || fields.next().is_some() {
                        return Err("invalid GLSL version directive");
                    }
                    match (number, profile) {
                        ("110" | "120" | "130" | "140", None) => {}
                        (
                            "150" | "330" | "400" | "410" | "420" | "430",
                            None | Some("core" | "compatibility"),
                        ) => {
                            // These describe the supported shader profiles,
                            // independent of the context creation flags.
                            defs.push(("GL_core_profile", "1"));
                            defs.push(("GL_compatibility_profile", "1"));
                        }
                        _ => return Err("unsupported GLSL version"),
                    }
                    version = number.parse().ok();
                    defs.push(("__VERSION__", number));
                }
                "extension"
                    if text.split_once(':').is_some_and(|(key, _)| {
                        matches!(
                            key.trim(),
                            "GL_ARB_draw_instanced"
                                | "GL_ARB_texture_multisample"
                                | "GL_ARB_shader_draw_parameters"
                                | "GL_ARB_explicit_attrib_location"
                                | "GL_ARB_explicit_uniform_location"
                                | "GL_ARB_shading_language_420pack"
                                | "all"
                        )
                    }) =>
                {
                    let (key, mode) = text.split_once(':').ok_or("missing extension mode")?;
                    let enabled = match mode.trim() {
                        "enable" | "require" | "warn" => true,
                        "disable" => false,
                        _ => return Err("invalid extension mode"),
                    };
                    match key.trim() {
                        "all" => {
                            if !matches!(mode.trim(), "disable" | "warn") {
                                return Err("invalid extension mode for all");
                            }
                            explicit_locations = enabled;
                            uniform_locations = enabled;
                            binding_layout = enabled;
                            draw_instanced = enabled;
                            draw_parameters = enabled;
                            texture_multisample = enabled;
                        }
                        "GL_ARB_explicit_attrib_location" => explicit_locations = enabled,
                        "GL_ARB_explicit_uniform_location" => uniform_locations = enabled,
                        "GL_ARB_shading_language_420pack" => binding_layout = enabled,
                        "GL_ARB_draw_instanced" => draw_instanced = enabled,
                        "GL_ARB_shader_draw_parameters" => draw_parameters = enabled,
                        _ => texture_multisample = enabled,
                    }
                }
                "line" | "pragma" | "" => {}
                "extension" if !text.ends_with("require") => {}
                _ => return Err("unsupported preprocessor directive"),
            }
            continue;
        }
        while !text.is_empty() {
            if block {
                let Some((_, tail)) = text.split_once("*/") else {
                    break;
                };
                text = tail;
                block = false;
                continue;
            }
            text = text.trim_start();
            if text.starts_with("//") {
                break;
            }
            if let Some(tail) = text.strip_prefix("/*") {
                text = tail;
                block = true;
                continue;
            }
            let Some(word) = next(&mut text) else { break };
            if active {
                if let Some(m) = macros
                    .iter()
                    .rev()
                    .find(|m| m.name == word && text.trim_start().starts_with('('))
                {
                    m.apply(&mut text, &defs, &mut tokens)?
                } else {
                    expand(word, &defs, &mut tokens, 0)?
                }
            }
        }
    }
    if block || !stack.is_empty() {
        return Err("unterminated comment or conditional");
    }
    Ok(Source {
        words: tokens,
        version: version.unwrap_or(110),
        draw_instanced,
        draw_parameters,
        texture_multisample,
        explicit_locations,
        uniform_locations,
        binding_layout,
    })
}
