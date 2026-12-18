//! OpenGL 3.x renderer backend (port of `backends/opengl3/vg_renderer_opengl3.vg`).
//!
//! For OpenGL 3.0+ (core or compatibility) and OpenGL ES 3.0+ / WebGL 2
//! (`use_es3`). One VAO / VBO / EBO and one shader program; no GL 3.2+ calls
//! (indices are already absolute, so plain glDrawElements is enough). Every
//! piece of GL state it changes is saved and restored, so VanGUI can be drawn
//! in the middle of an application's own rendering.
//!
//! Loading: the bundled [`loader`] resolves the GL entry points through
//! `get_proc_address`, which the application sets before `init()`, with its
//! GL context current (SDL_GL_GetProcAddress, glfwGetProcAddress,
//! eglGetProcAddress, or [`crate::backends::opengl2::win32_get_proc_address`] for WGL).
//!
//! ```ignore
//! let mut r = RendererOpenGl3::new();
//! r.get_proc_address = Some(Box::new(vangui::backends::opengl2::win32_get_proc_address));
//! assert!(r.init());
//! // per frame, with the target framebuffer bound:
//! r.new_frame();
//! r.render_draw_data(&ctx.draw_data());
//! ```
//!
//! C++ → Rust: the state lives in an `Rc<RefCell<..>>` shared with the
//! multi-viewport callback ([`RendererOpenGl3::install_viewport_callbacks`]);
//! the C++ `shutdown()` also removes that callback through the current
//! context, here [`RendererOpenGl3::shutdown_viewports`]; the context's debug
//! log is [`RendererOpenGl3::take_log`]. Where the C++ code calls through
//! entry points that were never loaded (a texture or `new_frame()` before a
//! successful `init()`), the port does nothing instead; `create_texture`
//! also refuses a pixel buffer shorter than `width * height * 4`.

pub mod loader;

use std::cell::RefCell;
use std::ffi::CStr;
use std::rc::Rc;

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::{null, null_mut};

use vangui::core::viewport::{Viewport, ViewportFlags};
use vangui::draw::blur::{self, MAX_TAPS};
use vangui::draw::draw_list::{DrawCallback, SamplerFilter};
use vangui::platform::Renderer;
use vangui::{BlurRequest, Context, DrawData, DrawIdx, DrawVert, TextureId};

use loader::*;

// ---------------------------------------------------------------------------
// Shaders (byte for byte the C++ sources)
// ---------------------------------------------------------------------------

const VERTEX_SHADER_GLSL_130: &CStr = cr##"#version 130
uniform mat4 ProjMtx;
in vec2 Position;
in vec2 UV;
in vec4 Color;
out vec2 Frag_UV;
out vec4 Frag_Color;
void main() {
    Frag_UV = UV;
    Frag_Color = Color;
    gl_Position = ProjMtx * vec4(Position.xy, 0.0, 1.0);
}
"##;

const FRAGMENT_SHADER_GLSL_130: &CStr = cr##"#version 130
uniform sampler2D Texture;
in vec2 Frag_UV;
in vec4 Frag_Color;
out vec4 Out_Color;
void main() {
    Out_Color = Frag_Color * texture(Texture, Frag_UV.st);
}
"##;

const VERTEX_SHADER_GLSL_300ES: &CStr = cr##"#version 300 es
precision highp float;
uniform mat4 ProjMtx;
layout(location = 0) in vec2 Position;
layout(location = 1) in vec2 UV;
layout(location = 2) in vec4 Color;
out vec2 Frag_UV;
out vec4 Frag_Color;
void main() {
    Frag_UV = UV;
    Frag_Color = Color;
    gl_Position = ProjMtx * vec4(Position.xy, 0.0, 1.0);
}
"##;

const FRAGMENT_SHADER_GLSL_300ES: &CStr = cr##"#version 300 es
precision mediump float;
uniform sampler2D Texture;
in vec2 Frag_UV;
in vec4 Frag_Color;
layout(location = 0) out vec4 Out_Color;
void main() {
    Out_Color = Frag_Color * texture(Texture, Frag_UV.st);
}
"##;

// ---- Backdrop blur shaders (port of 1.x vangui_impl_opengl3_blur.cpp) ----
// A fullscreen triangle from gl_VertexID; no vertex buffers.
const BLUR_VERTEX: &CStr = cr##"
out vec2 v_uv;
void main() {
    vec2 uv = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_uv = uv;
    gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}
"##;

const BLUR_COMMON: &CStr = cr##"
#ifdef GL_ES
precision highp float;
#endif
in vec2 v_uv;
out vec4 o_color;
uniform sampler2D u_tex;
uniform vec4 u_step;     // xy: one texel along the pass; zw: down-pass tap offset
uniform vec4 u_scale;    // xy: output uv -> source uv; zw: largest source uv to sample
uniform vec4 u_rect;     // panel, top-down framebuffer px (x0, y0, x1, y1)
uniform vec4 u_region;   // copied region's GL origin; zw: framebuffer px -> blurred uv
uniform vec4 u_misc;     // x: rounding px, y: saturation, z: taps, w: framebuffer height
uniform vec4 u_taps[12]; // x: offset (texels), y: weight
vec4 Fetch(vec2 uv) { return texture(u_tex, min(uv, u_scale.zw)); }
"##;

const BLUR_DOWN: &CStr = cr##"
void main() {
    vec2 uv = v_uv * u_scale.xy, d = u_step.zw;
    o_color = 0.25 * (Fetch(uv + vec2(-d.x, -d.y)) + Fetch(uv + vec2(d.x, -d.y)) +
                      Fetch(uv + vec2(-d.x,  d.y)) + Fetch(uv + vec2(d.x,  d.y)));
}
"##;

const BLUR_BLUR: &CStr = cr##"
void main() {
    vec2 uv = v_uv * u_scale.xy;
    vec4 c = Fetch(uv) * u_taps[0].y;
    int n = int(u_misc.z);
    for (int k = 1; k < 12; ++k) {
        if (k < n) {
            vec2 o = u_step.xy * u_taps[k].x;
            c += (Fetch(uv + o) + Fetch(uv - o)) * u_taps[k].y;
        }
    }
    o_color = c;
}
"##;

const BLUR_COMPOSITE: &CStr = cr##"
void main() {
    vec2 frag = gl_FragCoord.xy;
    vec3 c = Fetch((frag - u_region.xy) * u_region.zw).rgb;
    float l = dot(c, vec3(0.2126, 0.7152, 0.0722));
    c = mix(vec3(l), c, u_misc.y);
    vec2 p = vec2(frag.x, u_misc.w - frag.y);
    vec2 halfsz = (u_rect.zw - u_rect.xy) * 0.5;
    vec2 centre = (u_rect.xy + u_rect.zw) * 0.5;
    float r = min(u_misc.x, min(halfsz.x, halfsz.y));
    vec2 q = abs(p - centre) - (halfsz - r);
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
    o_color = vec4(clamp(c, 0.0, 1.0), clamp(0.5 - d, 0.0, 1.0));
}
"##;

