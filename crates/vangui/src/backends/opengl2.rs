//! OpenGL 2 (fixed-function) renderer backend (port of
//! `backends/opengl2/vg_renderer_opengl2.vg`, itself the 1.x opengl2 backend).
//!
//! Renders with client-side vertex arrays and the fixed-function pipeline: no
//! shaders, no buffers; works on any OpenGL 1.3+ / compatibility context (old
//! drivers, remote desktops, VMs, embedding in legacy engines). Prefer
//! [`crate::backends::opengl3::RendererOpenGl3`] when you can.
//!
//! Loading: the GL entry points are resolved through `get_proc_address` (set it
//! before `init()`). On Windows, `wglGetProcAddress` does not return OpenGL 1.1
//! functions: pass [`win32_get_proc_address`], which falls back to the exports
//! of opengl32.dll.
//!
//! Every piece of GL state it touches is saved and restored, so it can be used
//! in the middle of an application's own rendering. Backdrop blur needs
//! framebuffer objects, so blur commands show their tint only, or run the
//! application's blur handler: [`RendererOpenGl2::render_draw_data_with_blur`]
//! takes it (C++ `run_blur_handler`; the handler lives in the context, which
//! the draw data borrows — `Context::take_blur_handler` / `set_blur_handler`
//! around the call). `create_texture` also refuses a pixel buffer shorter than
//! `width * height * 4`.

#![allow(non_snake_case)]

use core::ffi::c_void;
use core::mem::{offset_of, size_of};

use vangui::draw::draw_list::{DrawCallback, SamplerFilter};
use vangui::effects::draw::BlurHandler;
use vangui::platform::Renderer;
use vangui::{DrawData, DrawIdx, DrawVert, TextureId};

pub use crate::backends::opengl3::loader::{GLbitfield, GLboolean, GLenum, GLfloat, GLint, GLsizei, GLuint, GetProcAddress};
use crate::backends::opengl3::loader::gl_table;

pub type GLdouble = f64;

pub const GL_TRIANGLES: GLenum = 0x0004;
pub const GL_SRC_ALPHA: GLenum = 0x0302;
pub const GL_ONE_MINUS_SRC_ALPHA: GLenum = 0x0303;
pub const GL_ONE: GLenum = 1;
pub const GL_FRONT_AND_BACK: GLenum = 0x0408;
pub const GL_FRONT: GLenum = 0x0404;
pub const GL_BACK: GLenum = 0x0405;
pub const GL_CULL_FACE: GLenum = 0x0B44;
pub const GL_LIGHTING: GLenum = 0x0B50;
pub const GL_DEPTH_TEST: GLenum = 0x0B71;
pub const GL_STENCIL_TEST: GLenum = 0x0B90;
pub const GL_POLYGON_MODE: GLenum = 0x0B40;
pub const GL_SHADE_MODEL: GLenum = 0x0B54;
pub const GL_VIEWPORT: GLenum = 0x0BA2;
pub const GL_BLEND: GLenum = 0x0BE2;
pub const GL_SCISSOR_BOX: GLenum = 0x0C10;
pub const GL_SCISSOR_TEST: GLenum = 0x0C11;
pub const GL_TEXTURE_2D: GLenum = 0x0DE1;
pub const GL_ALPHA_TEST: GLenum = 0x0BC0;
pub const GL_UNPACK_ROW_LENGTH: GLenum = 0x0CF2;
pub const GL_UNPACK_ALIGNMENT: GLenum = 0x0CF5;
pub const GL_UNSIGNED_BYTE: GLenum = 0x1401;
pub const GL_UNSIGNED_SHORT: GLenum = 0x1403;
pub const GL_UNSIGNED_INT: GLenum = 0x1405;
pub const GL_FLOAT: GLenum = 0x1406;
pub const GL_MODELVIEW: GLenum = 0x1700;
pub const GL_PROJECTION: GLenum = 0x1701;
pub const GL_TEXTURE: GLenum = 0x1702;
pub const GL_RGBA: GLenum = 0x1908;
pub const GL_FILL: GLenum = 0x1B02;
pub const GL_SMOOTH: GLenum = 0x1D01;
pub const GL_MODULATE: GLenum = 0x2100;
pub const GL_TEXTURE_ENV_MODE: GLenum = 0x2200;
pub const GL_TEXTURE_ENV: GLenum = 0x2300;
pub const GL_LINEAR: GLenum = 0x2601;
pub const GL_NEAREST: GLenum = 0x2600;
pub const GL_TEXTURE_MAG_FILTER: GLenum = 0x2800;
pub const GL_TEXTURE_MIN_FILTER: GLenum = 0x2801;
pub const GL_TEXTURE_WRAP_S: GLenum = 0x2802;
pub const GL_TEXTURE_WRAP_T: GLenum = 0x2803;
pub const GL_CLAMP_TO_EDGE: GLenum = 0x812F;
pub const GL_TEXTURE_BINDING_2D: GLenum = 0x8069;
pub const GL_VERTEX_ARRAY: GLenum = 0x8074;
pub const GL_NORMAL_ARRAY: GLenum = 0x8075;
pub const GL_COLOR_ARRAY: GLenum = 0x8076;
pub const GL_TEXTURE_COORD_ARRAY: GLenum = 0x8078;
pub const GL_CURRENT_PROGRAM: GLenum = 0x8B8D;
pub const GL_ARRAY_BUFFER_BINDING: GLenum = 0x8894;
pub const GL_ELEMENT_ARRAY_BUFFER_BINDING: GLenum = 0x8895;
pub const GL_ARRAY_BUFFER: GLenum = 0x8892;
pub const GL_ELEMENT_ARRAY_BUFFER: GLenum = 0x8893;
pub const GL_ENABLE_BIT: GLbitfield = 0x0000_2000;
pub const GL_COLOR_BUFFER_BIT: GLbitfield = 0x0000_4000;
pub const GL_TRANSFORM_BIT: GLbitfield = 0x0000_1000;

