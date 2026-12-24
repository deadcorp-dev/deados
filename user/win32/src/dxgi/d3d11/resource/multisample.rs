//! Multisample storage is private to the renderer. Only compatible copies
//! or a color resolve can transfer it to another resource.
use super::*;

const STANDARD_PATTERN: u32 = u32::MAX;
pub(in crate::dxgi::d3d11) const CENTER_PATTERN: u32 = u32::MAX - 1;

fn count_supported(count: u32) -> bool {
    matches!(count, 1 | 2 | 4 | 8 | 16)
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn quality_levels(
    _: *mut Device,
    format: u32,
    count: u32,
    out: *mut u32,
) -> i32 {
    if out.is_null() || format != 0 && !renderable(format) && blocks::compression(format).is_none()
    {
        return ARG;
    }
    // Standard and center are reserved selectors, not additional quality levels.
    // R24_UNORM_X8_TYPELESS can read a multisampled R24G8_TYPELESS
    // allocation, but cannot itself be the multisampled storage format.
    let supported = count == 1
        || count_supported(count) && renderable(format) && format != R24_UNORM_X8_TYPELESS;
    unsafe { out.write(u32::from(supported)) };
    if (1..=32).contains(&count) {
        0
    } else {
        0x80004005u32 as i32
    }
}

pub(super) fn validate(t: TextureDesc, initial: bool) -> Result<(), i32> {
    if !count_supported(t.samples) || !matches!(t.quality, 0 | STANDARD_PATTERN | CENTER_PATTERN) {
        return Err(ARG);
    }
    if t.samples == 1 {
        return Ok(());
    }
    if t.usage != DEFAULT || t.mips != 1 || t.cpu != 0 || initial || t.bind == 0 {
        return Err(ARG);
    }
    if t.format == R24_UNORM_X8_TYPELESS {
        return Err(ARG);
    }
    // Binding roles for color and depth are checked with the common
    // resource description, including typed versus typeless storage.
    if !renderable(t.format) || t.misc != 0 {
        return Err(UNSUPPORTED);
    }
    Ok(())
}

pub(super) fn average(samples: &[u32], format: u32) -> u32 {
    if format == RG16_FLOAT {
        return float::average_rg16(samples);
    }
    if format == RG16_UNORM {
        return unorm::average_rg16(samples);
    }
    if format == R32_FLOAT {
        return float::average(samples);
    }
    if format == RGB10A2 {
        return packed::average(samples);
    }
    if format == RG11B10_FLOAT {
        return float::average_rg11b10(samples);
    }
    let n = samples.len() as u32;
    if srgb(format) {
        // Decode in storage order, including for BGRA. Alpha stays linear.
        let mut sum = [0.; 4];
        for &pixel in samples {
            for (dst, value) in sum
                .iter_mut()
                .zip(deados_softgl::srgb::rgba(pixel.to_le_bytes()))
            {
                *dst += value;
            }
        }
        return pack(sum.map(|x| x / n as f32), 29);
    }
    let mut sum = [0u32; 4];
    for &pixel in samples {
        for (dst, byte) in sum.iter_mut().zip(pixel.to_le_bytes()) {
            *dst += u32::from(byte);
        }
    }
    u32::from_le_bytes(sum.map(|total| unorm::mean(total, n) as u8))
}

pub(in crate::dxgi::d3d11) unsafe extern "system" fn resolve_subresource(
    ctx: *mut Immediate,
    dst: *mut Resource,
    di: u32,
    src: *mut Resource,
    si: u32,
    format: u32,
) {
    unsafe {
        if (*ctx).state.skip_command() {
            return;
        }
        let d = (*ctx).device;
        if !owned(d, dst) || !owned(d, src) || dst == src || (*dst).mapped || (*src).mapped {
            return fault(ctx);
        }
        let Some((Desc::Texture(from), start)) = (*src).desc.level(si) else {
            return fault(ctx);
        };
        let Some((Desc::Texture(to), end)) = (*dst).desc.level(di) else {
            return fault(ctx);
        };
        if from.samples == 1
            || to.samples != 1
            || to.usage != DEFAULT
            || (from.width, from.height) != (to.width, to.height)
            || !matches!(
                format,
                28 | 29
                    | BGRA
                    | 91
                    | R16_FLOAT
                    | R16_UNORM
                    | R8_UNORM
                    | A8_UNORM
                    | RG8_UNORM
                    | RG16_FLOAT
                    | RG16_UNORM
                    | RGBA16_FLOAT
                    | RGBA16_UNORM
                    | R32_FLOAT
                    | RGB10A2
                    | RG11B10_FLOAT
            )
            || view_format(from.format, format) != Some(format)
            || view_format(to.format, format) != Some(format)
        {
            return fault(ctx);
        }
        resolve_draws(ctx);
        // Distinct live allocations and validated subresource offsets.
        // Consume only actual pixels, leaving the alignment tail alone.
        let source =
            core::slice::from_raw_parts((*src).bytes.add(start).cast::<u32>(), from.words());
        let target =
            core::slice::from_raw_parts_mut((*dst).bytes.add(end).cast::<u32>(), to.words());
        if let Some(view) = Rgba16::view(format) {
            subresource::resolve(
                source.as_chunks::<2>().0,
                target.as_chunks_mut::<2>().0,
                from.samples as usize,
                |samples| view.average(samples),
            );
            return;
        }
        if format == R16_FLOAT {
            float::resolve16(source, target, from.samples as usize);
            return;
        }
        if format == R16_UNORM {
            unorm::resolve16(source, target, from.samples as usize);
            return;
        }
        if matches!(format, A8_UNORM | R8_UNORM) {
            unorm::resolve8::<1>(source, target, from.samples as usize, to.sample_count());
            return;
        }
        if format == RG8_UNORM {
            unorm::resolve8::<2>(source, target, from.samples as usize, to.sample_count());
            return;
        }
        subresource::resolve(source, target, from.samples as usize, |samples| {
            average(samples, format)
        });
    }
}
