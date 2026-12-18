//! Allegro 5 platform + renderer backends (port of `backends/allegro5/vg_backend_allegro5.vg`).
//!
//! The platform half translates `ALLEGRO_EVENT`s (keyboard, mouse, touch,
//! display focus / resize) into VanGUI events; the renderer half draws with
//! `al_draw_indexed_prim` (Allegro's primitives addon). Needs Allegro 5.2+ with
//! the primitives addon initialised (`al_init_primitives_addon`) and keyboard /
//! mouse installed.
//!
//! ```ignore
//! let al = Allegro5::open().expect("Allegro 5.2");
//! let mut platform = PlatformAllegro5::new(al.clone()); platform.display = disp; platform.init();
//! let mut renderer = RendererAllegro5::new(al.clone()); renderer.init();
//! while al_get_next_event(queue, &mut ev) { platform.process_event(&ev); }
//! ctx.feed_events(platform.poll_events()); platform.new_frame(); platform.sync_context(&mut ctx);
//! ctx.set_display_size(platform.display_size());
//! ctx.new_frame(); /* ui */ ctx.render();
//! renderer.render_draw_data(&ctx.draw_data()); al_flip_display();
//! ```
//!
//! Backdrop blur is not available: blur commands show their tint, or run the
//! application's blur handler ([`RendererAllegro5::render_draw_data_with_blur`],
//! C++ `run_blur_handler`).
//!
//! C++ → Rust: Allegro is loaded at run time ([`Allegro5`]). What the C++
//! platform read or wrote through the current context (backend flags,
//! `NoMouseCursorChange`) is done by [`PlatformAllegro5::sync_context`].
//! `create_texture` also refuses a pixel buffer shorter than `width * height * 4`.
//!
//! Fix over C++: input can arrive between two frames (`process_event()` from
//! the application's event loop), and the C++ `new_frame()` cleared the queue,
//! so everything gathered before it was lost (the documented C++ order, events
//! then `new_frame()` then `poll_events()`, delivered none). Here `new_frame()`
//! keeps the events and `poll_events()` hands over everything gathered since
//! the previous `poll_events()` (at most `MAX_PENDING_EVENTS` wait), so both
//! call orders work.

use core::ffi::{c_int, c_void, CStr};
use core::mem::{offset_of, size_of};
use std::collections::HashSet;
use std::rc::Rc;

use vangui::core::flags::{BackendFlags, ConfigFlags};
use vangui::core::input_types::{Event, EventType, Key, ModFlags, MouseButton, MouseCursor};
use vangui::draw::draw_list::DrawCallback;
use vangui::effects::draw::BlurHandler;
use vangui::platform::{Platform, Renderer};
use vangui::{Context, DrawData, TextureId, Vec2};

pub use crate::backends::sys::allegro5::Allegro5;
use crate::backends::sys::allegro5::*;

/// The C++ mouse-leave position (`-3.4e38f`).
const MOUSE_GONE: f32 = -3.4e38;

// ---------------------------------------------------------------------------
// Platform
// ---------------------------------------------------------------------------

/// The Allegro 5 implementation of [`Platform`] (`VgPlatformAllegro5`).
pub struct PlatformAllegro5 {
    /// Set before `init()`.
    pub display: AlDisplay,
    al: Rc<Allegro5>,
    events: Vec<Event>,
    out_events: Vec<Event>,
    clipboard: String,
    invisible_cursor: AlMouseCursor,
    current_cursor: MouseCursor,
    may_change_cursor: bool,
    time_base: f64,
}

impl PlatformAllegro5 {
    pub fn new(al: Rc<Allegro5>) -> PlatformAllegro5 {
        PlatformAllegro5 {
            display: core::ptr::null_mut(),
            al,
            events: Vec::new(),
            out_events: Vec::new(),
            clipboard: String::new(),
            invisible_cursor: core::ptr::null_mut(),
            current_cursor: MouseCursor::Arrow,
            may_change_cursor: true,
            time_base: 0.0,
        }
    }

    /// The context-dependent half of `new_frame()`: reports the backend's
    /// capabilities and reads `NoMouseCursorChange`.
    pub fn sync_context(&mut self, ctx: &mut Context) {
        ctx.config_mut().backend_flags |= BackendFlags::HAS_MOUSE_CURSORS;
        self.may_change_cursor = !ctx.config().flags.has(ConfigFlags::NO_MOUSE_CURSOR_CHANGE);
    }