gl_table! {
    /// The entry points the renderer needs (`VG_GL2_FUNCTIONS`).
    pub struct Gl2 {
        glBindTexture: fn(GLenum, GLuint),
        glBlendFunc: fn(GLenum, GLenum),
        glColorPointer: fn(GLint, GLenum, GLsizei, *const c_void),
        glDeleteTextures: fn(GLsizei, *const GLuint),
        glDisable: fn(GLenum),
        glDisableClientState: fn(GLenum),
        glDrawElements: fn(GLenum, GLsizei, GLenum, *const c_void),
        glEnable: fn(GLenum),
        glEnableClientState: fn(GLenum),
        glGenTextures: fn(GLsizei, *mut GLuint),
        glGetIntegerv: fn(GLenum, *mut GLint),
        glGetTexEnviv: fn(GLenum, GLenum, *mut GLint),
        glLoadIdentity: fn(),
        glMatrixMode: fn(GLenum),
        glOrtho: fn(GLdouble, GLdouble, GLdouble, GLdouble, GLdouble, GLdouble),
        glPixelStorei: fn(GLenum, GLint),
        glPolygonMode: fn(GLenum, GLenum),
        glPopAttrib: fn(),
        glPopMatrix: fn(),
        glPushAttrib: fn(GLbitfield),
        glPushMatrix: fn(),
        glScissor: fn(GLint, GLint, GLsizei, GLsizei),
        glShadeModel: fn(GLenum),
        glTexCoordPointer: fn(GLint, GLenum, GLsizei, *const c_void),
        glTexEnvi: fn(GLenum, GLenum, GLint),
        glTexImage2D: fn(GLenum, GLint, GLint, GLsizei, GLsizei, GLint, GLenum, GLenum, *const c_void),
        glTexParameteri: fn(GLenum, GLenum, GLint),
        glVertexPointer: fn(GLint, GLenum, GLsizei, *const c_void),
        glViewport: fn(GLint, GLint, GLsizei, GLsizei),
    }
}

/// The loaded entry points (`vg::gl2::Functions`).
#[derive(Clone, Copy)]
pub struct Functions {
    pub gl: Gl2,
    /// Optional (GL 2.0): a compatibility context may have a program bound that
    /// would break the fixed-function draw; it is unbound when available.
    pub glUseProgram: Option<unsafe extern "system" fn(GLuint)>,
    /// Optional (GL 1.5): bound buffers would break client-side arrays.
    pub glBindBuffer: Option<unsafe extern "system" fn(GLenum, GLuint)>,
}