const GLSL_VERSION_130: &CStr = c"#version 130\n";
const GLSL_VERSION_300ES: &CStr = c"#version 300 es\n";

// ---------------------------------------------------------------------------
// GL state backup
// ---------------------------------------------------------------------------

/// Saves and restores the GL state the renderer touches, so VanGUI can be
/// drawn in the middle of an application's own rendering.
struct StateBackup {
    program: GLint,
    texture: GLint,
    active_texture: GLint,
    array_buffer: GLint,
    vertex_array: GLint,
    viewport: [GLint; 4],
    scissor_box: [GLint; 4],
    blend_src_rgb: GLint,
    blend_dst_rgb: GLint,
    blend_src_alpha: GLint,
    blend_dst_alpha: GLint,
    blend_eq_rgb: GLint,
    blend_eq_alpha: GLint,
    unpack_alignment: GLint,
    /// Unit 0's sampler object (GL 3.3 / ES 3.0).
    sampler: GLint,
    blend: GLboolean,
    cull_face: GLboolean,
    depth_test: GLboolean,
    stencil_test: GLboolean,
    scissor_test: GLboolean,
}

impl StateBackup {
    /// A sampler object bound to unit 0 overrides a texture's own filtering:
    /// an application's mipmapping sampler makes VanGUI's textures (no
    /// mipmaps) incomplete, and they sample black. 1.x unbound it for its draw,
    /// as this does. [found by SFL2.0, its Documents/16 §4]
    ///
    /// # Safety
    /// A GL context is current and `f` was loaded for it.
    unsafe fn save(f: &Functions) -> StateBackup {
        let gl = &f.gl;
        let mut s = StateBackup {
            program: 0,
            texture: 0,
            active_texture: 0,
            array_buffer: 0,
            vertex_array: 0,
            viewport: [0; 4],
            scissor_box: [0; 4],
            blend_src_rgb: 0,
            blend_dst_rgb: 0,
            blend_src_alpha: 0,
            blend_dst_alpha: 0,
            blend_eq_rgb: 0,
            blend_eq_alpha: 0,
            unpack_alignment: 4,
            sampler: 0,
            blend: 0,
            cull_face: 0,
            depth_test: 0,
            stencil_test: 0,
            scissor_test: 0,
        };
        // SAFETY: per the contract; every out pointer is a local of the right size.
        unsafe {
            (gl.glGetIntegerv)(GL_ACTIVE_TEXTURE, &mut s.active_texture);
            (gl.glActiveTexture)(GL_TEXTURE0);
            (gl.glGetIntegerv)(GL_CURRENT_PROGRAM, &mut s.program);
            (gl.glGetIntegerv)(GL_TEXTURE_BINDING_2D, &mut s.texture);
            (gl.glGetIntegerv)(GL_ARRAY_BUFFER_BINDING, &mut s.array_buffer);
            (gl.glGetIntegerv)(GL_VERTEX_ARRAY_BINDING, &mut s.vertex_array);
            (gl.glGetIntegerv)(GL_VIEWPORT, s.viewport.as_mut_ptr());
            (gl.glGetIntegerv)(GL_SCISSOR_BOX, s.scissor_box.as_mut_ptr());
            (gl.glGetIntegerv)(GL_BLEND_SRC_RGB, &mut s.blend_src_rgb);
            (gl.glGetIntegerv)(GL_BLEND_DST_RGB, &mut s.blend_dst_rgb);
            (gl.glGetIntegerv)(GL_BLEND_SRC_ALPHA, &mut s.blend_src_alpha);
            (gl.glGetIntegerv)(GL_BLEND_DST_ALPHA, &mut s.blend_dst_alpha);
            (gl.glGetIntegerv)(GL_BLEND_EQUATION_RGB, &mut s.blend_eq_rgb);
            (gl.glGetIntegerv)(GL_BLEND_EQUATION_ALPHA, &mut s.blend_eq_alpha);
            (gl.glGetIntegerv)(GL_UNPACK_ALIGNMENT, &mut s.unpack_alignment);
            if let Some(bind_sampler) = f.bind_sampler {
                (gl.glGetIntegerv)(GL_SAMPLER_BINDING, &mut s.sampler);
                bind_sampler(0, 0);
            }
            s.blend = (gl.glIsEnabled)(GL_BLEND);
            s.cull_face = (gl.glIsEnabled)(GL_CULL_FACE);
            s.depth_test = (gl.glIsEnabled)(GL_DEPTH_TEST);
            s.stencil_test = (gl.glIsEnabled)(GL_STENCIL_TEST);
            s.scissor_test = (gl.glIsEnabled)(GL_SCISSOR_TEST);
        }
        s
    }

