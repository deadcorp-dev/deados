//! Shared x86 and x64 triangle transport. The kernel owns the VirGL context,
//! packets and shaders. Only WGL uses the optional retained list data.
use deados_abi::graphics as op;
use deados_softgl::{ListTexture, LitGroup};

pub(crate) fn available() -> bool {
    !cfg!(any(
        feature = "reference-coverage",
        feature = "gen6-coverage"
    )) && crate::d3dkmt::call(op::TRIANGLE_LIMIT, &[]) == Ok(op::TRIANGLE_VERTICES as u32)
}

fn submit(
    code: u64,
    base: &[u32],
    texture: Option<ListTexture<'_>>,
    groups: &[LitGroup],
    buffer: Option<u32>,
    expected: u32,
) -> bool {
    let send = |args: &[u32]| {
        if groups.is_empty() {
            return crate::d3dkmt::call(code, args) == Ok(expected);
        }
        if groups.len() > op::TRIANGLE_GROUPS {
            return false;
        }
        let mut request = [0; op::MAX_WORDS];
        let n = args.len();
        request[..n].copy_from_slice(args);
        let (code, n) = if let Some(id) = buffer {
            request[..2].copy_from_slice(&[id, 0]);
            let op = if code == op::PRESENT_TRIANGLES {
                op::PRESENT_GEOMETRY
            } else {
                op::DRAW_GEOMETRY
            };
            // A retained textured mesh already owns its UV stream.
            if n > base.len() {
                request.copy_within(base.len() + 2..n, base.len());
                (op, n - 2)
            } else {
                (op, n)
            }
        } else {
            (code, n)
        };
        // Preserve the shorter layout and shader for the common one-light
        // case. The call captures these rows synchronously.
        let mut compact = [[0; op::TRIANGLE_GROUP_WORDS]; op::TRIANGLE_GROUPS];
        let mut count = groups.len() as u32;
        let ptr = if groups
            .iter()
            .any(|g| g[op::TRIANGLE_GROUP_WORDS..].iter().any(|&v| v != 0))
        {
            count |= op::TRIANGLE_MULTI_LIGHT;
            groups.as_ptr() as u64
        } else if groups.len() == 1 {
            groups.as_ptr() as u64
        } else {
            for (dst, src) in compact.iter_mut().zip(groups) {
                dst.copy_from_slice(&src[..op::TRIANGLE_GROUP_WORDS]);
            }
            compact.as_ptr() as u64
        };
        request[n..n + 3].copy_from_slice(&[ptr as u32, (ptr >> 32) as u32, count]);
        crate::d3dkmt::call(code, &request[..n + 3]) == Ok(expected)
    };
    let Some(t) = texture else {
        return send(base);
    };
    if t.coords.len() != base[2] as usize
        || !t
            .size
            .iter()
            .all(|n| (1..=op::TRIANGLE_TEXTURE_SIDE).contains(n))
    {
        return false;
    }
    let mut words = [0; op::MAX_WORDS];
    let uv = t.coords.as_ptr() as u64;
    let [w, h] = t.size;
    let last = if t.mip_linear.is_some() {
        w.max(h).ilog2() as usize
    } else {
        0
    };
    let mut pointers = [0u64; op::TRIANGLE_TEXTURE_LEVELS];
    for (i, ptr) in pointers[..=last].iter_mut().enumerate() {
        let pixels = t.levels[i];
        if pixels.len() != (w >> i).max(1) * (h >> i).max(1) {
            return false;
        }
        *ptr = pixels.as_ptr() as u64;
    }
    let image = if t.mip_linear.is_some() {
        pointers.as_ptr() as u64
    } else {
        pointers[0]
    };
    let flags = (w as u32 & 255)
        | (h as u32 & 255) << 8
        | u32::from(w == 256) * op::TEXTURE_WIDTH_256
        | u32::from(h == 256) * op::TEXTURE_HEIGHT_256
        | u32::from(t.linear) * op::TEXTURE_LINEAR
        | u32::from(t.mag_linear != t.linear) * op::TEXTURE_MAG_DIFFERENT
        | u32::from(t.clamp[0]) * op::TEXTURE_EDGE_S
        | u32::from(t.clamp[1]) * op::TEXTURE_EDGE_T
        | match t.mip_linear {
            None => 0,
            Some(false) => op::TEXTURE_MIP_NEAREST,
            Some(true) => op::TEXTURE_MIP_LINEAR,
        };
    let handle = t.retain_image(
        || {
            crate::d3dkmt::call(
                op::CREATE_IMAGE,
                &[image as u32, (image >> 32) as u32, flags],
            )
            .ok()
        },
        |id| {
            let _ = crate::d3dkmt::call(op::RELEASE_IMAGE, &[id]);
        },
    );
    let (image, flags) = match handle {
        Some(id) => (u64::from(id), flags | op::TEXTURE_HANDLE),
        None => (image, flags),
    };
    let n = base.len();
    words[..n].copy_from_slice(base);
    words[n..n + 5].copy_from_slice(&[
        uv as u32,
        (uv >> 32) as u32,
        image as u32,
        (image >> 32) as u32,
        flags,
    ]);
    send(&words[..n + 5])
}