    /// Feed every `ALLEGRO_EVENT` from your queue; true if VanGUI used it.
    pub fn process_event(&mut self, ev: &ALLEGRO_EVENT) -> bool {
        let used = self.translate(ev);
        self.events.truncate(crate::backends::MAX_PENDING_EVENTS);
        used
    }

    fn translate(&mut self, ev: &ALLEGRO_EVENT) -> bool {
        let d = self.display;
        // SAFETY (block): each union member is read only for its event type.
        unsafe {
            let ty = ev.type_;
            match ty {
                ALLEGRO_EVENT_MOUSE_AXES => {
                    let m = &ev.mouse;
                    if m.display != d {
                        return false;
                    }
                    self.events.push(Event::make_mouse_move(m.x as f32, m.y as f32));
                    if m.dz != 0 || m.dw != 0 {
                        self.events.push(Event::make_mouse_wheel(-(m.dw as f32), m.dz as f32));
                    }
                    true
                }
                ALLEGRO_EVENT_MOUSE_BUTTON_DOWN | ALLEGRO_EVENT_MOUSE_BUTTON_UP => {
                    let m = &ev.mouse;
                    if m.display != d || m.button < 1 || m.button > 5 {
                        return false;
                    }
                    let Some(b) = MouseButton::from_index(m.button as usize - 1) else { return false };
                    self.events.push(Event::make_mouse_move(m.x as f32, m.y as f32));
                    self.events.push(Event::make_mouse_button(b, ty == ALLEGRO_EVENT_MOUSE_BUTTON_DOWN));
                    true
                }
                ALLEGRO_EVENT_TOUCH_MOVE => {
                    let t = &ev.touch;
                    if t.display != d {
                        return false;
                    }
                    self.events.push(Event::make_mouse_move(t.x, t.y));
                    true
                }
                ALLEGRO_EVENT_TOUCH_BEGIN | ALLEGRO_EVENT_TOUCH_END | ALLEGRO_EVENT_TOUCH_CANCEL => {
                    let t = &ev.touch;
                    if t.display != d || !t.primary {
                        return false;
                    }
                    self.events.push(Event::make_mouse_move(t.x, t.y));
                    self.events.push(Event::make_mouse_button(MouseButton::Left, ty == ALLEGRO_EVENT_TOUCH_BEGIN));
                    true
                }
                ALLEGRO_EVENT_MOUSE_LEAVE_DISPLAY => {
                    if ev.mouse.display != d {
                        return false;
                    }
                    self.events.push(Event::make_mouse_move(MOUSE_GONE, MOUSE_GONE));
                    true
                }
                ALLEGRO_EVENT_KEY_CHAR => {
                    let k = &ev.keyboard;
                    if k.display != d {
                        return false;
                    }
                    if k.unichar > 0 {
                        self.events.push(Event::make_char(k.unichar as u32));
                    }
                    true
                }
                ALLEGRO_EVENT_KEY_DOWN | ALLEGRO_EVENT_KEY_UP => {
                    let k = &ev.keyboard;
                    if k.display != d {
                        return false;
                    }
                    let key = map_key(k.keycode);
                    if key != Key::None {
                        let mods = self.current_mods();
                        self.events.push(Event::make_key(key, ty == ALLEGRO_EVENT_KEY_DOWN, mods));
                    }
                    true
                }
                ALLEGRO_EVENT_DISPLAY_SWITCH_OUT | ALLEGRO_EVENT_DISPLAY_SWITCH_IN => {
                    if ev.display.source != d {
                        return false;
                    }
                    self.events.push(Event::make_focus(ty == ALLEGRO_EVENT_DISPLAY_SWITCH_IN));
                    true
                }
                ALLEGRO_EVENT_DISPLAY_RESIZE => {
                    let de = &ev.display;
                    if de.source != d {
                        return false;
                    }
                    (self.al.api.al_acknowledge_resize)(d);
                    self.events.push(Event::make_resize(de.width as f32, de.height as f32));
                    true
                }
                ALLEGRO_EVENT_DISPLAY_CLOSE => {
                    if ev.display.source != d {
                        return false;
                    }
                    self.events.push(Event { kind: EventType::WindowClose, ..Default::default() });
                    true
                }
                _ => false,
            }
        }
    }

