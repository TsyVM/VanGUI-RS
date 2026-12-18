//! Minimal OpenGL 3.x loader for the OpenGL 3 renderer (port of
//! `backends/opengl3/vg_gl3_loader.h`).
//!
//! Declares exactly the GL entry points the renderer uses and loads them
//! through a get-proc-address function the application supplies (SDL, GLFW,
//! EGL, WGL...; on Windows [`crate::backends::opengl2::win32_get_proc_address`]). No
//! system GL headers and no third-party loader.
//!
//! C++ → Rust: the C++ loader fills global function pointers; [`load`]
//! returns them as tables instead, which the renderer keeps.

#![allow(non_snake_case, non_upper_case_globals)]

use core::ffi::{c_char, c_void};

pub type GLenum = u32;
pub type GLboolean = u8;
pub type GLbitfield = u32;
pub type GLint = i32;
pub type GLuint = u32;
pub type GLsizei = i32;
pub type GLfloat = f32;
pub type GLchar = c_char;
pub type GLubyte = u8;
pub type GLsizeiptr = isize;
pub type GLintptr = isize;

/// A get-proc-address function: the address of the named GL entry point, or null.
pub type GetProcAddress = Box<dyn FnMut(&str) -> *const c_void>;

pub const GL_FALSE: GLenum = 0;
pub const GL_TRUE: GLenum = 1;
pub const GL_NO_ERROR: GLenum = 0;
pub const GL_ONE: GLenum = 1;
pub const GL_TRIANGLES: GLenum = 0x0004;
pub const GL_SRC_ALPHA: GLenum = 0x0302;
pub const GL_ONE_MINUS_SRC_ALPHA: GLenum = 0x0303;
pub const GL_CULL_FACE: GLenum = 0x0B44;
pub const GL_DEPTH_TEST: GLenum = 0x0B71;
pub const GL_STENCIL_TEST: GLenum = 0x0B90;
pub const GL_VIEWPORT: GLenum = 0x0BA2;
pub const GL_BLEND: GLenum = 0x0BE2;
pub const GL_SCISSOR_BOX: GLenum = 0x0C10;
pub const GL_SCISSOR_TEST: GLenum = 0x0C11;
pub const GL_UNPACK_ROW_LENGTH: GLenum = 0x0CF2;
pub const GL_UNPACK_ALIGNMENT: GLenum = 0x0CF5;
pub const GL_PACK_ALIGNMENT: GLenum = 0x0D05;
pub const GL_TEXTURE_2D: GLenum = 0x0DE1;
pub const GL_UNSIGNED_BYTE: GLenum = 0x1401;
pub const GL_UNSIGNED_SHORT: GLenum = 0x1403;
pub const GL_UNSIGNED_INT: GLenum = 0x1405;
pub const GL_FLOAT: GLenum = 0x1406;
pub const GL_RGBA: GLenum = 0x1908;
pub const GL_VERSION: GLenum = 0x1F02;
pub const GL_LINEAR: GLenum = 0x2601;
pub const GL_TEXTURE_MAG_FILTER: GLenum = 0x2800;
pub const GL_TEXTURE_MIN_FILTER: GLenum = 0x2801;
pub const GL_TEXTURE_WRAP_S: GLenum = 0x2802;
pub const GL_TEXTURE_WRAP_T: GLenum = 0x2803;
pub const GL_COLOR_BUFFER_BIT: GLenum = 0x4000;
pub const GL_FUNC_ADD: GLenum = 0x8006;
pub const GL_BLEND_EQUATION_RGB: GLenum = 0x8009;
pub const GL_TEXTURE_BINDING_2D: GLenum = 0x8069;
pub const GL_RGBA8: GLenum = 0x8058;
pub const GL_BLEND_DST_RGB: GLenum = 0x80C8;
pub const GL_BLEND_SRC_RGB: GLenum = 0x80C9;
pub const GL_BLEND_DST_ALPHA: GLenum = 0x80CA;
pub const GL_BLEND_SRC_ALPHA: GLenum = 0x80CB;
pub const GL_CLAMP_TO_EDGE: GLenum = 0x812F;
pub const GL_TEXTURE0: GLenum = 0x84C0;
pub const GL_ACTIVE_TEXTURE: GLenum = 0x84E0;
pub const GL_VERTEX_ARRAY_BINDING: GLenum = 0x85B5;
pub const GL_BLEND_EQUATION_ALPHA: GLenum = 0x883D;
pub const GL_ARRAY_BUFFER: GLenum = 0x8892;
pub const GL_ELEMENT_ARRAY_BUFFER: GLenum = 0x8893;
pub const GL_ARRAY_BUFFER_BINDING: GLenum = 0x8894;
pub const GL_STREAM_DRAW: GLenum = 0x88E0;
pub const GL_FRAGMENT_SHADER: GLenum = 0x8B30;
pub const GL_VERTEX_SHADER: GLenum = 0x8B31;
pub const GL_COMPILE_STATUS: GLenum = 0x8B81;
pub const GL_LINK_STATUS: GLenum = 0x8B82;
pub const GL_INFO_LOG_LENGTH: GLenum = 0x8B84;
pub const GL_CURRENT_PROGRAM: GLenum = 0x8B8D;
pub const GL_FRAMEBUFFER_COMPLETE: GLenum = 0x8CD5;
pub const GL_COLOR_ATTACHMENT0: GLenum = 0x8CE0;
pub const GL_FRAMEBUFFER: GLenum = 0x8D40;
pub const GL_RENDERBUFFER: GLenum = 0x8D41;
// Backdrop blur
pub const GL_NEAREST: GLenum = 0x2600;
pub const GL_HALF_FLOAT: GLenum = 0x140B;
pub const GL_RGBA16F: GLenum = 0x881A;
pub const GL_SAMPLER_BINDING: GLenum = 0x8919;
pub const GL_DRAW_FRAMEBUFFER_BINDING: GLenum = 0x8CA6;
pub const GL_READ_FRAMEBUFFER: GLenum = 0x8CA8;
pub const GL_DRAW_FRAMEBUFFER: GLenum = 0x8CA9;
pub const GL_READ_FRAMEBUFFER_BINDING: GLenum = 0x8CAA;