impl Functions {
    /// On failure, the number of required functions that could not be resolved
    /// (-1 without a get-proc-address function).
    pub fn load(get_proc: Option<&mut dyn FnMut(&str) -> *const c_void>) -> Result<Functions, i32> {
        let Some(get_proc) = get_proc else { return Err(-1) };
        let gl = Gl2::load(get_proc)?;
        let (p, b) = (get_proc("glUseProgram"), get_proc("glBindBuffer"));
        // SAFETY: the named entry points have these C signatures.
        unsafe {
            Ok(Functions {
                gl,
                glUseProgram: (!p.is_null()).then(|| core::mem::transmute::<*const c_void, unsafe extern "system" fn(GLuint)>(p)),
                glBindBuffer: (!b.is_null()).then(|| core::mem::transmute::<*const c_void, unsafe extern "system" fn(GLenum, GLuint)>(b)),
            })
        }
    }
}

/// get_proc_address for WGL: `wglGetProcAddress`, then the exports of
/// opengl32.dll (which is where every OpenGL 1.1 function lives). Call it with
/// the GL context current.
#[cfg(windows)]
pub fn win32_get_proc_address(name: &str) -> *const c_void {
    use std::sync::OnceLock;
    static LIB: OnceLock<Option<(crate::backends::sys::Library, usize)>> = OnceLock::new();
    let Some((lib, wgl_get)) = LIB.get_or_init(|| {
        let lib = crate::backends::sys::Library::open("opengl32.dll")?;
        let wgl_get = lib.symbol("wglGetProcAddress") as usize;
        Some((lib, wgl_get))
    }) else {
        return core::ptr::null();
    };
    let Ok(cname) = std::ffi::CString::new(name) else { return core::ptr::null() };
    let mut p: *const c_void = core::ptr::null();
    if *wgl_get != 0 {
        // SAFETY: wglGetProcAddress has this signature; `cname` is NUL-terminated.
        unsafe {
            let wgl: unsafe extern "system" fn(*const core::ffi::c_char) -> *const c_void = core::mem::transmute(*wgl_get);
            p = wgl(cname.as_ptr());
        }
    }
    let v = p as usize;
    if v <= 3 || v == usize::MAX {
        p = lib.symbol(name) as *const c_void;
    }
    p
}

/// The OpenGL 2 implementation of [`Renderer`] (`VgRendererOpenGL2`).
#[derive(Default)]
pub struct RendererOpenGl2 {
    /// Set before `init()` (the GL context current).
    pub get_proc_address: Option<GetProcAddress>,
    gl: Option<Functions>,
    ready: bool,
    textures: Vec<GLuint>,
    log: Vec<String>,
}

impl RendererOpenGl2 {
    pub fn new() -> RendererOpenGl2 { RendererOpenGl2::default() }