    /// # Safety
    /// As [`StateBackup::save`], on the same context.
    unsafe fn restore(&self, f: &Functions) {
        let gl = &f.gl;
        let u = |v: GLint| v as GLuint;
        let e = |v: GLint| v as GLenum;
        // SAFETY: per the contract; the values are the ones GL reported.
        unsafe {
            (gl.glUseProgram)(u(self.program));
            (gl.glActiveTexture)(GL_TEXTURE0);
            (gl.glBindTexture)(GL_TEXTURE_2D, u(self.texture)); // unit 0, which save() read
            if let Some(bind_sampler) = f.bind_sampler {
                bind_sampler(0, u(self.sampler));
            }
            (gl.glActiveTexture)(e(self.active_texture));
            (gl.glBindVertexArray)(u(self.vertex_array));
            (gl.glBindBuffer)(GL_ARRAY_BUFFER, u(self.array_buffer));
            (gl.glBlendEquationSeparate)(e(self.blend_eq_rgb), e(self.blend_eq_alpha));
            (gl.glBlendFuncSeparate)(e(self.blend_src_rgb), e(self.blend_dst_rgb), e(self.blend_src_alpha), e(self.blend_dst_alpha));
            let set = |cap: GLenum, on: GLboolean| if on != 0 { (gl.glEnable)(cap) } else { (gl.glDisable)(cap) };
            set(GL_BLEND, self.blend);
            set(GL_CULL_FACE, self.cull_face);
            set(GL_DEPTH_TEST, self.depth_test);
            set(GL_STENCIL_TEST, self.stencil_test);
            set(GL_SCISSOR_TEST, self.scissor_test);
            (gl.glPixelStorei)(GL_UNPACK_ALIGNMENT, self.unpack_alignment);
            (gl.glViewport)(self.viewport[0], self.viewport[1], self.viewport[2], self.viewport[3]);
            (gl.glScissor)(self.scissor_box[0], self.scissor_box[1], self.scissor_box[2], self.scissor_box[3]);
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// A backdrop-blur render target.
#[derive(Clone, Copy, Default)]
struct BlurSurface {
    tex: GLuint,
    fbo: GLuint,
    w: i32,
    h: i32,
}

/// The info log of a shader (`program == false`) or program, at most 1023 bytes.
///
/// # Safety
/// A GL context is current and `gl` was loaded for it; `object` is a shader / program name.
unsafe fn info_log(gl: &Gl3, object: GLuint, program: bool) -> String {
    let mut log = [0 as GLchar; 1024];
    // SAFETY: per the contract; GL writes at most len - 1 bytes and a NUL.
    unsafe {
        if program {
            (gl.glGetProgramInfoLog)(object, (log.len() - 1) as GLsizei, null_mut(), log.as_mut_ptr());
        } else {
            (gl.glGetShaderInfoLog)(object, (log.len() - 1) as GLsizei, null_mut(), log.as_mut_ptr());
        }
        CStr::from_ptr(log.as_ptr()).to_string_lossy().into_owned()
    }
}

/// # Safety
/// A GL context is current and `f` was loaded for it.
unsafe fn release_surface(f: &Functions, s: &mut BlurSurface) {
    // SAFETY: per the contract; the names are ours.
    unsafe {
        if s.fbo != 0 {
            if let Some(b) = &f.blur {
                (b.glDeleteFramebuffers)(1, &s.fbo);
            }
        }
        if s.tex != 0 {
            (f.gl.glDeleteTextures)(1, &s.tex);
        }
    }
    *s = BlurSurface::default();
}

/// Grows `s` to at least w x h (never shrinks, so a steady UI stops allocating).
///
/// # Safety
/// A GL context is current and `f` was loaded for it.
unsafe fn ensure_surface(f: &Functions, use_es3: bool, s: &mut BlurSurface, w: i32, h: i32, low_precision: bool) -> bool {
    let (gl, Some(b)) = (&f.gl, f.blur.as_ref()) else { return false };
    if s.tex != 0 && s.w >= w && s.h >= h {
        return true;
    }
    let (nw, nh) = (s.w.max(w), s.h.max(h));
    if nw > 16384 || nh > 16384 {
        return false;
    }
    // SAFETY (block): per the contract; the texture and framebuffer names are ours.
    unsafe {
        release_surface(f, s);
        let half = low_precision && !use_es3; // RGBA16F targets are an extension on ES 3.0
        (gl.glGenTextures)(1, &mut s.tex);
        (gl.glBindTexture)(GL_TEXTURE_2D, s.tex);
        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR as GLint);
        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR as GLint);
        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as GLint);
        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as GLint);
        (gl.glTexImage2D)(GL_TEXTURE_2D, 0, (if half { GL_RGBA16F } else { GL_RGBA8 }) as GLint, nw, nh, 0, GL_RGBA,
                          if half { GL_HALF_FLOAT } else { GL_UNSIGNED_BYTE }, null());
        (b.glGenFramebuffers)(1, &mut s.fbo);
        (b.glBindFramebuffer)(GL_FRAMEBUFFER, s.fbo);
        (b.glFramebufferTexture2D)(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, s.tex, 0);
        if (b.glCheckFramebufferStatus)(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE {
            release_surface(f, s);
            return false;
        }
    }
    s.w = nw;
    s.h = nh;
    true
}

/// `glUniform4fv(glGetUniformLocation(prog, name), 1, {a, b, c, d})`.
///
/// # Safety
/// A GL context is current, `prog` is in use, and `f` was loaded for it.
unsafe fn set4(gl: &Gl3, b: &Gl3Blur, prog: GLuint, name: &CStr, a: f32, bb: f32, c: f32, d: f32) {
    let v: [GLfloat; 4] = [a, bb, c, d];
    // SAFETY: per the contract.
    unsafe { (b.glUniform4fv)((gl.glGetUniformLocation)(prog, name.as_ptr()), 1, v.as_ptr()) }
}

/// One fullscreen-triangle pass from `src` into `dst`.
///
/// # Safety
/// A GL context is current with the blur VAO bound; the surfaces are complete.
unsafe fn blur_pass(gl: &Gl3, b: &Gl3Blur, prog: GLuint, src: &BlurSurface, dst: &BlurSurface, w: i32, h: i32) {
    // SAFETY: per the contract.
    unsafe {
        (b.glBindFramebuffer)(GL_FRAMEBUFFER, dst.fbo);
        (gl.glViewport)(0, 0, w, h);
        (gl.glUseProgram)(prog);
        (gl.glBindTexture)(GL_TEXTURE_2D, src.tex);
        (b.glDrawArrays)(GL_TRIANGLES, 0, 3);
    }
}

/// Sets up the vertex attributes of the bound VAO for `DrawVert`.
///
/// # Safety
/// A GL context is current with a VAO and the vertex buffer bound.
unsafe fn vertex_layout(gl: &Gl3, pos: GLuint, uv: GLuint, col: GLuint) {
    let stride = size_of::<DrawVert>() as GLsizei;
    // SAFETY: per the contract; offsets are into the bound buffer.
    unsafe {
        (gl.glEnableVertexAttribArray)(pos);
        (gl.glEnableVertexAttribArray)(uv);
        (gl.glEnableVertexAttribArray)(col);
        (gl.glVertexAttribPointer)(pos, 2, GL_FLOAT, GL_FALSE as GLboolean, stride, std::ptr::null::<c_void>());
        (gl.glVertexAttribPointer)(uv, 2, GL_FLOAT, GL_FALSE as GLboolean, stride, 8usize as *const c_void);
        (gl.glVertexAttribPointer)(col, 4, GL_UNSIGNED_BYTE, GL_TRUE as GLboolean, stride, 16usize as *const c_void);
    }
}

/// Uploads one list's vertices and indices into the bound buffers.
///
/// # Safety
/// A GL context is current with the renderer's VAO and vertex buffer bound.
unsafe fn upload_list(gl: &Gl3, vtx: &[DrawVert], idx: &[DrawIdx]) {
    // SAFETY: per the contract; the slices are valid for their byte length.
    unsafe {
        (gl.glBufferData)(GL_ARRAY_BUFFER, core::mem::size_of_val(vtx) as GLsizeiptr, vtx.as_ptr() as *const c_void, GL_STREAM_DRAW);
        (gl.glBufferData)(GL_ELEMENT_ARRAY_BUFFER, core::mem::size_of_val(idx) as GLsizeiptr, idx.as_ptr() as *const c_void, GL_STREAM_DRAW);
    }
}

// ---------------------------------------------------------------------------
// Renderer state
// ---------------------------------------------------------------------------

struct Core {
    fns: Option<Functions>,
    use_es3: bool,
    program: GLuint,
    loc_tex: GLint,
    loc_proj: GLint,
    vbo: GLuint,
    ebo: GLuint,
    vao: GLuint,
    /// Temporary VAO while rendering a secondary viewport.
    active_vao: GLuint,
    attr_pos: GLint,
    attr_uv: GLint,
    attr_col: GLint,
    viewport_pass: bool,
    failed_frames: u32,
    textures: Vec<GLuint>,
    blur_down: GLuint,
    blur_blur: GLuint,
    blur_comp: GLuint,
    blur_vao: GLuint,
    blur_src: BlurSurface,
    blur_a: BlurSurface,
    blur_b: BlurSurface,
    blur_ready: bool,
    blur_enabled: bool,
    blurs_drawn: u64,
    log: Vec<String>,
}