/// Tables of GL entry points: [`crate::backends::sys::proc_table`] (`"system"` is
/// APIENTRY: `__stdcall` on 32-bit Windows, the C convention elsewhere).
pub(crate) use crate::backends::sys::proc_table as gl_table;

gl_table! {
    /// The entry points the renderer needs (`VG_GL3_FUNCTIONS`).
    pub struct Gl3 {
        glActiveTexture: fn(GLenum),
        glAttachShader: fn(GLuint, GLuint),
        glBindBuffer: fn(GLenum, GLuint),
        glBindTexture: fn(GLenum, GLuint),
        glBindVertexArray: fn(GLuint),
        glBlendEquation: fn(GLenum),
        glBlendEquationSeparate: fn(GLenum, GLenum),
        glBlendFuncSeparate: fn(GLenum, GLenum, GLenum, GLenum),
        glClear: fn(GLbitfield),
        glClearColor: fn(GLfloat, GLfloat, GLfloat, GLfloat),
        glBufferData: fn(GLenum, GLsizeiptr, *const c_void, GLenum),
        glCompileShader: fn(GLuint),
        glCreateProgram: fn() -> GLuint,
        glCreateShader: fn(GLenum) -> GLuint,
        glDeleteBuffers: fn(GLsizei, *const GLuint),
        glDeleteProgram: fn(GLuint),
        glDeleteShader: fn(GLuint),
        glDeleteTextures: fn(GLsizei, *const GLuint),
        glDeleteVertexArrays: fn(GLsizei, *const GLuint),
        glDetachShader: fn(GLuint, GLuint),
        glDisable: fn(GLenum),
        glDrawElements: fn(GLenum, GLsizei, GLenum, *const c_void),
        glEnable: fn(GLenum),
        glEnableVertexAttribArray: fn(GLuint),
        glGenBuffers: fn(GLsizei, *mut GLuint),
        glGenTextures: fn(GLsizei, *mut GLuint),
        glGenVertexArrays: fn(GLsizei, *mut GLuint),
        glGetAttribLocation: fn(GLuint, *const GLchar) -> GLint,
        glGetError: fn() -> GLenum,
        glGetIntegerv: fn(GLenum, *mut GLint),
        glGetProgramInfoLog: fn(GLuint, GLsizei, *mut GLsizei, *mut GLchar),
        glGetProgramiv: fn(GLuint, GLenum, *mut GLint),
        glGetShaderInfoLog: fn(GLuint, GLsizei, *mut GLsizei, *mut GLchar),
        glGetShaderiv: fn(GLuint, GLenum, *mut GLint),
        glGetString: fn(GLenum) -> *const GLubyte,
        glGetUniformLocation: fn(GLuint, *const GLchar) -> GLint,
        glIsEnabled: fn(GLenum) -> GLboolean,
        glLinkProgram: fn(GLuint),
        glPixelStorei: fn(GLenum, GLint),
        glScissor: fn(GLint, GLint, GLsizei, GLsizei),
        glShaderSource: fn(GLuint, GLsizei, *const *const GLchar, *const GLint),
        glTexImage2D: fn(GLenum, GLint, GLint, GLsizei, GLsizei, GLint, GLenum, GLenum, *const c_void),
        glTexParameteri: fn(GLenum, GLenum, GLint),
        glUniform1i: fn(GLint, GLint),
        glUniformMatrix4fv: fn(GLint, GLsizei, GLboolean, *const GLfloat),
        glUseProgram: fn(GLuint),
        glVertexAttribPointer: fn(GLuint, GLint, GLenum, GLboolean, GLsizei, *const c_void),
        glViewport: fn(GLint, GLint, GLsizei, GLsizei),
    }
}