#[cfg(not(any(feature = "reference-coverage", feature = "gen6-coverage")))]
fn create(vertices: &[[u32; 8]], uv: &[[u32; 2]]) -> Option<u32> {
    let v = vertices.as_ptr() as u64;
    let t = uv.as_ptr() as u64;
    let words = [
        v as u32,
        (v >> 32) as u32,
        vertices.len() as u32,
        t as u32,
        (t >> 32) as u32,
    ];
    let n = if uv.is_empty() { 3 } else { 5 };
    crate::d3dkmt::call(op::CREATE_GEOMETRY, &words[..n])
        .ok()
        .filter(|&id| id != 0)
}

#[cfg(not(any(feature = "reference-coverage", feature = "gen6-coverage")))]
pub(super) fn install(surface: &mut deados_softgl::Surface) {
    if available() {
        surface.set_list_renderer(op::TRIANGLE_SIDE, op::TRIANGLE_VERTICES, readback);
        surface.set_list_buffers(create, |id| {
            let _ = crate::d3dkmt::call(op::RELEASE_GEOMETRY, &[id]);
        });
    }
}

#[cfg(not(any(feature = "reference-coverage", feature = "gen6-coverage")))]
pub(super) fn present(
    surface: &mut deados_softgl::Surface,
    c: &deados_softgl::Context,
    dc: crate::Handle,
) -> bool {
    let Ok(dc) = u32::try_from(dc) else {
        return false;
    };
    surface.present_lists(c, |vertices, [w, h], texture, groups, buffer| {
        let input = vertices.as_ptr() as u64;
        submit(
            op::PRESENT_TRIANGLES,
            &[
                input as u32,
                (input >> 32) as u32,
                vertices.len() as u32,
                dc,
                w as u32,
                h as u32,
            ],
            texture,
            groups,
            buffer,
            1,
        )
    })
}

/// A successful stage rotates the ticket. Other clients can replace the
/// target at any time, so callers retain replay data until readback.
#[derive(Default)]
pub(crate) struct Target(u32);

impl Target {
    pub(crate) fn held(&self) -> bool {
        self.0 != 0
    }

    pub(crate) fn discard(&mut self) {
        if self.held() {
            let _ = crate::d3dkmt::call(op::DISCARD_TRIANGLES, &[self.0]);
            self.0 = 0;
        }
    }

    pub(crate) fn stage(
        &mut self,
        vertices: &[[u32; 8]],
        [w, h]: [usize; 2],
        background: [u32; 3],
        window: Option<u32>,
    ) -> bool {
        let input = if vertices.is_empty() {
            0
        } else {
            vertices.as_ptr() as u64
        };
        let [r, g, b] = background;
        let args = [
            window.unwrap_or(0),
            input as u32,
            (input >> 32) as u32,
            vertices.len() as u32,
            w as u32,
            h as u32,
            self.0,
            r,
            g,
            b,
        ];
        let result = if window.is_some() {
            crate::d3dkmt::call(op::PRESENT_TARGET, &args)
        } else {
            crate::d3dkmt::call(op::STAGE_TRIANGLES, &args[1..])
        };
        match result {
            Ok(ticket) if ticket != 0 => {
                self.0 = ticket;
                if window.is_some() {
                    super::coverage::report_present();
                }
                true
            }
            // Ineligible windows fall through to the regular readback.
            _ if window.is_some() => false,
            _ => {
                super::coverage::report_batch(false);
                false
            }
        }
    }

    pub(crate) fn read(&mut self, [w, h]: [usize; 2], output: &mut [u32]) -> bool {
        if !(1..=op::TRIANGLE_SIDE).contains(&w)
            || !(1..=op::TRIANGLE_SIDE).contains(&h)
            || output.len() != 2 * w * h
        {
            return false;
        }
        let ptr = output.as_mut_ptr() as u64;
        let bytes = core::mem::size_of_val(output) as u32;
        let args = [
            self.0,
            ptr as u32,
            (ptr >> 32) as u32,
            bytes,
            w as u32,
            h as u32,
        ];
        let accepted = crate::d3dkmt::call(op::READ_TRIANGLES, &args) == Ok(bytes);
        if accepted {
            self.0 = 0;
        }
        validate(accepted, output)
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        self.discard();
    }
}

/// Submit clip coordinates and normalized color, with optional WGL streams.
/// The output is two tightly packed planes (BGRA8, then binary32 depth).
pub(crate) fn readback(
    vertices: &[[u32; 8]],
    [w, h]: [usize; 2],
    texture: Option<ListTexture<'_>>,
    groups: &[LitGroup],
    buffer: Option<u32>,
    output: &mut [u32],
) -> bool {
    let input = vertices.as_ptr() as u64;
    if !(1..=op::TRIANGLE_SIDE).contains(&w)
        || !(1..=op::TRIANGLE_SIDE).contains(&h)
        || output.len() != 2 * w * h
        || vertices.is_empty()
        || vertices.len() > op::TRIANGLE_VERTICES
        || vertices.len() % 3 != 0
    {
        return false;
    }
    let result = output.as_mut_ptr() as u64;
    let bytes = core::mem::size_of_val(output) as u32;
    let accepted = submit(
        op::DRAW_TRIANGLES,
        &[
            input as u32,
            (input >> 32) as u32,
            vertices.len() as u32,
            result as u32,
            (result >> 32) as u32,
            bytes,
            w as u32,
            h as u32,
        ],
        texture,
        groups,
        buffer,
        bytes,
    );
    validate(accepted, output)
}

// No API may merge a partial or malformed depth plane.
fn validate(accepted: bool, output: &[u32]) -> bool {
    let valid = accepted
        && output[output.len() / 2..]
            .iter()
            .all(|&bits| bits <= 1f32.to_bits());
    super::coverage::report_batch(valid);
    valid
}