impl Core {
    fn new() -> Core {
        Core {
            fns: None,
            use_es3: false,
            program: 0,
            loc_tex: -1,
            loc_proj: -1,
            vbo: 0,
            ebo: 0,
            vao: 0,
            active_vao: 0,
            attr_pos: -1,
            attr_uv: -1,
            attr_col: -1,
            viewport_pass: false,
            failed_frames: 0,
            textures: Vec::new(),
            blur_down: 0,
            blur_blur: 0,
            blur_comp: 0,
            blur_vao: 0,
            blur_src: BlurSurface::default(),
            blur_a: BlurSurface::default(),
            blur_b: BlurSurface::default(),
            blur_ready: false,
            blur_enabled: true,
            blurs_drawn: 0,
            log: Vec::new(),
        }
    }

    fn init(&mut self, get_proc: Option<&mut dyn FnMut(&str) -> *const c_void>, use_es3: bool) -> bool {
        self.use_es3 = use_es3;
        match loader::load(get_proc) {
            Ok(f) => self.fns = Some(f),
            Err(missing) => {
                self.fns = None;
                self.log.push(format!("opengl3: {missing} GL entry points missing (set get_proc_address before init())"));
                return false;
            }
        }
        self.create_device_objects()
    }

    fn shutdown(&mut self) {
        self.destroy_device_objects();
        if let Some(f) = &self.fns {
            for tex in &self.textures {
                // SAFETY: our texture names, on the context they were made on.
                unsafe { (f.gl.glDeleteTextures)(1, tex) };
            }
        }
        self.textures.clear();
    }

