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
    pub fn wglCreateLayerContext(dc: Handle, layer: i32) -> Handle;
    pub fn wglShareLists(source: Handle, destination: Handle) -> i32;
    pub fn wglDeleteContext(ctx: Handle) -> i32;
    pub fn wglGetCurrentContext() -> Handle;
    pub fn wglGetCurrentDC() -> Handle;
    pub fn wglMakeCurrent(dc: Handle, ctx: Handle) -> i32;
    pub fn glClear(mask: u32);
    pub fn glClearColor(r: f32, g: f32, b: f32, _alpha: f32);
    pub fn glBegin(mode: u32);
    pub fn glEnd();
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
    pub fn glCallLists(n: i32, kind: u32, lists: *const u8);
    pub fn glListBase(base: u32);
    pub fn glBitmap(
        width: i32,
        height: i32,
        xorig: f32,
        yorig: f32,
        xmove: f32,
        ymove: f32,
        data: *const u8,
    );
    pub fn glRasterPos2d(x: f64, y: f64);
    pub fn glRasterPos2dv(v: *const f64);
    pub fn glRasterPos2f(x: f32, y: f32);
    pub fn glRasterPos2fv(v: *const f32);
    pub fn glRasterPos2i(x: i32, y: i32);
    pub fn glRasterPos2iv(v: *const i32);
    pub fn glRasterPos2s(x: i16, y: i16);
    pub fn glRasterPos2sv(v: *const i16);
    pub fn glRasterPos3d(x: f64, y: f64, z: f64);
    pub fn glRasterPos3dv(v: *const f64);
    pub fn glRasterPos3f(x: f32, y: f32, z: f32);
    pub fn glRasterPos3fv(v: *const f32);
    pub fn glRasterPos3i(x: i32, y: i32, z: i32);
    pub fn glRasterPos3iv(v: *const i32);
    pub fn glRasterPos3s(x: i16, y: i16, z: i16);
    pub fn glRasterPos3sv(v: *const i16);
    pub fn glRasterPos4d(x: f64, y: f64, z: f64, w: f64);
    pub fn glRasterPos4dv(v: *const f64);
    pub fn glRasterPos4f(x: f32, y: f32, z: f32, w: f32);
    pub fn glRasterPos4fv(v: *const f32);
    pub fn glRasterPos4i(x: i32, y: i32, z: i32, w: i32);
    pub fn glRasterPos4iv(v: *const i32);
    pub fn glRasterPos4s(x: i16, y: i16, z: i16, w: i16);
    pub fn glRasterPos4sv(v: *const i16);
    pub fn glViewport(x: i32, y: i32, w: i32, h: i32);
    pub fn glColorMaterial(face: u32, mode: u32);
    pub fn glFogf(pname: u32, param: f32);
    pub fn glFogfv(pname: u32, params: *const f32);
    pub fn glFogi(pname: u32, param: i32);
    pub fn glFogiv(pname: u32, params: *const i32);
    pub fn glGetLightfv(light: u32, pname: u32, params: *mut f32);
    pub fn glGetLightiv(light: u32, pname: u32, params: *mut i32);
    pub fn glGetMaterialfv(face: u32, pname: u32, params: *mut f32);
    pub fn glGetMaterialiv(face: u32, pname: u32, params: *mut i32);
    pub fn glLightModelf(pname: u32, param: f32);
    pub fn glLightModelfv(pname: u32, params: *const f32);
    pub fn glLightModeli(pname: u32, param: i32);
    pub fn glLightModeliv(pname: u32, params: *const i32);
    pub fn glLightf(light: u32, pname: u32, param: f32);
    pub fn glLightfv(light: u32, pname: u32, params: *const f32);
    pub fn glLighti(light: u32, pname: u32, param: i32);
    pub fn glLightiv(light: u32, pname: u32, params: *const i32);
    pub fn glMaterialf(face: u32, pname: u32, param: f32);
    pub fn glMaterialfv(face: u32, pname: u32, params: *const f32);
    pub fn glMateriali(face: u32, pname: u32, param: i32);
    pub fn glMaterialiv(face: u32, pname: u32, params: *const i32);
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
    pub fn glColor3b(red: i8, green: i8, blue: i8);
    pub fn glColor3bv(v: *const i8);
    pub fn glColor3d(red: f64, green: f64, blue: f64);
    pub fn glColor3dv(v: *const f64);
    pub fn glColor3f(red: f32, green: f32, blue: f32);
    pub fn glColor3fv(v: *const f32);
    pub fn glColor3i(red: i32, green: i32, blue: i32);
    pub fn glColor3iv(v: *const i32);
    pub fn glColor3s(red: i16, green: i16, blue: i16);
    pub fn glColor3sv(v: *const i16);
    pub fn glColor3ub(red: u8, green: u8, blue: u8);
    pub fn glColor3ubv(v: *const u8);
    pub fn glColor3ui(red: u32, green: u32, blue: u32);
    pub fn glColor3uiv(v: *const u32);
    pub fn glColor3us(red: u16, green: u16, blue: u16);
    pub fn glColor3usv(v: *const u16);
    pub fn glColor4b(red: i8, green: i8, blue: i8, alpha: i8);
    pub fn glColor4bv(v: *const i8);
    pub fn glColor4d(red: f64, green: f64, blue: f64, alpha: f64);
    pub fn glColor4dv(v: *const f64);
    pub fn glColor4f(red: f32, green: f32, blue: f32, alpha: f32);
    pub fn glColor4fv(v: *const f32);
    pub fn glColor4i(red: i32, green: i32, blue: i32, alpha: i32);
    pub fn glColor4iv(v: *const i32);
    pub fn glColor4s(red: i16, green: i16, blue: i16, alpha: i16);
    pub fn glColor4sv(v: *const i16);
    pub fn glColor4ub(red: u8, green: u8, blue: u8, alpha: u8);
    pub fn glColor4ubv(v: *const u8);
    pub fn glColor4ui(red: u32, green: u32, blue: u32, alpha: u32);
    pub fn glColor4uiv(v: *const u32);
    pub fn glColor4us(red: u16, green: u16, blue: u16, alpha: u16);
    pub fn glColor4usv(v: *const u16);
    pub fn glColorMask(r: u8, g: u8, b: u8, a: u8);
    pub fn glColorPointer(size: i32, kind: u32, stride: i32, p: *const u8);
    pub fn glCopyTexImage1D(
        target: u32,
        level: i32,
        internal: u32,
        x: i32,
        y: i32,
        width: i32,
        border: i32,
    );
    pub fn glCopyTexImage2D(
        target: u32,
        level: i32,
        internal: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        border: i32,
    );
    pub fn glCopyTexSubImage1D(target: u32, level: i32, xoffset: i32, x: i32, y: i32, w: i32);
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
    pub fn glGetPointerv(name: u32, out: *mut *mut u8);
    pub fn glGetDoublev(pname: u32, params: *mut f64);
    pub fn glGetFloatv(name: u32, out: *mut f32);
    pub fn glGetIntegerv(name: u32, out: *mut i32);
    pub fn glGetTexImage(target: u32, level: i32, format: u32, kind: u32, pixels: *mut u8);
    pub fn glGetTexParameteriv(target: u32, name: u32, out: *mut i32);
    pub fn glGetTexParameterfv(target: u32, name: u32, out: *mut f32);
    pub fn glGetTexLevelParameteriv(target: u32, level: i32, name: u32, out: *mut i32);
    pub fn glGetTexLevelParameterfv(target: u32, level: i32, name: u32, out: *mut f32);
    pub fn glIsList(id: u32) -> u8;
    pub fn glIsTexture(id: u32) -> u8;
    pub fn glLineWidth(w: f32);
    pub fn glLoadMatrixf(m: *const f32);
    pub fn glLoadMatrixd(m: *const f64);
    pub fn glMultMatrixf(m: *const f32);
    pub fn glMultMatrixd(m: *const f64);
    pub fn glRotated(angle: f64, x: f64, y: f64, z: f64);
    pub fn glScalef(x: f32, y: f32, z: f32);
    pub fn glScaled(x: f64, y: f64, z: f64);
    pub fn glTranslated(x: f64, y: f64, z: f64);
    pub fn glInterleavedArrays(format: u32, stride: i32, pointer: *const u8);
    pub fn glNormal3b(nx: i8, ny: i8, nz: i8);
    pub fn glNormal3bv(v: *const i8);
    pub fn glNormal3d(nx: f64, ny: f64, nz: f64);
    pub fn glNormal3dv(v: *const f64);
    pub fn glNormal3f(nx: f32, ny: f32, nz: f32);
    pub fn glNormal3fv(v: *const f32);
    pub fn glNormal3i(nx: i32, ny: i32, nz: i32);
    pub fn glNormal3iv(v: *const i32);
    pub fn glNormal3s(nx: i16, ny: i16, nz: i16);
    pub fn glNormal3sv(v: *const i16);
    pub fn glNormalPointer(kind: u32, stride: i32, p: *const u8);
    pub fn glOrtho(l: f64, r: f64, b: f64, t: f64, n: f64, f: f64);
    pub fn glPixelStoref(name: u32, value: f32);
    pub fn glPixelZoom(x: f32, y: f32);
    pub fn glDrawPixels(w: i32, h: i32, format: u32, kind: u32, pixels: *const u8);
    pub fn glCopyPixels(x: i32, y: i32, w: i32, h: i32, kind: u32);
    pub fn glPixelStorei(name: u32, value: i32);
    pub fn glPolygonMode(face: u32, mode: u32);
    pub fn glPolygonOffset(factor: f32, units: f32);
    pub fn glReadBuffer(mode: u32);
    pub fn glRectd(x1: f64, y1: f64, x2: f64, y2: f64);
    pub fn glRectdv(v1: *const f64, v2: *const f64);
    pub fn glRectf(x1: f32, y1: f32, x2: f32, y2: f32);
    pub fn glRectfv(v1: *const f32, v2: *const f32);
    pub fn glRecti(x1: i32, y1: i32, x2: i32, y2: i32);
    pub fn glRectiv(v1: *const i32, v2: *const i32);
    pub fn glRects(x1: i16, y1: i16, x2: i16, y2: i16);
    pub fn glRectsv(v1: *const i16, v2: *const i16);
    pub fn glReadPixels(x: i32, y: i32, w: i32, h: i32, format: u32, kind: u32, pixels: *mut u8);
    pub fn glScissor(x: i32, y: i32, w: i32, h: i32);
    pub fn glStencilFunc(func: u32, reference: i32, mask: u32);
    pub fn glStencilMask(mask: u32);
    pub fn glStencilOp(fail: u32, zfail: u32, zpass: u32);
    pub fn glTexCoord1d(s: f64);
    pub fn glTexCoord1dv(v: *const f64);
    pub fn glTexCoord1f(s: f32);
    pub fn glTexCoord1fv(v: *const f32);
    pub fn glTexCoord1i(s: i32);
    pub fn glTexCoord1iv(v: *const i32);
    pub fn glTexCoord1s(s: i16);
    pub fn glTexCoord1sv(v: *const i16);
    pub fn glTexCoord2d(s: f64, t: f64);
    pub fn glTexCoord2dv(v: *const f64);
    pub fn glTexCoord2f(s: f32, t: f32);
    pub fn glTexCoord2fv(v: *const f32);
    pub fn glTexCoord2i(s: i32, t: i32);
    pub fn glTexCoord2iv(v: *const i32);
    pub fn glTexCoord2s(s: i16, t: i16);
    pub fn glTexCoord2sv(v: *const i16);
    pub fn glTexCoord3d(s: f64, t: f64, r: f64);
    pub fn glTexCoord3dv(v: *const f64);
    pub fn glTexCoord3f(s: f32, t: f32, r: f32);
    pub fn glTexCoord3fv(v: *const f32);
    pub fn glTexCoord3i(s: i32, t: i32, r: i32);
    pub fn glTexCoord3iv(v: *const i32);
    pub fn glTexCoord3s(s: i16, t: i16, r: i16);
    pub fn glTexCoord3sv(v: *const i16);
    pub fn glTexCoord4d(s: f64, t: f64, r: f64, q: f64);
    pub fn glTexCoord4dv(v: *const f64);
    pub fn glTexCoord4f(s: f32, t: f32, r: f32, q: f32);
    pub fn glTexCoord4fv(v: *const f32);
    pub fn glTexCoord4i(s: i32, t: i32, r: i32, q: i32);
    pub fn glTexCoord4iv(v: *const i32);
    pub fn glTexCoord4s(s: i16, t: i16, r: i16, q: i16);
    pub fn glTexCoord4sv(v: *const i16);
    pub fn glTexCoordPointer(size: i32, kind: u32, stride: i32, p: *const u8);
    pub fn glGetTexEnviv(target: u32, name: u32, out: *mut i32);
    pub fn glGetTexEnvfv(target: u32, name: u32, out: *mut f32);
    pub fn glTexEnviv(target: u32, name: u32, values: *const i32);
    pub fn glTexEnvfv(target: u32, name: u32, values: *const f32);
    pub fn glTexEnvf(target: u32, name: u32, value: f32);
    pub fn glTexEnvi(target: u32, name: u32, value: i32);
    pub fn glTexImage1D(
        target: u32,
        level: i32,
        internal: i32,
        w: i32,
        border: i32,
        format: u32,
        kind: u32,
        pixels: *const u8,
    );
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
    pub fn glTexSubImage1D(
        target: u32,
        level: i32,
        x: i32,
        w: i32,
        format: u32,
        kind: u32,
        pixels: *const u8,
    );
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
    pub fn glVertex2d(x: f64, y: f64);
    pub fn glVertex2dv(v: *const f64);
    pub fn glVertex2f(x: f32, y: f32);
    pub fn glVertex2fv(v: *const f32);
    pub fn glVertex2i(x: i32, y: i32);
    pub fn glVertex2iv(v: *const i32);
    pub fn glVertex2s(x: i16, y: i16);
    pub fn glVertex2sv(v: *const i16);
    pub fn glVertex3d(x: f64, y: f64, z: f64);
    pub fn glVertex3dv(v: *const f64);
    pub fn glVertex3f(x: f32, y: f32, z: f32);
    pub fn glVertex3fv(v: *const f32);
    pub fn glVertex3i(x: i32, y: i32, z: i32);
    pub fn glVertex3iv(v: *const i32);
    pub fn glVertex3s(x: i16, y: i16, z: i16);
    pub fn glVertex3sv(v: *const i16);
    pub fn glVertex4d(x: f64, y: f64, z: f64, w: f64);
    pub fn glVertex4dv(v: *const f64);
    pub fn glVertex4f(x: f32, y: f32, z: f32, w: f32);
    pub fn glVertex4fv(v: *const f32);
    pub fn glVertex4i(x: i32, y: i32, z: i32, w: i32);
    pub fn glVertex4iv(v: *const i32);
    pub fn glVertex4s(x: i16, y: i16, z: i16, w: i16);
    pub fn glVertex4sv(v: *const i16);
    pub fn glVertexPointer(size: i32, kind: u32, stride: i32, p: *const u8);
}
