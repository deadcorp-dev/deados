//! D3D9 stream frequencies are device state independent of buffer bindings.
//! The high bits classify indexed geometry and per-instance data.
const INDEXED: u32 = 0x4000_0000;
const INSTANCE: u32 = 0x8000_0000;
const FLAGS: u32 = INDEXED | INSTANCE;

pub(super) fn valid(slot: u32, setting: u32) -> bool {
    setting != 0 && setting & FLAGS != FLAGS && (slot != 0 || setting & INSTANCE == 0)
}

pub(super) fn instances(setting: u32, programmable: bool, count: u32) -> Option<usize> {
    if setting == 1 {
        return Some(1);
    }
    if !programmable || setting & FLAGS != INDEXED {
        return None;
    }
    let n = setting & !FLAGS;
    // Bound the entire call by the renderer's primitive limit, including
    // broadcasts where there is no buffer length to bound the repetition.
    if n == 0 || n.checked_mul(count.max(1))? > 0x00ff_ffff {
        return None;
    }
    Some(n as usize)
}

pub(super) struct Window {
    pub(super) start: usize,
    pub(super) divisor: usize,
}

// The base vertex and minimum index affect vertex streams only. Validate
// the last accessed attribute of the last record, allowing zero stride.
pub(super) fn window(
    setting: u32,
    indexed: bool,
    first: u32,
    vertices: usize,
    instances: usize,
    offset: u32,
    stride: usize,
    size: usize,
    bytes: usize,
) -> Option<Window> {
    let (begin, last, divisor) = if setting == 1 || indexed && setting & FLAGS == INDEXED {
        (first as usize, vertices.saturating_sub(1), 0)
    } else if indexed && setting & FLAGS == INSTANCE {
        let divisor = (setting & !FLAGS) as usize;
        (
            0,
            (instances.checked_sub(1)?).checked_div(divisor)?,
            divisor,
        )
    } else {
        // Nonindexed repeat rates require a different vertex fetch path.
        return None;
    };
    let start = begin.checked_mul(stride)?.checked_add(offset as usize)?;
    let end = start
        .checked_add(last.checked_mul(stride)?)?
        .checked_add(size)?;
    (end <= bytes).then_some(Window { start, divisor })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flags_and_limits() {
        assert!(!valid(1, 0));
        assert!(!valid(0, INSTANCE | 1));
        assert!(!valid(3, FLAGS | 2));
        assert!(valid(0, INDEXED | 4) && valid(15, INSTANCE | 2));
        assert_eq!(instances(INDEXED | 4, true, 2), Some(4));
        assert_eq!(instances(INDEXED | 4, false, 2), None);
        assert_eq!(instances(INDEXED, true, 2), None);
        assert_eq!(instances(INDEXED | 0x3fff_ffff, true, 64), None);
        assert_eq!(instances(INDEXED | 0x2000000, true, 0), None);
    }
    #[test]
    fn dividers_offsets_and_last_record() {
        let span = |setting, n, stride, bytes| window(setting, true, 3, 7, n, 4, stride, 4, bytes);
        let x = span(INSTANCE | 2, 3, 8, 16).unwrap();
        assert_eq!((x.start, x.divisor), (4, 2));
        assert!(span(INSTANCE | 2, 4, 8, 16).is_some());
        assert!(span(INSTANCE | 2, 5, 8, 16).is_none());
        assert!(span(INSTANCE | 2, 4, 8, 15).is_none());
        assert!(span(INSTANCE | 1, 4, 0, 8).is_some());
        assert!(span(INSTANCE, 4, 8, 16).is_none());
        assert!(span(INSTANCE | 1, 4, usize::MAX, usize::MAX).is_none());
        assert!(span(1, 4, 8, 79).is_none());
        assert_eq!(span(1, 4, 8, 80).unwrap().start, 28);
    }
}