    fn new_frame(&mut self) {
        self.blurs_drawn = 0;
        // Retry device creation at most once per second of frames after a
        // failure, instead of recompiling shaders every frame.
        if self.program == 0 && self.fns.is_some() {
            let retry = self.failed_frames % 60 == 0;
            self.failed_frames = self.failed_frames.wrapping_add(1);
            if retry {
                let _ = self.create_device_objects();
            }
        }
    }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        let Some(f) = self.fns else { return TextureId::NONE };
        if width == 0 || height == 0 || width > 16384 || height > 16384 || pixels.len() < width as usize * height as usize * 4 {
            return TextureId::NONE;
        }
        let gl = &f.gl;
        let mut tex: GLuint = 0;
        // SAFETY: GL calls on the current context; the pixel buffer holds width * height RGBA texels.
        unsafe {
            (gl.glGenTextures)(1, &mut tex);
            if tex == 0 {
                return TextureId::NONE;
            }
            let (mut last_texture, mut last_alignment): (GLint, GLint) = (0, 4);
            (gl.glGetIntegerv)(GL_TEXTURE_BINDING_2D, &mut last_texture);
            (gl.glGetIntegerv)(GL_UNPACK_ALIGNMENT, &mut last_alignment);
            (gl.glBindTexture)(GL_TEXTURE_2D, tex);
            (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR as GLint);
            (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR as GLint);
            (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE as GLint);
            (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE as GLint);
            (gl.glPixelStorei)(GL_UNPACK_ROW_LENGTH, 0);
            (gl.glPixelStorei)(GL_UNPACK_ALIGNMENT, 1);
            (gl.glTexImage2D)(GL_TEXTURE_2D, 0, GL_RGBA as GLint, width as GLsizei, height as GLsizei, 0, GL_RGBA, GL_UNSIGNED_BYTE,
                              pixels.as_ptr() as *const c_void);
            (gl.glPixelStorei)(GL_UNPACK_ALIGNMENT, last_alignment);
            (gl.glBindTexture)(GL_TEXTURE_2D, last_texture as GLuint);
        }
        self.textures.push(tex);
        TextureId(u64::from(tex))
    }

    fn destroy_texture(&mut self, tex_id: TextureId) {
        let tex = tex_id.0 as GLuint;
        // Only textures this renderer created are deleted (never an id the
        // application owns), and each exactly once.
        let Some(i) = self.textures.iter().position(|&t| t == tex) else { return };
        if tex == 0 {
            return;
        }
        if let Some(f) = &self.fns {
            // SAFETY: our texture name.
            unsafe { (f.gl.glDeleteTextures)(1, &tex) };
        }
        self.textures.remove(i);
    }

    /// Compiles one shader; None (logged) on failure.
    ///
    /// # Safety
    /// A GL context is current and `gl` was loaded for it.
    unsafe fn compile_shader(&mut self, gl: &Gl3, kind: GLenum, source: &CStr) -> Option<GLuint> {
        // SAFETY: per the contract; `source` is NUL-terminated.
        unsafe {
            let shader = (gl.glCreateShader)(kind);
            if shader == 0 {
                return None;
            }
            let src = source.as_ptr();
            (gl.glShaderSource)(shader, 1, &src, null());
            (gl.glCompileShader)(shader);
            let mut status: GLint = 0;
            (gl.glGetShaderiv)(shader, GL_COMPILE_STATUS, &mut status);
            if status == GL_FALSE as GLint {
                let log = info_log(gl, shader, false);
                self.log.push(format!("opengl3: shader compile failed: {log}"));
                (gl.glDeleteShader)(shader);
                return None;
            }
            Some(shader)
        }
    }

    fn create_device_objects(&mut self) -> bool {
        let Some(f) = self.fns else { return false };
        let gl = &f.gl;
        self.destroy_device_objects();
        let (vs_src, fs_src) = if self.use_es3 {
            (VERTEX_SHADER_GLSL_300ES, FRAGMENT_SHADER_GLSL_300ES)
        } else {
            (VERTEX_SHADER_GLSL_130, FRAGMENT_SHADER_GLSL_130)
        };
        // SAFETY (block): GL calls on the current context with our own object names.
        unsafe {
            let Some(vs) = self.compile_shader(gl, GL_VERTEX_SHADER, vs_src) else { return false };
            let Some(fs) = self.compile_shader(gl, GL_FRAGMENT_SHADER, fs_src) else {
                (gl.glDeleteShader)(vs);
                return false;
            };

            self.program = (gl.glCreateProgram)();
            (gl.glAttachShader)(self.program, vs);
            (gl.glAttachShader)(self.program, fs);
            (gl.glLinkProgram)(self.program);
            let mut linked: GLint = 0;
            (gl.glGetProgramiv)(self.program, GL_LINK_STATUS, &mut linked);
            (gl.glDetachShader)(self.program, vs);
            (gl.glDetachShader)(self.program, fs);
            (gl.glDeleteShader)(vs);
            (gl.glDeleteShader)(fs);
            if linked != GL_TRUE as GLint {
                let log = info_log(gl, self.program, true);
                self.log.push(format!("opengl3: program link failed: {log}"));
                (gl.glDeleteProgram)(self.program);
                self.program = 0;
                return false;
            }

            self.loc_tex = (gl.glGetUniformLocation)(self.program, c"Texture".as_ptr());
            self.loc_proj = (gl.glGetUniformLocation)(self.program, c"ProjMtx".as_ptr());
            let pos = (gl.glGetAttribLocation)(self.program, c"Position".as_ptr());
            let uv = (gl.glGetAttribLocation)(self.program, c"UV".as_ptr());
            let col = (gl.glGetAttribLocation)(self.program, c"Color".as_ptr());
            self.attr_pos = pos;
            self.attr_uv = uv;
            self.attr_col = col;
            if pos < 0 || uv < 0 || col < 0 {
                self.log.push("opengl3: vertex attributes not found".into());
                (gl.glDeleteProgram)(self.program);
                self.program = 0;
                return false;
            }

            let (mut last_vao, mut last_vbo): (GLint, GLint) = (0, 0);
            (gl.glGetIntegerv)(GL_VERTEX_ARRAY_BINDING, &mut last_vao);
            (gl.glGetIntegerv)(GL_ARRAY_BUFFER_BINDING, &mut last_vbo);
            (gl.glGenVertexArrays)(1, &mut self.vao);
            (gl.glGenBuffers)(1, &mut self.vbo);
            (gl.glGenBuffers)(1, &mut self.ebo);
            (gl.glBindVertexArray)(self.vao);
            (gl.glBindBuffer)(GL_ARRAY_BUFFER, self.vbo);
            (gl.glBindBuffer)(GL_ELEMENT_ARRAY_BUFFER, self.ebo); // element binding is VAO state
            vertex_layout(gl, pos as GLuint, uv as GLuint, col as GLuint);
            (gl.glBindVertexArray)(last_vao as GLuint);
            (gl.glBindBuffer)(GL_ARRAY_BUFFER, last_vbo as GLuint);
        }
        self.failed_frames = 0;
        self.blur_ready = self.create_blur_objects(); // optional: failure only disables blur
        true
    }

    fn destroy_device_objects(&mut self) {
        if let Some(f) = &self.fns {
            let gl = &f.gl;
            // SAFETY: our own object names, on the context they were made on.
            unsafe {
                if self.vao != 0 {
                    (gl.glDeleteVertexArrays)(1, &self.vao);
                }
                if self.vbo != 0 {
                    (gl.glDeleteBuffers)(1, &self.vbo);
                }
                if self.ebo != 0 {
                    (gl.glDeleteBuffers)(1, &self.ebo);
                }
                if self.program != 0 {
                    (gl.glDeleteProgram)(self.program);
                }
            }
        }
        self.vao = 0;
        self.vbo = 0;
        self.ebo = 0;
        self.program = 0;
        self.destroy_blur_objects();
    }

    // ---- Backdrop blur ----

    /// A blur program: the shared vertex shader and `body` after the common part; 0 on failure.
    ///
    /// # Safety
    /// A GL context is current and `gl` was loaded for it; `vs` is a compiled vertex shader.
    unsafe fn link_blur_program(&mut self, gl: &Gl3, vs: GLuint, body: &CStr) -> GLuint {
        let version = if self.use_es3 { GLSL_VERSION_300ES } else { GLSL_VERSION_130 };
        let parts = [version.as_ptr(), BLUR_COMMON.as_ptr(), body.as_ptr()];
        // SAFETY: per the contract; the parts are NUL-terminated.
        unsafe {
            let fs = (gl.glCreateShader)(GL_FRAGMENT_SHADER);
            if fs == 0 {
                return 0;
            }
            (gl.glShaderSource)(fs, 3, parts.as_ptr(), null());
            (gl.glCompileShader)(fs);
            let mut ok: GLint = 0;
            (gl.glGetShaderiv)(fs, GL_COMPILE_STATUS, &mut ok);
            if ok != GL_TRUE as GLint {
                let log = info_log(gl, fs, false);
                self.log.push(format!("opengl3: blur shader failed: {log}"));
                (gl.glDeleteShader)(fs);
                return 0;
            }
            let p = (gl.glCreateProgram)();
            (gl.glAttachShader)(p, vs);
            (gl.glAttachShader)(p, fs);
            (gl.glLinkProgram)(p);
            (gl.glDetachShader)(p, vs);
            (gl.glDetachShader)(p, fs);
            (gl.glDeleteShader)(fs);
            (gl.glGetProgramiv)(p, GL_LINK_STATUS, &mut ok);
            if ok != GL_TRUE as GLint {
                (gl.glDeleteProgram)(p);
                return 0;
            }
            (gl.glUseProgram)(p);
            (gl.glUniform1i)((gl.glGetUniformLocation)(p, c"u_tex".as_ptr()), 0);
            p
        }
    }

    fn create_blur_objects(&mut self) -> bool {
        let Some(f) = self.fns else { return false };
        if f.blur.is_none() {
            return false; // blur_functions_loaded()
        }
        let gl = &f.gl;
        let mut ok;
        // SAFETY (block): GL calls on the current context; the program binding is put back.
        unsafe {
            let mut last_program: GLint = 0;
            (gl.glGetIntegerv)(GL_CURRENT_PROGRAM, &mut last_program);
            let version = if self.use_es3 { GLSL_VERSION_300ES } else { GLSL_VERSION_130 };
            let vparts = [version.as_ptr(), BLUR_VERTEX.as_ptr()];
            let vs = (gl.glCreateShader)(GL_VERTEX_SHADER);
            ok = vs != 0;
            if ok {
                (gl.glShaderSource)(vs, 2, vparts.as_ptr(), null());
                (gl.glCompileShader)(vs);
                let mut st: GLint = 0;
                (gl.glGetShaderiv)(vs, GL_COMPILE_STATUS, &mut st);
                ok = st == GL_TRUE as GLint;
            }
            if ok {
                self.blur_down = self.link_blur_program(gl, vs, BLUR_DOWN);
                self.blur_blur = self.link_blur_program(gl, vs, BLUR_BLUR);
                self.blur_comp = self.link_blur_program(gl, vs, BLUR_COMPOSITE);
                ok = self.blur_down != 0 && self.blur_blur != 0 && self.blur_comp != 0;
            }
            if vs != 0 {
                (gl.glDeleteShader)(vs);
            }
            (gl.glUseProgram)(last_program as GLuint);
            if ok {
                (gl.glGenVertexArrays)(1, &mut self.blur_vao);
            }
        }
        if !ok || self.blur_vao == 0 {
            self.destroy_blur_objects();
            return false;
        }
        true
    }

    fn destroy_blur_objects(&mut self) {
        if let Some(f) = self.fns {
            let gl = &f.gl;
            // SAFETY: our own object names.
            unsafe {
                release_surface(&f, &mut self.blur_src);
                release_surface(&f, &mut self.blur_a);
                release_surface(&f, &mut self.blur_b);
                if self.blur_down != 0 {
                    (gl.glDeleteProgram)(self.blur_down);
                }
                if self.blur_blur != 0 {
                    (gl.glDeleteProgram)(self.blur_blur);
                }
                if self.blur_comp != 0 {
                    (gl.glDeleteProgram)(self.blur_comp);
                }
                if self.blur_vao != 0 {
                    (gl.glDeleteVertexArrays)(1, &self.blur_vao);
                }
            }
        }
        self.blur_src = BlurSurface::default();
        self.blur_a = BlurSurface::default();
        self.blur_b = BlurSurface::default();
        self.blur_down = 0;
        self.blur_blur = 0;
        self.blur_comp = 0;
        self.blur_vao = 0;
        self.blur_ready = false;
    }

    fn apply_blur(&mut self, req: &BlurRequest, dd: &DrawData<'_>, fb_wf: f32, fb_hf: f32) {
        let Some(f) = self.fns else { return };
        let Some(b) = f.blur else { return };
        let gl = &f.gl;
        let (fb_w, fb_h) = (fb_wf as i32, fb_hf as i32);
        let Some(pass) = blur::make_pass(req, dd.display_pos, dd.framebuffer_scale, fb_w, fb_h) else { return };
        let Some(rg) = blur::region_for(pass.x0, pass.y0, pass.x1, pass.y1, blur::margin(pass.sigma), fb_w, fb_h) else { return };
        let cx0 = pass.cx0.max(pass.x0.floor()) as i32;
        let cy0 = pass.cy0.max(pass.y0.floor()) as i32;
        let cx1 = pass.cx1.min(pass.x1.ceil()) as i32;
        let cy1 = pass.cy1.min(pass.y1.ceil()) as i32;
        if cx1 <= cx0 || cy1 <= cy0 {
            return;
        }

        // SAFETY (block): GL calls on the current context; the framebuffer bindings are put back.
        unsafe {
            let (mut draw_fbo, mut read_fbo): (GLint, GLint) = (0, 0);
            (gl.glGetIntegerv)(GL_DRAW_FRAMEBUFFER_BINDING, &mut draw_fbo);
            (gl.glGetIntegerv)(GL_READ_FRAMEBUFFER_BINDING, &mut read_fbo);
            let (rw, rh) = (rg.x1 - rg.x0, rg.y1 - rg.y0);
            let factor = blur::downsample(pass.sigma);
            let (dw, dh) = ((rw + factor - 1) / factor, (rh + factor - 1) / factor);
            let ok = ensure_surface(&f, self.use_es3, &mut self.blur_src, rw, rh, false)
                && ensure_surface(&f, self.use_es3, &mut self.blur_a, dw, dh, true)
                && ensure_surface(&f, self.use_es3, &mut self.blur_b, dw, dh, true);
            if ok {
                // Copy the region out (the blit also resolves a multisampled framebuffer).
                // Scissor clips blits, so it goes off first.
                (gl.glDisable)(GL_SCISSOR_TEST);
                (gl.glDisable)(GL_BLEND);
                (b.glBindFramebuffer)(GL_READ_FRAMEBUFFER, draw_fbo as GLuint);
                (b.glBindFramebuffer)(GL_DRAW_FRAMEBUFFER, self.blur_src.fbo);
                (b.glBlitFramebuffer)(rg.x0, fb_h - rg.y1, rg.x1, fb_h - rg.y0, 0, 0, rw, rh, GL_COLOR_BUFFER_BIT, GL_NEAREST);

                (gl.glBindVertexArray)(self.blur_vao);
                (gl.glActiveTexture)(GL_TEXTURE0);
                let mut last_sampler: GLint = 0;
                if let Some(bind_sampler) = f.bind_sampler {
                    (gl.glGetIntegerv)(GL_SAMPLER_BINDING, &mut last_sampler);
                    bind_sampler(0, 0);
                }

                let k = blur::make_kernel(pass.sigma / factor as f32);
                let mut taps = [0.0 as GLfloat; MAX_TAPS * 4];
                for i in 0..k.taps.max(0) as usize {
                    taps[i * 4] = k.offsets[i];
                    taps[i * 4 + 1] = k.weights[i];
                }
                let (aw, ah) = (self.blur_a.w as f32, self.blur_a.h as f32);
                let (sw, sh) = (self.blur_src.w as f32, self.blur_src.h as f32);
                let (dw_u, dh_u) = (dw as f32 / aw, dh as f32 / ah);
                let (dw_max, dh_max) = ((dw as f32 - 0.5) / aw, (dh as f32 - 0.5) / ah);

                // Down: region -> A at 1/f, each texel averaging its f x f block.
                (gl.glUseProgram)(self.blur_down);
                let ff = factor as f32;
                set4(gl, &b, self.blur_down, c"u_step", 0.0, 0.0, if factor > 1 { ff * 0.25 / sw } else { 0.0 },
                     if factor > 1 { ff * 0.25 / sh } else { 0.0 });
                set4(gl, &b, self.blur_down, c"u_scale", ff * dw as f32 / sw, ff * dh as f32 / sh, (rw as f32 - 0.5) / sw, (rh as f32 - 0.5) / sh);
                blur_pass(gl, &b, self.blur_down, &self.blur_src, &self.blur_a, dw, dh);

                // Blur: A -> B across, B -> A up and down.
                (gl.glUseProgram)(self.blur_blur);
                (b.glUniform4fv)((gl.glGetUniformLocation)(self.blur_blur, c"u_taps".as_ptr()), MAX_TAPS as GLsizei, taps.as_ptr());
                set4(gl, &b, self.blur_blur, c"u_misc", 0.0, 0.0, k.taps as f32, 0.0);
                set4(gl, &b, self.blur_blur, c"u_scale", dw_u, dh_u, dw_max, dh_max);
                set4(gl, &b, self.blur_blur, c"u_step", 1.0 / aw, 0.0, 0.0, 0.0);
                blur_pass(gl, &b, self.blur_blur, &self.blur_a, &self.blur_b, dw, dh);
                set4(gl, &b, self.blur_blur, c"u_step", 0.0, 1.0 / ah, 0.0, 0.0);
                blur_pass(gl, &b, self.blur_blur, &self.blur_b, &self.blur_a, dw, dh);

                // Composite A inside the panel's rounded rectangle, on the original framebuffer.
                (b.glBindFramebuffer)(GL_FRAMEBUFFER, draw_fbo as GLuint);
                (gl.glViewport)(0, 0, fb_w, fb_h);
                (gl.glEnable)(GL_SCISSOR_TEST);
                (gl.glScissor)(cx0, fb_h - cy1, cx1 - cx0, cy1 - cy0);
                (gl.glEnable)(GL_BLEND);
                (gl.glBlendEquation)(GL_FUNC_ADD);
                (gl.glBlendFuncSeparate)(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
                (gl.glUseProgram)(self.blur_comp);
                set4(gl, &b, self.blur_comp, c"u_scale", dw_u, dh_u, dw_max, dh_max);
                set4(gl, &b, self.blur_comp, c"u_rect", pass.x0, pass.y0, pass.x1, pass.y1);
                set4(gl, &b, self.blur_comp, c"u_region", rg.x0 as f32, (fb_h - rg.y1) as f32, 1.0 / (ff * aw), 1.0 / (ff * ah));
                set4(gl, &b, self.blur_comp, c"u_misc", pass.rounding, pass.saturation, 0.0, fb_h as f32);
                (gl.glBindTexture)(GL_TEXTURE_2D, self.blur_a.tex);
                (b.glDrawArrays)(GL_TRIANGLES, 0, 3);
                if let Some(bind_sampler) = f.bind_sampler {
                    bind_sampler(0, last_sampler as GLuint);
                }
                self.blurs_drawn += 1;
            }
            (b.glBindFramebuffer)(GL_DRAW_FRAMEBUFFER, draw_fbo as GLuint);
            (b.glBindFramebuffer)(GL_READ_FRAMEBUFFER, read_fbo as GLuint);
        }
    }

    // ---- Rendering ----

    fn setup_render_state(&self, dd: &DrawData<'_>, fb_w: f32, fb_h: f32) {
        let Some(f) = &self.fns else { return };
        let gl = &f.gl;
        let l = dd.display_pos.x;
        let r = dd.display_pos.x + dd.display_size.x;
        let t = dd.display_pos.y;
        let b = dd.display_pos.y + dd.display_size.y;
        #[rustfmt::skip]
        let proj: [f32; 16] = [
            2.0 / (r - l),     0.0,               0.0,  0.0,
            0.0,               2.0 / (t - b),     0.0,  0.0,
            0.0,               0.0,              -1.0,  0.0,
            (r + l) / (l - r), (t + b) / (b - t), 0.0,  1.0,
        ];
        // SAFETY: GL calls on the current context with our live objects.
        unsafe {
            (gl.glEnable)(GL_BLEND);
            (gl.glBlendEquation)(GL_FUNC_ADD);
            (gl.glBlendFuncSeparate)(GL_SRC_ALPHA, GL_ONE_MINUS_SRC_ALPHA, GL_ONE, GL_ONE_MINUS_SRC_ALPHA);
            (gl.glDisable)(GL_CULL_FACE);
            (gl.glDisable)(GL_DEPTH_TEST);
            (gl.glDisable)(GL_STENCIL_TEST);
            (gl.glEnable)(GL_SCISSOR_TEST);
            (gl.glViewport)(0, 0, fb_w as GLsizei, fb_h as GLsizei);
            (gl.glUseProgram)(self.program);
            (gl.glUniform1i)(self.loc_tex, 0);
            (gl.glUniformMatrix4fv)(self.loc_proj, 1, GL_FALSE as GLboolean, proj.as_ptr());
            (gl.glActiveTexture)(GL_TEXTURE0);
            (gl.glBindVertexArray)(if self.active_vao != 0 { self.active_vao } else { self.vao });
            (gl.glBindBuffer)(GL_ARRAY_BUFFER, self.vbo);
        }
    }

    /// Vertex arrays are not shared between GL contexts: secondary viewport
    /// windows (their own contexts, sharing buffers / programs / textures with
    /// the main one) get a temporary one per render.
    fn make_temp_vao(&self) -> GLuint {
        let Some(f) = &self.fns else { return 0 };
        let gl = &f.gl;
        let mut v: GLuint = 0;
        // SAFETY: GL calls on the current context with our live buffers.
        unsafe {
            (gl.glGenVertexArrays)(1, &mut v);
            if v == 0 {
                return 0;
            }
            (gl.glBindVertexArray)(v);
            (gl.glBindBuffer)(GL_ARRAY_BUFFER, self.vbo);
            (gl.glBindBuffer)(GL_ELEMENT_ARRAY_BUFFER, self.ebo);
            vertex_layout(gl, self.attr_pos as GLuint, self.attr_uv as GLuint, self.attr_col as GLuint);
        }
        v
    }

    fn render_draw_data(&mut self, dd: &DrawData<'_>) {
        if self.program == 0 {
            return;
        }
        let Some(f) = self.fns else { return };
        let gl = &f.gl;
        let fb_w = dd.display_size.x * dd.framebuffer_scale.x;
        let fb_h = dd.display_size.y * dd.framebuffer_scale.y;
        if !(fb_w >= 1.0 && fb_h >= 1.0 && fb_w.is_finite() && fb_h.is_finite()) {
            return;
        }

        // SAFETY (block): GL calls on the current context; every list's indices
        // are checked against its uploaded index count before drawing.
        unsafe {
            let backup = StateBackup::save(&f);
            if self.viewport_pass {
                self.active_vao = self.make_temp_vao();
            }
            self.setup_render_state(dd, fb_w, fb_h);

            let clip_off = dd.display_pos;
            let clip_scale = dd.framebuffer_scale;
            let idx_type = if size_of::<DrawIdx>() == 2 { GL_UNSIGNED_SHORT } else { GL_UNSIGNED_INT };

            for list in &dd.draw_lists {
                let (vtx, idx) = (list.vertices(), list.indices());
                if vtx.is_empty() || idx.is_empty() {
                    continue;
                }
                upload_list(gl, vtx, idx);

                let mut nearest = false; // DrawList::add_sampler_filter; every list starts linear
                for cmd in list.commands() {
                    match cmd.callback {
                        Some(DrawCallback::Sampler(filter)) => {
                            nearest = filter == SamplerFilter::Nearest;
                            continue;
                        }
                        Some(DrawCallback::Blur(_)) => {
                            // Blur framebuffers belong to the main context: secondary windows show the tint.
                            if let Some(req) = list.blur_request(cmd) {
                                if self.blur_enabled && self.blur_ready && !self.viewport_pass {
                                    self.apply_blur(req, dd, fb_w, fb_h);
                                    self.setup_render_state(dd, fb_w, fb_h);
                                }
                            }
                            continue;
                        }
                        Some(DrawCallback::User(u)) => {
                            (u.func)(cmd, u.user_data);
                            self.setup_render_state(dd, fb_w, fb_h); // the callback may change any state
                            upload_list(gl, vtx, idx);
                            continue;
                        }
                        None => {}
                    }
                    if cmd.elem_count == 0 {
                        continue;
                    }
                    if cmd.idx_offset as usize + cmd.elem_count as usize > idx.len() {
                        continue; // corrupt command
                    }
                    let x0 = ((cmd.clip_rect.min.x - clip_off.x) * clip_scale.x).clamp(0.0, fb_w);
                    let y0 = ((cmd.clip_rect.min.y - clip_off.y) * clip_scale.y).clamp(0.0, fb_h);
                    let x1 = ((cmd.clip_rect.max.x - clip_off.x) * clip_scale.x).clamp(0.0, fb_w);
                    let y1 = ((cmd.clip_rect.max.y - clip_off.y) * clip_scale.y).clamp(0.0, fb_h);
                    if !(x1 > x0 && y1 > y0) {
                        continue;
                    }
                    // GL's scissor origin is bottom-left.
                    (gl.glScissor)(x0 as GLint, (fb_h - y1) as GLint, (x1 - x0) as GLsizei, (y1 - y0) as GLsizei);
                    (gl.glBindTexture)(GL_TEXTURE_2D, cmd.texture_id.0 as GLuint);
                    if nearest {
                        // our textures are linear; switch for this draw only
                        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_NEAREST as GLint);
                        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_NEAREST as GLint);
                    }
                    (gl.glDrawElements)(GL_TRIANGLES, cmd.elem_count as GLsizei, idx_type,
                                        (cmd.idx_offset as usize * size_of::<DrawIdx>()) as *const c_void);
                    if nearest {
                        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR as GLint);
                        (gl.glTexParameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR as GLint);
                    }
                }
            }
            if self.active_vao != 0 {
                (gl.glBindVertexArray)(0);
                (gl.glDeleteVertexArrays)(1, &self.active_vao);
                self.active_vao = 0;
            }
            backup.restore(&f);
        }
    }

    fn vp_render(&mut self, vp: &Viewport, dd: &DrawData<'_>) {
        let Some(f) = self.fns else { return };
        if self.program == 0 {
            return;
        }
        let gl = &f.gl;
        let w = vp.size.x * dd.framebuffer_scale.x;
        let h = vp.size.y * dd.framebuffer_scale.y;
        if !vp.flags.has(ViewportFlags::NO_RENDERER_CLEAR) {
            // SAFETY: GL calls on the context the platform made current for this window.
            unsafe {
                (gl.glViewport)(0, 0, w as GLsizei, h as GLsizei);
                (gl.glDisable)(GL_SCISSOR_TEST);
                (gl.glClearColor)(0.0, 0.0, 0.0, 1.0);
                (gl.glClear)(GL_COLOR_BUFFER_BIT);
            }
        }
        self.viewport_pass = true; // the platform made this window's context current
        self.render_draw_data(dd);
        self.viewport_pass = false;
    }
}

