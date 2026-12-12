//! Windows path spelling for callers that only need a lexical result.

const SLASH: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;
const SPACE: u16 = b' ' as u16;
const NAME_TOO_LONG: u32 = 206;
const INVALID_NAME: u32 = 123;

pub struct Path {
    pub length: usize,
    pub file_part: Option<usize>,
}

pub fn separator(unit: u16) -> bool {
    matches!(unit, 47 | 92)
}

pub fn drive(unit: u16) -> Option<u8> {
    u8::try_from(unit).ok().filter(u8::is_ascii_alphanumeric)
}

fn device_prefix(path: &[u16]) -> bool {
    path.len() >= 4 && matches!(path[2], 46 | 63) && separator(path[3])
}

fn split_component(path: &[u16]) -> (&[u16], &[u16]) {
    let start = path
        .iter()
        .position(|&u| !separator(u))
        .unwrap_or(path.len());
    let path = &path[start..];
    let end = path
        .iter()
        .position(|&u| separator(u))
        .unwrap_or(path.len());
    (&path[..end], &path[end..])
}

/// Bytes supplied as the root of a UNC spelling before lexical normalization.
/// The device form supplies just its prefix at this stage.
pub fn network_prefix(path: &[u16]) -> Option<usize> {
    if path.len() < 2 || !separator(path[0]) || !separator(path[1]) {
        return None;
    }
    if device_prefix(path) {
        return Some(4);
    }
    let (_, after_server) = split_component(&path[2..]);
    let (_, after_share) = split_component(after_server);
    Some(path.len() - after_share.len())
}

pub fn append(output: &mut [u16], start: usize, units: &[u16]) -> Result<usize, u32> {
    let end = start.checked_add(units.len()).ok_or(NAME_TOO_LONG)?;
    output
        .get_mut(start..end)
        .ok_or(NAME_TOO_LONG)?
        .copy_from_slice(units);
    Ok(end)
}

fn push_component(output: &mut [u16], mut end: usize, component: &[u16]) -> Result<usize, u32> {
    if end > 0 && output[end - 1] != SLASH {
        end = append(output, end, &[SLASH])?;
    }
    append(output, end, component)
}

pub fn normalize(input: &[u16], output: &mut [u16]) -> Result<Path, u32> {
    let (tail, root, unc) =
        if input.len() >= 3 && drive(input[0]).is_some() && input[1] == 58 && separator(input[2]) {
            (
                &input[3..],
                append(output, 0, &[input[0], 58, SLASH])?,
                false,
            )
        } else if let Some(prefix) = network_prefix(input) {
            if device_prefix(input) {
                let prefix_end = append(output, 0, &[SLASH, SLASH, input[2], SLASH])?;
                let (device, rest) = split_component(&input[prefix..]);
                let mut end = append(output, prefix_end, device)?;
                if device.len() == 2 && device[1] == 58 && !rest.is_empty() {
                    end = append(output, end, &[SLASH])?;
                }
                (rest, end, false)
            } else {
                let start = append(output, 0, &[SLASH, SLASH])?;
                let (server, rest) = split_component(&input[2..]);
                let (share, tail) = split_component(rest);
                let mut end = append(output, start, server)?;
                if !share.is_empty() {
                    end = push_component(output, end, share)?;
                }
                (tail, end, true)
            }
        } else {
            return Err(INVALID_NAME);
        };

    let mut length = root;
    let mut trailing = input.last().copied().is_some_and(separator);
    let mut components = tail.split(|&unit| separator(unit)).peekable();
    while let Some(mut component) = components.next() {
        if component.is_empty() || component == [DOT] {
            continue;
        }
        if component == [DOT, DOT] {
            length = output[..length]
                .iter()
                .rposition(|&unit| unit == SLASH)
                .unwrap_or(root)
                .max(root);
            continue;
        }
        if components.peek().is_none() {
            let end = component.iter().rposition(|&u| u != DOT && u != SPACE);
            component = &component[..end.map_or(0, |index| index + 1)];
            if component.is_empty() {
                trailing = true;
                continue;
            }
        } else if component.len() > 1
            && component.last() == Some(&DOT)
            && component[component.len() - 2] != DOT
        {
            component = &component[..component.len() - 1];
        }
        length = push_component(output, length, component)?;
    }
    if trailing && output[length - 1] != SLASH {
        length = append(output, length, &[SLASH])?;
    }
    let file_part = if (unc && length == root) || output[length - 1] == SLASH {
        None
    } else {
        output[..length]
            .iter()
            .rposition(|&u| u == SLASH)
            .map(|pos| pos + 1)
    };
    Ok(Path { length, file_part })
}