    fn current_mods(&self) -> ModFlags {
        let api = &self.al.api;
        let mut ks = ALLEGRO_KEYBOARD_STATE::default();
        // SAFETY: Allegro fills / reads the local state (the keyboard is installed).
        unsafe { (api.al_get_keyboard_state)(&mut ks) };
        let down = |k| unsafe { (api.al_key_down)(&ks, k) };
        let mut f = ModFlags::NONE;
        if down(ALLEGRO_KEY_LCTRL) || down(ALLEGRO_KEY_RCTRL) {
            f |= ModFlags::CTRL;
        }
        if down(ALLEGRO_KEY_LSHIFT) || down(ALLEGRO_KEY_RSHIFT) {
            f |= ModFlags::SHIFT;
        }
        if down(ALLEGRO_KEY_ALT) || down(ALLEGRO_KEY_ALTGR) {
            f |= ModFlags::ALT;
        }
        if down(ALLEGRO_KEY_LWIN) || down(ALLEGRO_KEY_RWIN) {
            f |= ModFlags::SUPER;
        }
        f
    }
}

fn key_offset(base: Key, off: c_int) -> Key { Key::from_index(base as usize + off as usize).unwrap_or(Key::None) }

fn map_key(k: c_int) -> Key {
    if (ALLEGRO_KEY_A..=ALLEGRO_KEY_Z).contains(&k) {
        return key_offset(Key::A, k - ALLEGRO_KEY_A);
    }
    if (ALLEGRO_KEY_0..=ALLEGRO_KEY_9).contains(&k) {
        return key_offset(Key::Num0, k - ALLEGRO_KEY_0);
    }
    if (ALLEGRO_KEY_PAD_0..=ALLEGRO_KEY_PAD_9).contains(&k) {
        return key_offset(Key::Kp0, k - ALLEGRO_KEY_PAD_0);
    }
    if (ALLEGRO_KEY_F1..=ALLEGRO_KEY_F12).contains(&k) {
        return key_offset(Key::F1, k - ALLEGRO_KEY_F1);
    }
    match k {
        ALLEGRO_KEY_TAB => Key::Tab,
        ALLEGRO_KEY_LEFT => Key::LeftArrow,
        ALLEGRO_KEY_RIGHT => Key::RightArrow,
        ALLEGRO_KEY_UP => Key::UpArrow,
        ALLEGRO_KEY_DOWN => Key::DownArrow,
        ALLEGRO_KEY_PGUP => Key::PageUp,
        ALLEGRO_KEY_PGDN => Key::PageDown,
        ALLEGRO_KEY_HOME => Key::Home,
        ALLEGRO_KEY_END => Key::End,
        ALLEGRO_KEY_INSERT => Key::Insert,
        ALLEGRO_KEY_DELETE => Key::Delete,
        ALLEGRO_KEY_BACKSPACE => Key::Backspace,
        ALLEGRO_KEY_SPACE => Key::Space,
        ALLEGRO_KEY_ENTER => Key::Enter,
        ALLEGRO_KEY_ESCAPE => Key::Escape,
        ALLEGRO_KEY_QUOTE => Key::Apostrophe,
        ALLEGRO_KEY_COMMA => Key::Comma,
        ALLEGRO_KEY_MINUS => Key::Minus,
        ALLEGRO_KEY_FULLSTOP => Key::Period,
        ALLEGRO_KEY_SLASH => Key::Slash,
        ALLEGRO_KEY_SEMICOLON => Key::Semicolon,
        ALLEGRO_KEY_EQUALS => Key::Equal,
        ALLEGRO_KEY_OPENBRACE => Key::LeftBracket,
        ALLEGRO_KEY_BACKSLASH => Key::Backslash,
        ALLEGRO_KEY_CLOSEBRACE => Key::RightBracket,
        ALLEGRO_KEY_TILDE => Key::GraveAccent,
        ALLEGRO_KEY_CAPSLOCK => Key::CapsLock,
        ALLEGRO_KEY_SCROLLLOCK => Key::ScrollLock,
        ALLEGRO_KEY_NUMLOCK => Key::NumLock,
        ALLEGRO_KEY_PRINTSCREEN => Key::PrintScreen,
        ALLEGRO_KEY_PAUSE => Key::Pause,
        ALLEGRO_KEY_PAD_DELETE => Key::KpDecimal,
        ALLEGRO_KEY_PAD_SLASH => Key::KpDivide,
        ALLEGRO_KEY_PAD_ASTERISK => Key::KpMultiply,
        ALLEGRO_KEY_PAD_MINUS => Key::KpSubtract,
        ALLEGRO_KEY_PAD_PLUS => Key::KpAdd,
        ALLEGRO_KEY_PAD_ENTER => Key::KpEnter,
        ALLEGRO_KEY_PAD_EQUALS => Key::KpEqual,
        ALLEGRO_KEY_LCTRL => Key::LeftControl,
        ALLEGRO_KEY_LSHIFT => Key::LeftShift,
        ALLEGRO_KEY_ALT => Key::LeftAlt,
        ALLEGRO_KEY_LWIN => Key::LeftSuper,
        ALLEGRO_KEY_RCTRL => Key::RightControl,
        ALLEGRO_KEY_RSHIFT => Key::RightShift,
        ALLEGRO_KEY_ALTGR => Key::RightAlt,
        ALLEGRO_KEY_RWIN => Key::RightSuper,
        ALLEGRO_KEY_MENU => Key::Menu,
        _ => Key::None,
    }
}

