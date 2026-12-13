//! Bounded, language-neutral Win32 private assemblies. Accept UTF-8 XML
//! with a default asm.v1 namespace. No entity expansion, external DTDs or
//! redirects. Names used for probing are single, validated path components.
use super::{File, resources::Name};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dependency<'a> {
    pub name: &'a str,
    version: [u16; 4],
    architecture: &'a str,
}
pub type Dependencies<'a> = [Option<Dependency<'a>>; 16];
const NS: &str = "urn:schemas-microsoft-com:asm.v1";

fn attributes<'a>(mut text: &'a str, wanted: &str) -> Option<&'a str> {
    let mut result = None;
    while !text.trim().is_empty() {
        let (key, rest) = text.trim_start().split_once('=')?;
        let key = key.trim_end();
        if key.is_empty() || key.contains(char::is_whitespace) {
            return None;
        }
        let rest = rest.trim_start();
        let quote = rest.chars().next()?;
        if !matches!(quote, '\'' | '"') {
            return None;
        }
        let (v, tail) = rest[1..].split_once(quote)?;
        if key == wanted {
            if result.is_some() {
                return None;
            }
            result = Some(v)
        }
        text = tail;
    }
    result
}

fn walk<'a>(data: &'a [u8], mut visit: impl FnMut(&[&str], &'a str)) -> Option<()> {
    if data.len() > 128 * 1024 {
        return None;
    }
    let mut text =
        core::str::from_utf8(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(data)).ok()?;
    let mut stack = [""; 24];
    let mut depth = 0;
    let mut root = false;
    while let Some((_, tail)) = text.split_once('<') {
        if let Some(after) = tail.strip_prefix("!--") {
            text = after.split_once("-->")?.1;
            continue;
        }
        if let Some(after) = tail.strip_prefix('?') {
            text = after.split_once("?>")?.1;
            continue;
        }
        if let Some(after) = tail.strip_prefix("![CDATA[") {
            text = after.split_once("]]>")?.1;
            continue;
        }
        if tail.starts_with('!') {
            return None;
        }
        let (tag, rest) = tail.split_once('>')?;
        text = rest;
        let tag = tag.trim_end();
        if let Some(close) = tag.strip_prefix('/') {
            if depth == 0 || stack[depth - 1] != close {
                return None;
            }
            depth -= 1;
            continue;
        }
        let body = tag.strip_suffix('/').unwrap_or(tag);
        let (name, fields) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        if depth == 0 {
            if root
                || name != "assembly"
                || attributes(fields, "xmlns") != Some(NS)
                || attributes(fields, "manifestVersion") != Some("1.0")
            {
                return None;
            }
            root = true;
        }
        *stack.get_mut(depth)? = name;
        depth += 1;
        visit(&stack[..depth], fields);
        if tag.ends_with('/') {
            depth -= 1
        }
    }
    (root && depth == 0).then_some(())
}

fn identity(fields: &str) -> Option<Dependency<'_>> {
    if attributes(fields, "type")? != "win32"
        || attributes(fields, "publicKeyToken").is_some()
        || !matches!(attributes(fields, "language"), None | Some("*"))
    {
        return None;
    }
    let name = attributes(fields, "name")?;
    if name.is_empty()
        || name.len() > 96
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return None;
    }
    let mut version = [0u16; 4];
    let mut parts = attributes(fields, "version")?.split('.');
    for n in &mut version {
        let part = parts.next()?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *n = part.parse().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(Dependency {
        name,
        version,
        architecture: attributes(fields, "processorArchitecture").unwrap_or("*"),
    })
}
fn parse(bytes: &[u8]) -> Option<Dependencies<'_>> {
    let mut deps = [None; 16];
    let mut count = 0;
    walk(bytes, |path, fields| {
        if path
            == [
                "assembly",
                "dependency",
                "dependentAssembly",
                "assemblyIdentity",
            ]
        {
            if let Some(id) = identity(fields) {
                if count < deps.len() {
                    deps[count] = Some(id)
                }
                count += 1
            }
        }
    })?;
    (count <= deps.len()).then_some(deps)
}

pub fn dependencies<'a>(image: File<'a>) -> Option<Dependencies<'a>> {
    let resources = image.resources().ok()?;
    let item = resources
        .find(Name::Id(24), Name::Id(1), &[0, 1033], true)
        .ok()?;
    parse(resources.data(item).ok()?)
}

impl Dependency<'_> {
    pub fn provides(self, bytes: &[u8], architecture: &str, file: &str) -> bool {
        let mut matched = false;
        let mut identities = 0;
        let mut listed = false;
        let ok = walk(bytes, |path, fields| {
            if path == ["assembly", "assemblyIdentity"] {
                identities += 1;
                matched = identity(fields).is_some_and(|id| {
                    self.name.eq_ignore_ascii_case(id.name)
                        && self.version == id.version
                        && [self.architecture, id.architecture]
                            .iter()
                            .all(|s| *s == "*" || s.eq_ignore_ascii_case(architecture))
                });
            }
            if path == ["assembly", "file"] {
                listed |= attributes(fields, "name").is_some_and(|v| v.eq_ignore_ascii_case(file))
            }
        });
        ok.is_some() && matched && identities == 1 && listed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const APP: &[u8] =
        br#"<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1">
    <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Suite.2" version="2.0.0.1" language="*"/>
    </dependentAssembly></dependency></assembly>"#;
    const PRIVATE: &[u8] = br#"<?xml version="1.0"?>
    <assembly xmlns='urn:schemas-microsoft-com:asm.v1' manifestVersion='1.0'>
    <assemblyIdentity type='win32' version='2.0.0.1' name='Suite.2' processorArchitecture='amd64'/>
    <!-- <file name='not.dll'/> --><file name = 'lib.dll'/></assembly>"#;

    #[test]
    fn private_file_requires_declared_identity_and_membership() {
        let mut id = parse(APP).unwrap()[0].unwrap();
        assert!(id.provides(PRIVATE, "amd64", "LIB.DLL"));
        assert!(!id.provides(PRIVATE, "x86", "lib.dll"));
        assert!(!id.provides(PRIVATE, "amd64", "not.dll"));
        assert!(!id.provides(&PRIVATE[..PRIVATE.len() - 1], "amd64", "lib.dll"));
        id.version[3] = 0;
        assert!(!id.provides(PRIVATE, "amd64", "lib.dll"));
    }
    #[test]
    fn paths_and_incomplete_versions_do_not_become_probe_roots() {
        for fields in [
            "type='win32' name='..' version='1.2.3.4'",
            "type='win32' name='../dir' version='1.2.3.4'",
            "type='win32' name='dir' version='1.2'",
            "type='win32' name='dir' version='1.2.3.4' publicKeyToken='1234'",
        ] {
            assert!(identity(fields).is_none())
        }
    }
}
