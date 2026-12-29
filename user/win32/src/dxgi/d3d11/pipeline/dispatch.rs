//! Graphics and compute resource bindings and immediate dispatch.
use super::*;

mod image;

pub(in super::super) unsafe extern "system" fn feature(
    _: *mut Device,
    query: u32,
    data: *mut u32,
    bytes: u32,
) -> i32 {
    match query {
        // D3D11_FEATURE_DATA_THREADING contains two consecutive BOOLs.
        // Resources can be created during a draw. No command list support.
        0 if !data.is_null() && bytes == 8 => unsafe {
            data.write_unaligned(1);
            data.add(1).write_unaligned(0);
        },
        // The partial interpreter does not qualify for the optional
        // D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS compute capability.
        4 if !data.is_null() && bytes == 4 => unsafe { data.write_unaligned(0) },
        0 | 4 => return ARG,
        _ => return UNSUPPORTED,
    }
    0
}

unsafe fn same_buffer(a: *mut View, b: *mut View) -> bool {
    unsafe { !a.is_null() && !b.is_null() && (*a).resource == (*b).resource }
}

pub(in super::super) unsafe extern "system" fn set_srv<const STAGE: usize>(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    views: *const *mut View,
) {
    if count == 0 {
        return;
    }
    unsafe {
        let n = count as usize;
        let start = start as usize;
        if start + n > program::GRAPHICS_SLOTS || views.is_null() {
            return fault(ctx);
        }
        // Validate and pin the entire incoming range before releasing any
        // old view. Swapping two context-held slots must keep both alive.
        let mut next = GraphicsViews::default().slots;
        for (i, slot) in next[..n].iter_mut().enumerate() {
            let v = views.add(i).read();
            if !valid_view(ctx, v, 8) {
                return fault(ctx);
            }
            let Some(view) = v.as_ref() else {
                continue;
            };
            let state = &(*ctx).state;
            if view.is_buffer() {
                if view.typed_buffer() != matches!(STAGE, 0..=2) {
                    return fault(ctx);
                }
                if same_buffer(v, state.cs_uav.0) || state.writing_stream(view.resource) {
                    continue;
                }
            } else {
                if state.output_overlaps(v) {
                    continue;
                }
            }
            slot.set(v);
        }
        // Keep the original texture pinned through a possible software replay.
        if STAGE == 0
            && (*ctx)
                .batch
                .sampled_slots()
                .any(|(slot, _)| (start..start + n).contains(&slot))
        {
            resolve_draws(ctx);
        }
        let state = &mut (*ctx).state;
        let slots: &mut [_] = match STAGE {
            0 => &mut state.ps_srv.slots,
            1 => &mut state.vs_srv.slots,
            2 => &mut state.gs_srv.slots,
            _ => &mut state.cs_srv.slots,
        };
        slots[start..start + n].swap_with_slice(&mut next[..n]);
    }
}

pub(in super::super) unsafe extern "system" fn set_uav(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    views: *const *mut View,
    _: *const u32,
) {
    // Initial counts have no effect without append/counter views.
    if count == 0 {
        return;
    }
    unsafe {
        if start != 0 || count != 1 || views.is_null() || !valid_view(ctx, *views, 128) {
            return fault(ctx);
        }
        let v = *views;
        let state = &mut (*ctx).state;
        // An entire buffer is one subresource, even for disjoint views.
        for slot in state
            .cs_srv
            .slots
            .iter_mut()
            .chain(&mut state.vs_srv.slots)
            .chain(&mut state.gs_srv.slots)
            .chain(&mut state.ps_srv.slots)
        {
            if same_buffer(v, slot.0) {
                slot.set(ptr::null_mut());
            }
        }
        if let Some(view) = v.as_ref() {
            for stream in &mut state.streams {
                if stream.buffer.0 == view.resource {
                    *stream = Stream::default();
                }
            }
            if state.index.0 == view.resource {
                state.index.set(ptr::null_mut());
                state.index_format = 0;
                state.index_offset = 0;
            }
        }
        state.cs_uav.set(v);
    }
}