/// Marker stored in `PlatformIO::renderer_user_data` by
/// [`RendererOpenGl3::install_viewport_callbacks`].
pub struct OpenGl3ViewportMarker(pub usize);

/// The OpenGL 3 implementation of [`Renderer`] (`VgRendererOpenGL3`).
pub struct RendererOpenGl3 {
    /// Set before `init()`: resolves the GL entry points (the GL context current).
    pub get_proc_address: Option<GetProcAddress>,
    /// true for OpenGL ES 3.0 / WebGL 2.
    pub use_es3: bool,
    core: Rc<RefCell<Core>>,
}

impl Default for RendererOpenGl3 {
    fn default() -> Self { RendererOpenGl3::new() }
}

impl RendererOpenGl3 {
    pub fn new() -> RendererOpenGl3 { RendererOpenGl3 { get_proc_address: None, use_es3: false, core: Rc::new(RefCell::new(Core::new())) } }

    pub fn ready(&self) -> bool { self.core.borrow().program != 0 }

    /// The entry points `init()` loaded (for an application drawing through the same table).
    pub fn functions(&self) -> Option<Functions> { self.core.borrow().fns }

    /// Backdrop blur needs framebuffer objects (GL 3.0 / ES 3.0). When they are
    /// unavailable blur commands draw only their tint.
    pub fn blur_supported(&self) -> bool { self.core.borrow().blur_ready }
    pub fn set_blur_enabled(&mut self, on: bool) { self.core.borrow_mut().blur_enabled = on; }
    /// Blur passes drawn since `new_frame()`.
    pub fn blurs_drawn(&self) -> u64 { self.core.borrow().blurs_drawn }
    pub fn texture_count(&self) -> usize { self.core.borrow().textures.len() }