    pub fn ready(&self) -> bool { self.ready }
    pub fn texture_count(&self) -> usize { self.textures.len() }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.log) }

    /// [`Renderer::render_draw_data`] that runs `blur` (the application's
    /// handler, C++ `set_blur_handler`) for each backdrop-blur command; without
    /// one, blur commands show their tint only.
    pub fn render_draw_data_with_blur(&mut self, dd: &DrawData<'_>, mut blur: Option<&mut BlurHandler>) {
        if !self.ready {
            return;
        }
        let Some(f) = self.gl else { return };
        let gl = &f.gl;
        let fb_w = dd.display_size.x * dd.framebuffer_scale.x;
        let fb_h = dd.display_size.y * dd.framebuffer_scale.y;
        if !(fb_w >= 1.0 && fb_h >= 1.0 && fb_w.is_finite() && fb_h.is_finite()) {
            return;
        }

        // SAFETY (block): GL calls on the current context; the client arrays
        // point into the lists' vertices, which outlive every draw below, and
        // the index ranges are checked before drawing.
        unsafe {
            // Backup GL state
            let mut last_texture: GLint = 0;
            let mut last_polygon_mode: [GLint; 2] = [0, 0];
            let mut last_viewport: [GLint; 4] = [0; 4];
            let mut last_scissor: [GLint; 4] = [0; 4];
            let (mut last_shade, mut last_env, mut last_program, mut last_array, mut last_element): (GLint, GLint, GLint, GLint, GLint) =
                (0, 0, 0, 0, 0);
            (gl.glGetIntegerv)(GL_TEXTURE_BINDING_2D, &mut last_texture);
            (gl.glGetIntegerv)(GL_POLYGON_MODE, last_polygon_mode.as_mut_ptr());
            (gl.glGetIntegerv)(GL_VIEWPORT, last_viewport.as_mut_ptr());
            (gl.glGetIntegerv)(GL_SCISSOR_BOX, last_scissor.as_mut_ptr());
            (gl.glGetIntegerv)(GL_SHADE_MODEL, &mut last_shade);
            (gl.glGetTexEnviv)(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, &mut last_env);
            if f.glUseProgram.is_some() {
                (gl.glGetIntegerv)(GL_CURRENT_PROGRAM, &mut last_program);
            }
            if f.glBindBuffer.is_some() {
                (gl.glGetIntegerv)(GL_ARRAY_BUFFER_BINDING, &mut last_array);
                (gl.glGetIntegerv)(GL_ELEMENT_ARRAY_BUFFER_BINDING, &mut last_element);
            }
            (gl.glPushAttrib)(GL_ENABLE_BIT | GL_COLOR_BUFFER_BIT | GL_TRANSFORM_BIT);
            (gl.glMatrixMode)(GL_PROJECTION);
            (gl.glPushMatrix)();
            (gl.glMatrixMode)(GL_MODELVIEW);
            (gl.glPushMatrix)();

            Self::setup_render_state(&f, dd, fb_w, fb_h);
            let (off, sc) = (dd.display_pos, dd.framebuffer_scale);
            let idx_type = if size_of::<DrawIdx>() == 2 { GL_UNSIGNED_SHORT } else { GL_UNSIGNED_INT };
            let stride = size_of::<DrawVert>() as GLsizei;
            for list in &dd.draw_lists {
                let (vtx, idx) = (list.vertices(), list.indices());
                if vtx.is_empty() || idx.is_empty() {
                    continue;
                }
                let base = vtx.as_ptr() as *const u8;
                let point_arrays = || {
                    (gl.glVertexPointer)(2, GL_FLOAT, stride, base.add(offset_of!(DrawVert, pos)) as *const c_void);
                    (gl.glTexCoordPointer)(2, GL_FLOAT, stride, base.add(offset_of!(DrawVert, uv)) as *const c_void);
                    (gl.glColorPointer)(4, GL_UNSIGNED_BYTE, stride, base.add(offset_of!(DrawVert, col)) as *const c_void);
                };
                point_arrays();
                let mut nearest = false; // DrawList::add_sampler_filter; every list starts linear
                for cmd in list.commands() {
                    match cmd.callback {
                        Some(DrawCallback::Sampler(filter)) => {
                            nearest = filter == SamplerFilter::Nearest;
                            continue;
                        }
                        Some(DrawCallback::Blur(_)) => {
                            // No FBO blur: the tint, or the application's handler.
                            let ran = match (blur.as_deref_mut(), list.blur_request(cmd)) {
                                (Some(h), Some(req)) => {
                                    h(list, cmd, req);
                                    true
                                }
                                _ => false,
                            };
                            if ran {
                                // As after any callback: the handler may have changed any state.
                                Self::setup_render_state(&f, dd, fb_w, fb_h);
                                point_arrays();
                            }
                            continue;
                        }
                        Some(DrawCallback::User(u)) => {
                            (u.func)(cmd, u.user_data);
                            Self::setup_render_state(&f, dd, fb_w, fb_h);
                            point_arrays();
                            continue;
                        }
                        None => {}
                    }
                    if cmd.elem_count == 0 || cmd.idx_offset as usize + cmd.elem_count as usize > idx.len() {
                        continue;
                    }
                    let x0 = ((cmd.clip_rect.min.x - off.x) * sc.x).clamp(0.0, fb_w);
                    let y0 = ((cmd.clip_rect.min.y - off.y) * sc.y).clamp(0.0, fb_h);
                    let x1 = ((cmd.clip_rect.max.x - off.x) * sc.x).clamp(0.0, fb_w);
                    let y1 = ((cmd.clip_rect.max.y - off.y) * sc.y).clamp(0.0, fb_h);
                    if !(x1 > x0 && y1 > y0) {
                        continue;
                    }
                    (gl.glScissor)(x0 as GLint, (fb_h - y1) as GLint, (x1 - x0) as GLsizei, (y1 - y0) as GLsizei);
                    (gl.glBindTexture)(GL_TEXTURE_2D, cmd.texture_id.0 as GLuint);
                    if nearest {
                        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST as GLint);
                        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST as GLint);
                    }
                    (gl.glDrawElements)(GL_TRIANGLES, cmd.elem_count as GLsizei, idx_type, idx.as_ptr().add(cmd.idx_offset as usize) as *const c_void);
                    if nearest {
                        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR as GLint);
                        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR as GLint);
                    }
                }
            }

            // Restore
            (gl.glDisableClientState)(GL_COLOR_ARRAY);
            (gl.glDisableClientState)(GL_TEXTURE_COORD_ARRAY);
            (gl.glDisableClientState)(GL_VERTEX_ARRAY);
            (gl.glBindTexture)(GL_TEXTURE_2D, last_texture as GLuint);
            (gl.glMatrixMode)(GL_MODELVIEW);
            (gl.glPopMatrix)();
            (gl.glMatrixMode)(GL_PROJECTION);
            (gl.glPopMatrix)();
            (gl.glPopAttrib)();
            (gl.glPolygonMode)(GL_FRONT, last_polygon_mode[0] as GLenum);
            (gl.glPolygonMode)(GL_BACK, last_polygon_mode[1] as GLenum);
            (gl.glViewport)(last_viewport[0], last_viewport[1], last_viewport[2], last_viewport[3]);
            (gl.glScissor)(last_scissor[0], last_scissor[1], last_scissor[2], last_scissor[3]);
            (gl.glShadeModel)(last_shade as GLenum);
            (gl.glTexEnvi)(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, last_env);
            if let Some(use_program) = f.glUseProgram {
                use_program(last_program as GLuint);
            }
            if let Some(bind_buffer) = f.glBindBuffer {
                bind_buffer(GL_ARRAY_BUFFER, last_array as GLuint);
                bind_buffer(GL_ELEMENT_ARRAY_BUFFER, last_element as GLuint);
            }
        }
    }

    /// # Safety
    /// A GL context is current and `f` was loaded for it; the projection and
    /// modelview matrices were pushed by the caller.
    unsafe fn setup_render_state(f: &Functions, dd: &DrawData<'_>, fb_w: f32, fb_h: f32) {
        let gl = &f.gl;
        // SAFETY: per the contract.
        unsafe {
            if let Some(use_program) = f.glUseProgram {
                use_program(0);
            }
            if let Some(bind_buffer) = f.glBindBuffer {
                bind_buffer(GL_ARRAY_BUFFER, 0);
                bind_buffer(GL_ELEMENT_ARRAY_BUFFER, 0);
            }
            (gl.glEnable)(GL_BLEND);
            (gl.glBlendFunc)(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA);
            (gl.glDisable)(GL_CULL_FACE);
            (gl.glDisable)(GL_DEPTH_TEST);
            (gl.glDisable)(GL_STENCIL_TEST);
            (gl.glDisable)(GL_LIGHTING);
            (gl.glDisable)(GL_ALPHA_TEST);
            (gl.glEnable)(GL_SCISSOR_TEST);
            (gl.glEnableClientState)(GL_VERTEX_ARRAY);
            (gl.glEnableClientState)(GL_TEXTURE_COORD_ARRAY);
            (gl.glEnableClientState)(GL_COLOR_ARRAY);
            (gl.glDisableClientState)(GL_NORMAL_ARRAY);
            (gl.glEnable)(GL_TEXTURE_2D);
            (gl.glPolygonMode)(GL_FRONT_AND_BACK, GL_FILL);
            (gl.glShadeModel)(GL_SMOOTH);
            (gl.glTexEnvi)(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_MODULATE as GLint);
            (gl.glViewport)(0, 0, fb_w as GLsizei, fb_h as GLsizei);
            (gl.glMatrixMode)(GL_PROJECTION); // pushed once in render_draw_data()
            (gl.glLoadIdentity)();
            (gl.glOrtho)(dd.display_pos.x as GLdouble, (dd.display_pos.x + dd.display_size.x) as GLdouble,
                         (dd.display_pos.y + dd.display_size.y) as GLdouble, dd.display_pos.y as GLdouble, -1.0, 1.0);
            (gl.glMatrixMode)(GL_MODELVIEW);
            (gl.glLoadIdentity)();
        }
    }
}