gl_table! {
    /// Used only by the backdrop blur (`VG_GL3_BLUR_FUNCTIONS`). Loaded
    /// separately: when any is missing the renderer still works and blur falls
    /// back to the tint.
    pub struct Gl3Blur {
        glGenFramebuffers: fn(GLsizei, *mut GLuint),
        glDeleteFramebuffers: fn(GLsizei, *const GLuint),
        glBindFramebuffer: fn(GLenum, GLuint),
        glFramebufferTexture2D: fn(GLenum, GLenum, GLenum, GLuint, GLint),
        glCheckFramebufferStatus: fn(GLenum) -> GLenum,
        glBlitFramebuffer: fn(GLint, GLint, GLint, GLint, GLint, GLint, GLint, GLint, GLbitfield, GLenum),
        glDrawArrays: fn(GLenum, GLint, GLsizei),
        glUniform4fv: fn(GLint, GLsizei, *const GLfloat),
    }
}

/// `glBindSampler` (GL 3.3 / ES 3.0; optional, `VG_GL3_OPTIONAL_FUNCTIONS`).
pub type PfnGlBindSampler = unsafe extern "system" fn(GLuint, GLuint);

/// Everything [`load`] resolved.
#[derive(Clone, Copy)]
pub struct Functions {
    pub gl: Gl3,
    /// None when any backdrop-blur entry point is missing
    /// (`blur_functions_loaded()` false).
    pub blur: Option<Gl3Blur>,
    /// Unbinding samplers so our filtering applies (GL 3.3 / ES 3.0).
    pub bind_sampler: Option<PfnGlBindSampler>,
}

/// Loads every entry point (call again after a context switch). On failure,
/// the number of required functions that could not be resolved (-1 without a
/// get-proc-address function), as the C++ `load()` returns it.
pub fn load(get_proc: Option<&mut dyn FnMut(&str) -> *const c_void>) -> Result<Functions, i32> {
    let Some(get_proc) = get_proc else { return Err(-1) };
    let gl = Gl3::load(get_proc)?;
    let blur = Gl3Blur::load(get_proc).ok();
    let p = get_proc("glBindSampler");
    // SAFETY: the glBindSampler entry point has this C signature.
    let bind_sampler = if p.is_null() { None } else { Some(unsafe { core::mem::transmute::<*const c_void, PfnGlBindSampler>(p) }) };
    Ok(Functions { gl, blur, bind_sampler })
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn stub() {}

    #[test]
    fn load_counts_the_missing_entry_points() {
        assert_eq!(load(None).err(), Some(-1));
        let mut none = |_: &str| core::ptr::null::<c_void>();
        assert_eq!(load(Some(&mut none)).err(), Some(48)); // every VG_GL3_FUNCTIONS entry
        let mut seen = Vec::new();
        let mut all_but_blur = |name: &str| {
            seen.push(name.to_string());
            if name.starts_with("glGenFramebuffers") || name == "glBindSampler" { core::ptr::null() } else { stub as *const c_void }
        };
        let f = load(Some(&mut all_but_blur)).ok().unwrap();
        assert!(f.blur.is_none() && f.bind_sampler.is_none());
        assert!(seen.iter().any(|n| n == "glBlitFramebuffer") && seen.iter().any(|n| n == "glViewport"));
    }
}