    /// Messages the C++ backend wrote to the context's debug log.
    pub fn take_log(&mut self) -> Vec<String> { core::mem::take(&mut self.core.borrow_mut().log) }

    /// Installs the renderer half of multi-viewport. The platform backend must
    /// create each viewport's GL context sharing objects with the main one and
    /// make it current in `platform_render_window` (the Win32 platform's
    /// `enable_opengl_viewports` does).
    pub fn install_viewport_callbacks(&mut self, ctx: &mut Context) {
        if self.core.borrow().program == 0 {
            return;
        }
        let io = ctx.platform_io_mut();
        io.renderer_user_data = Some(Box::new(OpenGl3ViewportMarker(Rc::as_ptr(&self.core) as usize)));
        let c = self.core.clone();
        io.renderer_render_window = Some(Box::new(move |vp: &Viewport, dd: &DrawData<'_>| c.borrow_mut().vp_render(vp, dd)));
    }

    /// Removes the callback `install_viewport_callbacks` set, when it is ours
    /// (the C++ `shutdown()` does this through the current context).
    pub fn shutdown_viewports(&mut self, ctx: &mut Context) {
        let ours = ctx.platform_io().renderer_user_data.as_ref().and_then(|d| d.downcast_ref::<OpenGl3ViewportMarker>())
            .is_some_and(|m| m.0 == Rc::as_ptr(&self.core) as usize);
        if ours {
            let io = ctx.platform_io_mut();
            io.renderer_user_data = None;
            io.renderer_render_window = None;
        }
    }
}

impl Renderer for RendererOpenGl3 {
    fn init(&mut self) -> bool {
        let use_es3 = self.use_es3;
        let get_proc = self.get_proc_address.as_mut().map(|g| g.as_mut() as &mut dyn FnMut(&str) -> *const c_void);
        self.core.borrow_mut().init(get_proc, use_es3)
    }
    fn shutdown(&mut self) { self.core.borrow_mut().shutdown(); }
    fn new_frame(&mut self) { self.core.borrow_mut().new_frame(); }
    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.core.borrow_mut().render_draw_data(draw_data); }
    fn create_texture(&mut self, width: u32, height: u32, rgba: &[u8]) -> TextureId { self.core.borrow_mut().create_texture(width, height, rgba) }
    fn destroy_texture(&mut self, id: TextureId) { self.core.borrow_mut().destroy_texture(id); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_context_nothing_is_called() {
        let mut r = RendererOpenGl3::new();
        assert!(!r.init()); // no get_proc_address
        assert_eq!(r.take_log(), ["opengl3: -1 GL entry points missing (set get_proc_address before init())"]);
        r.get_proc_address = Some(Box::new(|_| core::ptr::null()));
        assert!(!r.init());
        assert_eq!(r.take_log(), ["opengl3: 48 GL entry points missing (set get_proc_address before init())"]);
        assert!(!r.ready() && !r.blur_supported());
        r.new_frame(); // nothing loaded: no retry through null entry points
        assert_eq!(r.create_texture(2, 2, &[255; 16]), TextureId::NONE);
        r.destroy_texture(TextureId(5));
        r.render_draw_data(&DrawData::default());
        r.shutdown();
        assert_eq!(r.texture_count(), 0);
    }

    #[test]
    fn shaders_are_nul_terminated_glsl() {
        for s in [VERTEX_SHADER_GLSL_130, FRAGMENT_SHADER_GLSL_130, VERTEX_SHADER_GLSL_300ES, FRAGMENT_SHADER_GLSL_300ES] {
            assert!(s.to_str().unwrap().starts_with("#version "));
        }
        assert!(BLUR_COMMON.to_str().unwrap().contains("uniform vec4 u_taps[12];"));
        assert_eq!(MAX_TAPS, 12);
    }
}