pub(in super::super) unsafe extern "system" fn get_srv<const STAGE: usize>(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    out: *mut *mut View,
) {
    if count == 0 {
        return;
    }
    unsafe {
        let state = &(*ctx).state;
        let slots: &[_] = match STAGE {
            0 => &state.ps_srv.slots,
            1 => &state.vs_srv.slots,
            2 => &state.gs_srv.slots,
            _ => &state.cs_srv.slots,
        };
        let first = start as usize;
        let Some(range) = slots.get(first..first + count as usize) else {
            return fault(ctx);
        };
        if out.is_null() {
            return fault(ctx);
        }
        for (i, slot) in range.iter().enumerate() {
            slot.get(out.add(i));
        }
    }
}

pub(in super::super) unsafe extern "system" fn get_uav(
    ctx: *mut Immediate,
    start: u32,
    count: u32,
    out: *mut *mut View,
) {
    if count == 0 {
        return;
    }
    unsafe {
        if start != 0 || count != 1 || out.is_null() {
            return fault(ctx);
        }
        (*ctx).state.cs_uav.get(out);
    }
}

// Both D3D11 and D3D12 dispatch through this optional path. map_words
// stages writes until the entire grid succeeds, so a failed submission
// can replay the original dispatch without observing a partial output.
pub(super) fn try_words(
    program: &Compute,
    device: &mut deados_softgl::CoverageSource,
    groups: [u32; 3],
    constants: &[&[u32]],
    inputs: [&[u32]; INPUTS],
    output: &mut [u32],
) -> Option<()> {
    let mut virgl = if device.accepts_words() {
        None
    } else {
        crate::graphics_api::coverage::compute_words()
    };
    let use_virgl = virgl.is_some();
    let device = virgl.as_mut().unwrap_or(device);
    if device.accepts_words() {
        let mut attempted = false;
        let mut paired = false;
        let mut floating = false;
        let mapped = program.map_word_stages(
            groups,
            constants,
            inputs,
            output,
            device.accepts_word_prefix(),
            |base, ops, values, second, result| {
                paired |= second.is_some();
                floating |= ops[0][0] & 128 != 0;
                attempted = true;
                device.words(base, ops, values, second, result)
            },
        );
        if attempted {
            crate::graphics_api::coverage::report_words(
                mapped,
                paired,
                program.output == Some(0),
                floating,
            );
            if mapped.is_some() {
                if use_virgl {
                    crate::graphics_api::coverage::report_virgl_words(
                        program.output == Some(0),
                        paired,
                        floating,
                        device.fused_tiles() != 0,
                    );
                }
                return mapped;
            }
        }
    }
    None
}