fn map_cursor(c: MouseCursor) -> c_int {
    match c {
        MouseCursor::TextInput => ALLEGRO_SYSTEM_MOUSE_CURSOR_EDIT,
        MouseCursor::Move => ALLEGRO_SYSTEM_MOUSE_CURSOR_MOVE,
        MouseCursor::ResizeNS => ALLEGRO_SYSTEM_MOUSE_CURSOR_RESIZE_N,
        MouseCursor::ResizeEW => ALLEGRO_SYSTEM_MOUSE_CURSOR_RESIZE_E,
        MouseCursor::ResizeNESW => ALLEGRO_SYSTEM_MOUSE_CURSOR_RESIZE_NE,
        MouseCursor::ResizeNWSE => ALLEGRO_SYSTEM_MOUSE_CURSOR_RESIZE_NW,
        MouseCursor::Hand => ALLEGRO_SYSTEM_MOUSE_CURSOR_LINK,
        MouseCursor::NotAllowed => ALLEGRO_SYSTEM_MOUSE_CURSOR_UNAVAILABLE,
        MouseCursor::Wait => ALLEGRO_SYSTEM_MOUSE_CURSOR_BUSY,
        MouseCursor::Progress => ALLEGRO_SYSTEM_MOUSE_CURSOR_PROGRESS,
        _ => ALLEGRO_SYSTEM_MOUSE_CURSOR_DEFAULT,
    }
}

impl Platform for PlatformAllegro5 {
    fn init(&mut self) -> bool {
        if self.display.is_null() {
            return false;
        }
        let api = &self.al.api;
        // SAFETY (block): Allegro calls; the bitmap is ours and freed here.
        unsafe {
            let b = (api.al_create_bitmap)(8, 8); // an all-transparent cursor for MouseCursor::None
            if !b.is_null() {
                self.invisible_cursor = (api.al_create_mouse_cursor)(b, 0, 0);
                (api.al_destroy_bitmap)(b);
            }
            self.time_base = (api.al_get_time)();
        }
        true
    }

    fn shutdown(&mut self) {
        if !self.invisible_cursor.is_null() {
            // SAFETY: our cursor.
            unsafe { (self.al.api.al_destroy_mouse_cursor)(self.invisible_cursor) };
            self.invisible_cursor = core::ptr::null_mut();
        }
    }

    /// Keeps the events gathered so far (the C++ cleared them: see the module notes).
    fn new_frame(&mut self) {}

    /// The events gathered since the previous call.
    fn poll_events(&mut self) -> &[Event] {
        self.out_events.clear();
        self.out_events.append(&mut self.events);
        &self.out_events
    }

    fn display_size(&self) -> Vec2 {
        if self.display.is_null() {
            return Vec2::default();
        }
        // SAFETY: our display.
        unsafe { Vec2::new((self.al.api.al_get_display_width)(self.display) as f32, (self.al.api.al_get_display_height)(self.display) as f32) }
    }

    fn framebuffer_scale(&self) -> Vec2 { Vec2::new(1.0, 1.0) }

    fn time_seconds(&self) -> f64 {
        // SAFETY: plain Allegro timer.
        unsafe { (self.al.api.al_get_time)() - self.time_base }
    }

