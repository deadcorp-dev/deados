// Exercise the installed OpenGL runtime before the new linked compilers.
// A 4x4 repeat texture covers 64x64 pixels. Gradients are multiples
// of 32 so even bilinear taps at half-pixel centers give exact bytes.
fn texture_draws(reference: bool) -> TestResult<()> {
    use win32::opengl32::*;
    let target = target(64)?;
    let _context = gl::Context::new(target.0, &mut String::new(), Api::Gl)?;
    let image: [[u8; 4]; 16] = core::array::from_fn(|i| {
        let (x, y) = ((i % 4) as u8, (i / 4) as u8);
        [64 * x, 64 * y, 32 * (x + y), 32 + 32 * x]
    });
    let mut name = 0;
    // SAFETY: this thread owns the current GL context. The texture and
    // readback are tightly packed RGBA8 rows with four-byte alignment.
    unsafe {
        glViewport(0, 0, 64, 64);
        glDisable(0xb71);
        glEnable(0xde1);
        glGenTextures(1, &mut name);
        glBindTexture(0xde1, name);
        glTexImage2D(
            0xde1,
            0,
            0x1908,
            4,
            4,
            0,
            0x1908,
            0x1401,
            image.as_ptr().cast(),
        );
        glColor4f(1., 1., 1., 1.);
    }
    if name == 0 || unsafe { glGetError() } != 0 {
        return Err("texture upload".into());
    }
    for (filter, kind) in [(0x2600, "nearest"), (0x2601, "linear")] {
        let before = Activity::snapshot().ok_or("counters unavailable")?;
        let mut pixels = alloc::vec![[0u8;4];4096];
        // SAFETY: pixels spans all 4096 RGBA samples. Neither draw retains
        // a client pointer and both end before context destruction.
        unsafe {
            glTexParameteri(0xde1, 0x2800, filter);
            glTexParameteri(0xde1, 0x2801, filter);
            glClear(0x4000);
            glBegin(6); // GL_TRIANGLE_FAN
            for (s, t) in [(0., 0.), (1., 0.), (1., 1.), (0., 1.)] {
                glTexCoord2f(s, t);
                glVertex2f(2. * s - 1., 2. * t - 1.);
            }
            glEnd();
            glReadPixels(0, 0, 64, 64, 0x1908, 0x1401, pixels.as_mut_ptr().cast());
            let err = glGetError();
            if err != 0 {
                return Err(format!("{kind} GL error {err:x}"));
            }
        }
        let delta = before.since().ok_or("counters reset")?;
        if delta.reference() != reference
            || delta.rejected != 0
            || delta.valid != if reference { 0 } else { 2 }
        {
            return Err(format!("{kind} {}", delta.label()));
        }
        let axis = |p: usize| {
            if filter == 0x2600 {
                return (p / 16) * 32;
            }
            // Wrapped sample position in 1/32 texel units.
            let n = (2 * p + 1 + 128 - 16) % 128;
            let (i, f) = (n / 32, n % 32);
            i * (32 - f) + (i + 1) % 4 * f
        };
        for (i, pixel) in pixels.into_iter().enumerate() {
            let (u, v) = (axis(i % 64), axis(i / 64));
            // The window's RGB back buffer reads opaque alpha.
            let expected = [(2 * u) as u8, (2 * v) as u8, (u + v) as u8, 255];
            if pixel != expected {
                return Err(format!("{kind} pixel {i} {pixel:?} expected {expected:?}"));
            }
        }
        let msg = format!("gen6-texture {kind} pixels=4096 requests={}\0", delta.valid);
        unsafe { OutputDebugStringA(msg.as_ptr()) };
    }
    // The unshared context also releases its texture on every early return.
    unsafe { glDeleteTextures(1, &name) };
    if unsafe { glGetError() } != 0 {
        return Err("texture release".into());
    }
    Ok(())
}

pub(super) fn textures(reference: bool) -> bool {
    let result = texture_draws(reference).and_then(|_| {
        if reference {
            return Ok(());
        }
        let last = crate::texture_compare::compare().map_err(|why| format!("linked {why}"))?;
        let msg = format!("gen6-texture linked programs=13 requests=406 last={last}\0");
        unsafe { OutputDebugStringA(msg.as_ptr()) };
        Ok(())
    });
    if let Err(why) = result {
        let msg = format!("gen6-texture failed {why}\0");
        unsafe { OutputDebugStringA(msg.as_ptr()) };
        return false;
    }
    true
}
