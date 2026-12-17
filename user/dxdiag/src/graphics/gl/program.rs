//! Programmable chevrons. Entry points use the Khronos glext.h signatures.
//! Each test owns a fresh, unshared WGL context. Its destruction releases
//! the program, shaders and buffers even after a partial setup failure.
use super::{Api, TestResult, check, scene};
use alloc::format;
use core::{ffi::CStr, ptr::null};
use win32::opengl32::{glDrawArrays, glDrawElements, wglGetProcAddress};

const ARRAY: u32 = 0x8892;
const ELEMENT: u32 = 0x8893;
const FLOAT: u32 = 0x1406;
const TRIANGLES: u32 = 4;
const COUNT: i32 = scene::INDICES.len() as i32;
type Upload = unsafe extern "system" fn(u32, isize, *const u8, u32);
type BindArray = unsafe extern "system" fn(u32);
type Instances = unsafe extern "system" fn(u32, i32, i32, i32);

macro_rules! entry {
    ($name:ident, $ty:ty) => {{
        let address = wglGetProcAddress(concat!(stringify!($name), "\0").as_ptr());
        if address <= 3 || address == usize::MAX {
            return Err(concat!("Missing ", stringify!($name)).into());
        }
        core::mem::transmute::<usize, $ty>(address)
    }};
}

type Vertex = [f32; 6];
enum Draw {
    Arrays,
    Indexed { bind: BindArray, vao: u32 },
    Instanced(Instances),
}
pub(super) struct Program {
    upload: Upload,
    draw: Draw,
}

fn sources(api: Api) -> (&'static CStr, &'static CStr) {
    // The CPU supplies BGR. A pass-through shader would fail the red body check.
    match api {
        Api::Gl20 => (
            c"#version 110\nattribute vec3 pos; attribute vec3 tint; varying vec3 color;
              void main(){ gl_Position=vec4(pos,1.0); color=tint; }",
            c"#version 110\nvarying vec3 color; void main(){ gl_FragColor=vec4(color.bgr,1.0); }",
        ),
        Api::Gl30 => (
            c"#version 130\nin vec3 pos; in vec3 tint; out vec3 color;
              void main(){ gl_Position=vec4(pos,1.0); color=tint; }",
            c"#version 130\nin vec3 color; out vec4 pixel; void main(){ pixel=vec4(color.bgr,1.0); }",
        ),
        _ => (
            c"#version 140\nin vec3 pos; in vec3 tint; out vec3 color;
              void main(){
                float offsetX=float(gl_InstanceID)-0.5;
                gl_Position=vec4(pos.x*0.5+offsetX,pos.y*0.5,pos.z,1.0);
                color=tint;
              }",
            c"#version 140\nin vec3 color; out vec4 pixel; void main(){ pixel=vec4(color.bgr,1.0); }",
        ),
    }
}

fn link(api: Api) -> TestResult<()> {
    unsafe {
        let create = entry!(glCreateProgram, unsafe extern "system" fn() -> u32);
        let shader = entry!(glCreateShader, unsafe extern "system" fn(u32) -> u32);
        let source = entry!(
            glShaderSource,
            unsafe extern "system" fn(u32, i32, *const *const u8, *const i32)
        );
        let compile = entry!(glCompileShader, unsafe extern "system" fn(u32));
        let compiled = entry!(glGetShaderiv, unsafe extern "system" fn(u32, u32, *mut i32));
        let attach = entry!(glAttachShader, unsafe extern "system" fn(u32, u32));
        let delete = entry!(glDeleteShader, unsafe extern "system" fn(u32));
        let attribute = entry!(
            glBindAttribLocation,
            unsafe extern "system" fn(u32, u32, *const u8)
        );
        let link = entry!(glLinkProgram, unsafe extern "system" fn(u32));
        let linked = entry!(
            glGetProgramiv,
            unsafe extern "system" fn(u32, u32, *mut i32)
        );
        let activate = entry!(glUseProgram, unsafe extern "system" fn(u32));
        let program = create();
        if program == 0 {
            return Err("glCreateProgram failed".into());
        }
        let (vs, fs) = sources(api);
        for (kind, stage, text) in [(0x8b31, "Vertex", vs), (0x8b30, "Fragment", fs)] {
            let id = shader(kind);
            if id == 0 {
                return Err(format!("{stage} shader creation failed"));
            }
            source(id, 1, &text.as_ptr().cast(), null());
            compile(id);
            let mut ok = 0;
            compiled(id, 0x8b81, &mut ok);
            if ok == 0 {
                return Err(format!("{stage} shader compilation failed"));
            }
            attach(program, id);
            delete(id);
        }
        attribute(program, 0, c"pos".as_ptr().cast());
        attribute(program, 1, c"tint".as_ptr().cast());
        link(program);
        let mut ok = 0;
        linked(program, 0x8b82, &mut ok);
        if ok == 0 {
            return Err("GLSL program link failed".into());
        }
        activate(program);
        check("GLSL setup")
    }
}