    fn set_cursor(&mut self, cursor: MouseCursor) {
        if !self.may_change_cursor {
            return; // ConfigFlags::NO_MOUSE_CURSOR_CHANGE
        }
        if cursor == self.current_cursor || self.display.is_null() {
            return;
        }
        self.current_cursor = cursor;
        let api = &self.al.api;
        // SAFETY: our display and cursor.
        unsafe {
            if cursor == MouseCursor::None {
                if !self.invisible_cursor.is_null() {
                    (api.al_set_mouse_cursor)(self.display, self.invisible_cursor);
                }
                return;
            }
            (api.al_set_system_mouse_cursor)(self.display, map_cursor(cursor));
        }
    }

    fn set_clipboard_text(&mut self, text: &str) {
        // At most 16 MiB, cut at a character boundary.
        let mut end = text.len().min(1 << 24);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.clipboard = text[..end].to_owned();
        if !self.display.is_null() {
            let c = crate::backends::sys::cstr(&self.clipboard);
            // SAFETY: our display; NUL-terminated text.
            unsafe { (self.al.api.al_set_clipboard_text)(self.display, c.as_ptr()) };
        }
    }

    fn clipboard_text(&mut self) -> String {
        if !self.display.is_null() {
            // SAFETY: Allegro returns its own allocation (or null), freed with al_free.
            unsafe {
                let s = (self.al.api.al_get_clipboard_text)(self.display);
                if !s.is_null() {
                    self.clipboard = CStr::from_ptr(s).to_string_lossy().into_owned();
                    self.al.free(s as *mut c_void);
                }
            }
        }
        self.clipboard.clone()
    }
}

// ---------------------------------------------------------------------------
// Renderer
// ---------------------------------------------------------------------------

/// The vertex the renderer hands Allegro (`Vertex`).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    col: ALLEGRO_COLOR,
}

/// The Allegro 5 implementation of [`Renderer`] (`VgRendererAllegro5`).
pub struct RendererAllegro5 {
    al: Rc<Allegro5>,
    decl: AlVertexDecl,
    verts: Vec<Vertex>,
    indices: Vec<c_int>,
    textures: HashSet<usize>,
}

impl RendererAllegro5 {
    pub fn new(al: Rc<Allegro5>) -> RendererAllegro5 {
        RendererAllegro5 { al, decl: core::ptr::null_mut(), verts: Vec::new(), indices: Vec::new(), textures: HashSet::new() }
    }

    pub fn texture_count(&self) -> usize { self.textures.len() }

    fn setup_render_state(&self, dd: &DrawData<'_>) {
        let api = &self.al.api;
        let mut t = ALLEGRO_TRANSFORM::default();
        // SAFETY: Allegro state calls on the current target; `t` is local.
        unsafe {
            (api.al_set_separate_blender)(ALLEGRO_ADD, ALLEGRO_ALPHA, ALLEGRO_INVERSE_ALPHA, ALLEGRO_ADD, ALLEGRO_ONE, ALLEGRO_INVERSE_ALPHA);
            (api.al_identity_transform)(&mut t);
            (api.al_use_transform)(&t);
            (api.al_orthographic_transform)(&mut t, dd.display_pos.x, dd.display_pos.y, 1.0, dd.display_pos.x + dd.display_size.x,
                                            dd.display_pos.y + dd.display_size.y, -1.0);
            (api.al_use_projection_transform)(&t);
        }
    }