unsafe fn run(
    state: &Pipeline,
    device: &mut deados_softgl::CoverageSource,
    groups: [u32; 2],
) -> Option<()> {
    unsafe {
        let Payload::Kernel(program) = &state.shaders[5].0.as_ref()?.payload else {
            return None;
        };
        check_samplers(&state.samplers[5], program.samplers, 0)?;
        let mut constants: [&[u32]; CBUFFERS] = [&[]; CBUFFERS];
        for (index, slot) in state.constants[5].iter().enumerate() {
            if program.constants[index] == 0 {
                continue;
            }
            if let Some(buffer) = slot.0.as_ref() {
                // Pinned, unmapped, 16-byte aligned allocations. A constant
                // buffer cannot also be bound as a writable resource.
                let data = buffer.buffer_bytes()?;
                constants[index] =
                    core::slice::from_raw_parts(data.as_ptr().cast::<u32>(), data.len() / 4);
            }
        }
        let dst = state.cs_uav.0;
        if state
            .streams
            .iter()
            .any(|stream| state.compute_writes(stream.buffer.0))
            || state.compute_writes(state.index.0)
            || state
                .vs_srv
                .slots
                .iter()
                .chain(&state.gs_srv.slots)
                .chain(&state.ps_srv.slots)
                .any(|slot| same_buffer(slot.0, dst))
        {
            return None;
        }
        if !device.accepts_words()
            && !state
                .cs_srv
                .slots
                .iter()
                .any(|slot| same_buffer(slot.0, dst))
            && let Some(job) = program.dense_stream(groups, &constants)
            && let Some((src, first)) = state.cs_srv.slots[job.first]
                .0
                .as_ref()
                .and_then(|v| v.stream_buffer(job.count, program.inputs[job.first]?))
            && let Some((out, at)) = dst
                .as_ref()
                .and_then(|v| v.stream_buffer(job.count, program.output?))
            && crate::graphics_api::coverage::compute_words().is_some()
            && match job.second {
                None => src
                    .dispatch_stream(first, out, at, job.count, &job.ops)
                    .is_some(),
                Some(slot) => state.cs_srv.slots[slot]
                    .0
                    .as_ref()
                    .and_then(|v| v.stream_buffer(job.count, program.inputs[slot]?))
                    .and_then(|right| {
                        out.combine_streams((src, first), right, at, job.count, &job.ops)
                    })
                    .is_some(),
            }
        {
            return Some(());
        }
        // Inputs can share one allocation. The output must be disjoint
        // from all bound inputs, including slots unused by the shader.
        let mut inputs: [&[u32]; INPUTS] = [&[]; INPUTS];
        let mut textures = [None; INPUTS];
        for (i, slot) in state.cs_srv.slots.iter().enumerate() {
            if same_buffer(slot.0, dst) {
                return None;
            }
            if let (Some(v), Some(stride)) = (slot.0.as_ref(), program.inputs[i]) {
                let (words, len) = v.words(stride)?;
                inputs[i] = core::slice::from_raw_parts(words, len);
            } else if let (Some(v), Some(kind)) = (slot.0.as_ref(), program.textures[i]) {
                // Both binding orders exclude overlapping render targets.
                // The only writable CS view is a disjoint buffer.
                if v.texture_kind != kind
                    || v.texture()?.samples != 1
                    || state.output_overlaps(slot.0)
                {
                    return None;
                }
                textures[i] = Some(v.source()?);
            }
        }
        let (words, len) = dst.as_ref()?.words(program.output?)?;
        let output = core::slice::from_raw_parts_mut(words, len);
        if try_words(
            program,
            device,
            [groups[0], groups[1], 1],
            &constants,
            inputs,
            output,
        )
        .is_some()
        {
            return Some(());
        }
        let mut blocks: [image::Block; INPUTS] = core::array::from_fn(|_| image::Block::default());
        let mut remaining = 4096;
        program.dispatch_images(groups, &constants, inputs, output, |slot, query| {
            let Some(source) = textures[slot] else {
                return [0.; 4];
            };
            if let program::TextureRead::Load(at) = query
                && source.kind != program::TextureKind::Volume
                && word_fetch(source.desc.format)
                && let Some(pixel) = blocks[slot].read(device, &mut remaining, source, at)
            {
                return fragment::unpack(pixel, source.desc.format);
            }
            fragment::read_texture(source, |i| state.samplers[5][i].sampler(), query)
        })
    }
}

pub(in super::super) unsafe extern "system" fn dispatch_groups(
    ctx: *mut Immediate,
    x: u32,
    y: u32,
    z: u32,
) {
    if x == 0 || y == 0 || z == 0 {
        return;
    }
    unsafe {
        if (*ctx).state.skip_command() {
            return;
        }
        resolve_draws(ctx);
        if z != 1 || run(&(*ctx).state, &mut (*ctx).coverage, [x, y]).is_none() {
            fault(ctx);
        }
    }
}