impl Renderer for RendererOpenGl2 {
    fn init(&mut self) -> bool {
        let get_proc = self.get_proc_address.as_mut().map(|g| g.as_mut() as &mut dyn FnMut(&str) -> *const c_void);
        match Functions::load(get_proc) {
            Ok(f) => {
                self.gl = Some(f);
                self.ready = true;
                true
            }
            Err(missing) => {
                self.log.push(format!("opengl2: {missing} GL entry points missing (set get_proc_address before init())"));
                self.ready = false;
                false
            }
        }
    }

    fn shutdown(&mut self) {
        if let (true, Some(f)) = (self.ready, &self.gl) {
            for t in &self.textures {
                // SAFETY: our texture names.
                unsafe { (f.gl.glDeleteTextures)(1, t) };
            }
        }
        self.textures.clear();
        self.ready = false;
    }

    fn new_frame(&mut self) {}

    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.render_draw_data_with_blur(draw_data, None); }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        let Some(f) = self.gl.filter(|_| self.ready) else { return TextureId::NONE };
        if width == 0 || height == 0 || width > 16384 || height > 16384 || pixels.len() < width as usize * height as usize * 4 {
            return TextureId::NONE;
        }
        let gl = &f.gl;
        let mut tex: GLuint = 0;
        // SAFETY: GL calls on the current context; the pixel buffer holds width * height RGBA texels.
        unsafe {
            let (mut last, mut last_align, mut last_row): (GLint, GLint, GLint) = (0, 4, 0);
            (gl.glGetIntegerv)(GL_TEXTURE_BINDING_2D, &mut last);
            (gl.glGetIntegerv)(GL_UNPACK_ALIGNMENT, &mut last_align);
            (gl.glGetIntegerv)(GL_UNPACK_ROW_LENGTH, &mut last_row);
            (gl.glGenTextures)(1, &mut tex);
            if tex == 0 {
                return TextureId::NONE;
            }
            (gl.glBindTexture)(GL_TEXTURE_2D, tex);
            (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR as GLint);
            (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR as GLint);
            (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as GLint);
            (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as GLint);
            (gl.glPixelStorei)(GL_UNPACK_ROW_LENGTH, 0);
            (gl.glPixelStorei)(GL_UNPACK_ALIGNMENT, 1);
            (gl.glTexImage2D)(GL_TEXTURE_2D, 0, GL_RGBA as GLint, width as GLsizei, height as GLsizei, 0, GL_RGBA, GL_UNSIGNED_BYTE,
                              pixels.as_ptr() as *const c_void);
            (gl.glPixelStorei)(GL_UNPACK_ALIGNMENT, last_align);
            (gl.glPixelStorei)(GL_UNPACK_ROW_LENGTH, last_row);
            (gl.glBindTexture)(GL_TEXTURE_2D, last as GLuint);
        }
        self.textures.push(tex);
        TextureId(u64::from(tex))
    }

    fn destroy_texture(&mut self, id: TextureId) {
        let tex = id.0 as GLuint;
        let Some(i) = self.textures.iter().position(|&t| t == tex) else { return };
        let Some(f) = self.gl.filter(|_| self.ready && tex != 0) else { return }; // only ours, each once
        // SAFETY: our texture name.
        unsafe { (f.gl.glDeleteTextures)(1, &tex) };
        self.textures.remove(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_context_nothing_is_called() {
        let mut r = RendererOpenGl2::new();
        assert!(!r.init());
        assert_eq!(r.take_log(), ["opengl2: -1 GL entry points missing (set get_proc_address before init())"]);
        r.get_proc_address = Some(Box::new(|_| core::ptr::null()));
        assert!(!r.init());
        assert_eq!(r.take_log(), ["opengl2: 29 GL entry points missing (set get_proc_address before init())"]);
        assert_eq!(r.create_texture(1, 1, &[0; 4]), TextureId::NONE);
        r.destroy_texture(TextureId(3));
        r.render_draw_data(&DrawData::default());
        r.shutdown();
        assert!(!r.ready());
    }

    #[cfg(windows)]
    #[test]
    fn opengl32_exports_resolve_without_a_context() {
        // GL 1.1 functions are plain exports of opengl32.dll; wglGetProcAddress
        // alone (no context current) returns null for them.
        assert!(!win32_get_proc_address("glClear").is_null());
        assert!(!win32_get_proc_address("glDrawElements").is_null());
        assert!(win32_get_proc_address("glNoSuchFunction").is_null());
        assert!(win32_get_proc_address("bad\0name").is_null());
    }
}