    /// [`Renderer::render_draw_data`] that runs `blur` (the application's
    /// handler, C++ `set_blur_handler`) for each backdrop-blur command; without
    /// one, blur commands show their tint only.
    pub fn render_draw_data_with_blur(&mut self, dd: &DrawData<'_>, mut blur: Option<&mut BlurHandler>) {
        if self.decl.is_null() || !(dd.display_size.x > 0.0 && dd.display_size.y > 0.0) {
            return;
        }
        let al = self.al.clone();
        let api = &al.api;
        let (mut cx, mut cy, mut cw, mut ch) = (0, 0, 0, 0);
        let (mut bop, mut bsrc, mut bdst) = (0, 0, 0);
        // SAFETY: Allegro returns pointers to its current transforms (copied here).
        let (last_transform, last_projection) = unsafe {
            let lt = *(api.al_get_current_transform)();
            let lp = *(api.al_get_current_projection_transform)();
            (api.al_get_clipping_rectangle)(&mut cx, &mut cy, &mut cw, &mut ch);
            (api.al_get_blender)(&mut bop, &mut bsrc, &mut bdst);
            (lt, lp)
        };
        self.setup_render_state(dd);
        let off = dd.display_pos;
        for list in &dd.draw_lists {
            let (vtx, idx) = (list.vertices(), list.indices());
            if vtx.is_empty() || idx.is_empty() {
                continue;
            }
            self.verts.clear();
            for v in vtx {
                // SAFETY: the colour's 4 bytes as they lie in memory (what C++ reads).
                let c: [u8; 4] = unsafe { (&v.col as *const vangui::Color as *const [u8; 4]).read_unaligned() };
                // SAFETY: plain Allegro colour mapping.
                let col = unsafe { (api.al_map_rgba)(c[0], c[1], c[2], c[3]) };
                self.verts.push(Vertex { pos: [v.pos.x, v.pos.y], uv: [v.uv.x, v.uv.y], col });
            }
            self.indices.clear();
            self.indices.extend(idx.iter().map(|&i| (i as usize).min(vtx.len() - 1) as c_int));
            for cmd in list.commands() {
                match cmd.callback {
                    Some(DrawCallback::Blur(_)) => {
                        // Tint only, or the application's handler.
                        if let (Some(h), Some(req)) = (blur.as_deref_mut(), list.blur_request(cmd)) {
                            h(list, cmd, req);
                            self.setup_render_state(dd);
                        }
                        continue;
                    }
                    Some(DrawCallback::Sampler(_)) => {
                        // C++: a no-op callback, then the state reset.
                        self.setup_render_state(dd);
                        continue;
                    }
                    Some(DrawCallback::User(u)) => {
                        (u.func)(cmd, u.user_data);
                        self.setup_render_state(dd);
                        continue;
                    }
                    None => {}
                }
                if cmd.elem_count == 0 || cmd.idx_offset as usize + cmd.elem_count as usize > idx.len() {
                    continue;
                }
                let (x0, y0) = (cmd.clip_rect.min.x - off.x, cmd.clip_rect.min.y - off.y);
                let (x1, y1) = (cmd.clip_rect.max.x - off.x, cmd.clip_rect.max.y - off.y);
                if !(x1 > x0 && y1 > y0) {
                    continue;
                }
                let tex = cmd.texture_id.0 as usize;
                if tex != 0 && !self.textures.contains(&tex) {
                    continue;
                }
                // SAFETY: our vertex declaration; vertices and indices cover the
                // range (indices clamped to the vertex count, range checked above).
                unsafe {
                    (api.al_set_clipping_rectangle)(x0 as c_int, y0 as c_int, (x1 - x0) as c_int, (y1 - y0) as c_int);
                    (al.prim.al_draw_indexed_prim)(self.verts.as_ptr() as *const c_void, self.decl, tex as AlBitmap,
                                                   self.indices.as_ptr().add(cmd.idx_offset as usize), cmd.elem_count as c_int,
                                                   ALLEGRO_PRIM_TRIANGLE_LIST);
                }
            }
        }
        // SAFETY: restoring the state read above.
        unsafe {
            (api.al_set_blender)(bop, bsrc, bdst);
            (api.al_set_clipping_rectangle)(cx, cy, cw, ch);
            (api.al_use_transform)(&last_transform);
            (api.al_use_projection_transform)(&last_projection);
        }
    }
}

impl Renderer for RendererAllegro5 {
    fn init(&mut self) -> bool {
        let elems = [
            ALLEGRO_VERTEX_ELEMENT { attribute: ALLEGRO_PRIM_POSITION, storage: ALLEGRO_PRIM_FLOAT_2, offset: offset_of!(Vertex, pos) as c_int },
            ALLEGRO_VERTEX_ELEMENT { attribute: ALLEGRO_PRIM_TEX_COORD, storage: ALLEGRO_PRIM_FLOAT_2, offset: offset_of!(Vertex, uv) as c_int },
            ALLEGRO_VERTEX_ELEMENT { attribute: ALLEGRO_PRIM_COLOR_ATTR, storage: 0, offset: offset_of!(Vertex, col) as c_int },
            ALLEGRO_VERTEX_ELEMENT { attribute: 0, storage: 0, offset: 0 },
        ];
        // SAFETY: a zero-terminated element list.
        self.decl = unsafe { (self.al.prim.al_create_vertex_decl)(elems.as_ptr(), size_of::<Vertex>() as c_int) };
        !self.decl.is_null()
    }

