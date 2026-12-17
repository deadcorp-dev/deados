mod program;
use super::{Api, TestResult, scene};
use alloc::{format, string::String};
use core::ptr::null_mut;
use program::Program;
use win32::{opengl32::*, *};

pub struct Context {
    window: Handle,
    dc: Handle,
    context: Handle,
    program: Option<Program>,
}

impl Context {
    pub fn new(window: Handle, renderer: &mut String, api: Api) -> TestResult<Self> {
        unsafe {
            let mut gl = Self {
                window,
                dc: GetDC(window),
                context: null_mut(),
                program: None,
            };
            if gl.dc.is_null() {
                return Err("GetDC failed".into());
            }
            let format = PixelFormatDescriptor {
                size: size_of::<PixelFormatDescriptor>() as u16,
                version: 1,
                flags: 0x25, // DRAW_TO_WINDOW | SUPPORT_OPENGL | DOUBLEBUFFER
                color_bits: 24,
                depth_bits: 24,
                ..Default::default()
            };
            let index = ChoosePixelFormat(gl.dc, &format);
            if index == 0 || SetPixelFormat(gl.dc, index, &format) == 0 {
                return Err("No double-buffered OpenGL pixel format".into());
            }
            gl.context = wglCreateContext(gl.dc);
            if gl.context.is_null() || wglMakeCurrent(gl.dc, gl.context) == 0 {
                return Err("Could not activate the OpenGL context".into());
            }
            let name = glGetString(0x1f01); // GL_RENDERER
            if !name.is_null() {
                let mut len = 0;
                while len < 128 && *name.add(len) != 0 {
                    len += 1;
                }
                *renderer =
                    String::from_utf8_lossy(core::slice::from_raw_parts(name, len)).into_owned();
            }
            let [r, g, b] = scene::BACKGROUND.map(|n| n as f32 / 255.);
            glClearColor(r, g, b, 1.);
            glEnable(0x0b71); // GL_DEPTH_TEST
            check("OpenGL setup")?;
            if api != Api::Gl {
                gl.program = Some(Program::new(api)?);
            }
            Ok(gl)
        }
    }

    pub fn draw(
        &self,
        mesh: &scene::Mesh,
        size: [i32; 2],
        check_back: Option<bool>,
    ) -> TestResult<()> {
        let [w, h] = size;
        unsafe {
            let [x, y, side] = scene::viewport(size);
            glViewport(x, y, side, side);
            glClear(0x4100); // COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT
            if let Some(program) = &self.program {
                program.draw(mesh);
            } else {
                glBegin(4); // GL_TRIANGLES
                for v in mesh {
                    let [r, g, b] = v.rgb.map(|n| n as f32 / 255.);
                    glColor3f(r, g, b);
                    glVertex3f(v.x, v.y, 2. * v.depth - 1.);
                }
                glEnd();
            }
            check("OpenGL draw")?;
            if let Some(back) = check_back {
                let sample = |(x, y)| {
                    let mut pixel = [0; 4];
                    glReadPixels(x, h - 1 - y, 1, 1, 0x1908, 0x1401, pixel.as_mut_ptr());
                    [pixel[0], pixel[1], pixel[2]]
                };
                let matched = if self.program.as_ref().is_some_and(Program::instanced) {
                    // Each half of the viewport must independently contain the
                    // colored face and empty notch. One instance cannot pass.
                    [x, x + side / 2].into_iter().all(|left| {
                        scene::matches(
                            scene::samples(side / 2, h, back).map(|(dx, y)| sample((left + dx, y))),
                        )
                    })
                } else {
                    scene::matches(scene::samples(w, h, back).map(sample))
                };
                check("glReadPixels")?;
                if !matched {
                    return Err("OpenGL pixel mismatch".into());
                }
            }
            if SwapBuffers(self.dc) == 0 {
                return Err("SwapBuffers failed".into());
            }
        }
        Ok(())
    }
}

fn check(stage: &str) -> TestResult<()> {
    let code = unsafe { glGetError() };
    if code == 0 {
        Ok(())
    } else {
        Err(format!("{stage} failed (0x{code:04X})"))
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        unsafe {
            if !self.context.is_null() {
                if wglGetCurrentContext() == self.context {
                    wglMakeCurrent(null_mut(), null_mut());
                }
                wglDeleteContext(self.context);
            }
            if !self.dc.is_null() {
                ReleaseDC(self.window, self.dc);
            }
        }
    }
}
