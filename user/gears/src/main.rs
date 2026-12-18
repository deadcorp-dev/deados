//! Win32 host for the classic Mesa OpenGL workload.
#![no_std]
#![no_main]
extern crate alloc;
extern crate deados_startup;

use alloc::format;
use core::ptr::null;
mod scene;
use win32::opengl32::*;
use win32::{gui, *};

#[unsafe(no_mangle)]
pub static _fltused: i32 = 0;

struct Demo {
    dc: Handle,
    ctx: Handle,
    lists: u32,
    failed: bool,
    pitch: f32,
    yaw: f32,
    paused: bool,
    texture: u8,
    mipmap: u32,
    show_mips: bool,
    elapsed: u64,
    tick: u64,
    start: u64,
    frames: u64,
}

static mut DEMO: Option<Demo> = None;
static PROCEDURE: WindowProc = procedure;

unsafe extern "system" fn procedure(window: Handle, msg: u32, wp: usize, lp: isize) -> isize {
    // SAFETY: only the creating GUI thread accesses DEMO. Do not retain
    // mutable borrows over dispatch or calls back into USER.
    unsafe {
        match msg {
            WM_TIMER if wp == 1 => {
                let now = GetTickCount64();
                let visible = IsIconic(window) == 0;
                if let Some(s) = (*(&raw mut DEMO)).as_mut() {
                    let dt = now.saturating_sub(s.tick);
                    s.tick = now;
                    if visible && !s.paused {
                        s.elapsed = s.elapsed.wrapping_add(dt);
                        InvalidateRect(window, null(), 0);
                    } else {
                        s.start = now;
                        s.frames = 0;
                    }
                }
                0
            }
            WM_KEYDOWN if wp == 27 => {
                DestroyWindow(window);
                0
            }
            WM_KEYDOWN if matches!(wp, 32 | 37..=40 | 77 | 82 | 84) => {
                if let Some(s) = (*(&raw mut DEMO)).as_mut() {
                    match wp {
                        32 if lp & (1 << 30) == 0 => s.paused = !s.paused,
                        37 => s.yaw += 5.,
                        39 => s.yaw -= 5.,
                        38 => s.pitch += 5.,
                        40 => s.pitch -= 5.,
                        77 if lp & (1 << 30) == 0 => {
                            if s.show_mips {
                                scene::texture(s.texture);
                                s.show_mips = false;
                            } else if scene::mipmap(&mut s.mipmap) {
                                s.show_mips = true;
                            } else {
                                s.failed = true;
                            }
                        }
                        84 if lp & (1 << 30) == 0 => {
                            s.show_mips = false;
                            s.texture = (s.texture + 1) % 3;
                            scene::texture(s.texture);
                        }
                        82 => {
                            s.pitch = 20.;
                            s.yaw = 30.;
                            s.elapsed = 0;
                        }
                        _ => return 0,
                    }
                    let paused = s.paused;
                    if wp == 32 {
                        gui::set_text(
                            window,
                            if paused {
                                "Gears  -  Paused  |  Space to resume"
                            } else {
                                "Gears  -  OpenGL"
                            },
                        );
                    }
                    InvalidateRect(window, null(), 0);
                }
                0
            }
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                let mut ps = PaintStruct::new();
                let dc = BeginPaint(window, &mut ps);
                if dc.is_null() {
                    return 0;
                }
                let mut title = None;
                if let Some(mut s) = (*(&raw mut DEMO)).take() {
                    scene::draw(s.lists, (s.elapsed % 360000) as f32 * 0.07, s.pitch, s.yaw);
                    let ok = glGetError() == 0 && SwapBuffers(s.dc) != 0;
                    if !ok {
                        s.failed = true;
                        title = Some(format!("Gears - OpenGL error"));
                    }
                    let now = GetTickCount64();
                    if !s.paused && ok {
                        s.frames += 1;
                        let dt = now.saturating_sub(s.start);
                        if dt >= 5000 {
                            let fps = (s.frames * 1000 + dt / 2) / dt;
                            title = Some(format!("Gears  -  OpenGL  |  {fps} fps"));
                            s.frames = 0;
                            s.start = now;
                        }
                    }
                    DEMO = Some(s);
                }
                EndPaint(window, &ps);
                if let Some(t) = title {
                    gui::set_text(window, &t);
                }
                0
            }
            WM_DESTROY => {
                gui::release_caption_icon(window);
                KillTimer(window, 1);
                let mut status = 0;
                if let Some(s) = (*(&raw mut DEMO)).take() {
                    if s.mipmap != 0 {
                        glDeleteTextures(1, &s.mipmap);
                    }
                    glDeleteLists(s.lists, 3);
                    let ok = glGetError() == 0;
                    let detached =
                        wglMakeCurrent(core::ptr::null_mut(), core::ptr::null_mut()) != 0;
                    let deleted = wglDeleteContext(s.ctx) != 0;
                    let released = ReleaseDC(window, s.dc) != 0;
                    if s.failed || !ok || !detached || !deleted || !released {
                        status = 5
                    }
                }
                PostQuitMessage(status);
                0
            }
            _ => DefWindowProcW(window, msg, wp, lp),
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        let window = gui::Window {
            class: "DeadOS_Gears",
            title: "Gears  -  OpenGL",
            procedure: &PROCEDURE,
            width: 300,
            height: 300,
            style: WS_MINIMIZEBOX | 0x04000000, // WS_CLIPSIBLINGS
            background: 0,
        }
        .create();
        gui::program_icon(window, &program::GEARS);
        let dc = GetDC(window);
        let format = PixelFormatDescriptor {
            size: 40,
            version: 1,
            flags: 0x25,
            color_bits: 24,
            depth_bits: 24,
            ..Default::default()
        };
        let index = ChoosePixelFormat(dc, &format);
        if index == 0 || SetPixelFormat(dc, index, &format) == 0 {
            if !dc.is_null() {
                ReleaseDC(window, dc);
            }
            DestroyWindow(window);
            ExitProcess(3);
        }
        let ctx = wglCreateContext(dc);
        if ctx.is_null() || wglMakeCurrent(dc, ctx) == 0 {
            if !ctx.is_null() {
                wglDeleteContext(ctx);
            }
            ReleaseDC(window, dc);
            DestroyWindow(window);
            ExitProcess(4);
        }
        let lists = scene::init();
        scene::reshape(300, 300);
        let now = GetTickCount64();
        DEMO = Some(Demo {
            dc,
            ctx,
            lists,
            failed: false,
            pitch: 20.,
            yaw: 30.,
            paused: false,
            texture: 0,
            mipmap: 0,
            show_mips: false,
            elapsed: 0,
            tick: now,
            start: now,
            frames: 0,
        });
        if lists == 0
            || glGetError() != 0
            || wglGetCurrentContext() != ctx
            || wglGetCurrentDC() != dc
            || SetTimer(window, 1, 16, None) == 0
        {
            DestroyWindow(window);
            ExitProcess(3);
        }
        gui::run_loop(window, |_| false, false)
    }
}