impl Program {
    pub(super) fn new(api: Api) -> TestResult<Self> {
        link(api)?;
        unsafe {
            let generate = entry!(glGenBuffers, unsafe extern "system" fn(i32, *mut u32));
            let bind = entry!(glBindBuffer, unsafe extern "system" fn(u32, u32));
            let upload = entry!(glBufferData, Upload);
            let pointer = entry!(
                glVertexAttribPointer,
                unsafe extern "system" fn(u32, i32, u32, u8, i32, *const u8)
            );
            let enable = entry!(glEnableVertexAttribArray, unsafe extern "system" fn(u32));
            let mut vbo = 0;
            generate(1, &mut vbo);
            if vbo == 0 {
                return Err("Vertex buffer unavailable".into());
            }
            let draw = match api {
                Api::Gl20 => Draw::Arrays,
                Api::Gl30 | Api::Gl31 => {
                    let gen_array =
                        entry!(glGenVertexArrays, unsafe extern "system" fn(i32, *mut u32));
                    let bind_array = entry!(glBindVertexArray, BindArray);
                    let mut vao = 0;
                    gen_array(1, &mut vao);
                    if vao == 0 {
                        return Err("Vertex array unavailable".into());
                    }
                    bind_array(vao);
                    if api == Api::Gl30 {
                        let mut ebo = 0;
                        generate(1, &mut ebo);
                        if ebo == 0 {
                            return Err("Index buffer unavailable".into());
                        }
                        bind(ELEMENT, ebo);
                        upload(
                            ELEMENT,
                            size_of_val(&scene::INDICES) as isize,
                            scene::INDICES.as_ptr().cast(),
                            0x88e4,
                        );
                        Draw::Indexed {
                            bind: bind_array,
                            vao,
                        }
                    } else {
                        Draw::Instanced(entry!(glDrawArraysInstanced, Instances))
                    }
                }
                _ => return Err("Unknown GL test".into()),
            };
            bind(ARRAY, vbo);
            // With a VBO bound, the final pointer argument is a byte offset.
            for index in 0..2 {
                let offset = index as usize * size_of::<[f32; 3]>();
                pointer(
                    index,
                    3,
                    FLOAT,
                    0,
                    size_of::<Vertex>() as i32,
                    offset as *const u8,
                );
                enable(index);
            }
            if let Draw::Indexed { bind, .. } = draw {
                bind(0);
            }
            check("GL vertex inputs")?;
            Ok(Self { upload, draw })
        }
    }

    pub(super) fn instanced(&self) -> bool {
        matches!(self.draw, Draw::Instanced(_))
    }

    pub(super) fn draw(&self, mesh: &scene::Mesh) {
        let vertices = mesh.map(|v| {
            let [r, g, b] = v.rgb.map(|n| n as f32 / 255.);
            [v.x, v.y, 2. * v.depth - 1., b, g, r]
        });
        // glBufferData copies the slice before returning. The dedicated
        // context keeps ARRAY_BUFFER bound throughout the test.
        let send = |v: &[Vertex]| unsafe {
            (self.upload)(ARRAY, size_of_val(v) as isize, v.as_ptr().cast(), 0x88e0);
        };
        unsafe {
            match self.draw {
                Draw::Arrays => {
                    send(&vertices);
                    glDrawArrays(TRIANGLES, 0, COUNT);
                }
                Draw::Indexed { bind, vao } => {
                    send(&scene::indexed(&vertices));
                    bind(vao);
                    glDrawElements(TRIANGLES, COUNT, 0x1403, null());
                    bind(0);
                }
                Draw::Instanced(draw) => {
                    send(&vertices);
                    draw(TRIANGLES, 0, COUNT, 2);
                }
            }
        }
    }
}