    fn shutdown(&mut self) {
        let al = &self.al;
        // SAFETY: our bitmaps and declaration, each destroyed once.
        unsafe {
            for &b in &self.textures {
                (al.api.al_destroy_bitmap)(b as AlBitmap);
            }
            self.textures.clear();
            if !self.decl.is_null() {
                (al.prim.al_destroy_vertex_decl)(self.decl);
                self.decl = core::ptr::null_mut();
            }
        }
    }

    fn new_frame(&mut self) {}

    fn render_draw_data(&mut self, draw_data: &DrawData<'_>) { self.render_draw_data_with_blur(draw_data, None); }

    fn create_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> TextureId {
        if width == 0 || height == 0 || width > 16384 || height > 16384 || pixels.len() < width as usize * height as usize * 4 {
            return TextureId::NONE;
        }
        let api = &self.al.api;
        // SAFETY (block): Allegro bitmap calls; each row copy stays within the
        // locked region's row (pitch) and the source rows of `pixels`.
        unsafe {
            let (old_flags, old_format) = ((api.al_get_new_bitmap_flags)(), (api.al_get_new_bitmap_format)());
            (api.al_set_new_bitmap_flags)(ALLEGRO_MEMORY_BITMAP | ALLEGRO_MIN_LINEAR | ALLEGRO_MAG_LINEAR);
            (api.al_set_new_bitmap_format)(ALLEGRO_PIXEL_FORMAT_ABGR_8888_LE); // RGBA bytes
            let cpu = (api.al_create_bitmap)(width as c_int, height as c_int);
            let mut gpu = core::ptr::null_mut();
            if !cpu.is_null() {
                let lr = (api.al_lock_bitmap)(cpu, (api.al_get_bitmap_format)(cpu), ALLEGRO_LOCK_WRITEONLY);
                if let Some(lr) = lr.as_ref() {
                    for y in 0..height as usize {
                        let dst = (lr.data as *mut u8).offset(lr.pitch as isize * y as isize);
                        core::ptr::copy_nonoverlapping(pixels.as_ptr().add(y * width as usize * 4), dst, width as usize * 4);
                    }
                    (api.al_unlock_bitmap)(cpu);
                    (api.al_set_new_bitmap_flags)(ALLEGRO_VIDEO_BITMAP | ALLEGRO_MIN_LINEAR | ALLEGRO_MAG_LINEAR);
                    (api.al_set_new_bitmap_format)(ALLEGRO_PIXEL_FORMAT_ANY_32_WITH_ALPHA);
                    gpu = (api.al_clone_bitmap)(cpu);
                }
                (api.al_destroy_bitmap)(cpu);
            }
            (api.al_set_new_bitmap_flags)(old_flags);
            (api.al_set_new_bitmap_format)(old_format);
            if gpu.is_null() {
                return TextureId::NONE;
            }
            self.textures.insert(gpu as usize);
            TextureId(gpu as usize as u64)
        }
    }

    fn destroy_texture(&mut self, id: TextureId) {
        let b = id.0 as usize;
        if b != 0 && self.textures.remove(&b) {
            // SAFETY: ours, once.
            unsafe { (self.al.api.al_destroy_bitmap)(b as AlBitmap) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_cursors_map_like_the_cpp_backend() {
        assert_eq!(map_key(ALLEGRO_KEY_A), Key::A);
        assert_eq!(map_key(ALLEGRO_KEY_Z), Key::Z);
        assert_eq!(map_key(ALLEGRO_KEY_0 + 5), Key::Num5);
        assert_eq!(map_key(ALLEGRO_KEY_PAD_9), Key::Kp9);
        assert_eq!(map_key(ALLEGRO_KEY_F12), Key::F12);
        assert_eq!(map_key(ALLEGRO_KEY_ALTGR), Key::RightAlt);
        assert_eq!(map_key(ALLEGRO_KEY_PAD_DELETE), Key::KpDecimal);
        assert_eq!(map_key(71), Key::None); // ALLEGRO_KEY_BACKSLASH2
        assert_eq!(map_cursor(MouseCursor::Hand), ALLEGRO_SYSTEM_MOUSE_CURSOR_LINK);
        assert_eq!(map_cursor(MouseCursor::Arrow), ALLEGRO_SYSTEM_MOUSE_CURSOR_DEFAULT);
        assert_eq!(size_of::<Vertex>(), 32);
    }
}
