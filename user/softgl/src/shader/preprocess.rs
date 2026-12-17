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
    let (a, t) = s.split_at(i);
    *s = t;
    Some(a)
}
fn lookup<'a>(defs: &[Def<'a>], key: &str) -> Option<&'a str> {
    defs.iter().rev().find(|def| def.0 == key).map(|d| d.1)
}
fn condition(mut text: &str, defs: &[Def<'_>]) -> Result<bool> {
    fn parse(s: &mut &str, defs: &[Def<'_>], min: u8, depth: u8) -> Result<bool> {
        if depth > 40 {
            return Err("macro condition too deep");
        }
        let mut a = match next(s).ok_or("missing condition")? {
            "!" => !parse(s, defs, 3, depth + 1)?,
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
                lookup(defs, key).is_some()
            }
            name => {
                lookup(defs, name)
                    .unwrap_or(name)
                    .trim()
                    .parse::<i32>()
                    .unwrap_or(0)
                    != 0
            }
        };
        loop {
            let mut tail = *s;
            let prec = match next(&mut tail) {
                Some("||") => 1,
                Some("&&") => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            *s = tail;
            let b = parse(s, defs, prec + 1, depth + 1)?;
            a = if prec == 1 { a || b } else { a && b };
        }
        Ok(a)
    }
    let value = parse(&mut text, defs, 0, 0)?;
    if !text.trim().is_empty() {
        return Err("unsupported conditional expression");
    }
    Ok(value)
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
}

pub(super) fn tokens(src: &str) -> Result<Source<'_>> {
    if src.len() > 256 * 1024 || !src.is_ascii() {
        return Err("shader must be bounded ASCII");
    }
    let mut tokens = Vec::new();
    let mut defs = Vec::new();
    let mut version = None;
    let mut draw_instanced = false;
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
                    if version.is_some()
                        || !tokens.is_empty()
                        || !matches!(text, "110" | "120" | "130" | "140")
                    {
                        return Err("unsupported GLSL version");
                    }
                    version = text.parse().ok();
                    defs.push(("__VERSION__", text));
                }
                "extension"
                    if text
                        .split_once(':')
                        .is_some_and(|(key, _)| key.trim() == "GL_ARB_draw_instanced") =>
                {
                    let (_, mode) = text.split_once(':').ok_or("missing extension mode")?;
                    draw_instanced = match mode.trim() {
                        "enable" | "require" | "warn" => true,
                        "disable" => false,
                        _ => return Err("invalid extension mode"),
                    };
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
    })
}
