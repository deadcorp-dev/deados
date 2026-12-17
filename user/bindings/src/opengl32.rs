//! OpenGL and WGL imports from gl.h and wingdi.h.
use crate::Handle;
#[cfg_attr(
    target_arch = "x86",
    link(
        name = "opengl32",
        kind = "raw-dylib",
        import_name_type = "undecorated"
    )
)]
#[cfg_attr(not(target_arch = "x86"), link(name = "opengl32", kind = "raw-dylib"))]
unsafe extern "system" {
    pub fn wglGetProcAddress(name: *const u8) -> usize;
    pub fn wglCreateContext(dc: Handle) -> Handle;
    pub fn wglDeleteContext(ctx: Handle) -> i32;
    pub fn wglGetCurrentContext() -> Handle;
    pub fn wglGetCurrentDC() -> Handle;
    pub fn wglMakeCurrent(dc: Handle, ctx: Handle) -> i32;
    pub fn glClear(mask: u32);
    pub fn glClearColor(r: f32, g: f32, b: f32, _alpha: f32);
    pub fn glColor3f(r: f32, g: f32, b: f32);
    pub fn glBegin(mode: u32);
    pub fn glEnd();
    pub fn glNormal3f(x: f32, y: f32, z: f32);
    pub fn glVertex3f(x: f32, y: f32, z: f32);
    pub fn glTranslatef(x: f32, y: f32, z: f32);
    pub fn glRotatef(angle: f32, x: f32, y: f32, z: f32);
    pub fn glMatrixMode(mode: u32);
    pub fn glLoadIdentity();
    pub fn glPushMatrix();
    pub fn glPopMatrix();
    pub fn glFrustum(l: f64, r: f64, b: f64, t: f64, n: f64, f: f64);
    pub fn glEnable(cap: u32);
    pub fn glDisable(cap: u32);
    pub fn glShadeModel(mode: u32);
    pub fn glCallList(id: u32);
    pub fn glViewport(x: i32, y: i32, w: i32, h: i32);
    pub fn glLightfv(light: u32, name: u32, p: *const f32);
    pub fn glMaterialfv(face: u32, name: u32, p: *const f32);
    pub fn glGenLists(count: i32) -> u32;
    pub fn glNewList(id: u32, mode: u32);
    pub fn glEndList();
    pub fn glDeleteLists(id: u32, count: i32);
    pub fn glGetError() -> u32;
    pub fn glGetString(name: u32) -> *const u8;
    pub fn glAlphaFunc(func: u32, value: f32);
    pub fn glArrayElement(i: i32);
    pub fn glBindTexture(target: u32, id: u32);
    pub fn glBlendFunc(src: u32, dst: u32);
    pub fn glClearDepth(depth: f64);
    pub fn glClearStencil(value: i32);
    pub fn glClipPlane(plane: u32, eq: *const f64);
    pub fn glColor4f(r: f32, g: f32, b: f32, a: f32);
    pub fn glColor4ubv(v: *const u8);
    pub fn glColorMask(r: u8, g: u8, b: u8, a: u8);
    pub fn glColorPointer(size: i32, kind: u32, stride: i32, p: *const u8);
    pub fn glCopyTexSubImage2D(
        target: u32,
        level: i32,
        xoffset: i32,
        yoffset: i32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    );
    pub fn glCullFace(face: u32);
    pub fn glDeleteTextures(n: i32, names: *const u32);
    pub fn glDepthFunc(func: u32);
    pub fn glDepthMask(mask: u8);
    pub fn glDepthRange(near: f64, far: f64);
    pub fn glDisableClientState(array: u32);
    pub fn glDrawArrays(mode: u32, first: i32, count: i32);
    pub fn glDrawBuffer(mode: u32);
    pub fn glDrawElements(mode: u32, count: i32, kind: u32, indices: *const u8);
    pub fn glEnableClientState(array: u32);
    pub fn glFinish();
    pub fn glFlush();
    pub fn glFrontFace(mode: u32);
    pub fn glGenTextures(n: i32, names: *mut u32);
    pub fn glGetBooleanv(name: u32, out: *mut u8);
    pub fn glIsEnabled(cap: u32) -> u8;
    pub fn glGetIntegerv(name: u32, out: *mut i32);
    pub fn glGetTexParameteriv(target: u32, name: u32, out: *mut i32);
    pub fn glGetTexParameterfv(target: u32, name: u32, out: *mut f32);
    pub fn glGetTexLevelParameteriv(target: u32, level: i32, name: u32, out: *mut i32);
    pub fn glGetTexLevelParameterfv(target: u32, level: i32, name: u32, out: *mut f32);
    pub fn glIsTexture(id: u32) -> u8;
    pub fn glLineWidth(w: f32);
    pub fn glLoadMatrixf(m: *const f32);
    pub fn glNormalPointer(kind: u32, stride: i32, p: *const u8);
    pub fn glOrtho(l: f64, r: f64, b: f64, t: f64, n: f64, f: f64);
    pub fn glPixelStorei(name: u32, value: i32);
    pub fn glPolygonMode(face: u32, mode: u32);
    pub fn glPolygonOffset(factor: f32, units: f32);
    pub fn glReadBuffer(mode: u32);
    pub fn glReadPixels(x: i32, y: i32, w: i32, h: i32, format: u32, kind: u32, pixels: *mut u8);
    pub fn glScissor(x: i32, y: i32, w: i32, h: i32);
    pub fn glStencilFunc(func: u32, reference: i32, mask: u32);
    pub fn glStencilMask(mask: u32);
    pub fn glStencilOp(fail: u32, zfail: u32, zpass: u32);
    pub fn glTexCoord2f(s: f32, t: f32);
    pub fn glTexCoord2fv(v: *const f32);
    pub fn glTexCoord3f(s: f32, t: f32, r: f32);
    pub fn glTexCoord3fv(v: *const f32);
    pub fn glTexCoord4f(s: f32, t: f32, r: f32, q: f32);
    pub fn glTexCoord4fv(v: *const f32);
    pub fn glTexCoordPointer(size: i32, kind: u32, stride: i32, p: *const u8);
    pub fn glTexEnvf(target: u32, name: u32, value: f32);
    pub fn glTexEnvi(target: u32, name: u32, value: i32);
    pub fn glTexImage2D(
        target: u32,
        level: i32,
        internal: i32,
        w: i32,
        h: i32,
        border: i32,
        format: u32,
        kind: u32,
        pixels: *const u8,
    );
    pub fn glTexParameterf(target: u32, name: u32, value: f32);
    pub fn glTexParameteri(target: u32, name: u32, value: i32);
    pub fn glTexParameteriv(target: u32, name: u32, values: *const i32);
    pub fn glTexParameterfv(target: u32, name: u32, values: *const f32);
    pub fn glTexSubImage2D(
        target: u32,
        level: i32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        format: u32,
        kind: u32,
        pixels: *const u8,
    );
    pub fn glVertex2f(x: f32, y: f32);
    pub fn glVertex3fv(v: *const f32);
    pub fn glVertexPointer(size: i32, kind: u32, stride: i32, p: *const u8);
}
