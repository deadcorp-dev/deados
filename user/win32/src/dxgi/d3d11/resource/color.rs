//! DXGI texture families with byte-identical typed views. Resource copies
//! preserve the stored bits. Only a typed view selects the transfer function.
use super::BGRA;

pub(in crate::dxgi::d3d11) fn linear_format(format: u32) -> u32 {
    match format {
        27..=29 => 28,
        70..=72 => 71,
        73..=75 => 74,
        76..=78 => 77,
        90 | 91 => BGRA,
        _ => format,
    }
}

pub(in crate::dxgi::d3d11) fn srgb(format: u32) -> bool {
    matches!(format, 29 | 72 | 75 | 78 | 91)
}

pub(super) fn typeless(format: u32) -> bool {
    matches!(format, 27 | 70 | 73 | 76 | 90)
}

pub(super) fn view_format(storage: u32, requested: u32) -> Option<u32> {
    let selected = if requested == 0 { storage } else { requested };
    if typeless(selected)
        || selected != storage
            && (!typeless(storage) || linear_format(storage) != linear_format(selected))
    {
        return None;
    }
    Some(selected)
}
