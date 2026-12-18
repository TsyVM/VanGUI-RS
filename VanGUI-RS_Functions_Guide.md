# VanGUI-RS — Functions Guide

A tour of the complete public API of VanGUI-RS: the one-call runner, the
immediate-mode core, the closure helpers, the fluent `van` facade, every module
and every backend.
Each section explains one area, shows how its pieces fit together, and ends
with a reference list of every public function it covers, each with a
one-line description. For exact signatures, generics and examples, run
`cargo doc --workspace --no-deps --open`.

---

## Conventions

- **One context, passed explicitly.** `Context::new()` creates a user
  interface (`Context::with_font_atlas(atlas)` shares an existing font
  atlas). Everything happens through methods of the context: `ctx.button(...)`,
  `ctx.begin(...)`. There is no global state, and dropping the context frees
  it together with all of its module state.
- **Names** are snake_case. Plain accessors have no `get_` prefix
  (`draw_data`, `style` / `style_mut`, `font_atlas` / `font_atlas_mut`,
  `time`). Variants of one operation carry a suffix (`value_bool`,
  `value_i32`, `value_f32`) or are generic (`slider<T: Scalar>`).
- **Types** are short: `Vec2`, `Vec4`, `Color`, `Id`, `Rect`, `DrawList`.
  Flags are bit-flag structs whose constants combine with `|`
  (`WindowFlags::NO_TITLE_BAR | WindowFlags::NO_RESIZE`); every flag type has
  `empty()`, `bits()`, `from_bits()`, `is_empty()`, `has()`, `contains()`,
  `intersects()`, `insert()`, `remove()`, `set()`, `with()` and `without()`.
- **Short calls and `_with`.** Rust has no default arguments, so a function
  whose C++ arguments have defaults comes in two forms. The short call takes
  only what C++ requires: `ctx.button("Save")`, `ctx.begin("Tools")`,
  `ctx.same_line()`, `dl.add_line(a, b, col)`. The `_with` form takes every
  argument, in the C++ order: `ctx.button_with("Save", Vec2::new(120.0, 0.0))`,
  `ctx.begin_with("Tools", Some(&mut open), WindowFlags::NO_TITLE_BAR)`. The
  short call passes the C++ defaults, so the two agree whenever the extra
  arguments are the defaults. The reference lists below show both forms.
- **Arguments.** An optional "open" flag is `Option<&mut bool>`; callbacks
  are closures.
- **Text.** Text calls take any string: `ui.text("Ready")`,
  `ui.text(format!("{fps} fps"))`, a `&String`. The `_fmt` helpers take
  `format_args!` and do not allocate.
- **Errors.** Operations that can fail return `Result`; file writes return
  `std::io::Result<()>`.
- **Scopes.** Every `begin_x` / `end_x` pair also exists as a closure
  (`ctx.window("Stats", |ui| ...)`) and as a guard
  (`ctx.scoped_window(...)` returns a `Scope` that ends the block when it is
  dropped). See [§12](#12-the-one-liner-layer).
- **Imports.** The core types, flags and widget enums are re-exported at the
  crate root (`use vangui::{Context, Vec2, Color, WindowFlags, Key};`).
  Module-specific types stay in their module (`vangui::tables::TableFlags`,
  `vangui::anim::motion::AnimParams`); the section headings below name them.
- **Threads.** A `Context` stays on the UI thread. Work done elsewhere comes
  back through the context's queues and runs inside `new_frame()`
  ([§17](#17-signals-undo-settings-threads-utilities)).
- **One crate.** `vangui` holds everything: the core and every module, the
  backends in `vangui::backends` and the CPU renderer in `vangui::software`
  (§29). `vangui::run` opens a window and runs the frame loop (§1).

**Coming from C++ VanGUI 2.0.** Every C++ free function `vg::name(...)` that
works on the current context is the method `ctx.name(...)`. Types lose the
`Vg` prefix (`VgVec2` → `Vec2`), flag values become SCREAMING_CASE constants
(`VgWindowFlags::NoTitleBar` → `WindowFlags::NO_TITLE_BAR`),
`vg::expected<T, E>` becomes `Result<T, E>`, and `bool* p_open` becomes
`Option<&mut bool>`. A call that leaves out C++ default arguments keeps its
C++ name (`vg::button("Save")` → `ctx.button("Save")`); one that passes them
adds `_with` (`vg::button("Save", {120, 0})` →
`ctx.button_with("Save", Vec2::new(120.0, 0.0))`). Names that clash with Rust keywords get a suffix
(`anim::loop` → `loop_`; `async` → `async_run`, `async_then`,
`async_with`), and the `va_list` (`_v`) variants are covered by `format!`.

---

## Table of Contents

- [1. Context and frame](#1-context-and-frame)
- [2. Windows and layout](#2-windows-and-layout)
- [3. Widgets](#3-widgets)
- [4. Menus, popups, tooltips, tabs](#4-menus-popups-tooltips-tabs)
- [5. Tables, multi-select and list clipping](#5-tables-multi-select-and-list-clipping)
- [6. Items, IDs, focus and input queries](#6-items-ids-focus-and-input-queries)
- [7. Style and fonts](#7-style-and-fonts)
- [8. Docking and viewports](#8-docking-and-viewports)
- [9. Drag and drop](#9-drag-and-drop)
- [10. Debug tools and logging](#10-debug-tools-and-logging)
- [11. Draw lists](#11-draw-lists)
- [12. The one-liner layer](#12-the-one-liner-layer)
- [13. The `van` facade](#13-the-van-facade)
- [14. Animation and motion](#14-animation-and-motion)
- [15. Notifications, banners, dialogs](#15-notifications-banners-dialogs)
- [16. Theming](#16-theming)
- [17. Signals, undo, settings, threads, utilities](#17-signals-undo-settings-threads-utilities)
- [18. Actions, shortcuts, command palette, key bindings](#18-actions-shortcuts-command-palette-key-bindings)
- [19. Controller, audio, video](#19-controller-audio-video)
- [20. Layout boxes, views, forms, property rows, wizards](#20-layout-boxes-views-forms-property-rows-wizards)
- [21. Tooling widgets](#21-tooling-widgets)
- [22. Loading, feedback and everyday widgets](#22-loading-feedback-and-everyday-widgets)
- [23. Touch](#23-touch)
- [24. Drop zones and reordering](#24-drop-zones-and-reordering)
- [25. Drawing modules](#25-drawing-modules)
- [26. Transform gizmo](#26-transform-gizmo)
- [27. Declarative UI (`.vui`) and localisation](#27-declarative-ui-vui-and-localisation)
- [28. Per-frame drivers](#28-per-frame-drivers)
- [29. Backends](#29-backends)
- [Appendix: system bindings (`vangui::backends::sys`)](#appendix-system-bindings-vanguibackendssys)

---

## 1. Context and frame

A `Context` holds the complete state of one user interface. `vangui::run`
creates one, opens a window and calls your closure once a frame with it:

```rust
fn main() -> Result<(), String> {
    let mut count = 0;
    vangui::run("Counter", move |ui| {
        ui.text(format!("Clicked {count} times"));
        if ui.button("Click") { count += 1; }
        if ui.button("Quit") { ui.close_app(); }
    })
}
```

`run` uses Win32 with Direct3D 11 on Windows and GLFW with OpenGL 3 on macOS
and Linux, loads the embedded font, and sleeps while nothing changes. The
closure draws into a window that fills the application window; `ui.window(...)`
adds floating windows. `App::new(title)` adds `.size(w, h)`, `.setup(|ui| ..)`
(runs once before the first frame: fonts, theme) and `.continuous(true)`
(redraw every frame, for games), then `.run(|ui| ..)`. `close_app()` ends the
application after the current frame; `close_requested()` and `cancel_close()`
serve programs with their own loop.

<!-- FNS:BEGIN vangui/src/backends/app.rs -->

<details><summary>Reference: all 6 functions</summary>

**`vangui::backends::app`**

| Function | What it does |
|---|---|
| `fn run(title: &str, ui: impl FnMut(&mut Context)) -> Result<(), String>` | Opens a window titled `title` and calls `ui` once a frame until the window closes (or `ui` calls `Context::close_app`). |

**`vangui::backends::app`** · `App`

| Function | What it does |
|---|---|
| `fn new(title: &str) -> App<'a>` | A 1280 x 800 window. |
| `fn size(width: u32, height: u32) -> Self` | The size of the window's drawing area, in pixels at 100% scale. |
| `fn setup(f: impl FnOnce(&mut Context) + 'a) -> Self` | Runs once on the new context before the first frame: add fonts (the atlas is built after this), pick a theme, load settings. |
| `fn continuous(on: bool) -> Self` | Redraws every frame instead of sleeping while nothing changes (games, live views). |
| `fn run(ui: impl FnMut(&mut Context)) -> Result<(), String>` | Opens the window and runs the frame loop until the application ends. |

</details>
<!-- FNS:END -->

**Your own loop.** A program that keeps its own loop (a game, an engine, a
tool inside another window) creates the context itself. Every frame, it gives
the context the input that arrived, starts the frame, describes the interface,
and ends the frame to get the draw data a renderer turns into pixels.

```rust
let mut ctx = Context::new();          // or Context::with_font_atlas(shared_atlas)
ctx.set_display_size(Vec2::new(1280.0, 720.0));
ctx.feed_events(platform.poll_events()); // what a platform backend returns
ctx.new_frame();                       // also advances animations, theme transitions and worker results
// ... the UI ...
ctx.render();                          // ends the frame
let draw_data = ctx.draw_data();       // hand to a renderer
```

**Input.** `feed_events(&[Event])` takes what a platform backend's
`poll_events()` returns. Events can also be fed one at a time with
`add_mouse_pos_event`, `add_mouse_button_event`, `add_mouse_wheel_event`,
`add_mouse_source_event`, `add_key_event`, `add_key_analog_event`,
`add_input_character`, `add_input_characters_utf8`,
`add_input_character_utf16`, `add_focus_event`, `add_gamepad_button_event`,
`add_gamepad_axis_event` and `add_gamepad_connection_event`;
`clear_events_queue`, `clear_input_keys` and `clear_input_mouse` reset the
input state. `Event::make_key`, `make_char`, `make_mouse_move`,
`make_mouse_button`, `make_mouse_wheel`, `make_resize`, `make_focus`,
`make_touch` and the `make_gamepad_*` constructors build events.

**Display and time.** `set_display_size`, `display_size`,
`set_framebuffer_scale`, `framebuffer_scale`, `time`, `delta_time`,
`frame_count`, `framerate`. `set_fixed_delta_time` makes every frame advance
by the same step, so a scripted test produces the same frames every run.

**What the application should do.** `want_capture_mouse`,
`want_capture_keyboard`, `want_text_input`, `want_set_mouse_pos` and
`want_save_ini_settings` tell the application whether the UI is using the
input this frame; `want_capture_mouse_unless_popup_close`,
`set_next_frame_want_capture_mouse`, `set_next_frame_want_capture_keyboard`,
`is_app_focused` and `set_app_accepting_events` refine that.

**Configuration.** `config()` / `config_mut()` give the `Config`:
`ConfigFlags` (`NAV_ENABLE_KEYBOARD`, `DOCKING_ENABLE`, `VIEWPORTS_ENABLE`,
…), double-click time, drag threshold, key repeat, the settings file name,
software mouse cursor and error recovery. `metrics()` returns frame
statistics (vertices, indices, windows). `backend_may_change_cursor()` tells a
platform backend whether it may set the OS cursor.

**Settings file.** `load_ini_settings_from_disk` / `_from_memory` and
`save_ini_settings_to_disk` / `_to_memory` store window positions and sizes,
table column settings and the dock layout.

**Basic types.** `Vec2`, `Vec4`, `Rect` (`width`, `height`, `size`,
`center`, `contains`, `unite`, …), `Color` (`rgba`, `r`, `g`, `b`, `a`,
`to_float4`, `from_float`, …) and `Id`.

<!-- FNS:BEGIN vangui/src/core/context.rs vangui/src/core/settings.rs vangui/src/core/input_types.rs vangui/src/core/types.rs vangui/src/core/enhance.rs -->

<details><summary>Reference: all 177 functions</summary>

**`vangui::core::context`** · `Context`

| Function | What it does |
|---|---|
| `fn new() -> Context` | A new context with the dark theme and the default font, its atlas built (so metrics are valid before the first frame). |
| `fn with_font_atlas(atlas: FontAtlas) -> Context` | A new context using `atlas` (fonts added and possibly built already). |
| `fn take_font_atlas() -> FontAtlas` | Takes the font atlas out (leaving an empty one that builds the default font). |
| `fn feed_event(ev: Event)` | Queues one event (validated; ignored while not accepting events). |
| `fn feed_events(events: &[Event])` | Queues a batch of events. |
| `fn add_mouse_pos_event(x: f32, y: f32)` |  |
| `fn add_mouse_button_event(b: MouseButton, down: bool)` |  |
| `fn add_mouse_wheel_event(wx: f32, wy: f32)` |  |
| `fn add_key_event(key: Key, down: bool)` |  |
| `fn add_input_character(cp: u32)` |  |
| `fn add_focus_event(focused: bool)` |  |
| `fn add_mouse_pos_invalid_event()` | Marks the mouse as outside every window. |
| `fn add_gamepad_button_event(b: GamepadButton, down: bool)` |  |
| `fn add_gamepad_axis_event(a: GamepadAxis, v: f32)` |  |
| `fn add_gamepad_connection_event(connected: bool)` | `add_gamepad_connection_event` with the default arguments. |
| `fn add_gamepad_connection_event_with(connected: bool, index: i32)` | `add_gamepad_connection_event` with every argument. |
| `fn add_input_character_utf16(unit: u16)` | UTF-16 code unit (Win32 `WM_CHAR`): pairs are combined, lone surrogates dropped. |
| `fn add_input_characters_utf8(utf8: &str)` | Every character of a UTF-8 string (invalid bytes skipped). |
| `fn clear_events_queue()` | Drops every queued event. |
| `fn clear_input_keys()` | Releases every key (no stuck keys after an OS dialog). |
| `fn clear_input_mouse()` | Releases every mouse button. |
| `fn set_app_accepting_events(accepting: bool)` | While false, fed events are ignored. |
| `fn is_app_focused() -> bool` |  |
| `fn set_next_frame_want_capture_mouse(want: bool)` |  |
| `fn set_next_frame_want_capture_keyboard(want: bool)` |  |
| `fn set_display_size(size: Vec2)` | Display size in pixels (NaN/Inf ignored, clamped to 0..65536). |
| `fn display_size() -> Vec2` |  |
| `fn set_framebuffer_scale(scale: Vec2)` | Framebuffer pixels per display unit (2 on Retina). |
| `fn framebuffer_scale() -> Vec2` |  |
| `fn set_fixed_delta_time(dt: f32)` | > 0: every frame advances time by exactly `dt` (tests, replays). |
| `fn want_capture_mouse() -> bool` |  |
| `fn want_capture_keyboard() -> bool` |  |
| `fn want_text_input() -> bool` |  |
| `fn close_app()` | Asks the application to close, as its window's close button does (`if ui.menu_item("Quit") { ui.close_app(); }`). |
| `fn close_requested() -> bool` | True once `Context::close_app` was called (until `Context::cancel_close`). |
| `fn cancel_close()` | Withdraws a `Context::close_app` request ("Save changes?" answered with Cancel). |
| `fn new_frame()` | Starts a frame: time, fonts, input, hover / focus, per-frame resets, and the implicit "Debug##Default" window that catches stray widgets. |
| `fn end_frame()` | Ends the frame (called by `render()` when needed): closes stray windows, settles settings, capture flags and popups. |
| `fn render()` | Ends the frame if needed and assembles the draw data (read it with `Context::draw_data`). |
| `fn draw_data() -> DrawData<'_>` | The draw data of the last `render()` (main viewport), borrowing the context's lists. |
| `fn config() -> &Config` |  |
| `fn config_mut() -> &mut Config` |  |
| `fn style() -> &Style` |  |
| `fn style_mut() -> &mut Style` |  |
| `fn font_atlas() -> &FontAtlas` |  |
| `fn font_atlas_mut() -> &mut FontAtlas` |  |
| `fn input() -> &InputState` |  |
| `fn want_set_mouse_pos() -> bool` |  |
| `fn want_save_ini_settings() -> bool` | True once after the settings changed when no ini file is set (reading clears it). |
| `fn want_capture_mouse_unless_popup_close() -> bool` | want_capture_mouse(), but false for a click that only closes a popup. |
| `fn is_nav_active() -> bool` |  |
| `fn is_nav_visible() -> bool` |  |
| `fn framerate() -> f32` | Frames per second averaged over the last 60 frames. |
| `fn mouse_delta() -> Vec2` |  |
| `fn mouse_wheel() -> f32` |  |
| `fn mouse_wheel_h() -> f32` |  |
| `fn metrics() -> Metrics` |  |
| `fn frame_count() -> u64` |  |
| `fn time() -> f64` |  |
| `fn delta_time() -> f32` |  |
| `fn mouse_cursor() -> MouseCursor` |  |
| `fn set_mouse_cursor(c: MouseCursor)` |  |
| `fn version() -> &'static str` |  |
| `fn stack_leak_frames() -> u64` | Frames whose push/pop stacks had to be repaired. |
| `fn background_draw_list() -> &mut DrawList` | The background overlay list (drawn behind every window). |
| `fn foreground_draw_list() -> &mut DrawList` | The foreground overlay list (drawn over every window). |
| `fn window_draw_list() -> Option<&mut DrawList>` | The current window's draw list. |
| `fn background_text(pos: Vec2, col: Color, text: &str, wrap_width: f32)` | Text into the background list with the current font. |
| `fn foreground_text(pos: Vec2, col: Color, text: &str, wrap_width: f32)` | Text into the foreground list with the current font. |
| `fn window_text(pos: Vec2, col: Color, text: &str, wrap_width: f32)` | Text into the current window's list with the current font. |
| `fn debug_log(line: String)` |  |
| `fn debug_log_lines() -> impl Iterator<Item = &str>` |  |
| `fn id_seed() -> Id` | Top of the ID stack (`NONE` if empty). |
| `fn push_id(str_id: &str)` |  |
| `fn push_id_int(int_id: i32)` |  |
| `fn push_id_ptr(ptr: usize)` | Pushes an address-derived ID (pass e.g. |
| `fn pop_id()` |  |
| `fn get_id(str_id: &str) -> Id` |  |
| `fn get_id_int(int_id: i32) -> Id` |  |
| `fn get_id_ptr(ptr: usize) -> Id` |  |
| `fn gamepad_connect()` | `gamepad_connect` with the default arguments. |
| `fn gamepad_connect_with(index: i32)` | `gamepad_connect` with every argument. |
| `fn gamepad_disconnect()` |  |
| `fn gamepad_reset()` |  |
| `fn gamepad_set_button(b: GamepadButton, down: bool)` |  |
| `fn gamepad_set_axis(a: GamepadAxis, v: f32)` | Sticks are clamped to -1..1, triggers to 0..1; non-finite values are ignored. |
| `fn gamepad_set_stick(right: bool, x: f32, y: f32)` |  |
| `fn gamepad_set_trigger(right: bool, v: f32)` |  |
| `fn nav_set_gamepad(lx: f32, ly: f32, a: bool, b: bool, lb: bool, rb: bool, start: bool, back: bool)` | Legacy shorthand over the controller API (`nav_set_gamepad`): the left stick and the A / B / shoulder / Start / Back buttons in one call. |
| `fn gamepad_connected() -> bool` |  |
| `fn gamepad_down(b: GamepadButton) -> bool` |  |
| `fn gamepad_pressed(b: GamepadButton) -> bool` |  |
| `fn gamepad_released(b: GamepadButton) -> bool` |  |
| `fn gamepad() -> &GamepadState` |  |

**`vangui::core::settings`** · `Context`

| Function | What it does |
|---|---|
| `fn save_ini_settings_to_memory() -> String` | The settings as INI text. |
| `fn save_ini_settings_to_disk(path: impl AsRef<Path>) -> std::io::Result<()>` | Writes the settings file. |
| `fn load_ini_settings_from_memory(data: &str) -> bool` | Reads settings text (unknown sections and malformed lines are ignored). |
| `fn load_ini_settings_from_disk(path: impl AsRef<Path>) -> bool` | Reads a settings file (at most 8 MB of it). |
| `fn mark_ini_settings_dirty()` | Something saved in the settings changed: save after `ini_saving_rate`. |

**`vangui::core::input_types`** · `Key`

| Function | What it does |
|---|---|
| `fn from_index(i: usize) -> Option<Key>` | The key with this index, if it is one. |
| `const fn index() -> usize` | Index into per-key arrays. |

**`vangui::core::input_types`** · `MouseButton`

| Function | What it does |
|---|---|
| `const fn index() -> usize` |  |
| `fn from_index(i: usize) -> Option<MouseButton>` |  |

**`vangui::core::input_types`** · `GamepadButton`

| Function | What it does |
|---|---|
| `const fn index() -> usize` |  |
| `fn from_index(i: usize) -> Option<GamepadButton>` |  |

**`vangui::core::input_types`** · `GamepadAxis`

| Function | What it does |
|---|---|
| `const fn index() -> usize` |  |

**`vangui::core::input_types`** · `BitSet`

| Function | What it does |
|---|---|
| `const fn new() -> Self` |  |
| `fn get(i: usize) -> bool` |  |
| `fn set(i: usize, v: bool)` |  |
| `fn reset()` |  |
| `fn any() -> bool` |  |

**`vangui::core::input_types`** · `GamepadState`

| Function | What it does |
|---|---|
| `fn is_down(b: GamepadButton) -> bool` |  |
| `fn is_pressed(b: GamepadButton) -> bool` |  |
| `fn is_released(b: GamepadButton) -> bool` |  |
| `fn raw_axis(a: GamepadAxis) -> f32` |  |
| `fn stick(right: bool) -> Vec2` | Deadzoned stick vector; magnitude re-normalised past the deadzone. |
| `fn axis(a: GamepadAxis) -> f32` | Processed axis: sticks deadzoned, triggers clamped to 0..1. |
| `fn trigger(right: bool) -> f32` |  |

**`vangui::core::input_types`** · `Event`

| Function | What it does |
|---|---|
| `fn make_key(k: Key, down: bool, mods: ModFlags) -> Event` |  |
| `fn make_char(cp: u32) -> Event` |  |
| `fn make_mouse_move(x: f32, y: f32) -> Event` |  |
| `fn make_mouse_button(b: MouseButton, down: bool) -> Event` |  |
| `fn make_mouse_wheel(dx: f32, dy: f32) -> Event` |  |
| `fn make_resize(w: f32, h: f32) -> Event` |  |
| `fn make_focus(gained: bool) -> Event` |  |
| `fn make_touch(finger: i32, x: f32, y: f32, down: bool) -> Event` |  |
| `fn make_touch_move(finger: i32, x: f32, y: f32) -> Event` |  |
| `fn make_gamepad_connected(connected: bool, index: i32) -> Event` |  |
| `fn make_gamepad_button(b: GamepadButton, down: bool) -> Event` |  |
| `fn make_gamepad_axis(a: GamepadAxis, v: f32) -> Event` |  |

**`vangui::core::input_types`** · `InputState`

| Function | What it does |
|---|---|
| `fn is_key_down(k: Key) -> bool` |  |
| `fn is_key_pressed(k: Key) -> bool` |  |
| `fn is_key_released(k: Key) -> bool` |  |
| `fn is_mouse_down(b: MouseButton) -> bool` |  |
| `fn is_mouse_clicked(b: MouseButton) -> bool` |  |
| `fn is_mouse_released(b: MouseButton) -> bool` |  |
| `fn is_mouse_double_clicked(b: MouseButton) -> bool` |  |
| `fn key_ctrl() -> bool` |  |
| `fn key_shift() -> bool` |  |
| `fn key_alt() -> bool` |  |
| `fn key_super() -> bool` |  |

**`vangui::core::types`** · `Id`

| Function | What it does |
|---|---|
| `const fn is_valid() -> bool` | True for any ID but `Id::NONE`. |
| `const fn is_none() -> bool` | True for `Id::NONE`. |

**`vangui::core::types`**

| Function | What it does |
|---|---|
| `const fn vec2(x: f32, y: f32) -> Vec2` | Shorthand constructor: `vec2(1.0, 2.0)`. |
| `fn dot(a: Vec2, b: Vec2) -> f32` | Dot product. |
| `fn length_sq(v: Vec2) -> f32` | Squared length. |

**`vangui::core::types`** · `Vec2`

| Function | What it does |
|---|---|
| `const fn new(x: f32, y: f32) -> Vec2` |  |
| `fn is_finite() -> bool` | Both components finite. |

**`vangui::core::types`** · `Vec4`

| Function | What it does |
|---|---|
| `const fn new(x: f32, y: f32, z: f32, w: f32) -> Vec4` |  |

**`vangui::core::types`** · `Rect`

| Function | What it does |
|---|---|
| `const fn new(min: Vec2, max: Vec2) -> Rect` |  |
| `const fn from_coords(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect` |  |
| `fn width() -> f32` |  |
| `fn height() -> f32` |  |
| `fn size() -> Vec2` |  |
| `fn center() -> Vec2` |  |
| `fn is_empty() -> bool` | True when it has no area (min >= max on an axis). |
| `fn contains(p: Vec2) -> bool` | True when it has no area (min >= max on an axis). |
| `fn intersect(o: Rect) -> Rect` | Intersection (may be empty / inverted, like the C++ version). |
| `fn expand(amount: f32)` | Grows the rectangle by `amount` on every side. |
| `fn clamp_point(p: Vec2) -> Vec2` | The point clamped into the rectangle. |
| `fn unite(o: Rect) -> Rect` | Smallest rectangle containing both (an empty one is ignored). |
| `fn translate(offset: Vec2) -> Rect` | Moved by `offset`. |

**`vangui::core::types`** · `Color`

| Function | What it does |
|---|---|
| `const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color` | From 8-bit channels. |
| `const fn rgb(r: u8, g: u8, b: u8) -> Color` | Opaque colour from 8-bit channels. |
| `const fn r() -> u8` |  |
| `const fn g() -> u8` |  |
| `const fn b() -> u8` |  |
| `const fn a() -> u8` |  |
| `fn from_float(r: f32, g: f32, b: f32, a: f32) -> Color` | From floats in 0..1 (clamped, rounded to nearest). |
| `fn blend(other: Color, t: f32) -> Color` | Linear blend toward `other` by `t` (0..1), rounded per channel. |
| `const fn with_alpha(a: u8) -> Color` | Same colour, another alpha. |
| `fn to_float4() -> Vec4` | The channels as floats in 0..1. |

**`vangui::core::enhance`**

| Function | What it does |
|---|---|
| `fn text_contains_ci(hay: &str, needle: &str) -> bool` | Small case-insensitive (ASCII) substring test shared by the modules. |

**`vangui::core::enhance`** · `ParityState`

| Function | What it does |
|---|---|
| `fn extra(key: u64, frame: u64) -> &mut ExtraSlot` |  |
| `fn new_frame(frame: u64)` | Unbalanced scopes are dropped at the start of a frame. |

**`vangui::core::enhance`** · `ModuleSlots`

| Function | What it does |
|---|---|
| `fn get<T: Default + 'static>(name: &'static str) -> &mut T` | The state of module `name`, created with `Default` on first use. |
| `fn try_get<T: 'static>(name: &'static str) -> Option<&T>` | The state of module `name` if it exists. |

</details>
<!-- FNS:END -->

---

## 2. Windows and layout

Windows are the top-level containers. Inside a window, a layout cursor places
widgets from top to bottom; the calls below move it, group widgets, indent
them and scroll the window.

```rust
if ctx.begin("Inspector") {
    ctx.text("Position");
    ctx.same_line();
    ctx.text_disabled("(world space)");
    ctx.separator();
    ctx.indent();
    ctx.text("x, y, z");
    ctx.unindent();
}
ctx.end();
```

**Windows.** `begin(name)` / `begin_with(name, Option<&mut bool>, WindowFlags)` / `end()` and
`begin_child(id)` / `begin_child_with(id, size, ChildFlags, WindowFlags)` / `end_child()`. Queries:
`is_window_appearing`, `is_window_collapsed`,
`is_window_focused()` / `is_window_focused_with(FocusedFlags)`, `is_window_hovered()` / `is_window_hovered_with(HoveredFlags)`,
`get_window_pos`, `get_window_size`, `get_window_width` / `_height`,
`window_draw_list`, `get_window_id`.

**Placing the next window.** `set_next_window_pos(pos, Cond)` / `set_next_window_pos_with(pos, Cond, pivot)`,
`set_next_window_size`, `set_next_window_size_constraints` (with a
`SizeCallback`), `set_next_window_content_size`,
`set_next_window_collapsed`, `set_next_window_focus`,
`set_next_window_scroll`, `set_next_window_bg_alpha`,
`set_next_window_viewport` and `set_next_window_refresh_when_idle`. The
current or a named window: `set_window_pos`, `set_window_size`,
`set_window_collapsed`, `set_window_focus`, `set_window_font_scale`.

**Cursor and layout.** `same_line`, `new_line`, `spacing`, `dummy`,
`separator`, `separator_text`, `indent`, `unindent`, `begin_group` /
`end_group`, `begin_disabled` / `end_disabled`,
`align_text_to_frame_padding`, `get_cursor_pos` (`_x` / `_y`),
`set_cursor_pos` (`_x` / `_y`), `get_cursor_screen_pos`,
`set_cursor_screen_pos`, `get_cursor_start_pos`, `get_content_region_avail`,
`get_window_content_region_min` / `_max`, `get_frame_height`
(`_with_spacing`), `get_text_line_height` (`_with_spacing`),
`calc_text_size`, `calc_item_width`, `set_next_item_width`,
`push_item_width` / `pop_item_width`, `push_text_wrap_pos` /
`pop_text_wrap_pos`.

**Scrolling.** `get_scroll_x` / `_y`, `get_scroll_max_x` / `_y`,
`set_scroll_x` / `_y`, `set_scroll_here_x` / `_y`, `set_scroll_from_pos_x` /
`_y` and `scroll_to_item`, with eased versions: `set_scroll_x_smooth`,
`set_scroll_y_smooth`, `set_scroll_here_y_smooth`, `scroll_to_item_smooth`.
`get_window_overscroll()` gives the rubber-band stretch of touch scrolling.

**Columns.** `columns`, `next_column`, `get_column_index`,
`get_column_width` / `set_column_width`, `get_column_offset` /
`set_column_offset`, `get_columns_count`. Tables (§5) are the more capable
choice for new code.

**Clipping.** `push_clip_rect` / `pop_clip_rect`, `is_rect_visible`.

<!-- FNS:BEGIN vangui/src/core/window.rs vangui/src/core/layout.rs vangui/src/core/window_state.rs -->

<details><summary>Reference: all 143 functions</summary>

**`vangui::core::window`** · `Context`

| Function | What it does |
|---|---|
| `fn begin(name: &str) -> bool` | Begins a window. |
| `fn begin_with(name: &str, p_open: Option<&mut bool>, flags: WindowFlags) -> bool` | `begin` with every argument. |
| `fn end()` | Ends the current window. |
| `fn begin_child(str_id: &str) -> bool` | Child window (`size` 0 = fill available; negative = available minus). |
| `fn begin_child_with(str_id: &str, size: Vec2, child_flags: ChildFlags, flags: WindowFlags) -> bool` | `begin_child` with every argument. |
| `fn begin_child_id(id: Id, size: Vec2, child_flags: ChildFlags, flags: WindowFlags) -> bool` | Child window named by an ID. |
| `fn end_child()` |  |
| `fn get_window_width() -> f32` |  |
| `fn get_window_height() -> f32` |  |
| `fn get_window_pos() -> Vec2` |  |
| `fn get_window_size() -> Vec2` |  |
| `fn is_window_collapsed() -> bool` |  |
| `fn is_window_appearing() -> bool` |  |
| `fn is_window_focused() -> bool` | `is_window_focused` with the default arguments. |
| `fn is_window_focused_with(flags: FocusedFlags) -> bool` | `is_window_focused` with every argument. |
| `fn is_window_hovered() -> bool` | `is_window_hovered` with the default arguments. |
| `fn is_window_hovered_with(flags: HoveredFlags) -> bool` | `is_window_hovered` with every argument. |
| `fn set_window_focus()` |  |
| `fn set_window_focus_by_name(name: &str)` |  |
| `fn set_window_pos(pos: Vec2)` | `set_window_pos` with the default arguments. |
| `fn set_window_pos_with(pos: Vec2, cond: Cond)` | `set_window_pos` with every argument. |
| `fn set_window_size(size: Vec2)` | `set_window_size` with the default arguments. |
| `fn set_window_size_with(size: Vec2, cond: Cond)` | `set_window_size` with every argument. |
| `fn set_window_collapsed(collapsed: bool)` | `set_window_collapsed` with the default arguments. |
| `fn set_window_collapsed_with(collapsed: bool, cond: Cond)` | `set_window_collapsed` with every argument. |
| `fn set_window_pos_by_name(name: &str, pos: Vec2, cond: Cond)` |  |
| `fn set_window_size_by_name(name: &str, size: Vec2, cond: Cond)` |  |
| `fn set_window_collapsed_by_name(name: &str, collapsed: bool, cond: Cond)` |  |
| `fn set_window_font_scale(scale: f32)` | Text scale of the current window (0.1..10). |
| `fn set_next_window_pos(pos: Vec2, cond: Cond)` | Position of the next window; `pivot` (0.5, 0.5) centres it on `pos`. |
| `fn set_next_window_pos_with(pos: Vec2, cond: Cond, pivot: Vec2)` | `set_next_window_pos` with every argument. |
| `fn set_next_window_size(size: Vec2)` | `set_next_window_size` with the default arguments. |
| `fn set_next_window_size_with(size: Vec2, cond: Cond)` | `set_next_window_size` with every argument. |
| `fn set_next_window_collapsed(collapsed: bool)` | `set_next_window_collapsed` with the default arguments. |
| `fn set_next_window_collapsed_with(collapsed: bool, cond: Cond)` | `set_next_window_collapsed` with every argument. |
| `fn set_next_window_focus()` |  |
| `fn set_next_window_bg_alpha(alpha: f32)` |  |
| `fn set_next_window_content_size(size: Vec2)` |  |
| `fn set_next_window_size_constraints(mn: Vec2, mx: Vec2)` | Size limits (a negative min and max on an axis keeps the current size on it). |
| `fn set_next_window_size_constraints_with(mn: Vec2, mx: Vec2, callback: Option<crate::core::context::SizeCallback>)` | `set_next_window_size_constraints` with every argument. |
| `fn set_next_window_scroll(scroll: Vec2)` |  |
| `fn set_next_window_refresh_when_idle(interval: f32)` | Replays the window's last drawing while it is idle (not hovered, not focused, no `interval` elapsed), skipping its contents. |
| `fn set_next_window_refresh_when_idle_with(interval: f32, on_hover: bool, on_focus: bool)` | `set_next_window_refresh_when_idle` with every argument. |
| `fn get_scroll_x() -> f32` |  |
| `fn get_scroll_y() -> f32` |  |
| `fn get_scroll_max_x() -> f32` |  |
| `fn get_scroll_max_y() -> f32` |  |
| `fn set_scroll_x(x: f32)` |  |
| `fn set_scroll_y(y: f32)` |  |
| `fn set_scroll_from_pos_x(local_x: f32)` | `set_scroll_from_pos_x` with the default arguments. |
| `fn set_scroll_from_pos_x_with(local_x: f32, center_ratio: f32)` | `set_scroll_from_pos_x` with every argument. |
| `fn set_scroll_from_pos_y(local_y: f32)` | `set_scroll_from_pos_y` with the default arguments. |
| `fn set_scroll_from_pos_y_with(local_y: f32, center_ratio: f32)` | `set_scroll_from_pos_y` with every argument. |
| `fn set_scroll_here_x()` | `set_scroll_here_x` with the default arguments. |
| `fn set_scroll_here_x_with(center_ratio: f32)` | `set_scroll_here_x` with every argument. |
| `fn set_scroll_here_y()` | `set_scroll_here_y` with the default arguments. |
| `fn set_scroll_here_y_with(center_ratio: f32)` | `set_scroll_here_y` with every argument. |
| `fn set_scroll_x_smooth(x: f32)` |  |
| `fn set_scroll_y_smooth(y: f32)` |  |
| `fn set_scroll_here_y_smooth()` | `set_scroll_here_y_smooth` with the default arguments. |
| `fn set_scroll_here_y_smooth_with(center_ratio: f32)` | `set_scroll_here_y_smooth` with every argument. |
| `fn scroll_to_item()` | `scroll_to_item` with the default arguments. |
| `fn scroll_to_item_with(center_ratio: f32)` | `scroll_to_item` with every argument. |
| `fn scroll_to_item_smooth()` | `scroll_to_item_smooth` with the default arguments. |
| `fn scroll_to_item_smooth_with(center_ratio: f32)` | `scroll_to_item_smooth` with every argument. |
| `fn get_window_overscroll() -> Vec2` | Touch rubber-band offset of the current window. |

**`vangui::core::layout`** · `Context`

| Function | What it does |
|---|---|
| `fn set_active_id(id: Id, win: Option<WinIdx>)` | Makes `id` the active item (or clears it with `Id::NONE`). |
| `fn clear_active_id()` |  |
| `fn keep_alive_id(id: Id)` | Marks the active item as still alive this frame. |
| `fn mark_item_edited(_id: Id)` | Flags that the last item changed its value this frame. |
| `fn active_id() -> Id` |  |
| `fn hovered_id() -> Id` |  |
| `fn get_content_region_avail() -> Vec2` |  |
| `fn get_content_region_max() -> Vec2` |  |
| `fn get_window_content_region_min() -> Vec2` |  |
| `fn get_window_content_region_max() -> Vec2` |  |
| `fn get_cursor_pos() -> Vec2` |  |
| `fn get_cursor_pos_x() -> f32` |  |
| `fn get_cursor_pos_y() -> f32` |  |
| `fn get_cursor_start_pos() -> Vec2` |  |
| `fn get_cursor_screen_pos() -> Vec2` |  |
| `fn set_cursor_pos(pos: Vec2)` |  |
| `fn set_cursor_pos_x(x: f32)` |  |
| `fn set_cursor_pos_y(y: f32)` |  |
| `fn set_cursor_screen_pos(pos: Vec2)` |  |
| `fn set_next_item_width(width: f32)` |  |
| `fn push_item_width(w: f32)` |  |
| `fn pop_item_width()` |  |
| `fn calc_item_width() -> f32` | Width of the next item (consumes `set_next_item_width`). |
| `fn calc_text_size(text: &str) -> Vec2` | Text size with the current font; `hide_after_double_hash` cuts "##..." and the width is rounded up. |
| `fn calc_text_size_with(text: &str, hide_after_double_hash: bool, wrap_width: f32) -> Vec2` | `calc_text_size` with every argument. |
| `fn item_size(size: Vec2, text_baseline_y: f32)` | Registers an item's size and advances the layout cursor. |
| `fn item_size_framed(size: Vec2)` | `item_size` for framed widgets: text on the same line aligns with the frame's label. |
| `fn same_line()` | Next item on the same line (offset from the line start, or after the previous item with `spacing`; negative spacing = style item spacing). |
| `fn same_line_with(offset_from_start: f32, spacing_w: f32)` | `same_line` with every argument. |
| `fn new_line()` |  |
| `fn spacing()` |  |
| `fn dummy(size: Vec2)` |  |
| `fn align_text_to_frame_padding()` |  |
| `fn indent()` | Indents by `indent_w` (0 = style.indent_spacing). |
| `fn indent_with(indent_w: f32)` | `indent` with every argument. |
| `fn unindent()` | `unindent` with the default arguments. |
| `fn unindent_with(indent_w: f32)` | `unindent` with every argument. |
| `fn separator()` |  |
| `fn begin_group()` |  |
| `fn end_group()` |  |
| `fn is_clipped(bb: Rect) -> bool` | True if the rectangle is fully outside the current window's clip rect. |
| `fn item_add(id: Id, bb: Rect) -> bool` | Registers an item for interaction; returns true if it is hovered. |
| `fn id_conflict_count() -> u32` | Number of ID conflicts seen this frame (debug builds). |
| `fn button_behavior(bb: Rect, id: Id, flags: ButtonFlags) -> (bool, bool, bool)` | Standard button behaviour. |
| `fn columns()` | Starts (count > 1) or ends (count <= 1) a legacy column set. |
| `fn columns_with(count: i32, id: Option<&str>, border: bool)` | `columns` with every argument. |
| `fn next_column()` |  |
| `fn get_columns_count() -> i32` |  |
| `fn get_column_index() -> i32` |  |
| `fn get_column_width() -> f32` | `get_column_width` with the default arguments. |
| `fn get_column_width_with(column_index: i32) -> f32` | `get_column_width` with every argument. |
| `fn set_column_width(column_index: i32, width: f32)` |  |
| `fn get_column_offset() -> f32` | `get_column_offset` with the default arguments. |
| `fn get_column_offset_with(column_index: i32) -> f32` | `get_column_offset` with every argument. |
| `fn set_column_offset(column_index: i32, offset_x: f32)` |  |
| `fn push_clip_rect(clip_min: Vec2, clip_max: Vec2)` | `push_clip_rect` with the default arguments. |
| `fn push_clip_rect_with(clip_min: Vec2, clip_max: Vec2, intersect_with_current: bool)` | `push_clip_rect` with every argument. |
| `fn pop_clip_rect()` |  |
| `fn push_text_wrap_pos()` | Wrap text at `wrap_pos_x` (window-local; 0 = content edge, < 0 = off). |
| `fn push_text_wrap_pos_with(wrap_pos_x: f32)` | `push_text_wrap_pos` with every argument. |
| `fn pop_text_wrap_pos()` |  |
| `fn push_item_flag(option: u32, enabled: bool)` | Pushes an item flag (`ITEM_FLAG_*`); the innermost push of a bit wins. |
| `fn pop_item_flag()` |  |
| `fn begin_disabled()` | Items until `end_disabled()` are greyed out and ignore input. |
| `fn begin_disabled_with(disabled: bool)` | `begin_disabled` with every argument. |
| `fn end_disabled()` |  |
| `fn push_button_repeat(repeat: bool)` |  |
| `fn pop_button_repeat()` |  |
| `fn get_text_line_height() -> f32` |  |
| `fn get_text_line_height_with_spacing() -> f32` |  |
| `fn get_frame_height() -> f32` |  |
| `fn get_frame_height_with_spacing() -> f32` |  |

**`vangui::core::window_state`** · `WinIdx`

| Function | What it does |
|---|---|
| `fn get() -> usize` |  |

**`vangui::core::window_state`**

| Function | What it does |
|---|---|
| `fn is_popup_kind(k: WindowKind) -> bool` | Popups, modals, menus, combos and tooltips. |
| `fn apply_window_settings(w: &mut Window, s: &WindowSettings)` | Applies saved settings to a window. |

**`vangui::core::window_state`** · `Columns`

| Function | What it does |
|---|---|
| `fn setup(n: i32, x_start: f32, x_end: f32, show_border: bool)` |  |

**`vangui::core::window_state`** · `DebugLog`

| Function | What it does |
|---|---|
| `fn add(line: String)` |  |

</details>
<!-- FNS:END -->

---

## 3. Widgets

The everyday controls. Each one draws itself and returns whether the user
changed or activated it this frame.

```rust
ctx.text("Settings");
if ctx.button("Apply") { apply(); }
ctx.checkbox("V-Sync", &mut vsync);
ctx.slider_float("Volume", &mut volume, 0.0, 1.0);
ctx.slider_float_with("Gain", &mut gain, 0.0, 2.0, "%.2f", SliderFlags::LOGARITHMIC);
ctx.input_text("Name", &mut name);
```

**Text.** `text`, `text_colored`, `text_disabled`, `text_wrapped`,
`text_unformatted`, `label_text`, `bullet_text`, `bullet`, `text_link`,
`text_link_open_url`, and `value_bool` / `value_i32` / `value_u32` /
`value_f32`. The text calls take any string, so `ui.text(format!("{n} items"))`
needs no `&`; `text_fmt(format_args!(...))` formats without allocating.

**Buttons and toggles.** `button(label)` / `button_with(label, size)`, `small_button`,
`invisible_button(id, size, ButtonFlags)`, `arrow_button`, `image_button`,
`color_button`, `checkbox`, `checkbox_flags`, `radio_button`, `toggle`,
`toggle_ex`, `progress_bar`, `image`, `image_with_bg`.

**Sliders.** `slider_float`, `slider_float2` / `3` / `4`, `slider_int`,
`slider_int2` / `3` / `4`, `slider_angle`, `vslider_float`, `vslider_int`,
`slider_scalar` (every integer type, `f32` and `f64`), `slider_scalar_n`,
`vslider_scalar`, `knob`, `knob_int`. Each takes a display format and
`SliderFlags` (`LOGARITHMIC`, `ALWAYS_CLAMP`, `WRAP_AROUND`, `NO_INPUT`,
`NO_ROUND_TO_FORMAT`, `CLAMP_ON_INPUT`, …).

**Drags.** `drag_float`, `drag_float2` / `3` / `4`, `drag_float_range2`,
`drag_int`, `drag_int2` / `3` / `4`, `drag_int_range2`, `drag_double`,
`drag_scalar`, `drag_scalar_n`.

**Text input.** `input_text` (edits a `String`), `input_text_multiline`,
`input_text_with_hint`, `input_text_with_callback` (an
`InputTextCallbackData` per event), `input_float`, `input_float2` / `3` /
`4`, `input_int`, `input_int2` / `3` / `4`, `input_double`, `input_scalar`,
`input_scalar_n`. `InputTextFlags` includes `CALLBACK_RESIZE`, `WORD_WRAP`,
`ELIDE_LEFT`, `CTRL_ENTER_FOR_NEW_LINE`, `ALWAYS_OVERWRITE` and
`CHARS_SCIENTIFIC`.

**Combos and lists.** `begin_combo` / `end_combo`, `combo` (from a slice, a
zero-separated string or a getter), `begin_list_box` / `end_list_box`,
`list_box`, `selectable` (`SelectableFlags`).

**Trees.** `tree_node`, `tree_node_ex`, `tree_node_ptr`, `tree_push`,
`tree_pop`, `collapsing_header`, `set_next_item_open(open, Cond)`,
`get_tree_node_to_label_spacing`. `TreeNodeFlags` includes
`SPAN_AVAIL_WIDTH`, `SPAN_ALL_COLUMNS`, `DRAW_LINES_FULL` and
`DRAW_LINES_TO_NODES`.

**Colour.** `color_edit3`, `color_edit4`, `color_picker3`, `color_picker4`
(with a reference colour), `color_button`, `set_color_edit_options`, the
conversions `color_convert_rgb_to_hsv`, `color_convert_hsv_to_rgb`,
`color_convert_rgb_to_hsl`, `color_convert_hsl_to_rgb`, and `get_color_u32`.

**Plots.** `plot_lines`, `plot_histogram`.

**Built-in extras.** `splitter`, `begin_toolbar` / `end_toolbar`,
`toolbar_button`, `toolbar_separator`, `begin_status_bar` /
`end_status_bar`, `status_bar_text`, `status_bar_separator`,
`breadcrumb_item`, `pagination`, `avatar`, `avatar_image`, `begin_card` /
`end_card`, `accordion`, `badge`, `badge_overlay`, and the drawn icons
(`icon_arrow_*`, `icon_chevron_*`, `icon_close`, `icon_plus`, `icon_check`,
`icon_search`, `icon_gear`, …) with `icon_button`.

<!-- FNS:BEGIN vangui/src/widgets/text.rs vangui/src/widgets/button.rs vangui/src/widgets/checkbox.rs vangui/src/widgets/slider.rs vangui/src/widgets/knob.rs vangui/src/widgets/input_text.rs vangui/src/widgets/combo.rs vangui/src/widgets/tree.rs vangui/src/widgets/color_picker.rs vangui/src/widgets/misc.rs vangui/src/widgets/progress.rs vangui/src/widgets/extras.rs vangui/src/widgets/toolbar.rs -->

<details><summary>Reference: all 221 functions</summary>

**`vangui::widgets::text`** · `Context`

| Function | What it does |
|---|---|
| `fn text(s: impl AsRef<str>)` | Text (no formatting is applied; see `crate::text!`). |
| `fn text_unformatted(s: &str)` | Same as `Context::text` (the C++ `text_unformatted`). |
| `fn text_colored(col: Color, s: impl AsRef<str>)` |  |
| `fn text_disabled(s: impl AsRef<str>)` |  |
| `fn text_wrapped(s: impl AsRef<str>)` | Text wrapped at the content edge (or the pushed wrap position). |
| `fn label_text(label: &str, value: impl AsRef<str>)` | Value text in an item-width box, label on the right (like an input). |
| `fn bullet_text(value: impl AsRef<str>)` | Text with a bullet in front. |
| `fn bullet()` | A bullet; the next item continues on the same line. |
| `fn separator_text(label: impl AsRef<str>)` | Separator with a text label on the left. |
| `fn value_bool(prefix: &str, b: bool)` |  |
| `fn value_i32(prefix: &str, v: i32)` |  |
| `fn value_u32(prefix: &str, v: u32)` |  |
| `fn value_f32(prefix: &str, v: f32)` | `prefix: value` with 3 decimals (the C++ default "%.3f"). |
| `fn value_f32_fmt(prefix: &str, v: f32, fmt: &str)` | `prefix: value` with a printf format for the value (`value(prefix, f32, fmt)`); a format without `%` means "%.3f". |
| `fn text_link(label: &str) -> bool` | Clickable text; returns true when clicked. |
| `fn text_link_open_url(label: &str) -> bool` | `text_link` that calls the open-URL handler when clicked. |
| `fn text_link_open_url_with(label: &str, url: &str) -> bool` | `text_link_open_url` with every argument. |
| `fn set_open_url_handler(f: Option<crate::core::context::TextFn>)` | Handler for `text_link_open_url` (e.g. |
| `fn log_text(s: &str)` | Adds a line to the active capture (bounded at 8 MB). |
| `fn log_to_buffer(auto_open_depth: i32)` | Starts capturing into the log buffer (`depth`: tree nodes opened while logging). |
| `fn log_to_clipboard(depth: i32)` |  |
| `fn log_to_file(depth: i32)` | Capture to a file (`None` = Config::log_filename or "vangui_log.txt"). |
| `fn log_to_file_with(depth: i32, path: Option<&str>)` | `log_to_file` with every argument. |
| `fn log_to_tty(depth: i32)` | Capture to stdout. |
| `fn log_finish()` | Ends the capture and delivers it. |
| `fn get_log_buffer() -> &str` |  |

**`vangui::widgets::button`** · `Context`

| Function | What it does |
|---|---|
| `fn button(label: &str) -> bool` | Button; `size` 0 on an axis = fit the label. |
| `fn button_with(label: &str, size: Vec2) -> bool` | `button` with every argument. |
| `fn small_button(label: &str) -> bool` | Button without vertical padding (fits in text lines). |
| `fn invisible_button(str_id: &str, size: Vec2, flags: ButtonFlags) -> bool` | Invisible hit area (at least 1×1). |

**`vangui::widgets::checkbox`** · `Context`

| Function | What it does |
|---|---|
| `fn checkbox(label: &str, v: &mut bool) -> bool` | Checkbox bound to `v`; returns true when toggled. |
| `fn checkbox_flags(label: &str, flags: &mut u32, flags_value: u32) -> bool` | Checkbox for the bits `flags_value` of `flags` (all set = checked). |
| `fn radio_button(label: &str, active: bool) -> bool` | Radio button showing `active`; returns true when clicked. |
| `fn radio_button_value(label: &str, v: &mut i32, v_button: i32) -> bool` | Radio button that sets `*v = v_button` when clicked. |

**`vangui::widgets::slider`** · `Context`

| Function | What it does |
|---|---|
| `fn slider_float(label: &str, v: &mut f32, v_min: f32, v_max: f32) -> bool` | Horizontal float slider (C++ default format "%.3f"). |
| `fn slider_float_with(label: &str, v: &mut f32, v_min: f32, v_max: f32, format: &str, flags: SliderFlags) -> bool` | `slider_float` with every argument. |
| `fn slider_int(label: &str, v: &mut i32, v_min: i32, v_max: i32) -> bool` | Horizontal integer slider (C++ default format "%d"). |
| `fn slider_int_with(label: &str, v: &mut i32, v_min: i32, v_max: i32, format: &str, flags: SliderFlags) -> bool` | `slider_int` with every argument. |
| `fn slider_float_ex(label: &str, v: &mut f32, v_min: f32, v_max: f32, format: &str, flags: SliderFlags) -> bool` | Same as `Context::slider_float` (the C++ `_ex` spelling). |
| `fn slider_int_ex(label: &str, v: &mut i32, v_min: i32, v_max: i32, format: &str, flags: SliderFlags) -> bool` |  |
| `fn slider_double(label: &str, v: &mut f64, v_min: f64, v_max: f64, format: &str, flags: SliderFlags) -> bool` |  |
| `fn slider_float2(label: &str, v: &mut [f32; 2], mn: f32, mx: f32) -> bool` | `slider_float2` with the default arguments. |
| `fn slider_float2_with(label: &str, v: &mut [f32; 2], mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool` | `slider_float2` with every argument. |
| `fn slider_float3(label: &str, v: &mut [f32; 3], mn: f32, mx: f32) -> bool` | `slider_float3` with the default arguments. |
| `fn slider_float3_with(label: &str, v: &mut [f32; 3], mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool` | `slider_float3` with every argument. |
| `fn slider_float4(label: &str, v: &mut [f32; 4], mn: f32, mx: f32) -> bool` | `slider_float4` with the default arguments. |
| `fn slider_float4_with(label: &str, v: &mut [f32; 4], mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool` | `slider_float4` with every argument. |
| `fn slider_int2(label: &str, v: &mut [i32; 2], mn: i32, mx: i32) -> bool` | `slider_int2` with the default arguments. |
| `fn slider_int2_with(label: &str, v: &mut [i32; 2], mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool` | `slider_int2` with every argument. |
| `fn slider_int3(label: &str, v: &mut [i32; 3], mn: i32, mx: i32) -> bool` | `slider_int3` with the default arguments. |
| `fn slider_int3_with(label: &str, v: &mut [i32; 3], mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool` | `slider_int3` with every argument. |
| `fn slider_int4(label: &str, v: &mut [i32; 4], mn: i32, mx: i32) -> bool` | `slider_int4` with the default arguments. |
| `fn slider_int4_with(label: &str, v: &mut [i32; 4], mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool` | `slider_int4` with every argument. |
| `fn slider_angle(label: &str, v_rad: &mut f32) -> bool` | Angle slider: the value is in radians, shown in degrees (format "" = "%.0f deg"; C++ defaults -360..360). |
| `fn slider_angle_with(label: &str, v_rad: &mut f32, deg_min: f32, deg_max: f32, format: &str, flags: SliderFlags) -> bool` | `slider_angle` with every argument. |
| `fn vslider_float(label: &str, size: Vec2, v: &mut f32, v_min: f32, v_max: f32) -> bool` | Vertical float slider of the given size. |
| `fn vslider_float_with(label: &str, size: Vec2, v: &mut f32, v_min: f32, v_max: f32, format: &str, flags: SliderFlags) -> bool` | `vslider_float` with every argument. |
| `fn vslider_int(label: &str, size: Vec2, v: &mut i32, v_min: i32, v_max: i32) -> bool` | `vslider_int` with the default arguments. |
| `fn vslider_int_with(label: &str, size: Vec2, v: &mut i32, v_min: i32, v_max: i32, format: &str, flags: SliderFlags) -> bool` | `vslider_int` with every argument. |
| `fn slider_scalar<T: Scalar>(label: &str, v: &mut T, v_min: T, v_max: T) -> bool` | Slider for any numeric type (`slider_scalar`); format "" = the type's default. |
| `fn slider_scalar_with<T: Scalar>(label: &str, v: &mut T, v_min: T, v_max: T, format: &str, flags: SliderFlags) -> bool` | `slider_scalar` with every argument. |
| `fn vslider_scalar<T: Scalar>(label: &str, size: Vec2, v: &mut T, v_min: T, v_max: T) -> bool` | `vslider_scalar` with the default arguments. |
| `fn vslider_scalar_with<T: Scalar>(label: &str, size: Vec2, v: &mut T, v_min: T, v_max: T, format: &str, flags: SliderFlags) -> bool` | `vslider_scalar` with every argument. |
| `fn slider_scalar_n<T: Scalar>(label: &str, v: &mut [T], v_min: T, v_max: T) -> bool` | Several values side by side (`slider_scalar_n`): each slider takes an equal share of what is left of the line. |
| `fn slider_scalar_n_with<T: Scalar>(label: &str, v: &mut [T], v_min: T, v_max: T, format: &str, flags: SliderFlags) -> bool` | `slider_scalar_n` with every argument. |
| `fn drag_scalar<T: Scalar>(label: &str, v: &mut T) -> bool` | Drag for any numeric type (`drag_scalar`): `None` bounds are 0. |
| `fn drag_scalar_with<T: Scalar>(label: &str, v: &mut T, speed: f32, v_min: Option<T>, v_max: Option<T>, format: &str, flags: SliderFlags) -> bool` | `drag_scalar` with every argument. |
| `fn drag_float(label: &str, v: &mut f32) -> bool` | Float drag (C++ defaults: speed 1, no range, "%.3f"). |
| `fn drag_float_with(label: &str, v: &mut f32, speed: f32, v_min: f32, v_max: f32, format: &str, flags: SliderFlags) -> bool` | `drag_float` with every argument. |
| `fn drag_int(label: &str, v: &mut i32) -> bool` | `drag_int` with the default arguments. |
| `fn drag_int_with(label: &str, v: &mut i32, speed: f32, v_min: i32, v_max: i32, format: &str, flags: SliderFlags) -> bool` | `drag_int` with every argument. |
| `fn drag_double(label: &str, v: &mut f64) -> bool` | `drag_double` with the default arguments. |
| `fn drag_double_with(label: &str, v: &mut f64, speed: f32, v_min: f64, v_max: f64, format: &str, flags: SliderFlags) -> bool` | `drag_double` with every argument. |
| `fn drag_float2(label: &str, v: &mut [f32; 2]) -> bool` | `drag_float2` with the default arguments. |
| `fn drag_float2_with(label: &str, v: &mut [f32; 2], s: f32, mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool` | `drag_float2` with every argument. |
| `fn drag_float3(label: &str, v: &mut [f32; 3]) -> bool` | `drag_float3` with the default arguments. |
| `fn drag_float3_with(label: &str, v: &mut [f32; 3], s: f32, mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool` | `drag_float3` with every argument. |
| `fn drag_float4(label: &str, v: &mut [f32; 4]) -> bool` | `drag_float4` with the default arguments. |
| `fn drag_float4_with(label: &str, v: &mut [f32; 4], s: f32, mn: f32, mx: f32, format: &str, flags: SliderFlags) -> bool` | `drag_float4` with every argument. |
| `fn drag_int2(label: &str, v: &mut [i32; 2]) -> bool` | `drag_int2` with the default arguments. |
| `fn drag_int2_with(label: &str, v: &mut [i32; 2], s: f32, mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool` | `drag_int2` with every argument. |
| `fn drag_int3(label: &str, v: &mut [i32; 3]) -> bool` | `drag_int3` with the default arguments. |
| `fn drag_int3_with(label: &str, v: &mut [i32; 3], s: f32, mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool` | `drag_int3` with every argument. |
| `fn drag_int4(label: &str, v: &mut [i32; 4]) -> bool` | `drag_int4` with the default arguments. |
| `fn drag_int4_with(label: &str, v: &mut [i32; 4], s: f32, mn: i32, mx: i32, format: &str, flags: SliderFlags) -> bool` | `drag_int4` with every argument. |
| `fn drag_scalar_n<T: Scalar>(label: &str, v: &mut [T]) -> bool` | Several drags side by side (`drag_scalar_n`). |
| `fn drag_scalar_n_with<T: Scalar>(label: &str, v: &mut [T], speed: f32, v_min: Option<T>, v_max: Option<T>, format: &str, flags: SliderFlags) -> bool` | `drag_scalar_n` with every argument. |
| `fn drag_float_range2(label: &str, v_lo: &mut f32, v_hi: &mut f32) -> bool` | Two drags editing a range: `lo` cannot pass `hi` (C++ formats default to "%.3f"; `format_max` "" = `format`). |
| `fn drag_float_range2_with(label: &str, v_lo: &mut f32, v_hi: &mut f32, speed: f32, mn: f32, mx: f32, format: &str, format_max: &str, flags: SliderFlags) -> bool` | `drag_float_range2` with every argument. |
| `fn drag_int_range2(label: &str, v_lo: &mut i32, v_hi: &mut i32) -> bool` | Integer range (C++ format default "%d"). |
| `fn drag_int_range2_with(label: &str, v_lo: &mut i32, v_hi: &mut i32, speed: f32, mn: i32, mx: i32, format: &str, format_max: &str, flags: SliderFlags) -> bool` | `drag_int_range2` with every argument. |

**`vangui::widgets::knob`** · `Context`

| Function | What it does |
|---|---|
| `fn knob(label: &str, value: &mut f32, v_min: f32, v_max: f32) -> bool` | Rotary knob (radius_px <= 0 = the frame height; C++ default 24). |
| `fn knob_with(label: &str, value: &mut f32, v_min: f32, v_max: f32, radius_px: f32) -> bool` | `knob` with every argument. |
| `fn knob_int(label: &str, value: &mut i32, v_min: i32, v_max: i32) -> bool` | Knob over integers (rounded to the nearest). |
| `fn knob_int_with(label: &str, value: &mut i32, v_min: i32, v_max: i32, radius_px: f32) -> bool` | `knob_int` with every argument. |

**`vangui::widgets::input_text`** · `InputTextCallbackData`

| Function | What it does |
|---|---|
| `fn text() -> &str` |  |
| `fn text_len() -> i32` |  |
| `fn delete_chars(pos: i32, bytes_count: i32)` | Removes `bytes_count` bytes at `pos` (clamped; a cut inside a UTF-8 sequence is widened to whole characters). |
| `fn insert_chars(pos: i32, text: &str)` | Inserts `text` at `pos` (clamped to the text and to a character boundary). |
| `fn select_all()` |  |
| `fn clear_selection()` |  |
| `fn has_selection() -> bool` |  |

**`vangui::widgets::input_text`** · `Context`

| Function | What it does |
|---|---|
| `fn set_ime_input_pos(pos: Vec2)` | Where the platform should place an IME candidate window (`set_ime_input_pos`). |
| `fn get_ime_input_pos() -> Vec2` |  |
| `fn input_text(label: &str, buf: &mut String) -> bool` | Single-line text field; true when the text changed (or, with `ENTER_RETURNS_TRUE`, when Enter was pressed). |
| `fn input_text_with(label: &str, buf: &mut String, flags: InputTextFlags) -> bool` | `input_text` with every argument. |
| `fn input_text_with_callback(label: &str, buf: &mut String, flags: InputTextFlags, callback: InputTextCallback<'_>) -> bool` | Text field with an edit callback. |
| `fn input_text_multiline(label: &str, buf: &mut String) -> bool` | Multi-line text field (`size` 0 = item width x 8 lines). |
| `fn input_text_multiline_with(label: &str, buf: &mut String, size: Vec2, flags: InputTextFlags) -> bool` | `input_text_multiline` with every argument. |
| `fn input_text_multiline_with_callback(label: &str, buf: &mut String, size: Vec2, flags: InputTextFlags, callback: InputTextCallback<'_>) -> bool` |  |
| `fn input_text_with_hint(label: &str, hint: &str, buf: &mut String) -> bool` | Text field showing `hint` (greyed) while empty. |
| `fn input_text_with_hint_with(label: &str, hint: &str, buf: &mut String, flags: InputTextFlags) -> bool` | `input_text_with_hint` with every argument. |
| `fn input_text_with_hint_and_callback(label: &str, hint: &str, buf: &mut String, flags: InputTextFlags, callback: InputTextCallback<'_>) -> bool` |  |
| `fn input_float(label: &str, v: &mut f32) -> bool` | Float field with optional -/+ step buttons (C++ defaults: step 0, format "%.3f"). |
| `fn input_float_with(label: &str, v: &mut f32, step: f32, step_fast: f32, format: &str, flags: InputTextFlags) -> bool` | `input_float` with every argument. |
| `fn input_double(label: &str, v: &mut f64) -> bool` | Double field (C++ default format "%.6f"). |
| `fn input_double_with(label: &str, v: &mut f64, step: f64, step_fast: f64, format: &str, flags: InputTextFlags) -> bool` | `input_double` with every argument. |
| `fn input_int(label: &str, v: &mut i32) -> bool` | Integer field (C++ defaults: step 1, step_fast 100; hexadecimal shows "%08X"). |
| `fn input_int_with(label: &str, v: &mut i32, step: i32, step_fast: i32, flags: InputTextFlags) -> bool` | `input_int` with every argument. |
| `fn input_scalar<T: Scalar>(label: &str, v: &mut T) -> bool` | Any numeric type (`input_scalar`); `step` 0 hides the buttons. |
| `fn input_scalar_with<T: Scalar>(label: &str, v: &mut T, step: Option<T>, step_fast: Option<T>, format: &str, flags: InputTextFlags) -> bool` | `input_scalar` with every argument. |
| `fn input_float2(label: &str, v: &mut [f32; 2]) -> bool` | `input_float2` with the default arguments. |
| `fn input_float2_with(label: &str, v: &mut [f32; 2], format: &str, flags: InputTextFlags) -> bool` | `input_float2` with every argument. |
| `fn input_float3(label: &str, v: &mut [f32; 3]) -> bool` | `input_float3` with the default arguments. |
| `fn input_float3_with(label: &str, v: &mut [f32; 3], format: &str, flags: InputTextFlags) -> bool` | `input_float3` with every argument. |
| `fn input_float4(label: &str, v: &mut [f32; 4]) -> bool` | `input_float4` with the default arguments. |
| `fn input_float4_with(label: &str, v: &mut [f32; 4], format: &str, flags: InputTextFlags) -> bool` | `input_float4` with every argument. |
| `fn input_int2(label: &str, v: &mut [i32; 2]) -> bool` | `input_int2` with the default arguments. |
| `fn input_int2_with(label: &str, v: &mut [i32; 2], flags: InputTextFlags) -> bool` | `input_int2` with every argument. |
| `fn input_int3(label: &str, v: &mut [i32; 3]) -> bool` | `input_int3` with the default arguments. |
| `fn input_int3_with(label: &str, v: &mut [i32; 3], flags: InputTextFlags) -> bool` | `input_int3` with every argument. |
| `fn input_int4(label: &str, v: &mut [i32; 4]) -> bool` | `input_int4` with the default arguments. |
| `fn input_int4_with(label: &str, v: &mut [i32; 4], flags: InputTextFlags) -> bool` | `input_int4` with every argument. |
| `fn input_scalar_n<T: Scalar>(label: &str, v: &mut [T]) -> bool` | Several values of one type side by side (`input_scalar_n`): each field takes an equal share of what is left of the line. |
| `fn input_scalar_n_with<T: Scalar>(label: &str, v: &mut [T], step: Option<T>, step_fast: Option<T>, format: &str, flags: InputTextFlags) -> bool` | `input_scalar_n` with every argument. |

**`vangui::widgets::combo`** · `Context`

| Function | What it does |
|---|---|
| `fn selectable(label: &str) -> bool` | A full-width highlightable line; true when clicked. |
| `fn selectable_with(label: &str, selected: bool, flags: SelectableFlags, size: Vec2) -> bool` | `selectable` with every argument. |
| `fn selectable_toggle(label: &str, p_selected: &mut bool, flags: SelectableFlags, size: Vec2) -> bool` | Selectable that toggles `*p_selected` when clicked. |
| `fn begin_combo(label: &str, preview: &str) -> bool` | Combo frame showing `preview`; true while its popup is open (fill it, then call `Context::end_combo`). |
| `fn begin_combo_with(label: &str, preview: &str, flags: ComboFlags) -> bool` | `begin_combo` with every argument. |
| `fn end_combo()` | Ends the popup of a `Context::begin_combo` that returned true. |
| `fn combo(label: &str, current_item: &mut i32, items: &[&str]) -> bool` | Combo over a list of strings; true when the selection changed (`popup_max_height` = visible items, -1 = default). |
| `fn combo_with(label: &str, current_item: &mut i32, items: &[&str], popup_max_height: i32) -> bool` | `combo` with every argument. |
| `fn combo_with_getter<'a>(label: &str, current_item: &mut i32, getter: &dyn Fn(i32) -> Option<&'a str>, items_count: i32, popup_max_height: i32) -> bool` | Combo whose items come from a function (the C++ getter + user data); rows are clipped, so huge lists are cheap. |
| `fn begin_list_box(label: &str) -> bool` | A framed scrolling region for selectables; call `Context::end_list_box` only when it returns true. |
| `fn begin_list_box_with(label: &str, size: Vec2) -> bool` | `begin_list_box` with every argument. |
| `fn end_list_box()` |  |
| `fn list_box(label: &str, current_item: &mut i32, items: &[&str]) -> bool` | List box over a list of strings (`height_items` -1 = up to 7 rows). |
| `fn list_box_with(label: &str, current_item: &mut i32, items: &[&str], height_items: i32) -> bool` | `list_box` with every argument. |
| `fn list_box_with_getter<'a>(label: &str, current_item: &mut i32, getter: &dyn Fn(i32) -> Option<&'a str>, items_count: i32, height_items: i32) -> bool` | List box whose items come from a function; rows are clipped. |

**`vangui::widgets::tree`** · `Context`

| Function | What it does |
|---|---|
| `fn set_state_storage(storage: Option<StateStorage>) -> Option<StateStorage>` | Redirects tree-node open state to `storage` (None = the context's own). |
| `fn get_state_storage() -> &mut StateStorage` | The storage tree nodes use (the user's one when set). |
| `fn set_next_item_storage_id(id: Id)` | Uses `id` (instead of the node's own ID) as the open-state key of the next node. |
| `fn tree_node_get_open(id: Id) -> bool` |  |
| `fn tree_node_set_open(id: Id, open: bool)` |  |
| `fn set_next_item_open(is_open: bool, cond: Cond)` | Opens / closes the next tree node or collapsing header. |
| `fn tree_push(str_id: &str)` | Indents and pushes `str_id` (a tree level without a node). |
| `fn tree_push_id(id: Id)` |  |
| `fn tree_pop()` | Closes a level opened by a tree node (or `tree_push`), drawing its hierarchy line. |
| `fn tree_node(label: &str) -> bool` | A tree node; when it returns true, emit the children then call `Context::tree_pop`. |
| `fn tree_node_with(label: &str, flags: TreeNodeFlags) -> bool` | `tree_node` with every argument. |
| `fn tree_node_fmt(str_id: &str, label: &str) -> bool` | Tree node showing `label` under the stable id `str_id` (`tree_node_fmt`, the 1.x printf form: the label becomes "label###str_id", so it can change... |
| `fn tree_node_ex_fmt(str_id: &str, flags: TreeNodeFlags, label: &str) -> bool` | `Context::tree_node_fmt` with flags (`tree_node_ex_fmt`). |
| `fn tree_node_ex(label: &str, flags: TreeNodeFlags) -> bool` |  |
| `fn tree_node_ptr(ptr_id: usize, flags: TreeNodeFlags, text: &str) -> bool` | A tree node whose ID is `ptr_id` and whose shown text is `text` (the C++ `tree_node_ptr(ptr, fmt, ...)`; format with `format!`). |
| `fn collapsing_header(label: &str) -> bool` | A framed node that does not push (no `tree_pop` needed). |
| `fn collapsing_header_with(label: &str, flags: TreeNodeFlags) -> bool` | `collapsing_header` with every argument. |
| `fn collapsing_header_closable(label: &str, p_visible: &mut bool, flags: TreeNodeFlags) -> bool` | A collapsing header with a close button that clears `*p_visible`. |

**`vangui::widgets::color_picker`** · `Context`

| Function | What it does |
|---|---|
| `fn set_color_edit_options(flags: ColorEditFlags)` | The flags the colour widgets use for groups the caller leaves empty. |
| `fn color_edit_options() -> ColorEditFlags` |  |
| `fn color_button(desc_id: &str, col: &[f32; 4], flags: ColorEditFlags) -> bool` | A colour swatch button; true when clicked. |
| `fn color_button_with(desc_id: &str, col: &[f32; 4], flags: ColorEditFlags, size: Vec2) -> bool` | `color_button` with every argument. |
| `fn color_picker4(label: &str, col: &mut [f32; 4]) -> bool` | Full picker for RGBA; `ref_col` shows the original colour (click to restore). |
| `fn color_picker4_with(label: &str, col: &mut [f32; 4], flags: ColorEditFlags, ref_col: Option<&[f32; 4]>) -> bool` | `color_picker4` with every argument. |
| `fn color_picker3(label: &str, col: &mut [f32; 3]) -> bool` | Full picker for RGB. |
| `fn color_picker3_with(label: &str, col: &mut [f32; 3], flags: ColorEditFlags) -> bool` | `color_picker3` with every argument. |
| `fn color_edit3(label: &str, col: &mut [f32; 3]) -> bool` | RGB fields + swatch. |
| `fn color_edit3_with(label: &str, col: &mut [f32; 3], flags: ColorEditFlags) -> bool` | `color_edit3` with every argument. |
| `fn color_edit4(label: &str, col: &mut [f32; 4]) -> bool` | RGBA fields + swatch. |
| `fn color_edit4_with(label: &str, col: &mut [f32; 4], flags: ColorEditFlags) -> bool` | `color_edit4` with every argument. |

**`vangui::widgets::misc`** · `Context`

| Function | What it does |
|---|---|
| `fn arrow_button(str_id: &str, dir: Dir) -> bool` | A square button with an arrow; true when clicked. |
| `fn plot_lines(label: &str, values: &[f32])` | A line graph of `values` starting at `values_offset` (scales `PLOT_AUTO_SCALE` = from the data; size 0 = item width x 3 lines). |
| `fn plot_lines_with(label: &str, values: &[f32], values_offset: i32, overlay: &str, scale_min: f32, scale_max: f32, graph_size: Vec2)` | `plot_lines` with every argument. |
| `fn plot_histogram(label: &str, values: &[f32])` | A histogram of `values` (see `Context::plot_lines`). |
| `fn plot_histogram_with(label: &str, values: &[f32], values_offset: i32, overlay: &str, scale_min: f32, scale_max: f32, graph_size: Vec2)` | `plot_histogram` with every argument. |
| `fn image(tex: TextureId, size: Vec2)` | A textured rectangle at the cursor (`tint` with zero alpha = white). |
| `fn image_with(tex: TextureId, size: Vec2, uv0: Vec2, uv1: Vec2, tint: Color)` | `image` with every argument. |
| `fn image_button(str_id: &str, tex: TextureId, size: Vec2) -> bool` | An image inside a button frame; true when clicked. |
| `fn image_button_with(str_id: &str, tex: TextureId, size: Vec2, uv0: Vec2, uv1: Vec2) -> bool` | `image_button` with every argument. |
| `fn splitter(vertical: bool, thickness: f32, size_a: &mut f32, size_b: &mut f32) -> bool` | A draggable bar between two regions whose sizes it trades; true when they changed. |
| `fn splitter_with(vertical: bool, thickness: f32, size_a: &mut f32, size_b: &mut f32, min_a: f32, min_b: f32) -> bool` | `splitter` with every argument. |
| `fn toggle(label: &str, value: &mut bool) -> bool` | An animated on / off switch; true when flipped. |
| `fn toggle_ex(label: &str, value: &mut bool, description: &str) -> bool` | A switch with a greyed description line under its label. |

**`vangui::widgets::progress`** · `Context`

| Function | What it does |
|---|---|
| `fn progress_bar(fraction: f32)` | Progress bar; `size.x` < 0 = available width, `size.y` <= 0 = default height; an empty overlay shows the percentage. |
| `fn progress_bar_with(fraction: f32, size: Vec2, overlay: &str)` | `progress_bar` with every argument. |

**`vangui::widgets::extras`** · `Context`

| Function | What it does |
|---|---|
| `fn breadcrumb_item(label: &str) -> bool` | Breadcrumb segment; returns true when clicked (never for the last one). |
| `fn breadcrumb_item_with(label: &str, is_last: bool) -> bool` | `breadcrumb_item` with every argument. |
| `fn pagination(current_page: &mut i32, total_pages: i32) -> bool` | Previous / page numbers / next; returns true when the page changed. |
| `fn pagination_with(current_page: &mut i32, total_pages: i32, visible_range: i32) -> bool` | `pagination` with every argument. |
| `fn avatar(initials: &str)` | Round avatar with initials (radius <= 0 = half the frame height; auto colour = blue). |
| `fn avatar_with(initials: &str, radius: f32, bg_color: Color)` | `avatar` with every argument. |
| `fn avatar_image(tex: TextureId)` | Image avatar with a circle border (a circular clip would need a stencil). |
| `fn avatar_image_with(tex: TextureId, radius: f32)` | `avatar_image` with every argument. |
| `fn begin_card(label: &str) -> bool` | Card with a rounded background sized to its contents (width <= 0 = the item width). |
| `fn begin_card_with(label: &str, width: f32) -> bool` | `begin_card` with every argument. |
| `fn end_card()` |  |
| `fn accordion(label: &str, open: &mut bool) -> bool` | Collapsible header; toggles `open` when clicked and returns it. |
| `fn badge(text: &str)` | Pill with text (auto colour = red). |
| `fn badge_with(text: &str, bg_color: Color)` | `badge` with every argument. |
| `fn badge_overlay(count: i32)` | Notification count over the previous item's top-right corner ("99+" past 99). |

**`vangui::widgets::toolbar`** · `Context`

| Function | What it does |
|---|---|
| `fn begin_toolbar(label: &str) -> bool` | Horizontal toolbar strip across the space left (height <= 0 = frame height + padding). |
| `fn begin_toolbar_with(label: &str, height: f32) -> bool` | `begin_toolbar` with every argument. |
| `fn end_toolbar()` |  |
| `fn toolbar_button(label: &str) -> bool` | Compact toolbar button; `selected` keeps it highlighted. |
| `fn toolbar_button_with(label: &str, selected: bool) -> bool` | `toolbar_button` with every argument. |
| `fn toolbar_separator()` | Vertical separator line inside a toolbar or status bar. |
| `fn begin_status_bar() -> bool` | Status bar along the bottom edge of the current window (height <= 0 = font size + padding). |
| `fn begin_status_bar_with(height: f32) -> bool` | `begin_status_bar` with every argument. |
| `fn end_status_bar()` |  |
| `fn status_bar_text(text: &str)` | Text item of a status bar. |
| `fn status_bar_separator()` | Separator of a status bar (same visual as the toolbar's). |

</details>
<!-- FNS:END -->

---

## 4. Menus, popups, tooltips, tabs

Overlays and navigation: menu bars and their menus, popups and modal dialogs,
tooltips, and tab bars.

```rust
if ctx.begin_menu_bar() {
    if ctx.begin_menu("File") {
        if ctx.menu_item_with("Save", "Ctrl+S", false, true) { save(); }
        ctx.end_menu();
    }
    ctx.end_menu_bar();
}
```

**Menus.** `begin_menu_bar` / `end_menu_bar`, `begin_main_menu_bar` /
`end_main_menu_bar`, `begin_menu` / `end_menu`, `menu_item`.

**Popups.** `open_popup(id)` / `open_popup_with_flags(id, PopupFlags)`,
`open_popup_on_item_click`, `begin_popup`, `begin_popup_modal`, `end_popup`,
`close_current_popup`, `is_popup_open`, `begin_popup_context_item`,
`begin_popup_context_window`, `begin_popup_context_void`,
`set_next_popup_pos`, `get_mouse_pos_on_opening_current_popup`.

**Tooltips.** `set_tooltip`, `begin_tooltip` / `end_tooltip`,
`set_item_tooltip`, `begin_item_tooltip`.

**Tabs.** `begin_tab_bar(id)` / `begin_tab_bar_with(id, TabBarFlags)` / `end_tab_bar`,
`begin_tab_item(label)` / `begin_tab_item_with(label, Option<&mut bool>, TabItemFlags)` / `end_tab_item`,
`tab_item_button`, `set_tab_item_closed`. Tab bars can shrink their tabs,
scroll them or mix both (`FITTING_POLICY_*`), let the user reorder tabs by
dragging, and offer a list of all tabs in a popup.

<!-- FNS:BEGIN vangui/src/widgets/menu.rs vangui/src/widgets/popup.rs vangui/src/widgets/tabs.rs -->

<details><summary>Reference: all 46 functions</summary>

**`vangui::widgets::menu`** · `Context`

| Function | What it does |
|---|---|
| `fn begin_menu_bar() -> bool` | Starts the menu bar of a window created with `WindowFlags::MENU_BAR`. |
| `fn end_menu_bar()` |  |
| `fn begin_main_menu_bar() -> bool` | A menu bar across the top of the display. |
| `fn end_main_menu_bar()` |  |
| `fn begin_menu(label: &str) -> bool` | A menu entry (in a menu bar or a menu); true while its menu is open (fill it, then call `Context::end_menu`). |
| `fn begin_menu_with(label: &str, enabled: bool) -> bool` | `begin_menu` with every argument. |
| `fn end_menu()` | Ends a menu whose `Context::begin_menu` returned true. |
| `fn menu_item(label: &str) -> bool` | A menu item (with a check mark when `selected`); true when activated. |
| `fn menu_item_with(label: &str, shortcut: &str, selected: bool, enabled: bool) -> bool` | `menu_item` with every argument. |
| `fn menu_item_toggle(label: &str, shortcut: &str, p_selected: &mut bool, enabled: bool) -> bool` | A menu item that toggles `*p_selected` (shown as a check mark). |

**`vangui::widgets::popup`** · `Context`

| Function | What it does |
|---|---|
| `fn is_any_popup_open() -> bool` |  |
| `fn open_popup(str_id: &str)` | Opens the popup `str_id` at the current level. |
| `fn open_popup_with_flags(str_id: &str, flags: PopupFlags)` | `open_popup` with `NO_REOPEN` / `NO_OPEN_OVER_EXISTING_POPUP`. |
| `fn open_popup_id(id: Id)` |  |
| `fn is_popup_open(str_id: &str) -> bool` |  |
| `fn is_popup_open_with_flags(str_id: &str, flags: PopupFlags) -> bool` | `ANY_POPUP_ID`: any popup at this level; `ANY_POPUP_LEVEL`: at any level. |
| `fn close_current_popup()` | Closes the popup being built and every popup above it. |
| `fn begin_popup(str_id: &str) -> bool` | Begins the popup `str_id` if it is open (end it with `end_popup()`). |
| `fn begin_popup_with(str_id: &str, flags: WindowFlags) -> bool` | `begin_popup` with every argument. |
| `fn begin_popup_modal(name: &str) -> bool` | Modal popup with a title bar, centred unless positioned. |
| `fn begin_popup_modal_with(name: &str, p_open: Option<&mut bool>, flags: WindowFlags) -> bool` | `begin_popup_modal` with every argument. |
| `fn end_popup()` |  |
| `fn open_popup_on_item_click()` | Opens a popup when the last item is released with `mb`. |
| `fn open_popup_on_item_click_with(str_id: Option<&str>, mb: MouseButton)` | `open_popup_on_item_click` with every argument. |
| `fn begin_popup_context_item() -> bool` | Context menu of the last item. |
| `fn begin_popup_context_item_with(str_id: Option<&str>, mb: MouseButton) -> bool` | `begin_popup_context_item` with every argument. |
| `fn begin_popup_context_window() -> bool` | Context menu of the current window's empty space. |
| `fn begin_popup_context_window_with(str_id: Option<&str>, mb: MouseButton) -> bool` | `begin_popup_context_window` with every argument. |
| `fn begin_popup_context_void() -> bool` | Context menu for clicks where no window is. |
| `fn begin_popup_context_void_with(str_id: Option<&str>, mb: MouseButton) -> bool` | `begin_popup_context_void` with every argument. |
| `fn get_mouse_pos_on_opening_current_popup() -> Vec2` |  |
| `fn set_next_popup_pos(pos: Vec2)` | Position for the next `open_popup()` (default: the mouse). |
| `fn begin_tooltip() -> bool` | Tooltip window next to the mouse (end it with `end_tooltip()`). |
| `fn end_tooltip()` |  |
| `fn set_tooltip(text: impl AsRef<str>)` | Tooltip with one line of text (at most 1023 bytes, as the C++ buffer). |
| `fn begin_item_tooltip() -> bool` | Tooltip of the last item, after the tooltip hover delay. |
| `fn set_item_tooltip(text: &str)` |  |

**`vangui::widgets::tabs`** · `Context`

| Function | What it does |
|---|---|
| `fn begin_tab_bar(str_id: &str) -> bool` | Starts a tab bar; always true inside a window (pair with `end_tab_bar`). |
| `fn begin_tab_bar_with(str_id: &str, flags: TabBarFlags) -> bool` | `begin_tab_bar` with every argument. |
| `fn end_tab_bar()` | Ends the tab bar: reorder drops, scrolling buttons, selection fallback. |
| `fn begin_tab_item(label: &str) -> bool` | A tab; true while it is the selected one (emit its contents, then call `Context::end_tab_item`). |
| `fn begin_tab_item_with(label: &str, p_open: Option<&mut bool>, flags: TabItemFlags) -> bool` | `begin_tab_item` with every argument. |
| `fn end_tab_item()` | Ends the contents of the selected tab. |
| `fn tab_item_button(label: &str) -> bool` | A tab that behaves like a button (never selected); true when clicked. |
| `fn tab_item_button_with(label: &str, flags: TabItemFlags) -> bool` | `tab_item_button` with every argument. |
| `fn set_tab_item_closed(label: &str)` | Notifies the bar that a tab was closed by code (selects a neighbour). |

</details>
<!-- FNS:END -->

---

## 5. Tables, multi-select and list clipping

Tables lay out rows and columns with sorting, resizing, reordering, frozen
rows and columns, and settings that persist. Multi-select adds
Explorer-style selection to any list, and the list clipper keeps lists of a
million rows fast.

```rust
if ctx.begin_table_with("files", 2, TableFlags::SORTABLE | TableFlags::RESIZABLE, Vec2::ZERO, 0.0) {
    ctx.table_setup_column("Name");
    ctx.table_setup_column("Size");
    ctx.table_headers_row();
    for f in &files {
        ctx.table_next_row();
        ctx.table_next_column();
        ctx.text(&f.name);
        ctx.table_next_column();
        ctx.text(&f.size);
    }
    ctx.end_table();
}
```

**Tables.** `begin_table(id, columns)` / `begin_table_with(id, columns, TableFlags, outer_size, inner_width)`
/ `end_table`, `table_setup_column(label, TableColumnFlags, width,
user_id)`, `table_setup_scroll_freeze`, `table_headers_row`,
`table_angled_headers_row`, `table_header`, `table_next_row(TableRowFlags,
min_height)`, `table_next_column`, `table_set_column_index`,
`table_set_bg_color(TableBgTarget, color)` / `table_set_bg_color_with(TableBgTarget, color, column)`. Queries:
`table_get_sort_specs`, `table_needs_sort`, `table_get_column_count`,
`table_get_column_index`, `table_get_row_index`, `table_get_column_name`,
`table_get_column_flags`, `table_get_hovered_column`,
`table_get_hovered_row`, `table_set_column_enabled`. Sorting covers several
columns at once and tri-state order; the header's context menu fits, resets
and hides columns; column settings are saved in the settings file.

**Multi-select.** `begin_multi_select(MultiSelectFlags, selection_size,
items_count)` returns a `MultiSelectIO` with the selection requests of the
frame; `end_multi_select`, `set_next_item_selection_user_data` and
`is_item_toggled_selection` complete it. `SelectionStorage` applies the
requests and iterates the selection in order. Box-select works in one and two
dimensions, with the usual Ctrl and Shift rules, `CLEAR_ON_ESCAPE`,
`CLEAR_ON_CLICK_VOID` and `NAV_WRAP_X`.

**List clipper.** `ListClipper` (`begin`, `step`, `display_start`,
`display_end`, `include_items_by_index`) submits only the visible rows of a
long list.

**Text filter.** `TextFilter` (`draw`, `pass_filter`, `is_active`) filters
lists with include and exclude terms.

<!-- FNS:BEGIN vangui/src/tables.rs vangui/src/core/multi_select.rs vangui/src/core/helpers.rs -->

<details><summary>Reference: all 59 functions</summary>

**`vangui::tables`** · `TableSortSpecs`

| Function | What it does |
|---|---|
| `fn specs_count() -> i32` |  |

**`vangui::tables`** · `Context`

| Function | What it does |
|---|---|
| `fn begin_table(str_id: &str, column_count: i32) -> bool` | Starts a table of `column_count` columns (1..=512). |
| `fn begin_table_with(str_id: &str, column_count: i32, flags: TableFlags, outer_size: Vec2, inner_width: f32) -> bool` | `begin_table` with every argument. |
| `fn end_table()` | Ends the table begun by a successful `Context::begin_table`. |
| `fn table_setup_column(label: &str)` | Declares the next column: `init_width_or_weight` is a fixed width or a stretch weight (0 = automatic); `user_id` is reported in the sort specs. |
| `fn table_setup_column_with(label: &str, flags: TableColumnFlags, init_width_or_weight: f32, user_id: Id)` | `table_setup_column` with every argument. |
| `fn table_setup_scroll_freeze(cols: i32, rows: i32)` | Keeps the first `cols` columns (with SCROLL_X) and `rows` rows in view. |
| `fn table_set_column_enabled(column_n: i32, enabled: bool)` | Shows / hides a column by code (`column_n` < 0 = the current one). |
| `fn table_next_row()` | Starts a new row (`min_row_height` 0 = one line). |
| `fn table_next_row_with(row_flags: TableRowFlags, min_row_height: f32)` | `table_next_row` with every argument. |
| `fn table_set_column_index(column_n: i32) -> bool` | Moves to column `column_n` of the current row; true when it is visible. |
| `fn table_next_column() -> bool` | Moves to the next column (a new row after the last); true when visible. |
| `fn table_header(label: &str)` | A header cell (sortable, reorderable, with the context menu); outside a table cell it is plain text. |
| `fn table_headers_row()` | One header cell per active column, with the names given to `table_setup_column`. |
| `fn table_angled_headers_row()` | Angled headers: labels of ANGLED_HEADER columns drawn rotated in their own row. |
| `fn table_get_sort_specs() -> Option<&mut TableSortSpecs>` | The sort keys of a SORTABLE table (sort when `dirty`, then clear it). |
| `fn table_needs_sort() -> bool` | True when the sort keys changed since the data was last sorted. |
| `fn table_get_column_count() -> i32` |  |
| `fn table_get_column_index() -> i32` |  |
| `fn table_get_row_index() -> i32` |  |
| `fn table_get_column_flags() -> TableColumnFlags` | The column's flags plus its status bits (`column_n` < 0 = current). |
| `fn table_get_column_flags_with(column_n: i32) -> TableColumnFlags` | `table_get_column_flags` with every argument. |
| `fn table_get_column_name() -> &str` | `table_get_column_name` with the default arguments. |
| `fn table_get_column_name_with(column_n: i32) -> &str` | `table_get_column_name` with every argument. |
| `fn table_get_hovered_column() -> i32` |  |
| `fn table_get_hovered_row() -> i32` |  |
| `fn table_set_bg_color(target: TableBgTarget, color: Color)` | Row / cell background colours (`column_n` < 0 = the current column). |
| `fn table_set_bg_color_with(target: TableBgTarget, color: Color, column_n: i32)` | `table_set_bg_color` with every argument. |
| `fn table_set_bg_color_i(target: i32, color: Color, column_n: i32)` | Older integer form: 0 / 1 = row colour, 2 = row overlay, 3 (or anything else) = cell. |

**`vangui::core::multi_select`** · `SelectionStorage`

| Function | What it does |
|---|---|
| `fn contains(index: i64) -> bool` |  |
| `fn size() -> i32` |  |
| `fn clear()` |  |
| `fn set(index: i64, selected: bool)` |  |
| `fn set_item_selected(index: i64, selected: bool)` |  |
| `fn sorted() -> Vec<i64>` | The selection, smallest index first. |
| `fn get_next_selected_item(it: &mut usize, out_index: &mut i64) -> bool` | Iterates the selection in order: start with `*it = 0`; false at the end. |
| `fn swap(other: &mut SelectionStorage)` |  |
| `fn apply_requests(io: &MultiSelectIO, items_count: i32)` | Applies a scope's requests for a list of `items_count` items. |

**`vangui::core::multi_select`** · `Context`

| Function | What it does |
|---|---|
| `fn begin_multi_select(flags: MultiSelectFlags) -> &MultiSelectIO` | Opens a multi-select scope; returns the requests to apply now (Ctrl+A, Escape). |
| `fn begin_multi_select_with(flags: MultiSelectFlags, selection_size: i32, items_count: i32) -> &MultiSelectIO` | `begin_multi_select` with every argument. |
| `fn end_multi_select() -> &MultiSelectIO` | Closes the scope; returns the requests to apply (void clicks, box start). |
| `fn set_next_item_selection_user_data(selection_user_data: i64)` | The index the next selectable / tree node reports to the scope. |
| `fn multi_select_item_clicked(idx: i64, was_selected: bool)` | Older entry point: a click (on release) on an item with selection data. |
| `fn is_item_toggled_selection() -> bool` | True when the last item's selection was toggled this frame. |

**`vangui::core::helpers`** · `ListClipper`

| Function | What it does |
|---|---|
| `fn begin(ctx: &mut Context, count: i32, item_height: f32)` | Starts clipping `count` rows of `item_height` (<= 0: measured from the first row). |
| `fn step(ctx: &mut Context) -> bool` | Next range of rows to submit; false (and the clipper ends) when done. |
| `fn end(ctx: &mut Context)` | Ends the clipper: reserves the space of every row (scrollbars stay right). |
| `fn include_item(item_index: i32)` | Makes sure `item_index` is part of the submitted range (e.g. |
| `fn include_items_by_index(item_begin: i32, item_end: i32)` | Makes sure items [begin, end) are submitted. |
| `fn seek_cursor_for_item(ctx: &mut Context, item_index: i32)` | Moves the cursor to where item `item_index` starts. |
| `fn is_active() -> bool` | True between `begin` and the end of the loop. |

**`vangui::core::helpers`** · `TextFilter`

| Function | What it does |
|---|---|
| `fn new(default_filter: &str) -> TextFilter` |  |
| `fn input() -> &str` | The filter text being edited. |
| `fn set_input(s: &str)` |  |
| `fn build()` | Re-parses the filter text into its ranges. |
| `fn pass_filter(text: &str) -> bool` | True when `text` passes: no exclude term matches and, if there are include terms, one of them matches. |
| `fn is_active() -> bool` |  |
| `fn clear()` |  |
| `fn draw(ctx: &mut Context, label: &str, width: f32) -> bool` | The filter's text field (width 0 = item width); true when it changed. |

</details>
<!-- FNS:END -->

---

## 6. Items, IDs, focus and input queries

Every widget is an *item* with an ID derived from its label and the ID stack.
These calls build IDs, query the last item, read the keyboard and mouse, and
drive keyboard and gamepad navigation.

**IDs.** `push_id` (a string), `push_id_int`, `push_id_ptr` / `pop_id`,
`get_id`, `get_id_int`, `get_id_ptr`. Item flags: `push_item_flag(ItemFlags,
bool)` / `pop_item_flag` (`NO_NAV`, `NO_NAV_DEFAULT_FOCUS`,
`BUTTON_REPEAT`, `AUTO_CLOSE_POPUPS`, `ALLOW_DUPLICATE_ID`), `push_tab_stop`
/ `pop_tab_stop`, `push_button_repeat` / `pop_button_repeat`. Debug builds
count clashing IDs: `debug_id_conflict_count()`.

**The last item.** `is_item_hovered()` / `is_item_hovered_with(HoveredFlags)`, `is_item_active`,
`is_item_focused`, `is_item_clicked`, `is_item_double_clicked`,
`is_item_visible`, `is_item_edited`, `is_item_activated`,
`is_item_deactivated`, `is_item_deactivated_after_edit`,
`is_item_toggled_open`, `get_item_rect_min` / `_max` / `_size`,
`get_item_id`, `get_item_flags`, `set_item_default_focus`,
`set_next_item_allow_overlap`, `is_any_item_hovered` / `_active` /
`_focused`, `cancel_item_press`.

**Keyboard.** `is_key_down`, `is_key_pressed(key, repeat)`,
`is_key_pressed_repeat`, `is_key_released`, `is_key_chord_pressed`,
`get_key_pressed_amount`, `get_key_mods`, `get_key_name`,
`get_key_analog_value`, `set_keyboard_focus_here`, `set_item_key_owner`,
`is_key_owned`.

**Shortcuts.** `shortcut(mods, key)` / `shortcut_with(mods, key, InputFlags)` routes a shortcut to the
active item first, then the focused window, then the global handlers, and
ignores keys typed into text fields. `set_next_item_shortcut(mods, key)` gives
the next item a shortcut, optionally shown in its tooltip
(`set_next_item_shortcut_flags`).

**Mouse.** `get_mouse_pos`, `is_mouse_down`, `is_mouse_clicked`,
`is_mouse_double_clicked`, `is_mouse_released`,
`is_mouse_released_with_delay`, `is_mouse_dragging`, `get_mouse_drag_delta`,
`reset_mouse_drag_delta`, `get_mouse_clicked_count`,
`is_mouse_hovering_rect`, `is_any_mouse_down`, `is_mouse_pos_valid`,
`get_mouse_source`, `set_mouse_cursor` / `get_mouse_cursor`, `mouse_delta`,
`mouse_wheel`, `mouse_wheel_h`.

**Navigation.** `is_nav_active`, `is_nav_visible`, `set_nav_cursor_visible`,
`nav_enable` / `nav_disable`, `nav_set_focus`, `nav_get_focused_id`,
`nav_set_gamepad`.

**Overlays.** `overlay_hit_area(id, min, max, flags)` makes an area on top of
something already drawn interactive, and reports whether it is hovered and
held.

**Clipboard, URLs and IME.** `get_clipboard_text`, `set_clipboard_text`,
`set_clipboard_handlers(ClipboardGetFn, TextFn)`, `set_open_url_handler`,
`set_ime_input_pos`.

**State storage.** `get_state_storage`, `set_state_storage` and
`set_next_item_storage_id` give access to `StateStorage`: per-ID integers,
floats, booleans and pointer-sized values.

<!-- FNS:BEGIN vangui/src/core/input.rs vangui/src/core/compat.rs vangui/src/core/id.rs vangui/src/nav.rs vangui/src/core/state_storage.rs -->

<details><summary>Reference: all 147 functions</summary>

**`vangui::core::input`**

| Function | What it does |
|---|---|
| `fn get_key_name(key: Key) -> &'static str` | Display name of a key. |

**`vangui::core::input`** · `Context`

| Function | What it does |
|---|---|
| `fn is_item_hovered() -> bool` | Is the last item hovered (with the relaxations and delays of `flags`)? |
| `fn is_item_hovered_with(flags: HoveredFlags) -> bool` | `is_item_hovered` with every argument. |
| `fn is_item_active() -> bool` |  |
| `fn is_item_focused() -> bool` |  |
| `fn is_item_clicked() -> bool` | `is_item_clicked` with the default arguments. |
| `fn is_item_clicked_with(b: MouseButton) -> bool` | `is_item_clicked` with every argument. |
| `fn is_item_double_clicked() -> bool` | `is_item_double_clicked` with the default arguments. |
| `fn is_item_double_clicked_with(b: MouseButton) -> bool` | `is_item_double_clicked` with every argument. |
| `fn is_item_toggled_open() -> bool` |  |
| `fn is_item_edited() -> bool` |  |
| `fn is_item_activated() -> bool` |  |
| `fn is_item_deactivated() -> bool` |  |
| `fn is_item_deactivated_after_edit() -> bool` |  |
| `fn is_item_visible() -> bool` |  |
| `fn is_rect_visible_rect(min: Vec2, max: Vec2) -> bool` |  |
| `fn is_rect_visible(size: Vec2) -> bool` |  |
| `fn is_any_item_hovered() -> bool` |  |
| `fn is_any_item_active() -> bool` |  |
| `fn is_any_item_focused() -> bool` |  |
| `fn get_item_id() -> Id` |  |
| `fn get_item_rect_min() -> Vec2` |  |
| `fn get_item_rect_max() -> Vec2` |  |
| `fn get_item_rect_size() -> Vec2` |  |
| `fn set_next_item_allow_overlap()` |  |
| `fn set_item_default_focus()` |  |
| `fn set_keyboard_focus_here()` | Keyboard focus to the `offset`-th next item (negative: the last item). |
| `fn set_keyboard_focus_here_with(offset: i32)` | `set_keyboard_focus_here` with every argument. |
| `fn get_mouse_pos() -> Vec2` |  |
| `fn is_mouse_clicked(b: MouseButton) -> bool` |  |
| `fn is_mouse_clicked_repeat(b: MouseButton, repeat: bool) -> bool` | Clicked this frame, or (with `repeat`) a repeat tick while held. |
| `fn is_mouse_double_clicked(b: MouseButton) -> bool` |  |
| `fn is_mouse_down(b: MouseButton) -> bool` |  |
| `fn is_mouse_released(b: MouseButton) -> bool` |  |
| `fn get_mouse_clicked_count(b: MouseButton) -> i32` |  |
| `fn is_mouse_hovering_rect(mn: Vec2, mx: Vec2, clip: bool) -> bool` | Is the mouse in the rectangle (clipped by the current window when `clip`)? |
| `fn is_mouse_dragging(b: MouseButton) -> bool` | Held and moved past the threshold (negative: Config::mouse_drag_threshold). |
| `fn is_mouse_dragging_with(b: MouseButton, lock_threshold: f32) -> bool` | `is_mouse_dragging` with every argument. |
| `fn get_mouse_drag_delta() -> Vec2` | `get_mouse_drag_delta` with the default arguments. |
| `fn get_mouse_drag_delta_with(b: MouseButton, lock_threshold: f32) -> Vec2` | `get_mouse_drag_delta` with every argument. |
| `fn reset_mouse_drag_delta()` | `reset_mouse_drag_delta` with the default arguments. |
| `fn reset_mouse_drag_delta_with(b: MouseButton)` | `reset_mouse_drag_delta` with every argument. |
| `fn get_mouse_cursor() -> MouseCursor` |  |
| `fn is_any_mouse_down() -> bool` |  |
| `fn is_mouse_pos_valid() -> bool` | The mouse (or `pos`) is a real position (not the "no mouse" sentinel). |
| `fn is_mouse_pos_valid_with(pos: Option<Vec2>) -> bool` | `is_mouse_pos_valid` with every argument. |
| `fn backend_may_change_cursor() -> bool` | Platform backends: false when Config::flags has NO_MOUSE_CURSOR_CHANGE. |
| `fn is_key_down(k: Key) -> bool` |  |
| `fn is_key_released(k: Key) -> bool` |  |
| `fn is_key_pressed(k: Key) -> bool` |  |
| `fn is_key_pressed_repeat(key: Key) -> bool` | Pressed this frame, or a repeat tick while held. |
| `fn get_key_pressed_amount(key: Key, repeat_delay: f32, rate: f32) -> i32` | Repeat ticks this frame for a held key (0, 1, or more on a hitch; at most 64). |
| `fn is_key_chord_pressed(mods: ModFlags, key: Key) -> bool` | `key` pressed with exactly `mods` held. |
| `fn is_key_chord_pressed_with(mods: ModFlags, key: Key, repeat: bool) -> bool` | `is_key_chord_pressed` with every argument. |
| `fn get_key_mods() -> ModFlags` |  |
| `fn is_key_owned(key: Key) -> bool` | Ownership lasts while it is refreshed every frame. |
| `fn shortcut_simple(mods: ModFlags, key: Key) -> bool` | Unrouted shortcut: `mods` exactly and `key` pressed, unless the key is owned. |
| `fn shortcut(mods: ModFlags, key: Key) -> bool` | Routed shortcut (see the module docs for the routing rules). |
| `fn shortcut_with(mods: ModFlags, key: Key, flags: InputFlags) -> bool` | `shortcut` with every argument. |
| `fn get_clipboard_text() -> String` | Clipboard text (the backend's handler, or the internal buffer). |
| `fn set_clipboard_text(text: &str)` |  |
| `fn set_clipboard_handlers(get: Option<crate::core::context::ClipboardGetFn>, set: Option<crate::core::context::TextFn>)` | Installs the platform clipboard (both `None` = the internal buffer). |

**`vangui::core::compat`** · `Payload`

| Function | What it does |
|---|---|
| `fn is_data_type(t: &str) -> bool` |  |
| `fn is_preview() -> bool` |  |
| `fn is_delivery() -> bool` |  |

**`vangui::core::compat`**

| Function | What it does |
|---|---|
| `fn set_allocator_functions(alloc_func: Option<MemAllocFunc>, free_func: Option<MemFreeFunc>, user_data: usize)` | Routes `mem_alloc` / `mem_free` through the given functions. |
| `fn get_allocator_functions() -> (MemAllocFunc, MemFreeFunc, usize)` | The current allocator hooks (alloc, free, user data). |
| `fn mem_alloc(size: usize) -> *mut u8` | Allocates `size` bytes (at least 1) through the hooks. |
| `unsafe fn mem_free(ptr: *mut u8)` | Frees a block from `mem_alloc` (null is ignored). |
| `fn get_shortcut_label(mods: ModFlags, key: Key) -> String` | "Ctrl+Shift+S" from modifiers and a key (`get_shortcut_label`). |
| `fn color_from_hsv(h: f32, s: f32, v: f32, a: f32) -> Color` | 1.x VanColor::HSV / SetHSV. |
| `fn debug_check_version_and_data_layout(version: &str, sz_style: usize, sz_vec2: usize, sz_vec4: usize, sz_drawvert: usize, sz_drawidx: usize) -> bool` | Detects header/library mismatches: compares the version string and struct sizes (`VG_CHECKVERSION`). |
| `fn check_version() -> bool` | `VG_CHECKVERSION()`: true when this crate's layout is the expected one (asserts in debug builds otherwise). |

**`vangui::core::compat`** · `Context`

| Function | What it does |
|---|---|
| `fn gamepad_index() -> i32` | Index of the connected controller. |
| `fn gamepad_axis(axis: GamepadAxis) -> f32` | Processed axis (sticks deadzoned, triggers 0..1); 0 when disconnected. |
| `fn gamepad_stick() -> Vec2` | Deadzoned stick; zero when disconnected. |
| `fn gamepad_stick_with(right: bool) -> Vec2` | `gamepad_stick` with every argument. |
| `fn gamepad_trigger() -> f32` | Trigger 0..1; 0 when disconnected. |
| `fn gamepad_trigger_with(right: bool) -> f32` | `gamepad_trigger` with every argument. |
| `fn gamepad_set_deadzone(deadzone: f32)` | Radial stick deadzone (clamped to 0..0.9; non-finite values are ignored). |
| `fn gamepad_deadzone() -> f32` |  |
| `fn gamepad_state() -> &GamepadState` | The controller snapshot. |
| `fn gamepad_rumble(low: f32, high: f32) -> bool` | Requests rumble (low / high motor 0..1) for up to 10 s; false when no controller is connected. |
| `fn gamepad_rumble_with(low: f32, high: f32, seconds: f32) -> bool` | `gamepad_rumble` with every argument. |
| `fn add_mouse_source_event(source: MouseSource)` |  |
| `fn get_mouse_source() -> MouseSource` |  |
| `fn add_key_analog_event(key: Key, down: bool, value: f32)` | Analog key (e.g. |
| `fn get_key_analog_value(key: Key) -> f32` |  |
| `fn set_key_event_native_data(key: Key, native_keycode: i32, native_scancode: i32)` | Records the platform's native key/scan code of the last key event (debug tools). |
| `fn get_key_native_data(key: Key) -> Option<(i32, i32)>` | The platform codes last reported for `key` (`None` when none were). |
| `fn get_key_index(key: Key) -> Key` | Identity (1.x compatibility). |
| `fn is_mouse_chord_pressed(mods: ModFlags, button: MouseButton) -> bool` | The button was clicked with exactly `mods` held. |
| `fn is_mouse_released_with_delay(button: MouseButton, delay: f32) -> bool` | True once, `delay` seconds after a release that was not followed by another click. |
| `fn set_next_item_shortcut(mods: ModFlags, key: Key)` | The next item is activated when the chord is pressed while its window is focused (or anywhere with `global`). |
| `fn set_next_item_shortcut_with(mods: ModFlags, key: Key, global: bool)` | `set_next_item_shortcut` with every argument. |
| `fn set_next_item_shortcut_flags(mods: ModFlags, key: Key, flags: InputFlags)` | `set_next_item_shortcut` with routing / tooltip flags. |
| `fn set_item_key_owner(key: Key) -> bool` | Claims `key` for the last item while it is hovered or active: shortcut(), keyinput actions and navigation then ignore it. |
| `fn set_nav_cursor_visible(visible: bool)` |  |
| `fn cancel_item_press()` | Drop the press the last/active item got (gestures that take over a press). |
| `fn overlay_hit_area(id: Id, p_min: Vec2, p_max: Vec2) -> (bool, bool, bool)` | A hit area over earlier items: does not move the cursor, takes the mouse from items under it, activates on mouse down. |
| `fn get_tree_node_to_label_spacing() -> f32` | Arrow + gap, as tree nodes lay out. |
| `fn image_with_bg(tex: TextureId, size: Vec2)` | An image over a background colour. |
| `fn image_with_bg_with(tex: TextureId, size: Vec2, uv0: Vec2, uv1: Vec2, bg_col: Color, tint_col: Color)` | `image_with_bg` with every argument. |
| `fn get_style_color_vec4(idx: StyleColor) -> Vec4` | A style colour as floats. |
| `fn get_font() -> usize` | Current font index. |
| `fn get_font_tex_uv_white_pixel() -> Vec2` |  |
| `fn calc_word_wrap_position(text: &str, wrap_width: f32) -> usize` | Byte offset where a line of `text` should wrap for `wrap_width` pixels. |
| `fn log_buttons()` | "Log To TTY / File / Clipboard" buttons. |
| `fn debug_start_item_picker()` | Starts the item picker: the next clicked item's ID is reported by `Context::debug_item_picker_result` and logged; Escape cancels. |
| `fn debug_item_picker_result() -> Id` |  |
| `fn debug_flash_style_color(idx: StyleColor)` | Flashes a style colour for half a second (find where it is used). |
| `fn debug_text_encoding(s: &str)` | Shows each code point of a UTF-8 string with its bytes (encoding debugging). |
| `fn tree_node_with_id(str_id: &str, flags: crate::core::flags::TreeNodeFlags, label: &str) -> bool` | Tree node with a formatted label and a separate, stable id (`tree_node_fmt` / `tree_node_ex_fmt`): shows `label`, keyed by `str_id`. |
| `fn push_tab_stop(tab_stop: bool)` | Tab / Shift+Tab skip the items submitted while `tab_stop` is false. |
| `fn pop_tab_stop()` |  |
| `fn get_item_flags() -> u32` | The `ITEM_FLAG_*` bits in effect for the next item. |
| `fn debug_id_conflict_count() -> u32` | Items submitted this frame whose ID was already used by another item. |
| `fn get_drag_drop_payload() -> Option<Payload<'_>>` | Peek at the payload from anywhere; `None` when nothing is being dragged. |
| `fn debug_edit_font_loader_flags(freetype_flags: &mut u32) -> bool` | Checkboxes for a font's FreeType flags (1.x VanGuiFreeType::DebugEditFontLoaderFlags). |

**`vangui::core::id`**

| Function | What it does |
|---|---|
| `fn hash_bytes(s: &[u8], seed: Id) -> Id` | Hash of a label (bytes), seeded by `seed`. |
| `fn hash_str(s: &str, seed: Id) -> Id` | Hash of a label, seeded by `seed` (`hash_string`). |
| `fn hash_int(n: i32, seed: Id) -> Id` | Hash of an integer (its four little-endian bytes, as `std::bit_cast` on x86). |
| `fn hash_ptr(ptr: usize, seed: Id) -> Id` | Hash of an address (`hash_ptr`); pass the pointer value as `usize`. |

**`vangui::nav`** · `Context`

| Function | What it does |
|---|---|
| `fn nav_enable()` |  |
| `fn nav_disable()` |  |
| `fn nav_is_enabled() -> bool` |  |
| `fn nav_is_focused(id: Id) -> bool` |  |
| `fn nav_set_focus(id: Id)` | Moves the navigation focus to `id` and shows the ring. |
| `fn nav_update()` | Kept for API compatibility: navigation runs automatically in `new_frame()`. |
| `fn nav_get_focused_id() -> Id` |  |
| `fn nav_wants_capture_keyboard() -> bool` |  |

**`vangui::core::state_storage`** · `StateStorage`

| Function | What it does |
|---|---|
| `fn get_int(key: Id, default_val: i32) -> i32` |  |
| `fn set_int(key: Id, val: i32)` |  |
| `fn get_float(key: Id, default_val: f32) -> f32` |  |
| `fn set_float(key: Id, val: f32)` |  |
| `fn get_bool(key: Id, default_val: bool) -> bool` |  |
| `fn set_bool(key: Id, val: bool)` |  |
| `fn has_bool(key: Id) -> bool` | True when a bool is stored under `key`. |
| `fn get_ptr(key: Id) -> usize` |  |
| `fn set_ptr(key: Id, val: usize)` |  |
| `fn get_int_ref(key: Id, default_val: i32) -> &mut i32` | Reference to an int, inserting `default_val` when missing. |
| `fn get_bool_ref(key: Id, default_val: bool) -> &mut bool` |  |
| `fn get_float_ref(key: Id, default_val: f32) -> &mut f32` |  |
| `fn get_ptr_ref(key: Id, default_val: usize) -> &mut usize` |  |
| `fn set_all_int(val: i32)` | Sets every stored int. |
| `fn clear()` |  |
| `fn build_sort_by_key()` | Hashed storage: nothing to sort (1.x compatibility). |

</details>
<!-- FNS:END -->

---

## 7. Style and fonts

The style sets every colour, size and spacing of the interface; the font
atlas holds the glyphs every piece of text is drawn with.

```rust
ctx.style_mut().frame_rounding = 6.0;
ctx.push_style_color(StyleColor::Button, Color::rgb(60, 110, 200));
ctx.button("Primary");
ctx.pop_style_color();
```

**Style.** `style()` / `style_mut()` give the `Style`; `scale_all_sizes(factor)`
scales it for high-DPI displays. Temporary changes: `push_style_color(StyleColor,
color)` / `pop_style_color(count)`, `push_style_var` / `push_style_var_x` /
`push_style_var_y` / `pop_style_var`. Also `get_style_color_vec4`,
`get_style_color_name`, the presets `style_colors_dark`,
`style_colors_light`, `style_colors_classic`, `set_dark_theme` and
`set_light_theme`, and the editors `show_style_selector`,
`show_font_selector` and `show_style_editor`. `style.anti_aliased_lines` and
`anti_aliased_fill` apply to every draw list.

**Fonts.** `font_atlas()` / `font_atlas_mut()` give the `FontAtlas`:
`add_default_font`, `add_font(&FontConfig)` (merging, glyph ranges,
oversampling), `add_font_from_file`, `add_font_from_memory_compressed`,
`add_font_from_memory_compressed_base85`, `remove_font`, `clear_fonts`, and
glyph ranges for many scripts (`glyph_ranges_default`, `_greek`,
`_cyrillic`, `_japanese`, `_korean`, `_chinese_*`, `_thai`, `_vietnamese`,
or your own with `GlyphRangesBuilder`). `build()` bakes the atlas; a renderer
then uploads `pixel_data` (`tex_width` × `tex_height`) and hands back the
texture with `set_tex_id`; `tex_status` reports when it needs updating. The
`add_font*` calls return the new font's index. While drawing:
`push_font(index, size)` / `pop_font`, `get_font`, `get_font_size`. Fonts can
be embedded in source with `font_compress` / `font_decompress` and
`base85_encode` / `base85_decode`.

**FreeType.** `set_rasterizer(FontRasterizer::FreeType)` renders glyphs with
FreeType 2 when a FreeType library is present: hinting, OpenType and CFF
fonts, and each font's `FontConfig::freetype_flags` (the
`core::compat::FREETYPE_FLAGS_*` bits: no hinting, no or forced auto-hinting,
light or mono hinting, synthetic bold, oblique, monochrome). VanGUI-RS looks
for the library the first time it is needed (`freetype.dll`,
`libfreetype.so.6` or `libfreetype.6.dylib`); `load_freetype_library(path)`
loads a copy shipped with the application, and `freetype_available()` /
`freetype_version()` report what was found. OpenType fonts with CFF outlines
always go through FreeType. Without FreeType, `set_rasterizer` returns
`false` and the built-in rasterizer stays in use.

<!-- FNS:BEGIN vangui/src/core/style.rs vangui/src/core/style_types.rs vangui/src/text/font.rs vangui/src/text/compress.rs vangui/src/text/layout.rs vangui/src/text/rasterizer.rs vangui/src/text/truetype.rs -->

<details><summary>Reference: all 126 functions</summary>

**`vangui::core::style`**

| Function | What it does |
|---|---|
| `fn style_derive_extra_colors(s: &mut Style, light: bool)` | Fills the colours past the first 52 from the base palette (every theme calls it). |
| `fn color_convert_rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32)` | RGB (0..1) to HSV (0..1). |
| `fn color_convert_hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32)` | HSV (0..1) to RGB (0..1). |
| `fn color_convert_rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32)` | RGB (0..1, clamped) to HSL (0..1). |
| `fn color_convert_hsl_to_rgb(h: f32, s: f32, l: f32) -> (f32, f32, f32)` | HSL (0..1) to RGB (0..1); non-finite inputs are treated as 0. |
| `fn color_convert_u32_to_float4(c: u32) -> Vec4` | Packed colour to floats. |
| `fn color_convert_float4_to_u32(v: Vec4) -> u32` | Floats to a packed colour. |

**`vangui::core::style`** · `Style`

| Function | What it does |
|---|---|
| `fn set_dark_theme()` | The dark theme (default). |
| `fn set_light_theme()` | The light theme. |
| `fn set_classic_theme()` | The classic (1.x-like) theme: dark with blue-violet accents. |
| `fn scale_all_sizes(f: f32)` | Scales every size (padding, rounding, spacing...), truncating, e.g. |

**`vangui::core::style`** · `Context`

| Function | What it does |
|---|---|
| `fn style_color(idx: StyleColor, alpha_mul: f32) -> Color` | Style colour with `alpha_mul` (< 1) applied to its alpha (the internal `style_color()` every widget uses; global alpha is applied by the draw list). |
| `fn get_color_u32(idx: StyleColor) -> u32` | Style colour with `alpha_mul` and the global alpha applied (`get_color_u32`). |
| `fn get_color_u32_with(idx: StyleColor, alpha_mul: f32) -> u32` | `get_color_u32` with every argument. |
| `fn style_colors_dark()` |  |
| `fn style_colors_light()` |  |
| `fn style_colors_classic()` |  |
| `fn show_style_selector(label: &str) -> bool` | Combo that switches between the built-in Dark / Light / Classic colours (`show_style_selector`); true when the selection changed. |
| `fn show_font_selector(label: &str)` | Combo listing the fonts of the atlas ("Name (16 px)"); picking one makes it the default font (`show_font_selector`). |
| `fn push_style_color(idx: StyleColor, col: Color)` |  |
| `fn pop_style_color()` | `pop_style_color` with the default arguments. |
| `fn pop_style_color_with(count: i32)` | `pop_style_color` with every argument. |
| `fn push_style_var(idx: StyleVar, val: f32)` | Pushes a scalar style variable (ignored for a `Vec2` one). |
| `fn push_style_var_vec2(idx: StyleVar, val: Vec2)` | Pushes a `Vec2` style variable (ignored for a scalar one). |
| `fn push_style_var_x(idx: StyleVar, val: f32)` |  |
| `fn push_style_var_y(idx: StyleVar, val: f32)` |  |
| `fn pop_style_var()` | `pop_style_var` with the default arguments. |
| `fn pop_style_var_with(count: i32)` | `pop_style_var` with every argument. |
| `fn push_font(font_index: usize, size_pixels: f32)` | Switches font; `size_pixels` > 0 also sets the size (`font_size_base`). |
| `fn pop_font()` |  |
| `fn get_font_size() -> f32` | Line height of the font in effect. |
| `fn current_font() -> usize` | Index of the font in effect. |

**`vangui::core::style_types`** · `StyleColor`

| Function | What it does |
|---|---|
| `const fn index() -> usize` |  |
| `fn from_index(i: usize) -> Option<StyleColor>` | The colour with this index, if any. |

**`vangui::core::style_types`** · `StyleVar`

| Function | What it does |
|---|---|
| `const fn is_vec2() -> bool` | True for the `Vec2` variables. |

**`vangui::core::style_types`** · `Style`

| Function | What it does |
|---|---|
| `fn update_derived()` | Recomputes `frame_height` (call after changing `font_size` or `frame_padding`). |
| `fn var_f32_mut(v: StyleVar) -> Option<&mut f32>` | Address of a scalar style variable (`None` for a `Vec2` one). |
| `fn var_vec2_mut(v: StyleVar) -> Option<&mut Vec2>` | Address of a `Vec2` style variable (`None` for a scalar one). |

**`vangui::text::font`** · `FontAtlas`

| Function | What it does |
|---|---|
| `fn new() -> FontAtlas` | An empty atlas (`build()` adds the default font when none was added). |
| `fn add_font(config: &FontConfig<'_>) -> Result<usize, FontError>` | Adds a TrueType font (or merges it into the last one). |
| `fn add_font_from_file(path: impl AsRef<std::path::Path>, size_pixels: f32, config: Option<&FontConfig<'_>>) -> Result<usize, FontError>` | Loads a font file (64 MB cap). |
| `fn add_font_from_memory_compressed(compressed: &[u8], size_pixels: f32, config: Option<&FontConfig<'_>>) -> Result<usize, FontError>` | Adds a font compressed with the stb_compress format (`binary_to_compressed`). |
| `fn add_font_from_memory_compressed_base85(base85: &str, size_pixels: f32, config: Option<&FontConfig<'_>>) -> Result<usize, FontError>` | Same, from the base85 text form. |
| `fn add_default_font(size_pixels: f32) -> usize` | Adds the embedded default font (Inter, baked at 14 px; other sizes are scaled from it). |
| `fn remove_font(font_index: usize) -> bool` | Removes one font; later fonts shift down by one index. |
| `fn clear_fonts()` | Removes every font but keeps custom rectangles and the rasterizer choice. |
| `fn set_rasterizer(r: FontRasterizer) -> bool` | Chooses the glyph rasterizer. |
| `fn rasterizer() -> FontRasterizer` |  |
| `fn freetype_available() -> bool` | True when FreeType can be used. |
| `fn load_freetype_library(path: impl AsRef<std::path::Path>) -> bool` | Loads FreeType from a file (a library shipped beside the application, say) unless a FreeType library is already in use; true when FreeType is avail... |
| `fn freetype_version() -> Option<(i32, i32, i32)>` | The version (major, minor, patch) of the FreeType library in use, or None when FreeType is unavailable. |
| `fn add_custom_rect(width: u32, height: u32, rgba: &[u8]) -> FontAtlasRectId` | Reserves a rectangle in the atlas, optionally with RGBA pixels (w*h*4) copied on every build. |
| `fn remove_custom_rect(id: FontAtlasRectId)` |  |
| `fn get_custom_rect(id: FontAtlasRectId) -> Option<FontAtlasRect>` | Position and UVs of a packed custom rectangle. |
| `fn set_custom_rect_pixels(id: FontAtlasRectId, rgba: &[u8]) -> bool` | Replaces a custom rectangle's pixels (in place when already packed). |
| `fn add_custom_glyph(font_index: usize, codepoint: u32, width: u32, height: u32, advance_x: f32, offset: Vec2, rgba: &[u8]) -> FontAtlasRectId` | A custom rect that is also a glyph of `font_index` (e.g. |
| `fn set_custom_glyph_line_centered(id: FontAtlasRectId, centered: bool) -> bool` | Centres a custom glyph on its font's line box (applied at build time). |
| `fn build() -> Result<(), FontError>` | Rasterizes every glyph once and packs everything tallest-first into the smallest atlas (256 to 4096 rows) that fits. |
| `fn pixel_data() -> &[u8]` | Atlas texture, RGBA8. |
| `fn pixel_data_mut() -> &mut [u8]` | Writable pixels (re-upload afterwards). |
| `fn tex_width() -> u32` |  |
| `fn tex_height() -> u32` |  |
| `fn tex_id() -> TextureId` |  |
| `fn set_tex_id(id: TextureId)` | The renderer's texture for the atlas (or `NONE` after releasing it). |
| `fn tex_status() -> TextureStatus` | Texture life cycle for renderers. |
| `fn request_texture_destroy()` | Asks the renderer to release the texture. |
| `fn pixel_data_as(format: TextureFormat, out: &mut Vec<u8>)` | The texture in another format (Alpha8: one byte per pixel). |
| `fn version() -> u32` | Incremented by every successful build. |
| `fn white_pixel_uv() -> Vec2` | UV of a fully white texel (used by every solid primitive). |
| `fn font_count() -> usize` |  |
| `fn is_built() -> bool` |  |
| `fn find_glyph_no_fallback(font_index: usize, codepoint: u32) -> Option<Glyph>` | Glyph without falling back, scaled by the render scale. |
| `fn find_glyph(font_index: usize, codepoint: u32) -> Option<Glyph>` | Glyph with remaps applied, falling back to the font's fallback character (its own, U+FFFD, '?', ' '), scaled by the render scale. |
| `fn set_render_scale(scale: f32)` | Scales every metric and glyph handed out (1 = baked size). |
| `fn render_scale() -> f32` |  |
| `fn is_glyph_in_font(font_index: usize, codepoint: u32) -> bool` | True if the font's sources provide this codepoint (works before build()). |
| `fn get_char_advance(font_index: usize, codepoint: u32) -> f32` |  |
| `fn add_remap_char(font_index: usize, from: u32, to: u32)` | Display `from` with the glyph of `to` (from == to removes the remap). |
| `fn set_fallback_char(font_index: usize, codepoint: u32)` |  |
| `fn get_font_size(i: usize) -> f32` |  |
| `fn get_line_height(i: usize) -> f32` |  |
| `fn get_ascent(i: usize) -> f32` |  |
| `fn get_descent(i: usize) -> f32` |  |
| `fn get_font_name(i: usize) -> &str` |  |
| `fn glyph_count(i: usize) -> usize` |  |
| `fn clear()` | Clears fonts, custom rects and texture data. |
| `fn glyph_ranges_default() -> &'static [u32]` |  |
| `fn glyph_ranges_greek() -> &'static [u32]` |  |
| `fn glyph_ranges_korean() -> &'static [u32]` |  |
| `fn glyph_ranges_chinese_full() -> &'static [u32]` |  |
| `fn glyph_ranges_chinese_simplified_common() -> &'static [u32]` |  |
| `fn glyph_ranges_japanese() -> &'static [u32]` |  |
| `fn glyph_ranges_cyrillic() -> &'static [u32]` |  |
| `fn glyph_ranges_thai() -> &'static [u32]` |  |
| `fn glyph_ranges_vietnamese() -> &'static [u32]` |  |

**`vangui::text::font`** · `GlyphRangesBuilder`

| Function | What it does |
|---|---|
| `fn clear()` |  |
| `fn get_bit(c: u32) -> bool` |  |
| `fn set_bit(c: u32)` |  |
| `fn add_char(c: u32)` |  |
| `fn add_text(utf8: &str)` |  |
| `fn add_ranges(ranges: &[u32])` |  |
| `fn build_ranges() -> Vec<u32>` | Ranges terminated by 0 (pairs of inclusive [first, last]). |

**`vangui::text::compress`**

| Function | What it does |
|---|---|
| `fn font_compress(data: &[u8]) -> Vec<u8>` | Compresses data in the stb_compress format (empty for inputs over 64 MB). |
| `fn font_decompress(input: &[u8]) -> Result<Vec<u8>, FontError>` | Decompresses stb_compress data (validated, capped at 64 MB). |
| `fn base85_encode(data: &[u8]) -> String` | Base85 (4 little-endian bytes → 5 chars, '#'..'v' skipping '\\'), as 1.x. |
| `fn base85_decode(text: &str) -> Result<Vec<u8>, FontError>` | Inverse of `base85_encode`; rejects bad characters, lengths and values. |

**`vangui::text::layout`**

| Function | What it does |
|---|---|
| `fn utf8_decode(s: &[u8], pos: &mut usize) -> u32` | Decodes one codepoint at `*pos` and advances it. |
| `fn utf8_encode(cp: u32, out: &mut [u8; 4]) -> usize` | Encodes a codepoint into `out` (at least 4 bytes); returns the length. |
| `fn utf8_seq_len(s: &[u8], pos: usize) -> usize` | Byte length of the sequence at `pos` (1..4). |
| `fn glyph_advance(atlas: &FontAtlas, font: usize, cp: u32) -> f32` | Advance of a codepoint, falling back to '?' and then half the font size. |
| `fn calc_word_wrap_position(atlas: &FontAtlas, font: usize, text: &[u8], start: usize, wrap_width: f32) -> usize` | Where a line starting at `start` must break to fit `wrap_width`: at the last blank that fits, or inside a word wider than the line. |
| `fn line_height_of(atlas: &FontAtlas, font: usize) -> f32` | Line height of a font, or 1.2 × its size when it has none. |
| `fn calc_text_size_bytes(atlas: &FontAtlas, font: usize, text: &[u8], wrap_width: f32) -> Vec2` | Size of the text, wrapped at `wrap_width` when it is > 0. |
| `fn hit_test_text(atlas: &FontAtlas, font: usize, text_pos: Vec2, text: &[u8], click: Vec2) -> usize` | Byte offset of the caret closest to `click` for text drawn at `text_pos`. |
| `fn text_offset_of(atlas: &FontAtlas, font: usize, text: &[u8], pos: usize) -> Vec2` | X offset of byte position `pos` on its line, and the line index (as `y`). |
| `fn find_label_end(text: &[u8]) -> usize` | End of the visible part of a label: the position of the first "##", or the end. |
| `fn visible_label(label: &str) -> &str` | The visible part of a label ("Name##hidden" → "Name"). |

**`vangui::text::rasterizer`**

| Function | What it does |
|---|---|
| `fn rasterize_glyph(outline: &GlyphOutline, scale: f32, shift_x: f32, shift_y: f32, padding: i32) -> RasterResult` | Rasterizes an outline (font units, y up) scaled by `scale` and shifted by (`shift_x`, `shift_y`) pixels, with `padding` empty pixels around it. |

**`vangui::text::rasterizer`** · `AtlasPacker`

| Function | What it does |
|---|---|
| `fn init(w: u32, h: u32)` | Starts packing into a `w` × `h` area. |
| `fn used_height() -> u32` | Bottom of the last shelf. |
| `fn pack(w: u32, h: u32) -> Option<(u32, u32)>` | Places a `w` × `h` rectangle; `None` when it does not fit. |

**`vangui::text::truetype`**

| Function | What it does |
|---|---|
| `fn tt_init_font(data: &[u8]) -> Result<TtFontInfo<'_>, FontError>` | Parses the table directory and the header tables. |
| `fn tt_find_glyph_index(info: &TtFontInfo<'_>, codepoint: u32) -> u16` | Glyph index of a codepoint (0 = missing). |
| `fn tt_get_glyph_metrics(info: &TtFontInfo<'_>, glyph_index: u16) -> GlyphMetrics` | Horizontal metrics of a glyph. |
| `fn tt_get_glyph_outline(info: &TtFontInfo<'_>, glyph_index: u16) -> GlyphOutline` | Outline of a glyph (compound glyphs flattened). |
| `fn tt_scale_for_pixel_height(info: &TtFontInfo<'_>, pixel_height: f32) -> f32` | Scale so ascender − descender spans `pixel_height` (falls back to units per em). |

</details>
<!-- FNS:END -->

---

## 8. Docking and viewports

Docking lets the user arrange windows into tabs and splits inside a dock
space; viewports let windows leave the main window and become windows of
their own.

```rust
ctx.dock_space_over_viewport();
```

**Docking.** `dock_space()` / `dock_space_with(size)`, `dock_space_over_viewport`,
`set_next_window_dock_id`, `set_next_window_class(WindowClass)`,
`get_window_dock_id`, `is_window_docked`, `dock_window`, `undock_window`,
`dock_builder_split`, `dock_builder_clear`, `dock_set_split_ratio`,
`get_dock_node_rect`, `set_docking_with_shift`, `dock_layout_to_string`,
`dock_layout_from_string`. The layout is saved in the settings file.

**Viewports.** `enable_viewports`, `are_viewports_enabled`,
`get_main_viewport`, `get_window_viewport`, `get_mouse_viewport`,
`get_viewports`, `find_viewport_by_id`, `find_viewport_by_platform_handle`,
and `platform_io` / `platform_io_mut`, the `PlatformIO` callbacks a platform
backend installs to create, move and resize OS windows.
`update_platform_windows`, `render_platform_windows_default` and
`destroy_platform_windows` run them; `background_draw_list` and
`foreground_draw_list` draw behind or above every window.

<!-- FNS:BEGIN vangui/src/docking.rs vangui/src/core/viewport.rs -->

<details><summary>Reference: all 48 functions</summary>

**`vangui::docking`** · `Context`

| Function | What it does |
|---|---|
| `fn dock_space_ex(dockspace_id: Id, size: Vec2, flags: DockNodeFlags, window_class: Option<&WindowClass>) -> Id` | Dock space with an explicit ID (several per context), flags and class. |
| `fn dock_space() -> Id` | Dock space inside the current window. |
| `fn dock_space_with(size: Vec2) -> Id` | `dock_space` with every argument. |
| `fn dock_space_over_viewport_ex(dockspace_id: Id, viewport_id: Option<Id>, flags: DockNodeFlags, window_class: Option<&WindowClass>) -> Id` | Dock space covering a viewport (`None`: the main viewport). |
| `fn dock_space_over_viewport_with(dockspace_id: Id, flags: DockNodeFlags, window_class: Option<&WindowClass>) -> Id` | Dock space over the main viewport with an ID, flags and class. |
| `fn dock_space_over_viewport() -> Id` | Full-screen dock space below the main menu bar (one-liner). |
| `fn get_window_id(window_name: &str) -> Id` | ID used by docking for a window name (same as the window's own ID). |
| `fn dock_window(window_id: Id, node_id: Id) -> bool` | Dock a window into `node_id` (dir `None` = as a tab, otherwise split that way). |
| `fn dock_window_with(window_id: Id, node_id: Id, dir: DockDir) -> bool` | `dock_window` with every argument. |
| `fn dock_window_by_name(window_name: &str, node_id: Id, dir: DockDir) -> bool` | Dock a window, by name, into `node_id`. |
| `fn undock_window(window_id: Id) -> bool` | Takes a window out of its dock node. |
| `fn is_window_docked(window_id: Id) -> bool` | Is the window docked somewhere? |
| `fn get_dock_node_rect(node_id: Id) -> Rect` | Rectangle of a dock node (empty when unknown). |
| `fn dock_set_split_ratio(node_id: Id, ratio: f32)` | Sets the ratio of a split node (clamped to 0.05..0.95). |
| `fn dock_builder_split(node_id: Id, dir: DockDir, ratio: f32) -> Option<(Id, Id)>` | Split a leaf node; returns (new node at `dir`, remaining node). |
| `fn dock_builder_clear()` | Clears every dock space (windows float again); floating spaces go away. |
| `fn dock_shutdown()` | Drops the docking state. |
| `fn set_next_window_dock_id(dock_id: Id)` | Dock the next window into a node (cond: Always / Once / FirstUseEver / Appearing). |
| `fn set_next_window_dock_id_with(dock_id: Id, cond: Cond)` | `set_next_window_dock_id` with every argument. |
| `fn set_next_window_class(window_class: Option<&WindowClass>)` | Class of the next window (`None`: the default class). |
| `fn get_window_dock_id() -> Id` | Leaf node the current window is docked in (`NONE` when floating). |
| `fn is_window_dock_floating_host() -> bool` | Is the current window the host of a floating dock node? |
| `fn set_docking_with_shift(on: bool)` | Docking only while Shift is held (1.x ConfigDockingWithShift). |
| `fn dock_layout_to_string() -> String` | The dock layout as text (also written to the ini file). |
| `fn dock_layout_from_string(text: &str)` | Restores a layout written by `Context::dock_layout_to_string`; malformed text keeps the current layout. |

**`vangui::core::viewport`** · `Viewport`

| Function | What it does |
|---|---|
| `fn get_center() -> Vec2` | Centre of the viewport. |
| `fn get_work_center() -> Vec2` | Centre of the work area. |
| `fn window_id() -> Id` | The window that owns this secondary viewport (`NONE` for the main one). |

**`vangui::core::viewport`** · `Context`

| Function | What it does |
|---|---|
| `fn platform_io() -> &PlatformIO` | The backend callbacks and monitors (`get_platform_io`). |
| `fn platform_io_mut() -> &mut PlatformIO` | The backend callbacks and monitors, to install them (`get_platform_io`). |
| `fn enable_viewports(on: bool) -> bool` | Turns multi-viewport on/off. |
| `fn are_viewports_enabled() -> bool` | Multi-viewport on? |
| `fn get_main_viewport() -> &Viewport` | The main viewport (the application window). |
| `fn get_mouse_viewport() -> &Viewport` | The viewport under the mouse: what the backend reported with `Context::add_mouse_viewport_event` (`BackendFlags::HAS_MOUSE_HOVERED_VIEWPORT`), else... |
| `fn get_window_viewport() -> &Viewport` | The viewport of the current window (the main one outside a window). |
| `fn find_viewport_by_id(id: Id) -> Option<&Viewport>` | A viewport by ID. |
| `fn find_viewport_by_id_mut(id: Id) -> Option<&mut Viewport>` | A viewport by ID, mutable (backends write the platform fields). |
| `fn find_viewport_by_platform_handle(handle: usize) -> Option<&Viewport>` | The viewport whose platform handle (or raw handle) is `handle`. |
| `fn get_viewports() -> Vec<&Viewport>` | Every viewport, the main one first. |
| `fn viewports_mut() -> impl Iterator<Item = &mut Viewport>` | Every viewport, mutable (backends write the platform request flags). |
| `fn set_next_window_viewport(viewport_id: Id)` | Renders the next window into the viewport `viewport_id`. |
| `fn get_background_draw_list_for(viewport_id: Option<Id>) -> &mut DrawList` | Background draw list of a viewport (`None` = main). |
| `fn get_foreground_draw_list_for(viewport_id: Option<Id>) -> &mut DrawList` | Foreground draw list of a viewport (`None` = main). |
| `fn add_mouse_viewport_event(viewport_id: Id)` | The platform backend reports which viewport the mouse is over (`NONE` = unknown). |
| `fn viewport_draw_data(viewport_id: Id) -> Option<DrawData<'_>>` | The draw data of a viewport after `render()` (the main one: `Context::draw_data`). |
| `fn update_platform_windows()` | Creates, moves, resizes and destroys the OS windows (call after `render()`). |
| `fn render_platform_windows_default()` | Renders every visible secondary viewport through the callbacks. |
| `fn destroy_platform_windows()` | Destroys every secondary OS window (call before shutting the backends down). |

</details>
<!-- FNS:END -->

---

## 9. Drag and drop

Any item can be a drag source and any item a drop target. Payloads are typed
bytes, so data can move between windows and between modules.

```rust
if ctx.begin_drag_drop_source() {
    ctx.set_drag_drop_payload("ASSET", &index.to_le_bytes());
    ctx.text("Moving asset");
    ctx.end_drag_drop_source();
}
```

`begin_drag_drop_source()`, `set_drag_drop_payload(type, &[u8])`,
`end_drag_drop_source`, `begin_drag_drop_target`,
`accept_drag_drop_payload(Option<&str>)` / `accept_drag_drop_payload_with(Option<&str>, flags)` (returns the bytes when
dropped), `end_drag_drop_target`, `get_drag_drop_payload`,
`is_drag_drop_active`. A `Payload` tells `is_data_type`, `is_preview` and
`is_delivery`. Flags include `SOURCE_EXTERN`, `PAYLOAD_AUTO_EXPIRE`,
`ACCEPT_NO_PREVIEW_TOOLTIP` and `ACCEPT_DRAW_AS_HOVERED`.

<!-- FNS:BEGIN vangui/src/core/dragdrop.rs -->

<details><summary>Reference: all 12 functions</summary>

**`vangui::core::dragdrop`** · `Context`

| Function | What it does |
|---|---|
| `fn begin_drag_drop_source() -> bool` | Makes the last item a drag source; true while it is being dragged (emit the preview, then call `Context::end_drag_drop_source`). |
| `fn begin_drag_drop_source_with(flags: DragDropFlags) -> bool` | `begin_drag_drop_source` with every argument. |
| `fn set_drag_drop_payload(ty: &str, data: &[u8]) -> bool` | Sets what the drag carries; true when a target accepted it this frame. |
| `fn set_drag_drop_payload_with(ty: &str, data: &[u8], _flags: DragDropFlags) -> bool` | `set_drag_drop_payload` with every argument. |
| `fn end_drag_drop_source()` |  |
| `fn begin_drag_drop_target() -> bool` | Makes the last item a drop target; true while a drag hovers it. |
| `fn accept_drag_drop_payload(ty: Option<&str>) -> Option<&[u8]>` | The payload when it matches `ty` (None = any type) and was dropped this frame (or is still being dragged, with `ACCEPT_BEFORE_DELIVERY`). |
| `fn accept_drag_drop_payload_with(ty: Option<&str>, flags: DragDropFlags) -> Option<&[u8]>` | `accept_drag_drop_payload` with every argument. |
| `fn end_drag_drop_target()` |  |
| `fn is_drag_drop_active() -> bool` |  |
| `fn get_drag_drop_payload_type() -> Option<&str>` | The type name of the payload being dragged. |
| `fn get_drag_drop_payload_data() -> Option<&[u8]>` | The bytes of the payload being dragged. |

</details>
<!-- FNS:END -->

---

## 10. Debug tools and logging

Built-in windows for exploring and debugging an interface, and a logger that
captures text to a terminal, a file, the clipboard or a buffer.

**Tool windows.** `show_demo_window`, `show_metrics_window`,
`show_about_window`, `show_style_editor`, `show_user_guide`,
`show_debug_log_window`, `show_id_stack_tool_window`. Debugging:
`debug_log`, `debug_start_item_picker`, `debug_flash_style_color`,
`debug_check_version_and_data_layout`, `version`.

**Logging.** `log_to_tty`, `log_to_file`, `log_to_clipboard`,
`log_to_buffer`, `log_text`, `log_buttons`, `log_finish`, `get_log_buffer`.

**Testing.** `testing::DrawDump` records a frame's draw data, compares two
recordings and reports the first difference.

<!-- FNS:BEGIN vangui/src/widgets/debug_windows.rs vangui/src/widgets/demo.rs vangui/src/testing.rs -->

<details><summary>Reference: all 21 functions</summary>

**`vangui::widgets::debug_windows`** · `Context`

| Function | What it does |
|---|---|
| `fn show_metrics_window()` | Frame time, draw-data sizes, windows, the hovered / focused / active items and the open popups. |
| `fn show_metrics_window_with(p_open: Option<&mut bool>)` | `show_metrics_window` with every argument. |
| `fn show_about_window()` | `show_about_window` with the default arguments. |
| `fn show_about_window_with(p_open: Option<&mut bool>)` | `show_about_window` with every argument. |
| `fn show_user_guide()` | The basic controls, as bullet points. |
| `fn show_style_editor()` | Theme buttons, size sliders and a colour editor for the current style. |
| `fn show_style_editor_with(reference: Option<&Style>)` | `show_style_editor` with every argument. |
| `fn show_debug_log_window()` | The context's debug log, newest at the bottom. |
| `fn show_debug_log_window_with(p_open: Option<&mut bool>)` | `show_debug_log_window` with every argument. |
| `fn show_id_stack_tool_window()` | The hovered and active item ids and the ID stack at this window. |
| `fn show_id_stack_tool_window_with(p_open: Option<&mut bool>)` | `show_id_stack_tool_window` with every argument. |

**`vangui::widgets::demo`** · `Context`

| Function | What it does |
|---|---|
| `fn show_demo_window()` | The demo window: every widget, with a menu bar, tables, popups, tabs, drag and drop, toasts and the style editor. |
| `fn show_demo_window_with(p_open: Option<&mut bool>)` | `show_demo_window` with every argument. |

**`vangui::testing`** · `DrawDump`

| Function | What it does |
|---|---|
| `fn from_draw_data(dd: &DrawData<'_>) -> DrawDump` | Captures a frame's draw data. |
| `fn to_bytes() -> Vec<u8>` | Serializes to the VGDD format. |
| `fn parse(bytes: &[u8]) -> Result<DrawDump, String>` | Parses a VGDD dump. |
| `fn first_difference(other: &DrawDump) -> Option<String>` | The first difference between two dumps (floats compared bit for bit), described for a test failure; `None` when identical. |
| `fn total_vertices() -> usize` | Total vertices over all lists. |
| `fn total_indices() -> usize` | Total indices over all lists. |

**`vangui::testing`**

| Function | What it does |
|---|---|
| `fn window_pos(ctx: &crate::core::context::Context, name: &str) -> Option<Vec2>` | White-box window lookup for tests outside this crate that the C++ suite wrote against `vg_internal.vg.h` (`find_window_by_name(name)->pos`): the po... |
| `fn cff_test_font() -> Vec<u8>` | A minimal bare CFF font (Adobe Technical Note #5176) for tests of the FreeType path: the built-in TrueType parser rejects it, FreeType opens it. |

</details>
<!-- FNS:END -->

---

## 11. Draw lists

Everything VanGUI-RS shows ends up in draw lists: vertices, 32-bit indices and
commands. Draw into a window's list for custom graphics, or into the
background and foreground lists for overlays.

```rust
if let Some(dl) = ctx.window_draw_list() {
    dl.add_line(a, b, Color::rgb(200, 200, 210));                                      // 1 px
    dl.add_rect_filled_with(min, max, Color::rgb(40, 40, 48), 6.0, DrawFlags::NONE);   // rounded
    dl.add_circle_with(centre, 24.0, Color::rgb(230, 190, 120), 0, 2.0);               // 2 px outline
}
```

**Shapes.** `add_line`, `add_rect`, `add_rect_filled`,
`add_rect_filled_multicolor`, `add_quad` (`_filled`), `add_triangle`
(`_filled`), `add_triangle_filled_multicolor`, `add_circle` (`_filled`),
`add_ngon` (`_filled`), `add_ellipse` (`_filled`), `add_text`,
`add_polyline`, `add_convex_poly_filled`, `add_concave_poly_filled`,
`add_bezier_cubic`, `add_bezier_quadratic`.

**Images and callbacks.** `add_image`, `add_image_quad`, `add_image_rounded`,
`add_callback` (a `UserCallback`), `add_sampler_filter`.

**Paths.** `path_line_to`, `path_arc_to`, `path_bezier_*`, `path_rect`,
`path_fill_convex`, `path_stroke`.

**State.** `push_clip_rect` / `pop_clip_rect`, `push_texture` /
`pop_texture`, and channels for drawing out of order (`DrawListSplitter`).
`DrawFlags` round corners and close paths; `DrawListFlags` control
anti-aliasing.

**Frame output.** `DrawData` holds a frame's lists (`draw_lists`,
`total_vtx_count`, `display_pos`, `display_size`, `framebuffer_scale`).
Special commands are a `DrawCallback`: a backdrop blur, a sampler change or a
user callback. `vangui::draw::blur` holds the blur helpers that renderers
share.

<!-- FNS:BEGIN vangui/src/draw/draw_list.rs vangui/src/draw/primitives.rs vangui/src/draw/blur.rs -->

<details><summary>Reference: all 124 functions</summary>

**`vangui::draw::draw_list`** · `DrawList`

| Function | What it does |
|---|---|
| `fn new() -> DrawList` |  |
| `fn vertices() -> &[DrawVert]` |  |
| `fn vertices_mut() -> &mut [DrawVert]` | Writable vertices, for post-transforms of what was just drawn. |
| `fn indices() -> &[DrawIdx]` |  |
| `fn commands() -> &[DrawCmd]` |  |
| `fn vtx_count() -> u32` |  |
| `fn idx_count() -> u32` |  |
| `fn set_default_texture(tex: TextureId, white_uv: Vec2)` | Texture used by solid primitives (the font atlas) and its white texel UV. |
| `fn white_uv() -> Vec2` |  |
| `fn aa_lines() -> bool` |  |
| `fn aa_fill() -> bool` |  |
| `fn clear()` |  |
| `fn release_memory()` | `clear()` and give the buffers' memory back (long-unused windows). |
| `fn reset_for_new_frame()` | Clears for the next frame, keeping capacity (steady frames allocate nothing). |
| `fn channels_split(count: i32)` |  |
| `fn channels_set_current(index: i32)` |  |
| `fn channels_merge()` |  |
| `fn channels_count() -> i32` |  |
| `fn clip_rect() -> Rect` | Clip rect in effect. |
| `fn push_clip_rect(rect: Rect)` | Pushes a clip rect (intersected with the current one by default). |
| `fn push_clip_rect_with(rect: Rect, intersect_with_current: bool)` | `push_clip_rect` with every argument. |
| `fn push_clip_rect_full_screen()` |  |
| `fn pop_clip_rect()` |  |
| `fn push_texture(id: TextureId)` |  |
| `fn pop_texture()` |  |
| `fn add_callback(func: fn(&DrawCmd, usize), user_data: usize)` | Appends an application callback command. |
| `fn add_sampler_filter(filter: SamplerFilter)` | Switches texture filtering for the following commands of this list. |
| `fn sampler_command(cmd: &DrawCmd) -> Option<SamplerFilter>` | True for a sampler-filter command; returns its filter. |
| `fn is_blur_command(cmd: &DrawCmd) -> bool` | True for a backdrop-blur command. |
| `fn blur_request(cmd: &DrawCmd) -> Option<&BlurRequest>` | The request of a blur command of this list. |
| `fn add_backdrop_blur(min: Vec2, max: Vec2, radius: f32)` | Blurs what is already drawn behind [min, max] (rounded), then fills the panel with `tint`. |
| `fn add_backdrop_blur_with(min: Vec2, max: Vec2, radius: f32, rounding: f32, tint: Color, saturation: f32)` | `add_backdrop_blur` with every argument. |
| `fn clone_output() -> DrawList` | Deep copy of the recorded output (vertices, indices, commands, blurs). |
| `fn scale_clip_rects(scale: Vec2)` | Scales every command's clip rect (renderers working in framebuffer pixels). |
| `fn raw_buffers() -> (&mut Vec<DrawVert>, &mut Vec<DrawIdx>, &mut Vec<DrawCmd>)` | Direct access to the current channel's buffers. |
| `fn raw_buffers_changed()` |  |
| `fn prim_reserve(vtx_count: u32, idx_count: u32) -> DrawIdx` | Reserves space; returns the base vertex index. |
| `fn prim_unreserve(vtx_count: u32, idx_count: u32)` | Gives back the tail of the last reservation. |
| `fn prim_write_vtx(pos: Vec2, uv: Vec2, col: Color)` |  |
| `fn prim_write_idx(idx: DrawIdx)` |  |
| `fn prim_rect(a: Vec2, c: Vec2, col: Color)` |  |
| `fn prim_rect_uv(a: Vec2, c: Vec2, uv_a: Vec2, uv_c: Vec2, col: Color)` |  |
| `fn prim_quad_uv(a: Vec2, b: Vec2, c: Vec2, d: Vec2, uv_a: Vec2, uv_b: Vec2, uv_c: Vec2, uv_d: Vec2, col: Color)` |  |

**`vangui::draw::draw_list`** · `DrawListSplitter`

| Function | What it does |
|---|---|
| `fn split(list: &mut DrawList, count: i32)` |  |
| `fn set_current_channel(list: &mut DrawList, index: i32)` |  |
| `fn merge(list: &mut DrawList)` |  |
| `fn clear()` | Nothing to free: the channels belong to the list. |

**`vangui::draw::draw_list`** · `DrawData`

| Function | What it does |
|---|---|
| `fn is_valid() -> bool` | Something to draw on a non-empty display. |
| `fn add_draw_list(list: &'a DrawList)` | Appends a list (e.g. |
| `fn get_vtx_data() -> Vec<DrawVert>` | Flattened vertices of every list. |
| `fn get_idx_data() -> Vec<DrawIdx>` | Flattened indices, rebased into the flattened vertex buffer. |
| `fn get_cmd_data() -> Vec<DrawCmd>` | Flattened commands (idx_offset rebased). |
| `fn get_deindexed_vtx_data() -> Vec<DrawVert>` | Vertices expanded per index (renderers without index buffers). |
| `fn clear()` |  |

**`vangui::draw::primitives`** · `DrawList`

| Function | What it does |
|---|---|
| `fn calc_circle_segments(radius: f32) -> i32` | Segments for a full circle of this radius (12..512). |
| `fn path_clear()` |  |
| `fn path_line_to(p: Vec2)` |  |
| `fn path_line_to_merge_duplicate(p: Vec2)` |  |
| `fn path_arc_to_fast(center: Vec2, radius: f32, a_min_of_12: i32, a_max_of_12: i32)` | Arc in twelfths of a circle (0 = +x, 3 = +y, 12 = full turn). |
| `fn path_arc_to(center: Vec2, radius: f32, a_min: f32, a_max: f32)` | Arc from `a_min` to `a_max` radians (segments 0 = adaptive). |
| `fn path_arc_to_with(center: Vec2, radius: f32, a_min: f32, a_max: f32, segments: i32)` | `path_arc_to` with every argument. |
| `fn path_elliptical_arc_to(center: Vec2, radius: Vec2, rot: f32, a_min: f32, a_max: f32)` | Elliptical arc, rotated by `rot` radians. |
| `fn path_elliptical_arc_to_with(center: Vec2, radius: Vec2, rot: f32, a_min: f32, a_max: f32, segments: i32)` | `path_elliptical_arc_to` with every argument. |
| `fn path_bezier_cubic_to(p1: Vec2, p2: Vec2, p3: Vec2)` | `path_bezier_cubic_to` with the default arguments. |
| `fn path_bezier_cubic_to_with(p1: Vec2, p2: Vec2, p3: Vec2, segments: i32)` | `path_bezier_cubic_to` with every argument. |
| `fn path_bezier_quadratic_to(p1: Vec2, p2: Vec2)` | `path_bezier_quadratic_to` with the default arguments. |
| `fn path_bezier_quadratic_to_with(p1: Vec2, p2: Vec2, segments: i32)` | `path_bezier_quadratic_to` with every argument. |
| `fn path_rect(a: Vec2, b: Vec2)` | Rectangle path with optional per-corner rounding. |
| `fn path_rect_with(a: Vec2, b: Vec2, rounding: f32, flags: DrawFlags)` | `path_rect` with every argument. |
| `fn path_stroke(col: Color, closed: bool)` | `path_stroke` with the default arguments. |
| `fn path_stroke_with(col: Color, closed: bool, thickness: f32)` | `path_stroke` with every argument. |
| `fn path_fill_convex(col: Color)` |  |
| `fn path_fill_concave(col: Color)` |  |
| `fn add_line(p1: Vec2, p2: Vec2, col: Color)` | Line (axis-aligned thin lines snap to pixel centres). |
| `fn add_line_with(p1: Vec2, p2: Vec2, col: Color, thickness: f32)` | `add_line` with every argument. |
| `fn add_line_h(x1: f32, x2: f32, y: f32, col: Color)` | Pixel-aligned horizontal line. |
| `fn add_line_h_with(x1: f32, x2: f32, y: f32, col: Color, thickness: f32)` | `add_line_h` with every argument. |
| `fn add_line_v(x: f32, y1: f32, y2: f32, col: Color)` | Pixel-aligned vertical line. |
| `fn add_line_v_with(x: f32, y1: f32, y2: f32, col: Color, thickness: f32)` | `add_line_v` with every argument. |
| `fn add_rect(min: Vec2, max: Vec2, col: Color)` | Rectangle outline, stroked inside the rectangle. |
| `fn add_rect_with(min: Vec2, max: Vec2, col: Color, rounding: f32, thickness: f32, flags: DrawFlags)` | `add_rect` with every argument. |
| `fn add_rect_filled(min: Vec2, max: Vec2, col: Color)` | `add_rect_filled` with the default arguments. |
| `fn add_rect_filled_with(min: Vec2, max: Vec2, col: Color, rounding: f32, flags: DrawFlags)` | `add_rect_filled` with every argument. |
| `fn add_rect_filled_multicolor(min: Vec2, max: Vec2, tl: Color, tr: Color, br: Color, bl: Color)` |  |
| `fn add_triangle_filled_multicolor(p1: Vec2, p2: Vec2, p3: Vec2, c1: Color, c2: Color, c3: Color)` |  |
| `fn add_quad(p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2, col: Color)` | `add_quad` with the default arguments. |
| `fn add_quad_with(p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2, col: Color, thickness: f32)` | `add_quad` with every argument. |
| `fn add_quad_filled(p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2, col: Color)` |  |
| `fn add_triangle(p1: Vec2, p2: Vec2, p3: Vec2, col: Color)` | `add_triangle` with the default arguments. |
| `fn add_triangle_with(p1: Vec2, p2: Vec2, p3: Vec2, col: Color, thickness: f32)` | `add_triangle` with every argument. |
| `fn add_triangle_filled(p1: Vec2, p2: Vec2, p3: Vec2, col: Color)` |  |
| `fn add_circle(c: Vec2, r: f32, col: Color)` | Circle outline (segments 0 = adaptive). |
| `fn add_circle_with(c: Vec2, r: f32, col: Color, segments: i32, thickness: f32)` | `add_circle` with every argument. |
| `fn add_circle_filled(c: Vec2, r: f32, col: Color)` | `add_circle_filled` with the default arguments. |
| `fn add_circle_filled_with(c: Vec2, r: f32, col: Color, segments: i32)` | `add_circle_filled` with every argument. |
| `fn add_ngon(c: Vec2, r: f32, col: Color, n: i32)` | `add_ngon` with the default arguments. |
| `fn add_ngon_with(c: Vec2, r: f32, col: Color, n: i32, thickness: f32)` | `add_ngon` with every argument. |
| `fn add_ngon_filled(c: Vec2, r: f32, col: Color, n: i32)` |  |
| `fn add_ellipse(c: Vec2, rx: f32, ry: f32, col: Color)` | `add_ellipse` with the default arguments. |
| `fn add_ellipse_with(c: Vec2, rx: f32, ry: f32, col: Color, rot: f32, segments: i32, thickness: f32)` | `add_ellipse` with every argument. |
| `fn add_ellipse_filled(c: Vec2, rx: f32, ry: f32, col: Color)` | `add_ellipse_filled` with the default arguments. |
| `fn add_ellipse_filled_with(c: Vec2, rx: f32, ry: f32, col: Color, rot: f32, segments: i32)` | `add_ellipse_filled` with every argument. |
| `fn add_bezier_cubic(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, col: Color)` | `add_bezier_cubic` with the default arguments. |
| `fn add_bezier_cubic_with(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, col: Color, thickness: f32, segments: i32)` | `add_bezier_cubic` with every argument. |
| `fn add_bezier_quadratic(p0: Vec2, p1: Vec2, p2: Vec2, col: Color)` | `add_bezier_quadratic` with the default arguments. |
| `fn add_bezier_quadratic_with(p0: Vec2, p1: Vec2, p2: Vec2, col: Color, thickness: f32, segments: i32)` | `add_bezier_quadratic` with every argument. |
| `fn add_polyline(points: &[Vec2], col: Color, closed: bool)` | `add_polyline` with the default arguments. |
| `fn add_polyline_with(points: &[Vec2], col: Color, closed: bool, thickness: f32)` | `add_polyline` with every argument. |
| `fn add_convex_poly_filled(points: &[Vec2], col: Color)` |  |
| `fn add_concave_poly_filled(points: &[Vec2], col: Color)` |  |
| `fn add_image(id: TextureId, min: Vec2, max: Vec2)` | `add_image` with the default arguments. |
| `fn add_image_with(id: TextureId, min: Vec2, max: Vec2, uv_min: Vec2, uv_max: Vec2, col: Color)` | `add_image` with every argument. |
| `fn add_image_quad(id: TextureId, p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2)` | `add_image_quad` with the default arguments. |
| `fn add_image_quad_with(id: TextureId, p1: Vec2, p2: Vec2, p3: Vec2, p4: Vec2, uv1: Vec2, uv2: Vec2, uv3: Vec2, uv4: Vec2, col: Color)` | `add_image_quad` with every argument. |
| `fn add_image_rounded(id: TextureId, min: Vec2, max: Vec2, uv_min: Vec2, uv_max: Vec2, col: Color, rounding: f32)` | `add_image_rounded` with the default arguments. |
| `fn add_image_rounded_with(id: TextureId, min: Vec2, max: Vec2, uv_min: Vec2, uv_max: Vec2, col: Color, rounding: f32, flags: DrawFlags)` | `add_image_rounded` with every argument. |
| `fn add_text_font(atlas: &FontAtlas, font: usize, pos: Vec2, col: Color, text: &[u8], wrap_width: f32)` | UTF-8 text in `font` of `atlas`. |

**`vangui::draw::blur`**

| Function | What it does |
|---|---|
| `fn sigma_for(radius: f32) -> f32` | Sigma in framebuffer pixels for a requested blur radius. |
| `fn downsample(sigma: f32) -> i32` | Power of two the region is reduced by (sigma / factor <= MAX_SIGMA, at most 8). |
| `fn margin(sigma: f32) -> f32` | How far outside the panel the copy reaches. |
| `fn make_kernel(sigma: f32) -> Kernel` | Gaussian kernel for `sigma` (a single tap below 0.3). |
| `fn region_for(x0: f32, y0: f32, x1: f32, y1: f32, m: f32, fb_w: i32, fb_h: i32) -> Option<Region>` | The panel grown by `m`, clipped; `None` when less than 2×2 is on screen. |
| `fn rounded_rect_sdf(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32` | Signed distance from (px, py) to a rounded rectangle (negative inside). |
| `fn make_pass(req: &BlurRequest, display_pos: Vec2, scale: Vec2, fb_w: i32, fb_h: i32) -> Option<Pass>` | Maps a request into framebuffer pixels; `None` when nothing is visible. |

</details>
<!-- FNS:END -->

---

## 12. The one-liner layer

Short forms of the common patterns. Every scope takes a closure and always
closes itself, even on an early return.

```rust
ctx.window("Stats", |ui| ui.text(format!("{fps} fps")));
ctx.button_then("Save", || save());                       // runs the closure when clicked
if ctx.on_button("Save") { save(); }                      // the same, as a bool
ctx.slider("Volume", &mut volume, 0.0f32, 1.0);           // any Scalar type
ctx.drag_with("Speed", &mut speed, 0.1, 0.0, 0.0);
ctx.input_value("Name", &mut name);                       // a String or any number
ctx.combo_range("Mode", &mut mode, &["Fast", "Safe"]);    // any list of strings
ctx.tooltip("Saves the file");
ctx.tree("Advanced", |ui| { /* ... */ });
ctx.table_of("Files", &mut files, &columns);              // a table from a slice
if ctx.shortcut(ModFlags::CTRL, Key::S) { save(); }
```

**Scopes.** `window`, `child`, `tree`, `section`, `menu`, `popup`,
`tab_bar`, `tab`, `group`, `disabled`, `indented`, `with_id`,
`with_style(...)` (a `StyleBuilder`), `item_flag`. The guard forms return a
`Scope` that ends the block when it is dropped: `scoped_window`,
`scoped_child`, `scoped_id`, `scoped_color`, `scoped_style_var`,
`scoped_table`, `scoped_tree_node`, `scoped_menu`, `scoped_popup`,
`scoped_font`, and more. A `Scope` dereferences to the `Context`, so calls go
through it.

**Widgets.** `button_then(label, action)`, `on_button`, `checkbox`,
`slider`, `drag`, `input_value`, `combo_range`, `enum_combo`,
`color(label, &mut Color)`, `tooltip`, `help_marker`, `text_fmt`,
`text_colored_fmt`, `bullet_fmt`, `kv(key, value)`, `prop(label, fn)` (a
labelled property row).

**Collections.** `table_of(label, items, columns)` with `ColumnDef`
(`ColumnRenderFn`), `list_of`, `select_list`.

**Controller and actions.** `pad(button)`, `on_pad`, `pad_axis`,
`pad_stick`, `pad_trigger`, `pad_rumble`; `fire(action)`,
`fire_down(action)`, `move_axis(negative, positive)`.

**Media.** `load_wav`, `play_audio`, `open_video`, `video_frame`.

**Headless frames.** `frame(ui)` runs one complete frame and returns its
draw data, for tests and tools; `frame_with(events, ui)` feeds input events
first.

**Shorthand** (`vangui::app::shorthand`). `kbd`, `centered_text`, `spacer`,
`hspacer`, `text_badge`, `toggle_button`, `property`, `bind`,
`toast_progress`, `toast_dismiss`, `confirm`, `prompt`, `alert`,
`ask_confirm`, `ask_yes_no`, `ask_prompt`, `debounced`, `throttled`,
`notification_center`, and `AsyncTask` (`is_running`, `just_finished`).

<!-- FNS:BEGIN vangui/src/oneliners.rs vangui/src/scope.rs vangui/src/app/shorthand.rs -->

<details><summary>Reference: all 165 functions</summary>

**`vangui::oneliners`** · `ColumnDef`

| Function | What it does |
|---|---|
| `fn new(header: &'f str, render: impl Fn(&mut Context, &mut T) + 'f) -> Self` |  |
| `fn with_flags(flags: TableColumnFlags) -> Self` |  |

**`vangui::oneliners`** · `StyleBuilder`

| Function | What it does |
|---|---|
| `fn new(ctx: &Context) -> StyleBuilder` | A builder holding a copy of `ctx`'s style (`VgStyleBuilder{}`). |
| `fn window_padding(pad: Vec2) -> Self` |  |
| `fn frame_padding(pad: Vec2) -> Self` |  |
| `fn frame_rounding(r: f32) -> Self` |  |
| `fn window_rounding(r: f32) -> Self` |  |
| `fn item_spacing(sp: Vec2) -> Self` |  |
| `fn indent_spacing(sp: f32) -> Self` |  |
| `fn font_size(sz: f32) -> Self` |  |
| `fn color(idx: StyleColor, col: Color) -> Self` |  |
| `fn apply(ctx: &mut Context)` | Writes the style into the context (`get_style() = style`). |

**`vangui::oneliners`**

| Function | What it does |
|---|---|
| `const fn static_id(s: &str) -> Id` | Compile-time ID: FNV-1a over the bytes (`vg_static_id`). |
| `fn load_wav(path: impl AsRef<std::path::Path>, clip: &mut AudioClip) -> bool` | Loads a WAV file into `clip`; false (clip unchanged) on failure (`load_wav`). |
| `fn open_video(path: impl AsRef<std::path::Path>, player: &mut VideoPlayer) -> bool` | Opens an uncompressed AVI into `player` (`open_video`). |
| `fn video_frame(player: &VideoPlayer) -> &VideoFrame` | The player's current frame (`video_frame`). |

**`vangui::oneliners`** · `Context`

| Function | What it does |
|---|---|
| `fn scoped_window(name: &str) -> Scope<'_>` | `VgScopedWindow`: `begin()` now, `end()` when the scope drops (always). |
| `fn scoped_window_with(name: &str, p_open: Option<&mut bool>, flags: WindowFlags) -> Scope<'_>` | `scoped_window` with every argument. |
| `fn scoped_child(id: &str) -> Scope<'_>` | `VgScopedChild` (the `bool border` overload of `begin_child`); `end_child()` always. |
| `fn scoped_child_with(id: &str, size: Vec2, border: bool, flags: WindowFlags) -> Scope<'_>` | `scoped_child` with every argument. |
| `fn scoped_color(idx: StyleColor, col: Color) -> Scope<'_>` | `VgScopedColor`. |
| `fn scoped_style_var(var: StyleVar, val: f32) -> Scope<'_>` | `VgScopedStyleVar` (float). |
| `fn scoped_style_var_vec2(var: StyleVar, val: Vec2) -> Scope<'_>` | `VgScopedStyleVar` (vector). |
| `fn scoped_id<I: IdSource + ?Sized>(id: &I) -> Scope<'_>` | `VgScopedID` (string, integer or pointer). |
| `fn scoped_disabled() -> Scope<'_>` | `VgScopedDisabled`. |
| `fn scoped_disabled_with(disabled: bool) -> Scope<'_>` | `scoped_disabled` with every argument. |
| `fn scoped_group() -> Scope<'_>` | `VgScopedGroup`. |
| `fn scoped_tab_bar(id: &str) -> Scope<'_>` | `VgScopedTabBar`: `end_tab_bar()` only when visible. |
| `fn scoped_tab_bar_with(id: &str, flags: TabBarFlags) -> Scope<'_>` | `scoped_tab_bar` with every argument. |
| `fn scoped_popup(id: &str) -> Scope<'_>` | `VgScopedPopup`: `end_popup()` only when visible. |
| `fn scoped_popup_with(id: &str, flags: WindowFlags) -> Scope<'_>` | `scoped_popup` with every argument. |
| `fn scoped_tree_node(label: &str) -> Scope<'_>` | `VgScopedTreeNode`: `tree_pop()` only when open. |
| `fn scoped_tree_node_with(label: &str, flags: TreeNodeFlags) -> Scope<'_>` | `scoped_tree_node` with every argument. |
| `fn scoped_menu_bar() -> Scope<'_>` | `VgScopedMenuBar`. |
| `fn scoped_menu(label: &str) -> Scope<'_>` | `VgScopedMenu`. |
| `fn scoped_menu_with(label: &str, enabled: bool) -> Scope<'_>` | `scoped_menu` with every argument. |
| `fn scoped_combo(label: &str, preview: &str) -> Scope<'_>` | `VgScopedCombo`. |
| `fn scoped_combo_with(label: &str, preview: &str, flags: ComboFlags) -> Scope<'_>` | `scoped_combo` with every argument. |
| `fn scoped_table(id: &str, columns: i32) -> Scope<'_>` | `VgScopedTable`. |
| `fn scoped_table_with(id: &str, columns: i32, flags: TableFlags, size: Vec2) -> Scope<'_>` | `scoped_table` with every argument. |
| `fn scoped_tab_item(label: &str) -> Scope<'_>` | `VgScopedTabItem`. |
| `fn scoped_tab_item_with(label: &str, p_open: Option<&mut bool>, flags: TabItemFlags) -> Scope<'_>` | `scoped_tab_item` with every argument. |
| `fn scoped_tooltip() -> Scope<'_>` | `VgScopedTooltip`. |
| `fn scoped_item_width(w: f32) -> Scope<'_>` | `VgScopedItemWidth`. |
| `fn scoped_indent() -> Scope<'_>` | `VgScopedIndent` (0 = the style's indent spacing). |
| `fn scoped_indent_with(width: f32) -> Scope<'_>` | `scoped_indent` with every argument. |
| `fn scoped_font(font_index: usize) -> Scope<'_>` | `VgScopedFont` (the font at its native size). |
| `fn scoped_opacity(alpha: f32) -> Scope<'_>` | `VgOpacityScope`: `push_opacity` now, `pop_opacity` on drop (`None` = the current window's list). |
| `fn scoped_opacity_with(alpha: f32, target: Option<crate::core::context::DrawTarget>) -> Scope<'_>` | `scoped_opacity` with every argument. |
| `fn scoped_transform(m: &crate::effects::draw::Transform) -> Scope<'_>` | `VgTransformScope`. |
| `fn scoped_transform_with(m: &crate::effects::draw::Transform, target: Option<crate::core::context::DrawTarget>) -> Scope<'_>` | `scoped_transform` with every argument. |
| `fn scoped_style_sheet(selector: &str) -> Scope<'_>` | `VgStyleSheetScope` (the leading dot of the selector is optional). |
| `fn scoped_box() -> Scope<'_>` | `VgBoxScope`: ends the box begun by `begin_hbox` / `begin_vbox` / `begin_grid` on drop. |
| `fn scoped_invalid(invalid: bool) -> Scope<'_>` | `VgInvalidScope`: the fields of the scope are tinted invalid when `invalid`. |
| `fn scoped_loading_overlay<'s>(id: &str, busy: bool, label: Option<&'s str>) -> Scope<'s>` | `VgLoadingOverlayScope`: open when the overlay is visible; `end_loading_overlay_with(label)` always runs on drop. |
| `fn enum_combo<E: ComboEnum>(label: &str, value: &mut E, names: &[&str]) -> bool` | Combo over an enum's values named by `names[index]` (`enum_combo`). |
| `fn table_of<T>(label: &str, items: &mut [T], columns: &[ColumnDef<'_, T>]) -> bool` | A table of `items`, one row each, with a header row (`table_of`); false when the table is not visible. |
| `fn table_of_with<T>(label: &str, items: &mut [T], columns: &[ColumnDef<'_, T>], flags: TableFlags) -> bool` | `table_of` with every argument. |
| `fn list_of<T, S: AsRef<str>>(label: &str, items: &[T], selected: &mut i32, label_fn: impl FnMut(&T) -> S) -> bool` | A list box of `items` labelled by `label_fn`; clicking selects (`list_of`). |
| `fn list_of_with<T, S: AsRef<str>>(label: &str, items: &[T], selected: &mut i32, label_fn: impl FnMut(&T) -> S, size: Vec2) -> bool` | `list_of` with every argument. |
| `fn prop<R>(label: &str, widget_fn: impl FnOnce(&mut Context) -> R) -> R` | Labeled property row: the label, then the widget at x = 140 filling the rest of the line (`prop`). |
| `fn with_style(overrides: &[StyleOverride], f: impl FnOnce(&mut Context))` | Colour overrides for the duration of `f` (`with_style`). |
| `fn style_builder() -> StyleBuilder` | A `StyleBuilder` starting from this context's style. |
| `fn text_fmt(args: core::fmt::Arguments<'_>)` | `text_fmt("{} fps", fps)` → `ctx.text_fmt(format_args!("{} fps", fps))`. |
| `fn text_colored_fmt(col: Color, args: core::fmt::Arguments<'_>)` | Coloured formatted text (`text_colored_fmt`). |
| `fn bullet_fmt(args: core::fmt::Arguments<'_>)` | Bullet + formatted text (`bullet_fmt`). |
| `fn window(name: &str, body: impl FnOnce(&mut Context)) -> bool` | A window whose body runs when visible (`window(name, body)`); true when visible. |
| `fn window_with(name: &str, p_open: Option<&mut bool>, flags: WindowFlags, body: impl FnOnce(&mut Context)) -> bool` | `window` with every argument. |
| `fn child(id: &str, size: Vec2, body: impl FnOnce(&mut Context)) -> bool` | A child region (`child(id, size, body, border)`). |
| `fn child_with(id: &str, size: Vec2, border: bool, body: impl FnOnce(&mut Context)) -> bool` | `child` with every argument. |
| `fn tree(label: &str, body: impl FnOnce(&mut Context)) -> bool` | A tree node popped after the body (`tree(label, body, flags)`). |
| `fn tree_with(label: &str, flags: TreeNodeFlags, body: impl FnOnce(&mut Context)) -> bool` | `tree` with every argument. |
| `fn section(label: &str, body: impl FnOnce(&mut Context)) -> bool` | A collapsing header whose body runs when open (`section`). |
| `fn section_with(label: &str, flags: TreeNodeFlags, body: impl FnOnce(&mut Context)) -> bool` | `section` with every argument. |
| `fn menu(label: &str, body: impl FnOnce(&mut Context)) -> bool` | A menu (`menu(label, body, enabled)`). |
| `fn menu_with(label: &str, enabled: bool, body: impl FnOnce(&mut Context)) -> bool` | `menu` with every argument. |
| `fn popup(id: &str, body: impl FnOnce(&mut Context)) -> bool` | A popup (`popup(id, body)`). |
| `fn tab(label: &str, body: impl FnOnce(&mut Context)) -> bool` | A tab item (`tab(label, body, p_open)`). |
| `fn tab_with(label: &str, p_open: Option<&mut bool>, body: impl FnOnce(&mut Context)) -> bool` | `tab` with every argument. |
| `fn group(body: impl FnOnce(&mut Context))` | A group (`group(body)`). |
| `fn disabled(is_disabled: bool, body: impl FnOnce(&mut Context))` | Disabled items when `is_disabled` (`disabled(is_disabled, body)`). |
| `fn indented(body: impl FnOnce(&mut Context))` | Indented items (`indented(body, width)`). |
| `fn indented_with(width: f32, body: impl FnOnce(&mut Context))` | `indented` with every argument. |
| `fn with_id<I: IdSource + ?Sized>(id: &I, body: impl FnOnce(&mut Context))` | Items under a pushed ID (`with_id(id, body)`). |
| `fn on_button(label: &str) -> bool` | Same as `button()`: reads as `if ctx.on_button("Save") { save() }`. |
| `fn on_button_with(label: &str, size: Vec2) -> bool` | `on_button` with every argument. |
| `fn button_then(label: &str, action: impl FnOnce()) -> bool` | A button that runs `action` when clicked (`button(label, action)`). |
| `fn tooltip(s: impl AsRef<str>)` | Tooltip text for the last item, after a short hover delay (`tooltip`). |
| `fn help_marker(s: &str)` | "(?)" marker showing `s` when hovered (`help_marker`). |
| `fn slider<T: Scalar>(label: &str, v: &mut T, v_min: T, v_max: T) -> bool` | Slider for any scalar type (`slider<T>`): `ctx.slider("Level", &mut level, 1, 99)`. |
| `fn drag<T: Scalar>(label: &str, v: &mut T) -> bool` | Drag for any scalar type (`drag<T>`); for types other than f32 / i32, `v_min >= v_max` means no range. |
| `fn drag_with<T: Scalar>(label: &str, v: &mut T, speed: f32, v_min: T, v_max: T) -> bool` | `drag` with every argument. |
| `fn input_value<T: InputValue + ?Sized>(label: &str, v: &mut T) -> bool` | Text or numeric input (`input(label, v)`): `String` or any scalar. |
| `fn combo_range<S: AsRef<str>>(label: &str, current: &mut i32, items: &[S]) -> bool` | Combo over any list of strings (`combo(label, current, range)`). |
| `fn color(label: &str, c: &mut Color) -> bool` | Colour editor for a `Color` (`color(label, c, flags)`). |
| `fn color_with(label: &str, c: &mut Color, flags: ColorEditFlags) -> bool` | `color` with every argument. |
| `fn tab_bar(id: &str, body: impl FnOnce(&mut Context)) -> bool` | A tab bar around `body` (`tab_bar(id, body, flags)`). |
| `fn tab_bar_with(id: &str, flags: TabBarFlags, body: impl FnOnce(&mut Context)) -> bool` | `tab_bar` with every argument. |
| `fn item_flag(flag: ItemFlags, enabled: bool, body: impl FnOnce(&mut Context))` | Items of `body` get an item flag (`item_flag(flag, enabled, body)`). |
| `fn select_list<S: AsRef<str>>(sel: &mut SelectionStorage, items: &[S]) -> bool` | A whole multi-select list in one call (Ctrl/Shift-click, Ctrl+A, box-select, Escape) (`select_list`); true when the selection changed. |
| `fn select_list_with<S: AsRef<str>>(sel: &mut SelectionStorage, items: &[S], flags: MultiSelectFlags) -> bool` | `select_list` with every argument. |
| `fn kv<T: core::fmt::Display + ?Sized>(key: &str, value: &T)` | Labeled value row: the key dimmed, the value at 9 em (`kv`). |
| `fn frame(ui: impl FnOnce(&mut Context)) -> DrawData<'_>` | One whole frame: feeds `events`, runs `ui` between `new_frame()` and `render()`, returns the draw data (`frame(ui, events)`). |
| `fn frame_with(events: &[Event], ui: impl FnOnce(&mut Context)) -> DrawData<'_>` | `frame` with every argument. |
| `fn pad(button: GamepadButton) -> bool` |  |
| `fn on_pad(button: GamepadButton) -> bool` |  |
| `fn pad_axis(axis: GamepadAxis) -> f32` |  |
| `fn pad_stick() -> Vec2` | `pad_stick` with the default arguments. |
| `fn pad_stick_with(right: bool) -> Vec2` | `pad_stick` with every argument. |
| `fn pad_trigger() -> f32` | `pad_trigger` with the default arguments. |
| `fn pad_trigger_with(right: bool) -> f32` | `pad_trigger` with every argument. |
| `fn pad_rumble(low: f32, high: f32) -> bool` | Rumble (C++ default duration 0.2 s). |
| `fn pad_rumble_with(low: f32, high: f32, seconds: f32) -> bool` | `pad_rumble` with every argument. |
| `fn fire(action: &str) -> bool` |  |
| `fn fire_down(action: &str) -> bool` |  |
| `fn move_axis(negative: &str, positive: &str) -> f32` | Axis from two actions or a stick (C++ default stick: LeftX). |
| `fn move_axis_with(negative: &str, positive: &str, stick: GamepadAxis) -> f32` | `move_axis` with every argument. |
| `fn play_audio(clip: &AudioClip) -> bool` | Plays a clip on the context's mixer; true when a voice started (`play_audio`). |
| `fn play_audio_with(clip: &AudioClip, gain: f32, pan: f32, looping: bool) -> bool` | `play_audio` with every argument. |

**`vangui::scope`** · `Scope`

| Function | What it does |
|---|---|
| `fn new(ctx: &'a mut Context, open: bool, end: fn(&mut Context), always_end: bool) -> Scope<'a>` | A scope whose `end` runs on close when the scope is `open`, or always when `always_end` (windows, children, groups and pushes end even when their c... |
| `fn with_arg(ctx: &'a mut Context, open: bool, end: fn(&mut Context, f32), arg: f32, always_end: bool) -> Scope<'a>` | Like `Scope::new` with an `f32` handed to the end function (an indent width). |
| `fn with_fn(ctx: &'a mut Context, open: bool, end: impl FnOnce(&mut Context) + 'a, always_end: bool) -> Scope<'a>` | Like `Scope::new` with any closure as the end (it may capture data, such as the label `end_loading_overlay` takes). |
| `fn none(ctx: &'a mut Context, open: bool) -> Scope<'a>` | A scope with nothing to end. |
| `fn is_open() -> bool` | Is the scope's content shown (the C++ `operator bool`)? |
| `fn then(f: impl FnOnce(&mut Context)) -> &mut Self` | Runs `f` when the scope is open; chains (`van::Scope::then`). |
| `fn close()` | Ends the scope now (when that end is due); the drop then does nothing. |
| `fn dismiss()` | Drops the pending end without running it (the caller ended the scope itself). |
| `fn ctx() -> &mut Context` | The borrowed context. |

**`vangui::app::shorthand`** · `Context`

| Function | What it does |
|---|---|
| `fn kbd(key: &str)` | One key cap. |
| `fn kbd_combo(keys: &[&str])` | Key caps joined by "+" (C++ `kbd(a, b[, c[, d]])`). |
| `fn centered_text(text_value: &str)` | Text centred in the space left on the line. |
| `fn spacer()` | Vertical gap (C++ default 4). |
| `fn spacer_with(height: f32)` | `spacer` with every argument. |
| `fn hspacer()` | Horizontal gap that keeps the line (C++ default 4). |
| `fn hspacer_with(width: f32)` | `hspacer` with every argument. |
| `fn text_badge(label: &str)` | Small coloured pill for status labels (C++ default colour (204, 127, 63)). |
| `fn text_badge_with(label: &str, bg: Color)` | `text_badge` with every argument. |
| `fn toggle_button(label: &str, v: &mut bool) -> bool` | A button that toggles `v` and looks pressed while it is true. |
| `fn toggle_button_with(label: &str, v: &mut bool, size: Vec2) -> bool` | `toggle_button` with every argument. |
| `fn labeled(label: &str, draw_widget: impl FnOnce(&mut Context))` | `Label   [widget]` on one line (label_width <= 0 = 120). |
| `fn labeled_with(label: &str, draw_widget: impl FnOnce(&mut Context), label_width: f32)` | `labeled` with every argument. |
| `fn property<T: PropertyValue>(label: &str, v: &mut T) -> bool` | Checkbox, drag, colour edit or text field, picked by the value's type. |
| `fn property_range<T: PropertyRangeValue>(label: &str, v: &mut T, mn: T, mx: T) -> bool` | A slider for an i32 / f32 within [mn, mx]. |
| `fn bind_property<T: PropertyValue>(label: &str, v: &mut T) -> bool` | Synonym of `property`. |
| `fn toast_progress(notify_id: NotifyId, fraction: f32, message: &str) -> NotifyId` | Creates (id 0) or updates a persistent toast with a progress bar and returns its id. |
| `fn toast_dismiss(notify_id: NotifyId)` |  |
| `fn open_message_box(id: &str)` | Opens the box drawn by confirm() / prompt() / alert() with the same id. |
| `fn ask_confirm(id: &str)` |  |
| `fn ask_yes_no(id: &str)` |  |
| `fn ask_prompt(id: &str)` |  |
| `fn message_box_asked(id: &str, message: &str) -> DialogResult` | Draws the box while it is open; returns the answer on the frame the user gives it, None otherwise. |
| `fn message_box_asked_with(id: &str, message: &str, buttons: DialogButtons) -> DialogResult` | `message_box_asked` with every argument. |
| `fn confirm(id: &str, message: &str) -> bool` | Yes + No: true on the frame the user clicks Yes. |
| `fn ask_yes_no_confirm(id: &str, message: &str) -> bool` | C++ `ask_yes_no(id, message)`: = confirm(). |
| `fn prompt(id: &str, message: &str) -> bool` | Ok + Cancel: true on the frame the user clicks Ok. |
| `fn alert(id: &str, message: &str) -> bool` | Ok only: true on the frame it is dismissed with Ok. |
| `fn debounced(key: &str, delay_seconds: f32, changed_now: bool) -> bool` | True once, after `delay_seconds` without another `changed_now == true` call. |
| `fn throttled(key: &str, interval_seconds: f32) -> bool` | True at most once per `interval_seconds`. |
| `fn notification_center()` | Tray window for the live toasts: how many there are and "Dismiss all" (C++ default title "Notifications"). |
| `fn notification_center_with(title: &str, open: Option<&mut bool>)` | `notification_center` with every argument. |

**`vangui::app::shorthand`** · `AsyncTask`

| Function | What it does |
|---|---|
| `fn new(pool: &'p ThreadPool) -> AsyncTask<'p>` |  |
| `fn run(work: impl FnOnce() + Send + 'static) -> bool` | Starts `work` on the pool. |
| `fn is_running() -> bool` |  |
| `fn just_finished() -> bool` | True on the one call following completion, then false again. |
| `fn draw_overlay(ctx: &mut Context, label: Option<&str>)` | Dims the current window with a spinner and `label` while the task runs (C++ default "Working..."). |

</details>
<!-- FNS:END -->

---

## 13. The `van` facade

A fluent layer over the whole library: scopes that close themselves, option
structs instead of long argument lists, and widget responses you can chain.
Every function takes the context first; a `Scope` dereferences to the
context, so nested calls pass the scope.

```rust
use vangui::van::{self, ButtonOpts, WindowOpts};

{
    let mut w = van::window_with(&mut ctx, "Settings", WindowOpts { size: Vec2::new(420.0, 300.0), ..Default::default() });
    if w.is_open() {
        van::row(&mut w, |ctx| {
            van::button_with(ctx, "Save", ButtonOpts { primary: true, ..Default::default() }).on_click(|| save());
            van::button(ctx, "Cancel").on_click(|| open = false);
        });
        van::checkbox(&mut w, "V-Sync", &mut vsync);
        van::slider(&mut w, "Volume", &mut volume, 0.0, 100.0).tooltip(&mut w, "Master volume");
    }
} // the window ends here
```

**Scopes** (a `Scope`; test it with `is_open()`). `window(title)` /
`window_with(title, WindowOpts)`, `child`, `group`, `disabled`, `popup`, `modal`, `menu`,
`menu_bar`, `main_menu_bar`, `tab_bar`, `tab`, `tooltip`, `combo`,
`list_box`, `table(id, cols)` / `table_with(id, cols, TableOpts)`, `tree`, `style_color`,
`style_var`, `id`, `item_width`, `indent`.

**Widgets** return a `Response` with `clicked()`, `changed()`,
`hovered(ctx)`, `active(ctx)` and the chainable `on_click(fn)`,
`on_change(fn)`, `on_hover(ctx, fn)` and `tooltip(ctx, text)`:
`button(label)` / `button_with(label, ButtonOpts)`, `small_button`, `checkbox`, `radio`,
`selectable` / `selectable_value` / `selectable_toggle`, `menu_item` /
`menu_item_toggle`, `slider` / `slider_fmt`, `drag`, `input`, `input_text`,
`color_edit`, `combo_items`, `combo_zero_separated`.

**Layout and text.** `row`, `column`, `grid(columns, count, fn)`,
`separator`, `spacing`, `same_line`, `new_line`, `dummy`, `text`,
`text_colored`, `text_disabled`, `heading`, `bullet`.

**The modules, through the facade.** Toasts (`toast_info` / `_success` /
`_warning` / `_error`), `confirm`, `spinner*`, `progress_*`, `skeleton*`,
`toggle`, `segmented`, `chip`, `badge`, `breadcrumb`, `stepper`, `rating`,
`search`, `sparkline`, `bars`, `gauge`, `icon*`, `gallery`, `copy_button`,
`kbd`, `avatar`, `empty_state` / `empty_state_icon`, `password_input`,
`text_ellipsis`, `key_value`, `divider_text`, `badge_dot`,
`rolling_number`, `virtual_list`, `range_slider`, `tag_input`, `stat_card`,
`highlight_match`, `pull_to_refresh`, `swipe_row`, `long_pressed`, `gizmo`,
`gizmo_2d`, `view_cube`, `gizmo_toolbar`, `form_row`, `field_error`,
`field_hint`, `splitter`, `list_view`, `tree_view`, `load_theme` /
`load_theme_named`, `show_theme_editor`, the node editor (`node_begin` /
`node_end`, or `node`), `init_threads`, `async_run` / `async_then` /
`async_with`, `post`, `inspect`, `property` / `property_f32` /
`property_i32`, `curve_editor`, `gradient_editor`, `calendar`,
`date_picker`, `time_picker`, `markdown` / `markdown_with_links`,
`rich_text`, `plot_values`, `plot_xy`, `timeline_track`, `data_grid`,
`banner`, `snackbar`, `perf_hud`, `reorder_item`, `tr`.

**Motion and power.** `reduce_motion`, `follow_system_motion`,
`system_prefers_reduced_motion`, `wants_redraw`, `wait_for_input`,
`idle_timeout`, `low_power`, `low_power_auto`, `is_low_power`, `quality`,
`refresh_when_idle`, `scroll_y_smooth`, `scroll_here_smooth`,
`scroll_to_item_smooth`.

**Formatting.** `format_bytes`, `format_duration`, `relative_time`,
`relative_time_since`, each returning a `String`.

Screen and window capture, which need the PNG encoder, are in
`vangui::software::image_tools`.

<!-- FNS:BEGIN vangui/src/van.rs vangui/src/van_kit.rs -->

<details><summary>Reference: all 344 functions</summary>

**`vangui::van`**

| Function | What it does |
|---|---|
| `fn window<'c>(ctx: &'c mut Context, title: &str) -> Scope<'c>` | A window; `end()` runs when the scope drops (always). |
| `fn window_with<'c>(ctx: &'c mut Context, title: &str, o: WindowOpts<'_>) -> Scope<'c>` | `window` with every argument. |
| `fn child<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | A child region (an empty id is "##child"). |
| `fn child_with<'c>(ctx: &'c mut Context, id: &str, o: ChildOpts) -> Scope<'c>` | `child` with every argument. |
| `fn group(ctx: &mut Context) -> Scope<'_>` |  |
| `fn disabled(ctx: &mut Context) -> Scope<'_>` | `disabled` with the default arguments. |
| `fn disabled_with(ctx: &mut Context, on: bool) -> Scope<'_>` | `disabled` with every argument. |
| `fn popup<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | `popup` with the default arguments. |
| `fn popup_with<'c>(ctx: &'c mut Context, id: &str, f: WindowFlags) -> Scope<'c>` | `popup` with every argument. |
| `fn modal<'c>(ctx: &'c mut Context, title: &str) -> Scope<'c>` | `modal` with the default arguments. |
| `fn modal_with<'c>(ctx: &'c mut Context, title: &str, p_open: Option<&mut bool>, f: WindowFlags) -> Scope<'c>` | `modal` with every argument. |
| `fn menu<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c>` | `menu` with the default arguments. |
| `fn menu_with<'c>(ctx: &'c mut Context, label: &str, enabled: bool) -> Scope<'c>` | `menu` with every argument. |
| `fn menu_bar(ctx: &mut Context) -> Scope<'_>` |  |
| `fn main_menu_bar(ctx: &mut Context) -> Scope<'_>` |  |
| `fn tab_bar<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | `tab_bar` with the default arguments. |
| `fn tab_bar_with<'c>(ctx: &'c mut Context, id: &str, f: TabBarFlags) -> Scope<'c>` | `tab_bar` with every argument. |
| `fn tab<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c>` | `tab` with the default arguments. |
| `fn tab_with<'c>(ctx: &'c mut Context, label: &str, p_open: Option<&mut bool>, f: TabItemFlags) -> Scope<'c>` | `tab` with every argument. |
| `fn tooltip(ctx: &mut Context) -> Scope<'_>` |  |
| `fn combo<'c>(ctx: &'c mut Context, label: &str, preview: &str) -> Scope<'c>` | A combo popup scope (`combo(label, preview, flags)`). |
| `fn combo_with<'c>(ctx: &'c mut Context, label: &str, preview: &str, f: ComboFlags) -> Scope<'c>` | `combo` with every argument. |
| `fn list_box<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c>` | `list_box` with the default arguments. |
| `fn list_box_with<'c>(ctx: &'c mut Context, label: &str, size: Vec2) -> Scope<'c>` | `list_box` with every argument. |
| `fn table<'c>(ctx: &'c mut Context, id: &str, columns: i32) -> Scope<'c>` | A table (open only when `columns > 0` and visible). |
| `fn table_with<'c>(ctx: &'c mut Context, id: &str, columns: i32, o: TableOpts) -> Scope<'c>` | `table` with every argument. |
| `fn table_setup(ctx: &mut Context, label: &str)` | `table_setup` with the default arguments. |
| `fn table_setup_with(ctx: &mut Context, label: &str, f: TableColumnFlags)` | `table_setup` with every argument. |
| `fn table_headers(ctx: &mut Context)` |  |
| `fn table_row(ctx: &mut Context)` | `table_row` with the default arguments. |
| `fn table_row_with(ctx: &mut Context, min_height: f32)` | `table_row` with every argument. |
| `fn table_col(ctx: &mut Context) -> bool` |  |
| `fn table_col_index(ctx: &mut Context, index: i32) -> bool` | `table_col(int index)`. |
| `fn tree<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c>` |  |
| `fn style_color(ctx: &mut Context, idx: StyleColor, col: impl IntoColor) -> Scope<'_>` |  |
| `fn style_var(ctx: &mut Context, idx: StyleVar, v: impl StyleVarValue) -> Scope<'_>` |  |
| `fn id<'c, I: IdSource + ?Sized>(ctx: &'c mut Context, s: &I) -> Scope<'c>` | A pushed ID: a string, an `i32` or a pointer. |
| `fn item_width(ctx: &mut Context, w: f32) -> Scope<'_>` |  |
| `fn indent(ctx: &mut Context) -> Scope<'_>` |  |
| `fn button(ctx: &mut Context, label: &str) -> Response` | `button` with the default arguments. |
| `fn button_with(ctx: &mut Context, label: &str, o: ButtonOpts<'_>) -> Response` | `button` with every argument. |
| `fn small_button(ctx: &mut Context, label: &str) -> Response` |  |
| `fn checkbox(ctx: &mut Context, label: &str, v: &mut bool) -> Response` |  |
| `fn radio(ctx: &mut Context, label: &str, v: &mut i32, btn: i32) -> Response` |  |
| `fn selectable(ctx: &mut Context, label: &str) -> Response` |  |
| `fn selectable_value(ctx: &mut Context, label: &str, selected: bool, size: Vec2) -> Response` | Selected state by value (`selectable(label, bool&&, size)`). |
| `fn selectable_toggle(ctx: &mut Context, label: &str, selected: &mut bool) -> Response` | Toggles `selected` on click (`selectable(label, bool&)`). |
| `fn menu_item(ctx: &mut Context, label: &str) -> Response` | `menu_item` with the default arguments. |
| `fn menu_item_with(ctx: &mut Context, label: &str, o: MenuItemOpts<'_>) -> Response` | `menu_item` with every argument. |
| `fn menu_item_toggle(ctx: &mut Context, label: &str, checked: &mut bool, shortcut: Option<&str>) -> Response` | A menu item toggling `checked` (`menu_item(label, bool&, shortcut)`). |
| `fn slider<T: Number>(ctx: &mut Context, label: &str, v: &mut T, mn: T, mx: T) -> Response` | Slider (`slider(label, float&, mn, mx)` with "%.3f" / `slider(label, int&, mn, mx)`). |
| `fn slider_fmt(ctx: &mut Context, label: &str, v: &mut f32, mn: f32, mx: f32, fmt: &str) -> Response` | Float slider with a printf format (`slider(label, float&, mn, mx, fmt)`). |
| `fn drag<T: Number>(ctx: &mut Context, label: &str, v: &mut T, speed: f32, mn: T, mx: T) -> Response` | Drag (C++ defaults: speed 1, no range). |
| `fn input<T: Number>(ctx: &mut Context, label: &str, v: &mut T) -> Response` |  |
| `fn input_text(ctx: &mut Context, label: &str, s: &mut String) -> Response` | `input_text` with the default arguments. |
| `fn input_text_with(ctx: &mut Context, label: &str, s: &mut String, f: InputTextFlags) -> Response` | `input_text` with every argument. |
| `fn color_edit(ctx: &mut Context, label: &str, c: &mut impl ColorValue) -> Response` | `color_edit` with the default arguments. |
| `fn color_edit_with(ctx: &mut Context, label: &str, c: &mut impl ColorValue, f: ColorEditFlags) -> Response` | `color_edit` with every argument. |
| `fn combo_items(ctx: &mut Context, label: &str, current: &mut i32, items: &[&str]) -> Response` | Combo over an item list (`combo(label, current, items, count)`). |
| `fn combo_zero_separated(ctx: &mut Context, label: &str, current: &mut i32, zero_separated: &str) -> Response` | Items separated by '\0', ended by an empty item: "One\0Two\0Three\0" (`combo(label, current, zero_separated)`). |
| `fn text(ctx: &mut Context, s: &str)` |  |
| `fn text_colored(ctx: &mut Context, col: impl IntoColor, s: &str)` |  |
| `fn text_disabled(ctx: &mut Context, s: &str)` |  |
| `fn heading(ctx: &mut Context, s: &str)` |  |
| `fn bullet(ctx: &mut Context, s: &str)` |  |
| `fn separator(ctx: &mut Context)` |  |
| `fn spacing(ctx: &mut Context)` |  |
| `fn same_line(ctx: &mut Context)` | `same_line(off = 0, gap = -1)`. |
| `fn same_line_with(ctx: &mut Context, off: f32, gap: f32)` | `same_line` with every argument. |
| `fn new_line(ctx: &mut Context)` |  |
| `fn dummy(ctx: &mut Context, size: Vec2)` |  |
| `fn row(ctx: &mut Context, f: impl FnOnce(&mut Context))` | Everything submitted by `f` goes on one line. |
| `fn column(ctx: &mut Context, f: impl FnOnce(&mut Context))` | Everything submitted by `f` is stacked (inside `row` for columns). |
| `fn grid(ctx: &mut Context, columns: i32, count: i32, f: impl FnMut(&mut Context, i32))` | `f(ctx, i)` for i in 0..count, `columns` to a line. |
| `fn on_value<T, E>(r: &Result<T, E>, f: impl FnOnce(&T)) -> &Result<T, E>` |  |
| `fn on_error<T, E>(r: &Result<T, E>, f: impl FnOnce(&E)) -> &Result<T, E>` |  |
| `fn value_or<T: Clone, E>(r: &Result<T, E>, fallback: T) -> T` |  |
| `fn toast_info(ctx: &mut Context, msg: &str)` |  |
| `fn toast_success(ctx: &mut Context, msg: &str)` |  |
| `fn toast_warning(ctx: &mut Context, msg: &str)` |  |
| `fn toast_error(ctx: &mut Context, msg: &str)` |  |
| `fn toast_on_error<'r, T, E>(ctx: &mut Context, r: &'r Result<T, E>) -> &'r Result<T, E>` | An error toast when `r` failed (C++ default message "Operation failed"). |
| `fn toast_on_error_with<'r, T, E>(ctx: &mut Context, r: &'r Result<T, E>, msg: &str) -> &'r Result<T, E>` | `toast_on_error` with every argument. |
| `fn confirm(ctx: &mut Context, title: &str)` |  |
| `fn toggle(ctx: &mut Context, label: &str, v: &mut bool) -> Response` |  |
| `fn segmented(ctx: &mut Context, id: &str, current: &mut i32, labels: &[&str]) -> Response` |  |
| `fn chip(ctx: &mut Context, label: &str) -> Response` | A removable chip: fires (and clears `*p_open`) when its close mark is clicked. |
| `fn chip_with(ctx: &mut Context, label: &str, p_open: Option<&mut bool>) -> Response` | `chip` with every argument. |
| `fn badge(ctx: &mut Context, label: &str)` | `badge` with the default arguments. |
| `fn badge_with(ctx: &mut Context, label: &str, col: VgColor)` | `badge` with every argument. |
| `fn breadcrumb(ctx: &mut Context, items: &[&str]) -> i32` | The clicked item, or -1. |
| `fn stepper(ctx: &mut Context, label: &str, v: &mut i32) -> Response` | `stepper` with the default arguments. |
| `fn stepper_with(ctx: &mut Context, label: &str, v: &mut i32, step: i32) -> Response` | `stepper` with every argument. |
| `fn rating(ctx: &mut Context, id: &str, stars: &mut i32) -> Response` | Stars (an empty id is "##rating"; C++ default 5 stars). |
| `fn rating_with(ctx: &mut Context, id: &str, stars: &mut i32, max_stars: i32) -> Response` | `rating` with every argument. |
| `fn search(ctx: &mut Context, id: &str, query: &mut String) -> Response` | Search box (C++ defaults: hint "Search", width 0). |
| `fn search_with(ctx: &mut Context, id: &str, query: &mut String, hint: &str, width: f32) -> Response` | `search` with every argument. |
| `fn counter(ctx: &mut Context, id: &str, value: f32)` | An animated number (C++ default format "%.0f"). |
| `fn counter_with(ctx: &mut Context, id: &str, value: f32, fmt: &str)` | `counter` with every argument. |
| `fn ripple_button(ctx: &mut Context, label: &str) -> Response` | `ripple_button` with the default arguments. |
| `fn ripple_button_with(ctx: &mut Context, label: &str, size: Vec2) -> Response` | `ripple_button` with every argument. |
| `fn elevated_button(ctx: &mut Context, label: &str) -> Response` | `elevated_button` with the default arguments. |
| `fn elevated_button_with(ctx: &mut Context, label: &str, size: Vec2) -> Response` | `elevated_button` with every argument. |
| `fn sparkline(ctx: &mut Context, id: &str, v: &[f32], size: Vec2)` | `sparkline` with the default arguments. |
| `fn sparkline_with(ctx: &mut Context, id: &str, v: &[f32], size: Vec2, c: VgColor)` | `sparkline` with every argument. |
| `fn bars(ctx: &mut Context, id: &str, v: &[f32], size: Vec2)` | `bars` with the default arguments. |
| `fn bars_with(ctx: &mut Context, id: &str, v: &[f32], size: Vec2, c: VgColor)` | `bars` with every argument. |
| `fn gauge(ctx: &mut Context, id: &str, frac: f32, radius: f32)` | `gauge` with the default arguments. |
| `fn gauge_with(ctx: &mut Context, id: &str, frac: f32, radius: f32, label: Option<&str>)` | `gauge` with every argument. |
| `fn spinner(ctx: &mut Context, id: &str)` | `spinner` with the default arguments. |
| `fn spinner_with(ctx: &mut Context, id: &str, radius: f32, thickness: f32, col: VgColor, speed: f32)` | `spinner` with every argument. |
| `fn spinner_dots(ctx: &mut Context, id: &str)` | `spinner_dots` with the default arguments. |
| `fn spinner_dots_with(ctx: &mut Context, id: &str, radius: f32, count: i32, col: VgColor)` | `spinner_dots` with every argument. |
| `fn spinner_bars(ctx: &mut Context, id: &str)` | `spinner_bars` with the default arguments. |
| `fn spinner_bars_with(ctx: &mut Context, id: &str, size: Vec2, col: VgColor)` | `spinner_bars` with every argument. |
| `fn indeterminate_bar(ctx: &mut Context, id: &str)` | `indeterminate_bar` with the default arguments. |
| `fn indeterminate_bar_with(ctx: &mut Context, id: &str, size: Vec2, col: VgColor)` | `indeterminate_bar` with every argument. |
| `fn progress_ring(ctx: &mut Context, id: &str, fraction: f32)` | `progress_ring` with the default arguments. |
| `fn progress_ring_with(ctx: &mut Context, id: &str, fraction: f32, radius: f32, thickness: f32, col: VgColor)` | `progress_ring` with every argument. |
| `fn skeleton(ctx: &mut Context, size: Vec2)` | A skeleton block (C++ default rounding 4). |
| `fn skeleton_with(ctx: &mut Context, size: Vec2, rounding: f32)` | `skeleton` with every argument. |
| `fn skeleton_text(ctx: &mut Context, lines: i32)` | `skeleton_text` with the default arguments. |
| `fn skeleton_text_with(ctx: &mut Context, lines: i32, line_height: f32)` | `skeleton_text` with every argument. |
| `fn spinner_comet(ctx: &mut Context, id: &str)` | `spinner_comet` with the default arguments. |
| `fn spinner_comet_with(ctx: &mut Context, id: &str, radius: f32, thickness: f32, col: VgColor, speed: f32)` | `spinner_comet` with every argument. |
| `fn spinner_pulse(ctx: &mut Context, id: &str)` | `spinner_pulse` with the default arguments. |
| `fn spinner_pulse_with(ctx: &mut Context, id: &str, radius: f32, col: VgColor)` | `spinner_pulse` with every argument. |
| `fn typing_dots(ctx: &mut Context, id: &str)` | `typing_dots` with the default arguments. |
| `fn typing_dots_with(ctx: &mut Context, id: &str, size: Vec2, col: VgColor)` | `typing_dots` with every argument. |
| `fn spinner_orbit(ctx: &mut Context, id: &str)` | `spinner_orbit` with the default arguments. |
| `fn spinner_orbit_with(ctx: &mut Context, id: &str, radius: f32, col: VgColor, col2: VgColor)` | `spinner_orbit` with every argument. |
| `fn spinner_dual_ring(ctx: &mut Context, id: &str)` | `spinner_dual_ring` with the default arguments. |
| `fn spinner_dual_ring_with(ctx: &mut Context, id: &str, radius: f32, thickness: f32, col: VgColor, col2: VgColor)` | `spinner_dual_ring` with every argument. |
| `fn progress_bar(ctx: &mut Context, id: &str, fraction: f32)` | `progress_bar` with the default arguments. |
| `fn progress_bar_with(ctx: &mut Context, id: &str, fraction: f32, size: Vec2, overlay: Option<&str>)` | `progress_bar` with every argument. |
| `fn progress_buffered(ctx: &mut Context, id: &str, value: f32, buffer: f32)` | `progress_buffered` with the default arguments. |
| `fn progress_buffered_with(ctx: &mut Context, id: &str, value: f32, buffer: f32, size: Vec2, col: VgColor)` | `progress_buffered` with every argument. |
| `fn progress_segments(ctx: &mut Context, id: &str, value: f32, segments: i32)` | `progress_segments` with the default arguments. |
| `fn progress_segments_with(ctx: &mut Context, id: &str, value: f32, segments: i32, size: Vec2, col: VgColor)` | `progress_segments` with every argument. |
| `fn countdown_ring(ctx: &mut Context, id: &str, remaining: f32, total: f32)` | `countdown_ring` with the default arguments. |
| `fn countdown_ring_with(ctx: &mut Context, id: &str, remaining: f32, total: f32, radius: f32, thickness: f32, col: VgColor)` | `countdown_ring` with every argument. |
| `fn spinner_status(ctx: &mut Context, id: &str, state: BusyState)` | `spinner_status` with the default arguments. |
| `fn spinner_status_with(ctx: &mut Context, id: &str, state: BusyState, radius: f32, col: VgColor)` | `spinner_status` with every argument. |
| `fn busy_button(ctx: &mut Context, label: &str, state: BusyState) -> bool` | `busy_button` with the default arguments. |
| `fn busy_button_with(ctx: &mut Context, label: &str, state: BusyState, size: Vec2) -> bool` | `busy_button` with every argument. |
| `fn loading_overlay<'c>(ctx: &'c mut Context, id: &str, busy: bool) -> Scope<'c>` |  |
| `fn icon(ctx: &mut Context, icon_id: Icon)` | `icon` with the default arguments. |
| `fn icon_with(ctx: &mut Context, icon_id: Icon, size: f32, col: VgColor)` | `icon` with every argument. |
| `fn icon_button(ctx: &mut Context, id: &str, icon_id: Icon) -> bool` | `icon_button` with the default arguments. |
| `fn icon_button_with(ctx: &mut Context, id: &str, icon_id: Icon, size: f32, tooltip: Option<&str>) -> bool` | `icon_button` with every argument. |
| `fn icon_label_button(ctx: &mut Context, icon_id: Icon, label: &str) -> bool` | `icon_label_button` with the default arguments. |
| `fn icon_label_button_with(ctx: &mut Context, icon_id: Icon, label: &str, size: Vec2) -> bool` | `icon_label_button` with every argument. |
| `fn icon_toggle(ctx: &mut Context, id: &str, morph: IconMorph, state: &mut bool) -> bool` | `icon_toggle` with the default arguments. |
| `fn icon_toggle_with(ctx: &mut Context, id: &str, morph: IconMorph, state: &mut bool, size: f32) -> bool` | `icon_toggle` with every argument. |
| `fn animated_icon(ctx: &mut Context, id: &str, icon_id: Icon, motion: IconMotion)` | `animated_icon` with the default arguments. |
| `fn animated_icon_with(ctx: &mut Context, id: &str, icon_id: Icon, motion: IconMotion, size: f32, col: VgColor, active: bool)` | `animated_icon` with every argument. |
| `fn find_icon(ctx: &mut Context, name: &str) -> Icon` |  |
| `fn gallery(ctx: &mut Context)` | `gallery` with the default arguments. |
| `fn gallery_with(ctx: &mut Context, open: Option<&mut bool>)` | `gallery` with every argument. |
| `fn appear<'c>(ctx: &'c mut Context, id: &str, p: &TransitionParams) -> Scope<'c>` |  |
| `fn transition<'c>(ctx: &'c mut Context, id: &str, key: i32, p: &TransitionParams) -> Scope<'c>` |  |
| `fn glide<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | Glide (C++ default duration 0.22 s). |
| `fn glide_with<'c>(ctx: &'c mut Context, id: &str, duration: f32) -> Scope<'c>` | `glide` with every argument. |
| `fn glide_int(ctx: &mut Context, id: i32, duration: f32) -> Scope<'_>` | `glide(int id, duration)`: keyed by "##glide" under the pushed integer. |
| `fn reduce_motion(ctx: &mut Context)` | `reduce_motion` with the default arguments. |
| `fn reduce_motion_with(ctx: &mut Context, on: bool)` | `reduce_motion` with every argument. |
| `fn follow_system_motion(ctx: &mut Context)` | `follow_system_motion` with the default arguments. |
| `fn follow_system_motion_with(ctx: &mut Context, on: bool)` | `follow_system_motion` with every argument. |
| `fn system_prefers_reduced_motion(ctx: &mut Context) -> bool` |  |
| `fn wants_redraw(ctx: &mut Context) -> bool` | True while something animates or a completion waits: draw another frame. |
| `fn wait_for_input(ctx: &mut Context) -> bool` |  |
| `fn idle_timeout(ctx: &mut Context) -> f32` |  |
| `fn low_power(ctx: &mut Context, on: bool)` |  |
| `fn low_power_auto(ctx: &mut Context)` |  |
| `fn is_low_power(ctx: &mut Context) -> bool` |  |
| `fn quality(ctx: &mut Context) -> Quality` |  |
| `fn refresh_when_idle(ctx: &mut Context)` |  |
| `fn scroll_y_smooth(ctx: &mut Context, y: f32)` |  |
| `fn scroll_here_smooth(ctx: &mut Context)` | C++ default ratio 0.5. |
| `fn scroll_here_smooth_with(ctx: &mut Context, ratio: f32)` | `scroll_here_smooth` with every argument. |
| `fn scroll_to_item_smooth(ctx: &mut Context)` |  |
| `fn copy_button(ctx: &mut Context, id: &str, what: &str) -> Response` | `copy_button` with the default arguments. |
| `fn copy_button_with(ctx: &mut Context, id: &str, what: &str, size: f32) -> Response` | `copy_button` with every argument. |
| `fn kbd(ctx: &mut Context, keys: &str)` |  |
| `fn avatar(ctx: &mut Context, name: &str)` | An avatar (C++ defaults: size 0, no image, transparent ring). |
| `fn avatar_with(ctx: &mut Context, name: &str, size: f32, image: TextureId, ring: VgColor)` | `avatar` with every argument. |
| `fn empty_state(ctx: &mut Context, title: &str) -> Response` | `empty_state` with the default arguments. |
| `fn empty_state_with(ctx: &mut Context, title: &str, hint: &str, action: &str) -> Response` | `empty_state` with every argument. |
| `fn empty_state_icon(ctx: &mut Context, icon_id: Icon, title: &str, hint: &str, action: &str) -> Response` | 1.x took an icon first; 2.0's empty state has no icon slot, so it is drawn above the text. |
| `fn password_input(ctx: &mut Context, label: &str, secret: &mut String) -> Response` | `password_input` with the default arguments. |
| `fn password_input_with(ctx: &mut Context, label: &str, secret: &mut String, f: InputTextFlags) -> Response` | `password_input` with every argument. |
| `fn text_ellipsis(ctx: &mut Context, s: &str)` | `text_ellipsis` with the default arguments. |
| `fn text_ellipsis_with(ctx: &mut Context, s: &str, width: f32)` | `text_ellipsis` with every argument. |
| `fn key_value(ctx: &mut Context, key: &str, value: &str)` | `key_value` with the default arguments. |
| `fn key_value_with(ctx: &mut Context, key: &str, value: &str, key_width: f32)` | `key_value` with every argument. |
| `fn divider_text(ctx: &mut Context, s: &str)` |  |
| `fn badge_dot(ctx: &mut Context)` | `badge_dot` with the default arguments. |
| `fn badge_dot_with(ctx: &mut Context, count: i32, col: VgColor)` | `badge_dot` with every argument. |
| `fn rolling_number(ctx: &mut Context, id: &str, value: f64)` | `rolling_number` with the default arguments. |
| `fn rolling_number_with(ctx: &mut Context, id: &str, value: f64, decimals: i32, prefix: Option<&str>, suffix: Option<&str>)` | `rolling_number` with every argument. |
| `fn cached<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | Cached contents: live (re-recorded) only when `dirty` or first seen. |
| `fn cached_with<'c>(ctx: &'c mut Context, id: &str, dirty: bool) -> Scope<'c>` | `cached` with every argument. |
| `fn virtual_list(ctx: &mut Context, count: i32, row_height: f32, draw_row: impl FnMut(&mut Context, i32))` |  |
| `fn lazy<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | `lazy` with the default arguments. |
| `fn lazy_with<'c>(ctx: &'c mut Context, id: &str, estimated_height: f32) -> Scope<'c>` | `lazy` with every argument. |
| `fn auto_height<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | Animated height (C++ default duration 0.18 s). |
| `fn auto_height_with<'c>(ctx: &'c mut Context, id: &str, duration: f32) -> Scope<'c>` | `auto_height` with every argument. |
| `fn loading_swap<'c>(ctx: &'c mut Context, id: &str, ready: bool) -> Scope<'c>` | Skeleton lines until `ready` (C++ default 3 lines). |
| `fn loading_swap_with<'c>(ctx: &'c mut Context, id: &str, ready: bool, skeleton_lines: i32) -> Scope<'c>` | `loading_swap` with every argument. |
| `fn prebake_glyphs(ctx: &mut Context, what: &str) -> i32` |  |
| `fn range_slider<T: Number>(ctx: &mut Context, label: &str, lo: &mut T, hi: &mut T, mn: T, mx: T) -> Response` | Two-handle range slider (float: format "%.2f"). |
| `fn tag_input(ctx: &mut Context, id: &str, tags: &mut Tags) -> Response` | Tag editor (C++ default hint "Add a tag"). |
| `fn tag_input_with(ctx: &mut Context, id: &str, tags: &mut Tags, hint: &str) -> Response` | `tag_input` with every argument. |
| `fn stat_card(ctx: &mut Context, label: &str, value: &str, delta: f32)` | `delta` is the change shown under the value (C++ defaults: suffix "%", up is good, width 0). |
| `fn stat_card_with(ctx: &mut Context, label: &str, value: &str, delta: f32, suffix: &str, up_is_good: bool, width: f32)` | `stat_card` with every argument. |
| `fn highlight_match(ctx: &mut Context, what: &str, query: &str) -> bool` |  |
| `fn pull_to_refresh(ctx: &mut Context, id: &str, refreshing: &mut bool) -> bool` | `pull_to_refresh` with the default arguments. |
| `fn pull_to_refresh_with(ctx: &mut Context, id: &str, refreshing: &mut bool, threshold: f32) -> bool` | `pull_to_refresh` with every argument. |
| `fn swipe_row(ctx: &mut Context, id: &str, leading: SwipeAction<'_>, trailing: SwipeAction<'_>, f: impl FnOnce(&mut Context)) -> Swipe` | A swipeable row around `f`; the row ends even when `f` panics. |
| `fn long_pressed(ctx: &mut Context) -> bool` | C++ default 0.5 s. |
| `fn long_pressed_with(ctx: &mut Context, seconds: f32) -> bool` | `long_pressed` with every argument. |
| `fn context_menu<'c>(ctx: &'c mut Context) -> Scope<'c>` | `context_menu` with the default arguments. |
| `fn context_menu_with<'c>(ctx: &'c mut Context, id: Option<&str>) -> Scope<'c>` | `context_menu` with every argument. |
| `fn canvas<'c>(ctx: &'c mut Context, id: &str, view: &mut CanvasView) -> Scope<'c>` | `canvas` with the default arguments. |
| `fn canvas_with<'c>(ctx: &'c mut Context, id: &str, view: &mut CanvasView, size: Vec2) -> Scope<'c>` | `canvas` with every argument. |
| `fn gizmo(ctx: &mut Context, id: &str, view: &[f32; 16], proj: &[f32; 16], matrix: &mut [f32; 16], ops: GizmoOp, o: &GizmoOptions) -> bool` |  |
| `fn gizmo_2d(ctx: &mut Context, id: &str, t: &mut Transform2D, ops: GizmoOp, view: Option<&CanvasView>, o: &GizmoOptions) -> bool` |  |
| `fn view_cube(ctx: &mut Context, id: &str, view: &mut [f32; 16], proj: &[f32; 16], pivot_distance: f32, pos: Vec2) -> bool` | `view_cube` with the default arguments. |
| `fn view_cube_with(ctx: &mut Context, id: &str, view: &mut [f32; 16], proj: &[f32; 16], pivot_distance: f32, pos: Vec2, size: f32, flags: ViewCubeFlags) -> bool` | `view_cube` with every argument. |
| `fn gizmo_toolbar(ctx: &mut Context, id: &str, ops: &mut GizmoOp) -> bool` | `gizmo_toolbar` with the default arguments. |
| `fn gizmo_toolbar_with(ctx: &mut Context, id: &str, ops: &mut GizmoOp, space: Option<&mut GizmoSpace>, snap: Option<&mut bool>, vertical: bool) -> bool` | `gizmo_toolbar` with every argument. |
| `fn gizmo_over(ctx: &mut Context) -> bool` |  |
| `fn gizmo_using(ctx: &mut Context) -> bool` |  |
| `fn format_bytes(bytes: f64) -> String` | C++ defaults: decimal units, 1 decimal. |
| `fn format_bytes_with(bytes: f64, binary: bool, decimals: i32) -> String` | `format_bytes` with every argument. |
| `fn format_duration(seconds: f64) -> String` | C++ default: 2 parts. |
| `fn format_duration_with(seconds: f64, parts: i32) -> String` | `format_duration` with every argument. |
| `fn relative_time(seconds_ago: f64) -> String` |  |
| `fn relative_time_since(when: i64) -> String` | "5 minutes ago" for a Unix time (`std::time_t`), measured against now. |
| `fn form<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | `form` with the default arguments. |
| `fn form_with<'c>(ctx: &'c mut Context, id: &str, label_width: f32) -> Scope<'c>` | `form` with every argument. |
| `fn form_row(ctx: &mut Context, label: &str)` |  |
| `fn field_error(ctx: &mut Context, msg: &str)` |  |
| `fn field_hint(ctx: &mut Context, msg: &str)` |  |
| `fn invalid_if(ctx: &mut Context, invalid: bool) -> Scope<'_>` | Marks the fields of the scope invalid when `invalid`. |
| `fn valid_not_empty(s: &str) -> bool` |  |
| `fn valid_in_range<T: Number>(v: T, lo: T, hi: T) -> bool` |  |
| `fn splitter(ctx: &mut Context, id: &str, vertical: bool, thickness: f32, a: &mut f32, b: &mut f32) -> bool` | A splitter between two panes (C++ default minimums 24). |
| `fn splitter_with(ctx: &mut Context, id: &str, vertical: bool, thickness: f32, a: &mut f32, b: &mut f32, min_a: f32, min_b: f32) -> bool` | `splitter` with every argument. |
| `fn accordion<'c>(ctx: &'c mut Context, label: &str, open: &mut bool) -> Scope<'c>` |  |
| `fn status_bar(ctx: &mut Context) -> Scope<'_>` |  |
| `fn toolbar<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | A toolbar (an empty id is "##toolbar"). |
| `fn toolbar_with<'c>(ctx: &'c mut Context, id: &str, height: f32) -> Scope<'c>` | `toolbar` with every argument. |
| `fn toolbar_separator(ctx: &mut Context)` |  |
| `fn list_view(ctx: &mut Context, id: &str, model: &mut dyn VgListModel, selected: &mut i32) -> bool` | `list_view` with the default arguments. |
| `fn list_view_with(ctx: &mut Context, id: &str, model: &mut dyn VgListModel, selected: &mut i32, size: Vec2) -> bool` | `list_view` with every argument. |
| `fn tree_view(ctx: &mut Context, id: &str, model: &mut dyn VgTreeModel, selected: &mut i32) -> bool` | `tree_view` with the default arguments. |
| `fn tree_view_with(ctx: &mut Context, id: &str, model: &mut dyn VgTreeModel, selected: &mut i32, size: Vec2) -> bool` | `tree_view` with every argument. |
| `fn load_theme(ctx: &mut Context, theme: ThemeID)` |  |
| `fn load_theme_named(ctx: &mut Context, name: &str) -> bool` | `load_theme(name)`: false for an unknown name. |
| `fn theme_name(theme: ThemeID) -> &'static str` |  |
| `fn save_theme_to_file(ctx: &mut Context, path: &str) -> bool` |  |
| `fn load_theme_from_file(ctx: &mut Context, path: &str) -> bool` |  |
| `fn show_theme_editor(ctx: &mut Context)` | `show_theme_editor` with the default arguments. |
| `fn show_theme_editor_with(ctx: &mut Context, p_open: Option<&mut bool>)` | `show_theme_editor` with every argument. |
| `fn show_theme_editor_window(ctx: &mut Context)` | `show_theme_editor_window` with the default arguments. |
| `fn show_theme_editor_window_with(ctx: &mut Context, p_open: Option<&mut bool>)` | `show_theme_editor_window` with every argument. |
| `fn node_graph_context(ctx: &mut Context) -> Option<NodeGraphContext>` |  |
| `fn destroy_node_graph_context(ctx: &mut Context, graph: NodeGraphContext)` |  |
| `fn node_graph<'c>(ctx: &'c mut Context, id: &str, graph: NodeGraphContext) -> Scope<'c>` | Open only when the canvas is visible; `end_node_graph()` runs when it closes. |
| `fn node_graph_with<'c>(ctx: &'c mut Context, id: &str, graph: NodeGraphContext, size: Vec2) -> Scope<'c>` | `node_graph` with every argument. |
| `fn node_begin(ctx: &mut Context, node_id: i32, pos: Vec2)` |  |
| `fn node_end(ctx: &mut Context) -> Option<Vec2>` | Ends the node; the dragged position (the C++ `begin_node` in/out position). |
| `fn node(ctx: &mut Context, node_id: i32, pos: &mut Vec2, body: impl FnOnce(&mut Context))` | `node_begin` + body + `node_end`, writing the dragged position back into `pos`. |
| `fn node_title(ctx: &mut Context, title: &str)` |  |
| `fn node_pin(ctx: &mut Context, pin_id: i32, is_output: bool, label: &str) -> bool` | `node_pin` with the default arguments. |
| `fn node_pin_with(ctx: &mut Context, pin_id: i32, is_output: bool, label: &str, color: Vec4) -> bool` | `node_pin` with every argument. |
| `fn node_link(ctx: &mut Context, from_node: i32, from_pin: i32, to_node: i32, to_pin: i32)` | `node_link` with the default arguments. |
| `fn node_link_with(ctx: &mut Context, from_node: i32, from_pin: i32, to_node: i32, to_pin: i32, color: Vec4)` | `node_link` with every argument. |
| `fn is_link_created(ctx: &mut Context) -> Option<(i32, i32, i32, i32)>` | (from_node, from_pin, to_node, to_pin) of a link made this frame. |
| `fn is_link_deleted(ctx: &mut Context) -> Option<(i32, i32, i32, i32)>` |  |
| `fn is_node_selected(ctx: &mut Context, node_id: i32) -> bool` |  |
| `fn init_threads(ctx: &mut Context, n: u32)` | Starts the pool (0 = hardware threads). |
| `fn shutdown_threads(ctx: &mut Context)` |  |
| `fn post(ctx: &mut Context, f: impl FnOnce(&mut Context) + Send + 'static)` | Runs `f` on the UI thread at the next `new_frame()`. |
| `fn async_run(ctx: &mut Context, work: impl FnOnce() + Send + 'static) -> bool` | `async(work)`. |
| `fn async_then(ctx: &mut Context, work: impl FnOnce() + Send + 'static, done: impl FnOnce(&mut Context) + Send + 'static) -> bool` | `async(work, done)`: `done` runs on the UI thread. |
| `fn async_with<T: Send + 'static>(ctx: &mut Context, work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&mut Context, T) + Send + 'static) -> bool` | `async<T>(work, done)`: the result is handed to `done` on the UI thread. |
| `fn async_future<T: Send + 'static>(ctx: &mut Context, work: impl FnOnce() -> T + Send + 'static) -> Future<T>` |  |
| `fn inspect(ctx: &mut Context, title: &str, obj: &mut dyn Describe) -> bool` |  |
| `fn property_grid<'c>(ctx: &'c mut Context, id: &str) -> Scope<'c>` | `property_grid` with the default arguments. |
| `fn property_grid_with<'c>(ctx: &'c mut Context, id: &str, label_width: f32) -> Scope<'c>` | `property_grid` with every argument. |
| `fn property_category<'c>(ctx: &'c mut Context, label: &str) -> Scope<'c>` | C++ default: open. |
| `fn property_category_with<'c>(ctx: &'c mut Context, label: &str, default_open: bool) -> Scope<'c>` | `property_category` with every argument. |
| `fn property(ctx: &mut Context, label: &str, v: &mut impl PropertyValue) -> Response` |  |
| `fn property_f32(ctx: &mut Context, label: &str, v: &mut f32, mn: f32, mx: f32, fmt: &str) -> Response` | `property(label, float&, mn, mx, fmt)`. |
| `fn property_i32(ctx: &mut Context, label: &str, v: &mut i32, mn: i32, mx: i32) -> Response` | `property(label, int&, mn, mx)`. |
| `fn property_combo(ctx: &mut Context, label: &str, current: &mut i32, items: &[&str]) -> Response` |  |
| `fn curve_editor(ctx: &mut Context, id: &str, size: Vec2, pts: &mut [CurvePoint], count: &mut i32) -> Response` | Edits `pts[..count]`; up to `pts.len()` points (C++ defaults: 0..1 both axes, theme colour). |
| `fn curve_editor_with(ctx: &mut Context, id: &str, size: Vec2, pts: &mut [CurvePoint], count: &mut i32, x0: f32, x1: f32, y0: f32, y1: f32, col: VgColor) -> Response` | `curve_editor` with every argument. |
| `fn curve_value(pts: &[CurvePoint], x: f32) -> f32` |  |
| `fn gradient_editor(ctx: &mut Context, id: &str, size: Vec2, stops: &mut [GradientStop], count: &mut i32) -> Response` |  |
| `fn gradient_bar(ctx: &mut Context, id: &str, size: Vec2, stops: &[GradientStop])` |  |
| `fn gradient_sample(stops: &[GradientStop], t: f32) -> Vec4` |  |
| `fn calendar(ctx: &mut Context, id: &str, d: &mut Date) -> Response` |  |
| `fn date_picker(ctx: &mut Context, label: &str, d: &mut Date) -> Response` |  |
| `fn time_picker(ctx: &mut Context, label: &str, t: &mut Time) -> Response` | C++ default: with seconds. |
| `fn time_picker_with(ctx: &mut Context, label: &str, t: &mut Time, with_seconds: bool) -> Response` | `time_picker` with every argument. |
| `fn markdown(ctx: &mut Context, source: &str)` |  |
| `fn markdown_with_links(ctx: &mut Context, source: &str, on_link: &mut dyn FnMut(&mut Context, &str))` | `markdown(source, on_link)`. |
| `fn rich_text(ctx: &mut Context, tagged: &str)` |  |
| `fn calc_rich_text_size(ctx: &Context, tagged: &str) -> Vec2` |  |
| `fn plot<'c>(ctx: &'c mut Context, id: &str, size: Vec2, x0: f32, x1: f32, y0: f32, y1: f32) -> Scope<'c>` |  |
| `fn plot_values(ctx: &mut Context, label: &str, v: &[f32])` | `plot_values` with the default arguments. |
| `fn plot_values_with(ctx: &mut Context, label: &str, v: &[f32], col: VgColor)` | `plot_values` with every argument. |
| `fn plot_xy(ctx: &mut Context, label: &str, xs: &[f32], ys: &[f32])` | `plot_xy` with the default arguments. |
| `fn plot_xy_with(ctx: &mut Context, label: &str, xs: &[f32], ys: &[f32], col: VgColor)` | `plot_xy` with every argument. |
| `fn plot_hline(ctx: &mut Context, y: f32)` | `plot_hline` with the default arguments. |
| `fn plot_hline_with(ctx: &mut Context, y: f32, col: VgColor)` | `plot_hline` with every argument. |
| `fn timeline<'c>(ctx: &'c mut Context, id: &str, size: Vec2, t0: f32, t1: f32, current: &mut f32) -> Scope<'c>` | Open when the timeline is visible; submit tracks only then. |
| `fn timeline_track(ctx: &mut Context, name: &str, keys: &mut [f32], count: &mut i32) -> Response` | Keys `keys[..count]`, up to `keys.len()`. |
| `fn data_grid(ctx: &mut Context, id: &str, cols: &[DataGridColumn], model: &dyn AppDataGridModel) -> i32` | The clicked row, or -1. |
| `fn data_grid_with(ctx: &mut Context, id: &str, cols: &[DataGridColumn], model: &dyn AppDataGridModel, size: Vec2, selected: Option<&mut i32>) -> i32` | `data_grid` with every argument. |
| `fn banner(ctx: &mut Context, id: &str, kind: BannerType, message: &str) -> bool` | `banner` with the default arguments. |
| `fn banner_with(ctx: &mut Context, id: &str, kind: BannerType, message: &str, action: Option<&str>, p_open: Option<&mut bool>) -> bool` | `banner` with every argument. |
| `fn snackbar(ctx: &mut Context, message: &str)` | A snackbar (C++ default duration 4 s). |
| `fn snackbar_with(ctx: &mut Context, message: &str, action: Option<&str>, duration: f32)` | `snackbar` with every argument. |
| `fn render_snackbars(ctx: &mut Context) -> i32` |  |
| `fn perf_hud(ctx: &mut Context)` | `perf_hud` with the default arguments. |
| `fn perf_hud_with(ctx: &mut Context, p_open: Option<&mut bool>)` | `perf_hud` with every argument. |
| `fn perf_hud_contents(ctx: &mut Context)` |  |
| `fn reorder_item(ctx: &mut Context, payload_type: &str, index: i32) -> Option<(i32, i32)>` | (from, to) when an item was dropped on item `index`. |
| `fn reorder_apply<T>(arr: &mut [T], from: i32, to: i32)` |  |
| `fn tr(ctx: &mut Context, key: &str) -> String` | The context's catalog entry for the current locale (`i18n_add` fills it). |

**`vangui::van`** · `Response`

| Function | What it does |
|---|---|
| `fn new(fired: bool) -> Response` |  |
| `fn clicked() -> bool` |  |
| `fn changed() -> bool` |  |
| `fn hovered(ctx: &Context) -> bool` |  |
| `fn active(ctx: &Context) -> bool` |  |
| `fn on_click(f: impl FnOnce()) -> Self` |  |
| `fn on_change(f: impl FnOnce()) -> Self` |  |
| `fn on_hover(ctx: &Context, f: impl FnOnce()) -> Self` |  |
| `fn tooltip(ctx: &mut Context, tip: &str) -> Self` | Tooltip for the item when hovered (an empty tip shows nothing). |

**`vangui::van_kit`**

| Function | What it does |
|---|---|
| `fn generate_theme(accent: Color, dark: bool) -> ThemeTokenSet` | 1.x `GenerateTheme()`: a token set from one accent colour (C++ default: dark). |

</details>
<!-- FNS:END -->

---

## 14. Animation and motion

Smooth values with one call: tweens and springs keyed by ID, easing curves,
transitions for content that appears or changes, keyframe clips, and the
settings that respect reduced motion and save power when nothing moves.

```rust
use vangui::anim::motion::{ease, AnimParams, Easing, SpringParams};

let mut a = ctx.anim();
let x: f32   = a.anim_float(id, target, &AnimParams::default());
let p: Vec2  = a.anim_vec2(id, target_pos, &AnimParams::default());
let c: Color = a.anim_color(id, target_color, &AnimParams::default());
let open_t   = a.anim_bool(id, open, &AnimParams::default());
let s        = a.spring_float(id, target, &SpringParams::default());
let y        = ease(Easing::CubicOut, t);     // plus ease_bezier, ease_steps
let busy     = ctx.anim().is_animating();
```

**Values.** The `Anim` handle that `ctx.anim()` returns also has
`anim_vec4`, `anim_presence`, `spring_vec2`, `spring_impulse`,
`spring_velocity`, `anim_keyframes` / `eval_keyframes`, `phase`, `loop_`,
`mix_color` (in sRGB, linear or OKLab), `state_color` and `state_float`.

**Transitions.** `begin_appear` / `end_appear`, `begin_transition(id, key)`
/ `end_transition`, and `begin_glide` / `end_glide` for layout changes.

**Motion settings.** `get_motion_config()` returns the `MotionConfig`:
reduced motion, following the OS setting, press scale, touch scrolling,
smooth scrolling and tab content slides. Also `is_motion_reduced`,
`system_prefers_reduced_motion` and `set_system_reduced_motion`.

**Idle and power.** `wait_for_events(wants_redraw)`, `idle_wait_timeout`,
`get_perf_config()` (power mode, low-power frame rate, automatic quality),
`is_low_power`, `system_on_battery`, `set_system_on_battery`,
`get_quality`, `report_frame_time`.

**Tweens on the context.** `anim_tween`, `anim_value`, `anim_lerp`,
`anim_color`, `anim_cancel`, `anim_hover`, `anim_active`,
`anim_set_time_scale`, `ease_value`.

**Keyframe clips** (`vangui::anim::keyframes`). `AnimClip` with
`anim_clip_add_key`, `anim_clip_update`, `anim_clip_set_time`,
`anim_clip_value`, `anim_clip_finished`, `anim_clip_draw`, and an editor,
`anim_clip_editor`.

<!-- FNS:BEGIN vangui/src/anim/motion.rs vangui/src/anim/easing.rs vangui/src/anim/keyframes.rs -->

<details><summary>Reference: all 136 functions</summary>

**`vangui::anim::motion`** · `Easing`

| Function | What it does |
|---|---|
| `fn from_i32(v: i32) -> Option<Easing>` | The curve with this number, if it is one. |

**`vangui::anim::motion`**

| Function | What it does |
|---|---|
| `fn ease_linear(t: f32) -> f32` |  |
| `fn ease_quad_in(t: f32) -> f32` |  |
| `fn ease_quad_out(t: f32) -> f32` |  |
| `fn ease_cubic_in(t: f32) -> f32` |  |
| `fn ease_cubic_out(t: f32) -> f32` |  |
| `fn ease_quart_in(t: f32) -> f32` |  |
| `fn ease_quart_out(t: f32) -> f32` |  |
| `fn ease_quint_in(t: f32) -> f32` |  |
| `fn ease_quint_out(t: f32) -> f32` |  |
| `fn ease_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32` | CSS cubic-bezier(x1, y1, x2, y2) at `t`. |
| `fn ease_steps(steps: i32, t: f32) -> f32` | CSS steps(n, jump-end) at `t`. |
| `fn ease(fn_: Easing, t: f32) -> f32` | The curve `fn_` at `t` (clamped: 0 below 0, NaN included; 1 from 1 on). |
| `fn ease_params(p: &AnimParams, t: f32) -> f32` | `ease(p, t)`: honours `bezier` / `steps`. |
| `fn easing_name(fn_: Easing) -> &'static str` | Name of a curve ("CubicOut", ...). |
| `fn color_to_space(c: Vec4, space: ColorSpace) -> Vec4` | sRGB floats into a blending space. |
| `fn color_from_space(c: Vec4, space: ColorSpace) -> Vec4` | A blending-space colour back to sRGB floats (clamped). |
| `fn mix_color_vec4(a_in: Vec4, b_in: Vec4, t: f32, space: ColorSpace) -> Vec4` | Blends two sRGB float colours in `space` (fading from / to clear keeps the hue). |
| `fn mix_color(a: Color, b: Color, t: f32, space: ColorSpace) -> Color` | Blends two packed colours in `space`. |
| `fn eval_keyframes(keys: &[Keyframe], time: f32, loop_mode: Loop) -> f32` | Samples a keyframe track at `time` (keys sorted by time). |
| `fn SystemParametersInfoW(action: u32, param: u32, pv: *core::ffi::c_void, win_ini: u32) -> i32` |  |
| `fn MsgWaitForMultipleObjectsEx(count: u32, handles: *const core::ffi::c_void, ms: u32, wake_mask: u32, flags: u32) -> u32` |  |
| `fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> i32` |  |
| `fn client_area_animations_off() -> Option<bool>` | SPI_GETCLIENTAREAANIMATION off? |
| `fn on_battery() -> Option<bool>` | Running on battery? |
| `fn wait_messages(seconds: f32) -> Option<bool>` | Sleeps in the message queue up to `seconds`; Some(true) when input arrived. |

**`vangui::anim::motion`** · `Keyframe`

| Function | What it does |
|---|---|
| `fn new(time: f32, value: f32, easing: Easing) -> Keyframe` |  |

**`vangui::anim::motion`** · `Context`

| Function | What it does |
|---|---|
| `fn anim() -> Anim<'_>` | The animation substrate of this context (C++ `vg::anim::`). |
| `fn anim_quality() -> Quality` | Effects quality (`anim::get_quality`), Full when the substrate is unused. |

**`vangui::anim::motion`** · `Anim`

| Function | What it does |
|---|---|
| `fn anim_float(id: Id, target: f32, p: &AnimParams) -> f32` |  |
| `fn anim_bool(id: Id, open: bool, p: &AnimParams) -> f32` |  |
| `fn anim_presence(id: Id, present: bool, p_in: &AnimParams) -> Presence` | Like anim_bool, animates in on first appearance and stays visible until the exit fade ends. |
| `fn anim_vec2(id: Id, target: Vec2, p: &AnimParams) -> Vec2` |  |
| `fn anim_vec4(id: Id, target: Vec4, p: &AnimParams) -> Vec4` |  |
| `fn anim_color_vec4(id: Id, target: Vec4, p: &AnimParams) -> Vec4` | Colour tween (floats, clamped 0..1). |
| `fn anim_color(id: Id, target: Color, p: &AnimParams) -> Color` | Colour tween (packed). |
| `fn spring_float(id: Id, target: f32, p: &SpringParams) -> f32` | Spring (fixed 1/240 s sub-steps: stable at any frame rate). |
| `fn spring_vec2(id: Id, target: Vec2, p: &SpringParams) -> Vec2` |  |
| `fn spring_impulse(id: Id, velocity: f32)` |  |
| `fn spring_impulse_vec2(id: Id, velocity: Vec2)` |  |
| `fn spring_velocity(id: Id) -> f32` |  |
| `fn get_anim_time() -> f64` |  |
| `fn get_anim_delta_time() -> f32` |  |
| `fn phase(period: f32, offset: f32, decorative: bool) -> f32` | 0..1 within a repeating cycle of `period` seconds. |
| `fn loop_(period: f32, mode: Loop, e: Easing, decorative: bool) -> f32` |  |
| `fn anim_clock(id: Id, playing: bool, rate: f32, restart: bool) -> f32` |  |
| `fn keyframes_playing(id: Id, keys: &[Keyframe]) -> bool` |  |
| `fn anim_keyframes(id: Id, keys: &[Keyframe], playing: bool, loop_mode: Loop) -> f32` |  |
| `fn get_motion_config() -> &mut MotionConfig` |  |
| `fn scaled_duration(seconds: f32, unscaled: bool) -> f32` |  |
| `fn scaled_fade_duration(seconds: f32, unscaled: bool) -> f32` |  |
| `fn is_motion_reduced() -> bool` |  |
| `fn state_color(key: Id, target: Vec4, rest: Vec4, duration: f32) -> Vec4` | Rest-aware colour easing for elements drawn every frame (no slot held at rest). |
| `fn state_float(key: Id, target: f32, rest: f32, duration: f32, easing: Easing) -> f32` |  |
| `fn keep_animating()` | Mark this frame as animating without a pooled tween. |
| `fn system_prefers_reduced_motion() -> bool` |  |
| `fn set_system_reduced_motion(reduced: bool)` |  |
| `fn begin_appear(id: Id, p: &TransitionParams)` | Fades / rises the contents in the first time `id` is drawn (again after a pause). |
| `fn end_appear()` |  |
| `fn begin_transition(id: Id, key_value: i32, p: &TransitionParams)` | Slides / fades between contents keyed by `key_value` (tab pages, wizard steps). |
| `fn end_transition()` |  |
| `fn begin_glide(id: Id, duration: f32)` | Glides the contents from where they were last frame to their new place. |
| `fn end_glide()` |  |
| `fn get_perf_config() -> &mut PerfConfig` |  |
| `fn system_on_battery() -> bool` |  |
| `fn set_system_on_battery(on_battery: bool)` |  |
| `fn is_low_power() -> bool` |  |
| `fn get_quality() -> Quality` |  |
| `fn report_frame_time(seconds: f32)` |  |
| `fn idle_wait_timeout(wants_redraw: bool) -> f32` | How long the application may sleep before the next frame. |
| `fn wait_for_events(wants_redraw: bool) -> bool` | Windows: sleeps in the message queue up to idle_wait_timeout(); true when input arrived. |
| `fn new_frame_update()` | new_frame() calls this; call it yourself only when driving the substrate without a frame. |
| `fn is_animating() -> bool` |  |
| `fn reset(id: Id)` |  |
| `fn shutdown()` |  |
| `fn set_eviction_frames(frames: i32)` |  |
| `fn set_delta_time_override_for_testing(dt: f32)` |  |
| `fn pool_active_count() -> i32` |  |
| `fn pool_capacity() -> i32` |  |

**`vangui::anim::easing`**

| Function | What it does |
|---|---|
| `fn linear(t: f32) -> f32` |  |
| `fn in_quad(t: f32) -> f32` |  |
| `fn out_quad(t: f32) -> f32` |  |
| `fn in_out_quad(t: f32) -> f32` |  |
| `fn in_cubic(t: f32) -> f32` |  |
| `fn out_cubic(t: f32) -> f32` |  |
| `fn in_out_cubic(t: f32) -> f32` |  |
| `fn in_quart(t: f32) -> f32` |  |
| `fn out_quart(t: f32) -> f32` |  |
| `fn in_out_quart(t: f32) -> f32` |  |
| `fn in_quint(t: f32) -> f32` |  |
| `fn out_quint(t: f32) -> f32` |  |
| `fn in_out_quint(t: f32) -> f32` |  |
| `fn in_sine(t: f32) -> f32` |  |
| `fn out_sine(t: f32) -> f32` |  |
| `fn in_out_sine(t: f32) -> f32` |  |
| `fn in_expo(t: f32) -> f32` |  |
| `fn out_expo(t: f32) -> f32` |  |
| `fn in_out_expo(t: f32) -> f32` |  |
| `fn in_circ(t: f32) -> f32` |  |
| `fn out_circ(t: f32) -> f32` |  |
| `fn in_out_circ(t: f32) -> f32` |  |
| `fn in_elastic(t: f32) -> f32` |  |
| `fn out_elastic(t: f32) -> f32` |  |
| `fn in_out_elastic(t: f32) -> f32` |  |
| `fn in_back(t: f32) -> f32` |  |
| `fn out_back(t: f32) -> f32` |  |
| `fn in_out_back(t: f32) -> f32` |  |
| `fn in_bounce(t: f32) -> f32` |  |
| `fn out_bounce(t: f32) -> f32` |  |
| `fn in_out_bounce(t: f32) -> f32` |  |
| `fn spring(t: f32, damping: f32, frequency: f32) -> f32` | Damped oscillation. |
| `fn spring_default(t: f32) -> f32` |  |
| `fn ease_value(ty: EaseType, t: f32) -> f32` | Evaluates an easing curve at t (clamped to [0, 1]). |

**`vangui::anim::easing`** · `Context`

| Function | What it does |
|---|---|
| `fn anim_tween(id: Id, from: f32, to: f32, duration: f32) -> &mut Tween` | Starts a tween, or retargets an existing one (from its current value). |
| `fn anim_tween_with(id: Id, from: f32, to: f32, duration: f32, ease: EaseType) -> &mut Tween` | `anim_tween` with every argument. |
| `fn anim_value(id: Id) -> f32` | Current animated value (`default_val` when there is no tween). |
| `fn anim_value_with(id: Id, default_val: f32) -> f32` | `anim_value` with every argument. |
| `fn anim_lerp(id: Id, target: f32, speed: f32) -> f32` | Moves a value smoothly toward `target` (frame-rate independent exponential smoothing); the first call returns `target`. |
| `fn anim_color(id: Id, target: Color, speed: f32) -> Color` | Moves a colour smoothly toward `target` (one smoothing per channel). |
| `fn anim_cancel(id: Id)` | Stops and forgets a tween. |
| `fn anim_set_time_scale(scale: f32)` | Global animation speed (0.5 = half speed, 2 = double speed). |
| `fn anim_update(dt_in: f32)` | Advances every tween by `dt_in` (once per frame; `new_frame()` calls it). |
| `fn anim_hover(id: Id, is_hovered: bool) -> f32` | 0 -> 1 while hovered, smoothed (speed <= 0 = 8). |
| `fn anim_hover_with(id: Id, is_hovered: bool, speed: f32) -> f32` | `anim_hover` with every argument. |
| `fn anim_active(id: Id, is_active: bool) -> f32` | 0 -> 1 while active, smoothed (speed <= 0 = 12). |
| `fn anim_active_with(id: Id, is_active: bool, speed: f32) -> f32` | `anim_active` with every argument. |
| `fn anim_clear_all()` | Forgets every tween and resets the time scale. |

**`vangui::anim::keyframes`**

| Function | What it does |
|---|---|
| `fn anim_clip_add_key(clip: &mut AnimClip, track_name: &str, time: f32, value: f32, ease: EaseType)` | Inserts (or replaces) a key at `time` and keeps the track sorted. |
| `fn anim_clip_set_time(clip: &mut AnimClip, time: f32)` | Moves the playhead and samples every track. |
| `fn anim_clip_update(clip: &mut AnimClip, dt: f32)` | Advances the playhead (wrapping when looping) and samples every track. |
| `fn anim_clip_value(clip: &AnimClip, track: &str, fallback: f32) -> f32` | The sampled value of a track (`fallback` when there is none). |
| `fn anim_clip_finished(clip: &AnimClip) -> bool` | A non-looping clip that played to its end. |

**`vangui::anim::keyframes`** · `Context`

| Function | What it does |
|---|---|
| `fn anim_clip_draw(clip: &AnimClip)` | One row per track with keys and the playhead. |
| `fn anim_clip_draw_with(clip: &AnimClip, size: Vec2)` | `anim_clip_draw` with every argument. |
| `fn anim_clip_editor(clip: &mut AnimClip) -> bool` | Interactive editor: drag keys on time/value axes, add/delete, play/pause. |
| `fn anim_clip_editor_with(clip: &mut AnimClip, size: Vec2) -> bool` | `anim_clip_editor` with every argument. |

</details>
<!-- FNS:END -->

---

## 15. Notifications, banners, dialogs

Ways to tell the user something or ask them something: toasts that stack in a
corner, banners and snackbars, and file and message dialogs drawn inside the
application.

```rust
ctx.toast_success("Saved");
match ctx.get_open_file_name_with("*.png") {
    Ok(path) => load_image(&path),
    Err(DialogResult::None) => {}   // still open
    Err(_) => {}                    // cancelled
}
```

**Toasts.** `notify_info` / `notify_success` / `notify_warning` /
`notify_error` (and the `_for` forms with a duration),
`insert_notification_titled`, `set_notification_progress`,
`dismiss_notification`, `is_notification_active`,
`set_notifications_pos(NotifyPos)`, `set_notifications_max_count`,
`clear_notifications`, `get_notification_count`. Short forms:
`toast_info` / `_success` / `_warning` / `_error(msg, duration)` and
`toast(type, msg)`. Toasts are drawn at the end of the frame.

**Banners and snackbars.** `banner(type, title, text)` / `banner_with(type, title, text, p_open)` in the flow of a
window; `banner_show`, `banner_clear` and `banner_draw` for a queue;
`snackbar(text)` / `snackbar_with(text, action_label, duration)`, `dismiss_snackbar`,
`render_snackbars()` (returns the snackbar whose action was clicked),
`snackbar_count`.

**Dialogs.**

```rust
fn get_open_file_name(&mut self) -> Result<String, DialogResult>;
fn get_open_file_name_with(&mut self, filters: &str) -> Result<String, DialogResult>; // "*.txt"
fn get_save_file_name(&mut self) -> Result<String, DialogResult>;
fn get_save_file_name_with(&mut self, default_name: &str, filters: &str) -> Result<String, DialogResult>;
fn message_box(&mut self, id: &str, title: &str, message: &str) -> DialogResult;          // an Ok button
fn message_box_with(&mut self, id: &str, title: &str, message: &str, buttons: DialogButtons) -> DialogResult;
```

The file dialogs are browsers drawn inside the application; call them every
frame while they are open. The error is `DialogResult::None` while the dialog
is still up and `Cancel` once the user backs out. `message_box_is_open` and
the shorthand `confirm`, `prompt` and `alert` (§12) complete the set.

<!-- FNS:BEGIN vangui/src/app/notify.rs vangui/src/app/banners.rs vangui/src/widgets/forms.rs -->

<details><summary>Reference: all 63 functions</summary>

**`vangui::app::notify`** · `Context`

| Function | What it does |
|---|---|
| `fn set_notifications_pos(pos: NotifyPos)` |  |
| `fn get_notifications_pos() -> NotifyPos` |  |
| `fn set_notifications_max_count(max_count: i32)` | Clamped to 1..64. |
| `fn get_notifications_max_count() -> i32` |  |
| `fn clear_notifications()` |  |
| `fn get_notification_count() -> i32` | Entries still on screen (including those fading out). |
| `fn dismiss_notification(id: NotifyId)` |  |
| `fn set_notification_progress(id: NotifyId, progress: f32)` | progress < 0 hides the bar; 0..1 shows it. |
| `fn is_notification_active(id: NotifyId) -> bool` |  |
| `fn insert_notification(kind: NotifyType, duration_ms: f32, message: &str) -> NotifyId` | duration_ms <= 0 uses the default (3000 ms). |
| `fn insert_notification_titled(kind: NotifyType, duration_ms: f32, title: Option<&str>, message: Option<&str>) -> NotifyId` | A toast with a title line above the message (2.0 extension). |
| `fn notify_info(message: &str) -> NotifyId` |  |
| `fn notify_success(message: &str) -> NotifyId` |  |
| `fn notify_warning(message: &str) -> NotifyId` |  |
| `fn notify_error(message: &str) -> NotifyId` |  |
| `fn notify_info_for(ms: f32, message: &str) -> NotifyId` |  |
| `fn notify_success_for(ms: f32, message: &str) -> NotifyId` |  |
| `fn notify_warning_for(ms: f32, message: &str) -> NotifyId` |  |
| `fn notify_error_for(ms: f32, message: &str) -> NotifyId` |  |
| `fn toast(kind: ToastType, title: Option<&str>, msg: Option<&str>)` | A toast with an optional bold title line (duration in seconds). |
| `fn toast_with(kind: ToastType, title: Option<&str>, msg: Option<&str>, dur: f32)` | `toast` with every argument. |
| `fn toast_info(msg: &str)` | Info toast (C++ default 3 s). |
| `fn toast_info_with(msg: &str, dur: f32)` | `toast_info` with every argument. |
| `fn toast_success(msg: &str)` | Success toast (C++ default 3 s). |
| `fn toast_success_with(msg: &str, dur: f32)` | `toast_success` with every argument. |
| `fn toast_warning(msg: &str)` | Warning toast (C++ default 5 s). |
| `fn toast_warning_with(msg: &str, dur: f32)` | `toast_warning` with every argument. |
| `fn toast_error(msg: &str)` | Error toast (C++ default 5 s). |
| `fn toast_error_with(msg: &str, dur: f32)` | `toast_error` with every argument. |
| `fn render_toasts()` | = render_notifications(). |
| `fn clear_toasts()` | = clear_notifications(). |
| `fn render_notifications()` | Submits the notification windows (once per frame; end_frame() calls it). |

**`vangui::app::banners`** · `Context`

| Function | What it does |
|---|---|
| `fn banner_show(kind: BannerType, message: &str)` | Queues a dismissible banner at the top of the viewport (see `banner_draw`). |
| `fn banner_show_with(kind: BannerType, message: &str, duration: f32, dismissible: bool)` | `banner_show` with every argument. |
| `fn banner_clear()` |  |
| `fn banner_count() -> i32` |  |
| `fn banner_draw() -> bool` | Draws the queued banners as an overlay. |
| `fn banner(kind: BannerType, title: &str, message: &str) -> bool` | Inline banner inside the current window: title, message and (with `p_open`) a close button that clears it. |
| `fn banner_with(kind: BannerType, title: &str, message: &str, p_open: Option<&mut bool>) -> bool` | `banner` with every argument. |
| `fn banner_with_action(id: &str, kind: BannerType, text: Option<&str>, action_label: Option<&str>, p_open: Option<&mut bool>) -> bool` | Inline full-width banner (1.x Banner; C++ overload `banner(id, type, text, action_label, p_open)`): tinted background, accent stripe, type glyph, o... |
| `fn snackbar(text: &str) -> i32` | Queues a bottom-centre snackbar (max 6, oldest dropped; duration <= 0 = 4 s). |
| `fn snackbar_with(text: &str, action_label: Option<&str>, duration: f32) -> i32` | `snackbar` with every argument. |
| `fn dismiss_snackbar(id: i32)` |  |
| `fn snackbar_count() -> i32` |  |
| `fn render_snackbars() -> i32` | Draws the snackbars (once per frame; end_frame() calls it). |

**`vangui::widgets::forms`** · `Context`

| Function | What it does |
|---|---|
| `fn message_box(id: &str, title: &str, message: &str) -> DialogResult` | Modal message box. |
| `fn message_box_with(id: &str, title: &str, message: &str, buttons: DialogButtons) -> DialogResult` | `message_box` with every argument. |
| `fn message_box_is_open(id: &str) -> bool` | The message box `id` is showing (matched by its name: the popup id depends on the window id seed). |
| `fn form_begin(id: &str)` | Two-column form: label on the left, editor at `label_width` (<= 0 = 120). |
| `fn form_begin_with(id: &str, label_width: f32)` | `form_begin` with every argument. |
| `fn form_end()` |  |
| `fn form_input_text(label: &str, value: &mut String) -> bool` |  |
| `fn form_input_int(label: &str, value: &mut i32) -> bool` | `form_input_int` with the default arguments. |
| `fn form_input_int_with(label: &str, value: &mut i32, step: i32) -> bool` | `form_input_int` with every argument. |
| `fn form_input_float(label: &str, value: &mut f32) -> bool` | `form_input_float` with the default arguments. |
| `fn form_input_float_with(label: &str, value: &mut f32, step: f32) -> bool` | `form_input_float` with every argument. |
| `fn form_checkbox(label: &str, value: &mut bool) -> bool` |  |
| `fn form_combo(label: &str, current: &mut i32, items: &[&str]) -> bool` |  |
| `fn wizard_begin(id: &str, wizard: &mut Wizard) -> bool` | Draws the step header; draw the page, then call `wizard_end`. |
| `fn wizard_end(wizard: &mut Wizard) -> bool` | Draws Back / Next / Finish / Cancel; true when the wizard closed. |
| `fn date_picker(id: &str, date: &mut Date) -> bool` | Month calendar with < / > navigation (Monday first). |
| `fn time_picker(id: &str, time: &mut Time) -> bool` | Hour / minute / second drag fields, wrapped into range. |
| `fn datetime_picker(id: &str, date: &mut Date, time: &mut Time) -> bool` |  |

</details>
<!-- FNS:END -->

---

## 16. Theming

Themes from presets, from one accent colour or from files; a token-based
engine that cross-fades between themes; `.vss` style sheets with selectors;
and a theme editor inside the running application.

```rust
ctx.load_theme(ThemeId::Nord);
ctx.transition_to_theme_with(ThemeId::Light, 400.0);       // cross-fade over 400 ms
ctx.load_style_sheet("app.vss")?;
```

**Presets.** `load_theme(ThemeId)` (Dark, Light, Classic, Dracula, Nord,
Monokai, Gruvbox, …), `get_theme_name`, `theme_id_from_name`,
`theme_preset_colors`, `theme_apply_named`, `theme_register`, `theme_has`,
`theme_names`, `theme_current`.

**Generated themes.** `theme_generate(accent, dark)` / `theme_generate_with(accent, dark, rounding)` builds a full
`Style` from one colour (also available as `generate_theme`).

**Theme engine.** Twelve semantic tokens (`ThemeToken`, `ThemeTokenSet`):
`theme_tokens`, `theme_token`, `theme_apply_tokens`, `theme_extract_tokens`,
`theme_generate_tokens`, `theme_style_from_tokens`, `theme_builtin_tokens`,
`get_builtin_token_set`. Animated changes: `transition_to_theme(id,
duration_ms)`, `theme_transition_to`, `theme_transition_to_tokens`,
`theme_transition_to_style`, `theme_is_transitioning`. Scoped overrides:
`push_theme_token` / `pop_theme_token`, `push_theme_token_set` /
`pop_theme_token_set`.

**Theme files.** `save_theme_to_file` / `load_theme_from_file`,
`save_theme_to_memory` / `load_theme_from_memory`, `theme_save_file` /
`theme_load_file`, `theme_to_vss` / `theme_from_vss`, `watch_theme_file`,
`poll_theme_file_changes`.

**Style sheets (`.vss`).**

```rust
fn load_style_sheet(&mut self, path: impl AsRef<Path>) -> Result<(), String>;
fn load_style_sheet_with(&mut self, path: impl AsRef<Path>, transition_ms: f32) -> Result<(), String>;
fn load_style_sheet_from_memory(&mut self, text: &str) -> Result<(), String>;
fn watch_style_sheet(&mut self, path: &str);          // reloaded by poll_style_sheet_changes()
fn push_style_sheet_scope(&mut self, selector: &str); // ".class" rules apply inside
fn pop_style_sheet_scope(&mut self);
```

An error message names the offending line. `scoped_style_sheet` is the guard
form.

**Editor.** `theme_editor()` / `theme_editor_with(Option<&mut bool>)`, `theme_preset_save`,
`theme_preset_load`.

<!-- FNS:BEGIN vangui/src/style/theme.rs vangui/src/style/engine.rs vangui/src/style/presets.rs vangui/src/style/editor.rs vangui/src/style/mod.rs -->

<details><summary>Reference: all 66 functions</summary>

**`vangui::style::theme`** · `Context`

| Function | What it does |
|---|---|
| `fn theme_generate(accent: Color, dark: bool) -> Style` | A complete style (every colour) from one accent colour; sizes come from the current style. |
| `fn theme_generate_with(accent: Color, dark: bool, rounding: f32) -> Style` | `theme_generate` with every argument. |
| `fn theme_apply(style: &Style)` | Replaces the live style (stops a running transition). |
| `fn theme_apply_named(name: &str) -> bool` | A registered theme, or a builtin ("dark", "light", "classic", the 1.x presets, the token presets). |
| `fn theme_register(name: &str, style: &Style)` | Registers a named theme (names are case-insensitive). |
| `fn theme_has(name: &str) -> bool` |  |
| `fn theme_names() -> Vec<String>` | Registered theme names, sorted. |
| `fn theme_current() -> &str` | Name of the theme last applied ("(custom)", "(tokens)" or a name). |
| `fn theme_to_vss() -> String` | The live style as `.vss` text. |
| `fn theme_from_vss(text: &str) -> bool` | Applies `.vss` text to the live style; true when anything was set. |

**`vangui::style::engine`**

| Function | What it does |
|---|---|
| `fn mix_oklab(a: Color, b: Color, t: f32) -> Color` | Perceptual colour blend (OKLab). |
| `fn theme_builtin_tokens(name: &str) -> Option<ThemeTokenSet>` | A builtin token set by name: dark, light, classic, dracula, nord, monokai, gruvbox_dark. |
| `fn theme_builtin_names() -> Vec<String>` |  |
| `fn theme_generate_tokens(accent: Color, dark: bool) -> ThemeTokenSet` | A coherent token set from one accent colour (1.x GenerateTheme). |

**`vangui::style::engine`** · `Context`

| Function | What it does |
|---|---|
| `fn theme_style_from_tokens(tokens: &ThemeTokenSet, base: &Style) -> Style` | `base` with every colour derived from `tokens` (sizes are kept). |
| `fn theme_apply_tokens(tokens: &ThemeTokenSet)` | Applies a token set to the live style. |
| `fn theme_extract_tokens() -> ThemeTokenSet` | Best-fit tokens read back from the live style (1.x ExtractTokenSet). |
| `fn theme_tokens() -> ThemeTokenSet` | The token set last applied (pushes are honoured), else the extracted one. |
| `fn theme_token(token: ThemeToken) -> Color` |  |
| `fn theme_transition_to(name: &str) -> bool` | Animates to a named theme (what `theme_apply_named` would give). |
| `fn theme_transition_to_with(name: &str, duration_ms: f32) -> bool` | `theme_transition_to` with every argument. |
| `fn theme_transition_to_tokens(tokens: &ThemeTokenSet)` | `theme_transition_to_tokens` with the default arguments. |
| `fn theme_transition_to_tokens_with(tokens: &ThemeTokenSet, duration_ms: f32)` | `theme_transition_to_tokens` with every argument. |
| `fn theme_transition_to_style(target: &Style)` | `theme_transition_to_style` with the default arguments. |
| `fn theme_transition_to_style_with(target: &Style, duration_ms: f32)` | `theme_transition_to_style` with every argument. |
| `fn theme_is_transitioning() -> bool` |  |
| `fn theme_update_transition()` | Advances the transition (`new_frame()` does it; a second call in one frame does nothing). |
| `fn push_theme_token(token: ThemeToken, color: Color)` | Pushes the style colours `token` drives, derived with `color` (popped by `Context::pop_theme_token` or at the end of the frame). |
| `fn pop_theme_token()` | `pop_theme_token` with the default arguments. |
| `fn pop_theme_token_with(count: i32)` | `pop_theme_token` with every argument. |
| `fn push_theme_token_set(tokens: &ThemeTokenSet)` | Pushes every style colour derived from `tokens`. |
| `fn pop_theme_token_set()` |  |
| `fn theme_save_file(path: impl AsRef<std::path::Path>) -> std::io::Result<()>` | Writes the live style as `.vss`. |
| `fn theme_load_file(path: impl AsRef<std::path::Path>) -> bool` | Loads a `.vss` file, animating over `transition_ms` (0 = at once). |
| `fn theme_load_file_with(path: impl AsRef<std::path::Path>, transition_ms: f32) -> bool` | `theme_load_file` with every argument. |
| `fn watch_theme_file(path: &str)` | Watches a `.vss` file for `Context::poll_theme_file_changes` ("" stops). |
| `fn poll_theme_file_changes() -> bool` | Reloads the watched theme when its modification time changed. |
| `fn poll_theme_file_changes_with(transition_ms: f32) -> bool` | `poll_theme_file_changes` with every argument. |
| `fn load_style_sheet_from_memory(text: &str) -> Result<(), String>` | Loads a style sheet from text; the error names the line. |
| `fn load_style_sheet_from_memory_with(text: &str, transition_ms: f32) -> Result<(), String>` | `load_style_sheet_from_memory` with every argument. |
| `fn load_style_sheet(path: impl AsRef<std::path::Path>) -> Result<(), String>` | Loads a style sheet file (at most 1 MiB). |
| `fn load_style_sheet_with(path: impl AsRef<std::path::Path>, transition_ms: f32) -> Result<(), String>` | `load_style_sheet` with every argument. |
| `fn push_style_sheet_scope(selector: &str)` | Pushes the rules of `.class` (or of a widget selector) from the last loaded sheet; pair with `Context::pop_style_sheet_scope`. |
| `fn pop_style_sheet_scope()` |  |
| `fn watch_style_sheet(path: &str)` | Watches a style sheet for `Context::poll_style_sheet_changes` ("" stops). |
| `fn poll_style_sheet_changes() -> bool` | Reloads the watched sheet when it changed (errors go to the debug log). |
| `fn poll_style_sheet_changes_with(transition_ms: f32) -> bool` | `poll_style_sheet_changes` with every argument. |

**`vangui::style::presets`**

| Function | What it does |
|---|---|
| `fn theme_preset_colors(theme: ThemeId, style: &mut Style) -> bool` | Writes a preset's colours into `style`; false for dark / light / classic (those are the `style_colors_*` functions). |
| `fn theme_id_from_name(name: &str) -> Option<ThemeId>` | The preset with this name ("dark", "light", "classic", "dracula", "nord", "monokai", "gruvbox_dark"). |
| `fn get_theme_name(theme: ThemeId) -> &'static str` |  |

**`vangui::style::presets`** · `Context`

| Function | What it does |
|---|---|
| `fn load_theme(theme: ThemeId)` | Applies a preset's colours (sizes are left alone). |
| `fn load_theme_named(name: &str) -> bool` | By preset name; an unknown name loads dark and returns false (as in 1.x). |
| `fn get_builtin_token_set(theme: ThemeId) -> ThemeTokenSet` | The builtin token set of a preset (dark for an unknown one). |
| `fn transition_to_theme(theme: ThemeId)` | Animates to a preset's colours. |
| `fn transition_to_theme_with(theme: ThemeId, duration_ms: f32)` | `transition_to_theme` with every argument. |
| `fn save_theme_to_memory() -> String` | The 1.x theme text (`[VanGuiStyle]` sizes, `[VanGuiColors]` colours). |
| `fn load_theme_from_memory(data: &str) -> bool` | Reads 1.x theme text: unknown keys are ignored, every value is clamped, input over 1 MiB is refused. |
| `fn save_theme_to_file(path: impl AsRef<std::path::Path>) -> std::io::Result<()>` |  |
| `fn load_theme_from_file(path: impl AsRef<std::path::Path>) -> bool` | Reads a 1.x theme file (at most 1 MiB). |

**`vangui::style::editor`** · `Context`

| Function | What it does |
|---|---|
| `fn theme_preset_save(name: &str) -> bool` | Registers the live style as the theme `name` and makes it current. |
| `fn theme_preset_load(name: &str) -> bool` | Applies the theme `name` (see `Context::theme_apply_named`). |
| `fn theme_editor()` | The theme editor window (`open` = `None`: no close button). |
| `fn theme_editor_with(open: Option<&mut bool>)` | `theme_editor` with every argument. |

**`vangui::style`**

| Function | What it does |
|---|---|
| `fn get_style_color_name(c: crate::core::style_types::StyleColor) -> &'static str` | The name of a style colour (`get_style_color_name`). |
| `fn style_var_from_index(i: usize) -> Option<StyleVar>` | Every style variable, in order. |

**`vangui::style`** · `ThemeState`

| Function | What it does |
|---|---|
| `fn new() -> ThemeState` |  |

</details>
<!-- FNS:END -->

---

## 17. Signals, undo, settings, threads, utilities

The building blocks of an application around its interface: signals and
slots, undo and redo, typed settings, reflection, background work, and string
and number helpers.

```rust
let saved = Signal::<String>::new();
let _conn = saved.connect(|path| println!("saved {path}"));   // disconnects when dropped
saved.emit("notes.txt".to_string());
```

**Signals.** `Signal<Args>` with `connect(slot)` (returns a `Connection` that
disconnects when dropped), `connect_queued(slot)` (runs on the UI thread),
`emit(args)` and `slot_count`. Named signals on the context:
`signal_connect`, `signal_emit`, `signal_disconnect`,
`signal_disconnect_all`, `signal_handler_count`.

**Undo.** `UndoStack<T>` (snapshots), `CommandStack` (`perform(redo, undo)`,
`undo`, `redo`, `can_undo`, `can_redo`), and the context-wide `undo_push`,
`undo_step`, `redo_step`, `undo_available`, `redo_available`, `undo_clear`,
`undo_depth`, `redo_depth`, `undo_next_name`.

**Settings.** `Settings`, a typed INI store (`bind`, `pull`, `push`,
`save`), and the context store `settings_set`, `settings_get`,
`settings_set_float` / `_int` / `_bool`, `settings_get_float` / `_int` /
`_bool`, `settings_has`, `settings_erase`, `settings_clear`,
`settings_to_string`, `settings_from_string`.

**Reflection.** `Reflector` (`field_f32`, `field_i32`, `field_bool`,
`field_color`, `field_string`, with `tooltip` and `read_only`) and
`inspect(title, object)` build an editing UI from a struct's fields; the
`vg_reflect!` macro declares the fields.

**Threads.** `ThreadPool` (`async_run(work)`, `async_then(work,
on_complete)`, `async_with`, `async_future`, `shutdown`) and `Future<T>`
(`ready`, `then`). A process-wide pool: `thread_pool_init()` / `thread_pool_init_with(threads)`,
`thread_pool_shutdown`, `thread_async`, `thread_async_future`,
`post_to_main_thread`, `drain_main_thread_queue`, `thread_pool_running`,
`thread_pool_size`, `thread_pool_pending`. The context's own queue:
`thread_queue`, `thread_post`, `thread_drain`, `thread_pending`. Completions
run inside `new_frame()`, on the UI thread.

**Strings and numbers.** `string_trim`, `string_split`, `string_join`,
`string_starts_with`, `string_ends_with`, `string_to_lower`,
`string_to_upper`, `string_to_int`, `string_to_float`, `format_bytes`,
`format_duration`, `format_relative_time`, `format_relative_time_since`.
`vangui::core::number_format` provides `printf`-style formatting (`sprintf`
over `Arg` values) and number parsing with the exact behaviour of the C
runtime, which widgets use for their display formats.

**Maths** (`vangui::core::math`). `lerp`, `clamp01`, `remap`, `snap`,
`length`, `normalize`, `hsv_to_rgb`, `bezier_quadratic`, `bezier_cubic`,
`vmin`, `vmax`.

<!-- FNS:BEGIN vangui/src/util/objects.rs vangui/src/util/signals.rs vangui/src/util/settings.rs vangui/src/util/thread.rs vangui/src/util/strings.rs vangui/src/core/math.rs vangui/src/core/number_format.rs vangui/src/core/file.rs -->

<details><summary>Reference: all 188 functions</summary>

**`vangui::util::objects`** · `UndoStack`

| Function | What it does |
|---|---|
| `fn new(capacity: usize) -> UndoStack<T>` |  |
| `fn record(current: T)` |  |
| `fn undo(current: &mut T) -> bool` |  |
| `fn redo(current: &mut T) -> bool` |  |
| `fn can_undo() -> bool` |  |
| `fn can_redo() -> bool` |  |
| `fn undo_count() -> usize` |  |
| `fn redo_count() -> usize` |  |
| `fn capacity() -> usize` |  |
| `fn clear()` |  |

**`vangui::util::objects`** · `CommandStack`

| Function | What it does |
|---|---|
| `fn new(capacity: usize) -> CommandStack` |  |
| `fn perform(do_fn: CmdFn, undo_fn: CmdFn)` |  |
| `fn undo() -> bool` |  |
| `fn redo() -> bool` |  |
| `fn can_undo() -> bool` |  |
| `fn can_redo() -> bool` |  |
| `fn undo_count() -> usize` |  |
| `fn redo_count() -> usize` |  |
| `fn clear()` |  |

**`vangui::util::objects`** · `Connection`

| Function | What it does |
|---|---|
| `fn disconnect()` |  |
| `fn release()` | Keep the slot connected for the signal's lifetime (drop the handle). |
| `fn connected() -> bool` |  |

**`vangui::util::objects`** · `Signal`

| Function | What it does |
|---|---|
| `fn new() -> Signal<A>` |  |
| `fn connect(slot: impl Fn(A) + Send + Sync + 'static) -> Connection` | A full signal gives a disconnected handle. |
| `fn connect_queued(queue: TaskQueue, slot: impl Fn(&mut Context, A) + Send + Sync + 'static) -> Connection` | The slot runs on the UI thread of the context owning `queue`, whichever thread emits. |
| `fn emit(a: A)` |  |
| `fn disconnect_all()` |  |
| `fn slot_count() -> usize` |  |

**`vangui::util::objects`**

| Function | What it does |
|---|---|
| `fn stagger_delay(index: i32, step: f32, max_total: f32) -> f32` | Delay of the `index`-th item of a staggered entrance: index * step, capped so a long list never waits longer than `max_total` for its last row. |
| `fn format_relative_time_since(when: i64, now: i64) -> String` | format_relative_time() of a wall-clock time (seconds since the epoch) against `now`: "5 min ago", "yesterday", "in 3 days". |
| `fn time_now() -> i64` | The current wall-clock time in seconds since the epoch (`std::time(nullptr)`). |

**`vangui::util::objects`** · `ExitTracker`

| Function | What it does |
|---|---|
| `fn new(capacity: usize) -> ExitTracker<T>` |  |
| `fn begin()` |  |
| `fn present(key: Id, value: &T)` |  |
| `fn for_each_exiting(ctx: &mut Context, f: impl FnMut(&mut Context, &T, f32))` | Calls `f` for every item no longer presented, with its fade (1 -> 0). |
| `fn exiting_count() -> i32` |  |
| `fn size() -> i32` |  |
| `fn clear()` |  |

**`vangui::util::objects`** · `StringCatalog`

| Function | What it does |
|---|---|
| `fn set(key: &str, value: &str)` |  |
| `fn tr<'a>(key: &'a str) -> &'a str` | The translation, or the key itself when there is none. |
| `fn has(key: &str) -> bool` |  |
| `fn size() -> usize` |  |
| `fn clear()` |  |
| `fn load_from_memory(text: &str) -> i32` | "key = value" lines; blank lines and lines starting with ';' or '#' are skipped. |

**`vangui::util::objects`** · `Reflector`

| Function | What it does |
|---|---|
| `fn new(ctx: &'c mut Context) -> Reflector<'c>` |  |
| `fn field_f32<'r, 'v>(label: &str, v: &'v mut f32) -> FieldF<'r, 'c, 'v>` |  |
| `fn field_i32<'r, 'v>(label: &str, v: &'v mut i32) -> FieldI<'r, 'c, 'v>` |  |
| `fn field_bool<'r, 'v>(label: &str, v: &'v mut bool) -> FieldB<'r, 'c, 'v>` |  |
| `fn field_color<'r, 'v>(label: &str, v: &'v mut Vec4) -> FieldC<'r, 'c, 'v>` |  |
| `fn field_string<'r, 'v>(label: &str, v: &'v mut String) -> FieldS<'r, 'c, 'v>` |  |
| `fn separator(heading: Option<&str>)` | A separator, with a heading when given. |

**`vangui::util::objects`** · `FieldF`

| Function | What it does |
|---|---|
| `fn range(a: f32, b: f32) -> Self` |  |
| `fn speed(s: f32) -> Self` |  |
| `fn suffix(s: &str) -> Self` | Shown after the number, e.g. |

**`vangui::util::objects`** · `FieldI`

| Function | What it does |
|---|---|
| `fn range(a: i32, b: i32) -> Self` |  |
| `fn speed(s: f32) -> Self` |  |

**`vangui::util::objects`** · `Context`

| Function | What it does |
|---|---|
| `fn inspect(title: &str, obj: &mut dyn Describe) -> bool` | Builds an editor for `obj` (see `Describe`). |

**`vangui::util::objects`** · `Settings`

| Function | What it does |
|---|---|
| `fn set(key: &str, value: &str)` |  |
| `fn get<'a>(key: &str, fallback: &'a str) -> &'a str` |  |
| `fn has(key: &str) -> bool` |  |
| `fn size() -> usize` |  |
| `fn clear()` |  |
| `fn set_int(key: &str, v: i32)` |  |
| `fn set_float(key: &str, v: f32)` |  |
| `fn set_bool(key: &str, v: bool)` |  |
| `fn set_color(key: &str, c: Vec4)` |  |
| `fn get_int(key: &str, fallback: i32) -> i32` |  |
| `fn get_float(key: &str, fallback: f32) -> f32` |  |
| `fn get_bool(key: &str, fallback: bool) -> bool` |  |
| `fn get_color(key: &str, fallback: Vec4) -> Vec4` |  |
| `fn parse(text: &str) -> bool` | Replaces the store with the INI text. |
| `fn dump() -> String` |  |
| `fn load(path: impl AsRef<std::path::Path>) -> bool` |  |
| `fn save(path: impl AsRef<std::path::Path>) -> bool` |  |
| `fn bind(key: &str, binding: SettingsBinding)` | Binds a shared variable to a key (see pull / push). |
| `fn clear_bindings()` |  |
| `fn pull()` | Store -> variables (a key that is missing leaves its variable alone). |
| `fn push()` | Variables -> store. |

**`vangui::util::objects`** · `OnceUponAFrame`

| Function | What it does |
|---|---|
| `fn new() -> OnceUponAFrame` |  |
| `fn test(ctx: &Context) -> bool` |  |

**`vangui::util::objects`** · `TextBuffer`

| Function | What it does |
|---|---|
| `fn view() -> &str` |  |
| `fn size() -> usize` |  |
| `fn empty() -> bool` |  |
| `fn clear()` |  |
| `fn reserve(capacity: usize)` |  |
| `fn append(text: &str)` |  |
| `fn appendf(args: std::fmt::Arguments<'_>)` | `appendf`: append formatted text (`buf.appendf(format_args!(...))`). |

**`vangui::util::signals`** · `TaskQueue`

| Function | What it does |
|---|---|
| `fn new() -> TaskQueue` | A new, empty queue. |
| `fn post(task: TaskFn)` | Queues work for the UI thread (dropped when THREAD_MAX_PENDING are waiting). |
| `fn pending() -> i32` | Tasks waiting. |

**`vangui::util::signals`** · `Context`

| Function | What it does |
|---|---|
| `fn signal_connect(name: &str, handler: SignalHandler) -> SignalId` | Connect to a named signal. |
| `fn signal_disconnect(name: &str, id: SignalId)` |  |
| `fn signal_disconnect_all()` | Disconnects every handler of `name` (empty: of every signal). |
| `fn signal_disconnect_all_with(name: &str)` | `signal_disconnect_all` with every argument. |
| `fn signal_emit(name: &str)` | Calls every handler of `name` with `payload`. |
| `fn signal_emit_with(name: &str, payload: &str)` | `signal_emit` with every argument. |
| `fn signal_handler_count(name: &str) -> i32` |  |
| `fn undo_push(name: &str, undo: UndoFn, redo: UndoFn)` | Push a reversible command (drops the redo branch). |
| `fn undo_step() -> bool` | Reverts the last command; false when there is none. |
| `fn redo_step() -> bool` | Re-applies the next command; false when there is none. |
| `fn undo_available() -> bool` |  |
| `fn redo_available() -> bool` |  |
| `fn undo_clear()` |  |
| `fn undo_depth() -> i32` |  |
| `fn redo_depth() -> i32` |  |
| `fn undo_next_name() -> String` | Name of the command that undo_step() would revert ("" when empty). |
| `fn thread_queue() -> TaskQueue` | A handle worker threads post through. |
| `fn thread_post(task: TaskFn)` | Posts to this context's queue. |
| `fn thread_drain() -> i32` | Runs queued tasks on the calling thread (`max_tasks < 0`: all). |
| `fn thread_drain_with(max_tasks: i32) -> i32` | `thread_drain` with every argument. |
| `fn thread_pending() -> i32` |  |

**`vangui::util::settings`** · `Context`

| Function | What it does |
|---|---|
| `fn settings_set(key: &str, value: &str)` |  |
| `fn settings_get(key: &str) -> String` | The value of `key`, or `default_value` when it is not set. |
| `fn settings_get_with(key: &str, default_value: &str) -> String` | `settings_get` with every argument. |
| `fn settings_set_float(key: &str, value: f32)` |  |
| `fn settings_get_float(key: &str) -> f32` | `settings_get_float` with the default arguments. |
| `fn settings_get_float_with(key: &str, default_value: f32) -> f32` | `settings_get_float` with every argument. |
| `fn settings_set_int(key: &str, value: i32)` |  |
| `fn settings_get_int(key: &str) -> i32` | `settings_get_int` with the default arguments. |
| `fn settings_get_int_with(key: &str, default_value: i32) -> i32` | `settings_get_int` with every argument. |
| `fn settings_set_bool(key: &str, value: bool)` |  |
| `fn settings_get_bool(key: &str) -> bool` | `settings_get_bool` with the default arguments. |
| `fn settings_get_bool_with(key: &str, default_value: bool) -> bool` | `settings_get_bool` with every argument. |
| `fn settings_has(key: &str) -> bool` |  |
| `fn settings_erase(key: &str)` |  |
| `fn settings_clear()` |  |
| `fn settings_count() -> i32` |  |
| `fn settings_to_string() -> String` | `key=value` lines, sorted by key. |
| `fn settings_from_string(data: &str) -> bool` | Replaces the store with `key=value` lines; bounded parsing, malformed lines and lines starting with '#' or ';' are ignored. |

**`vangui::util::thread`** · `Future`

| Function | What it does |
|---|---|
| `fn ready() -> bool` | True when the worker has produced a result or failed. |
| `fn valid() -> bool` |  |
| `fn get() -> Result<T, JobError>` | The result (a clone; blocks if called before ready()). |
| `fn wait() -> Result<T, JobError>` | Blocks until the result is there and returns a clone of it. |
| `fn then(on_complete: impl FnOnce(&mut Context, T) + Send + 'static)` | Runs `on_complete` on the UI thread once the work has finished (not when it failed). |

**`vangui::util::thread`** · `ThreadPool`

| Function | What it does |
|---|---|
| `fn new(threads: u32, main_queue: Option<TaskQueue>) -> ThreadPool` | `threads == 0`: one per hardware thread (at least 2, at most 64). |
| `fn async_run(work: impl FnOnce() + Send + 'static) -> bool` | Fire-and-forget work on a worker thread. |
| `fn async_then(work: impl FnOnce() + Send + 'static, on_complete: impl FnOnce(&mut Context) + Send + 'static) -> bool` | Work, then a notification on the UI thread. |
| `fn async_with<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, on_complete: impl FnOnce(&mut Context, T) + Send + 'static) -> bool` | Work producing a T, delivered to `on_complete` on the UI thread (not called when the work panicked). |
| `fn async_future<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Future<T>` | Work whose result is polled through a `Future`. |
| `fn post_to_main(f: impl FnOnce(&mut Context) + Send + 'static)` | Post to the UI thread through this pool's completion queue (any thread). |
| `fn shutdown()` | Stops accepting work, finishes what is queued and joins. |
| `fn running() -> bool` |  |
| `fn size() -> i32` | Worker threads. |
| `fn pending() -> i32` | Jobs waiting or running. |

**`vangui::util::strings`**

| Function | What it does |
|---|---|
| `fn string_trim(s: &str) -> String` | Trims spaces, tabs, CR, LF, VT and FF. |
| `fn format_bytes(bytes: f64, binary: bool, decimals: i32) -> String` | `format_bytes(1536.0, false, 1) == "1.5 kB"`; binary uses KiB / MiB. |
| `fn format_duration(seconds: f64, parts: i32) -> String` | `format_duration(3725.0, 2) == "1h 2m"` (at most `parts` units); under a second in ms. |
| `fn format_relative_time(seconds_ago: f64) -> String` | "just now", "5 min ago", "yesterday", "in 3 days"; positive = past. |
| `fn string_split(s: &str, sep: char) -> Vec<String>` | Splits on `sep`; empty segments are kept ("a,,b" -> 3 parts). |
| `fn string_join(parts: &[String], sep: &str) -> String` |  |
| `fn string_starts_with(s: &str, prefix: &str) -> bool` |  |
| `fn string_ends_with(s: &str, suffix: &str) -> bool` |  |
| `fn string_to_lower(s: &str) -> String` | ASCII lower-case. |
| `fn string_to_upper(s: &str) -> String` | ASCII upper-case. |
| `fn string_to_int(s: &str, fallback: i32) -> i32` | Strict parse (strtoll, base 10): trailing garbage returns the fallback; out-of-range values saturate to the i32 limits. |
| `fn string_to_float(s: &str, fallback: f32) -> f32` | Strict parse (strtof): trailing garbage or a non-finite result returns the fallback. |

**`vangui::core::math`**

| Function | What it does |
|---|---|
| `fn lerp(a: f32, b: f32, t: f32) -> f32` | `a + (b - a) * t`. |
| `fn clamp01(v: f32) -> f32` | Clamp to 0..1 (NaN stays NaN, as in C++). |
| `fn remap(v: f32, in_min: f32, in_max: f32, out_min: f32, out_max: f32) -> f32` | Maps `v` from [in_min, in_max] to [out_min, out_max]. |
| `fn snap(v: f32, grid: f32) -> f32` | Rounds to the nearest multiple of `grid` (no-op for a non-positive grid). |
| `fn lerp2(a: Vec2, b: Vec2, t: f32) -> Vec2` | Component-wise lerp. |
| `fn vmin(a: Vec2, b: Vec2) -> Vec2` | Component-wise minimum (`std::min` semantics: `b < a ? |
| `fn vmax(a: Vec2, b: Vec2) -> Vec2` | Component-wise maximum (`std::max` semantics: `a < b ? |
| `fn length(v: Vec2) -> f32` | Euclidean length. |
| `fn normalize(v: Vec2) -> Vec2` | Unit vector, or zero for a (near-)zero vector. |
| `fn minf(a: f32, b: f32) -> f32` | `std::min(a, b)`: returns `a` unless `b < a` (so NaN handling matches C++). |
| `fn maxf(a: f32, b: f32) -> f32` | `std::max(a, b)`: returns `a` unless `a < b`. |
| `fn clampf(v: f32, lo: f32, hi: f32) -> f32` | `std::clamp(v, lo, hi)`: `v < lo ? |
| `fn clampi(v: i32, lo: i32, hi: i32) -> i32` | Integer `std::clamp`. |
| `fn hsv_to_rgb(h: f32, s: f32, v: f32, a: f32) -> Color` | HSV (all 0..1) to a packed colour. |
| `fn bezier_quadratic(p0: Vec2, p1: Vec2, p2: Vec2, t: f32) -> Vec2` | Quadratic Bézier at `t`. |
| `fn bezier_cubic(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, t: f32) -> Vec2` | Cubic Bézier at `t`. |

**`vangui::core::number_format`**

| Function | What it does |
|---|---|
| `fn sprintf(fmt: &str, args: &[Arg<'_>]) -> String` | Formats like C `snprintf(buf, SIZE_MAX, fmt, args...)`. |
| `fn from_chars_int(s: &str) -> Option<i128>` | `std::from_chars` for integers (base 10): optional `-`, digits; stops at the first other character; `None` without digits or on overflow. |
| `fn from_chars_f64_prefix(s: &str) -> Option<(f64, usize)>` | `std::from_chars` (general format) for `f64`: the value and the number of bytes read; `None` without a number or when out of range. |
| `fn from_chars_f32_prefix(s: &str) -> Option<(f32, usize)>` | `std::from_chars` (general format) for `f32`: parsed in single precision (no double rounding); `None` without a number or when out of range. |
| `fn strtof(s: &str) -> Option<(f32, usize)>` | C `strtof`: skips leading whitespace, reads an optional sign and the longest decimal number (or inf / nan); returns the value and the bytes consume... |
| `fn atof(s: &str) -> f64` | C `atof`: `strtof` (as a double) or 0. |
| `fn atoi(s: &str) -> i32` | C `atoi`: leading whitespace, optional sign, digits; 0 when there are none (out-of-range values saturate). |
| `fn sanitize_format(fmt: &str, is_float: bool, is_unsigned: bool) -> String` | Validates a caller-supplied printf format: exactly one conversion that fits the value kind (literal `%%` allowed). |
| `fn format_number<T: Scalar>(fmt: &str, v: T) -> String` | A value printed with a caller format, validated first (C++ `detail::format_number`; the result is cut to 63 bytes like the C++ buffer). |
| `fn round_to_format<T: Scalar>(v: T, format: &str) -> T` | Rounds a float to what its format displays (`"%.2f"` -> 2 decimals), so a slider never holds digits the user cannot see. |
| `fn c_round(v: f64) -> f64` | C `round`: halfway cases away from zero. |
| `fn temp_input_text<T: Scalar>(v: T) -> String` | `%g` of a float and `%lld` of an integer: the text a temp input starts with. |

**`vangui::core::number_format`** · `DataType`

| Function | What it does |
|---|---|
| `const fn size() -> usize` | Size in bytes. |
| `const fn default_format() -> &'static str` | Default printf format. |

**`vangui::core::file`**

| Function | What it does |
|---|---|
| `fn read_file_capped(path: &Path, cap: usize) -> Result<Vec<u8>, ReadError>` | Reads a whole file, refusing files over `cap` bytes. |
| `fn write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()>` | Writes bytes to a file, replacing it. |

</details>
<!-- FNS:END -->

---

## 18. Actions, shortcuts, command palette, key bindings

Give an application's commands one home: register an action once, and it can
be invoked from a menu, a shortcut, the command palette or a gamepad button.
Key bindings are rebindable and can be saved.

```rust
ctx.keyinput_bind_with("file.save", Key::S, ModFlags::CTRL, "");
ctx.keyinput_bind_gamepad_with("jump", GamepadButton::A, "");
if ctx.keyinput_pressed("file.save") { save(); }
```

**Actions.** `Action { id, label, category, icon, shortcut, run, enabled }`
with `actions_register`, `actions_invoke`, `actions_find`,
`actions_set_enabled`, `actions_process_shortcuts`, `actions_count`,
`actions_at`, `actions_clear`.

**Shortcuts.** `register_shortcut`, `dispatch_shortcuts`,
`clear_shortcuts`, `parse_shortcut("Ctrl+Shift+P")`, `get_shortcut_label`;
and by name: `shortcut_register`, `shortcut_unregister`, `shortcut_rebind`,
`shortcut_triggered`, `shortcut_display`, `shortcut_conflict`,
`shortcut_count`.

**Command palette.** `register_command(Command)`, `clear_commands`,
`open_command_palette`, `close_command_palette`, `is_command_palette_open`,
`render_command_palette`; or `command_palette_register(id, label, ...)`,
`command_palette_toggle`, `command_palette_set_hotkey`,
`command_palette_draw`. Matching is fuzzy, and Ctrl+K opens the palette by
default.

**Key bindings.** Beyond binding and testing (above): `keyinput_bind_chord`,
`keyinput_unbind`, `keyinput_set_repeat`, `keyinput_released`,
`keyinput_down`, `keyinput_axis`, `keyinput_gamepad_axis`,
`keyinput_gamepad_trigger`; binding contexts (`keyinput_push_context`,
`keyinput_pop_context`); rebinding by example (`keyinput_capture_next`,
`keyinput_capturing`, `keyinput_cancel_capture`); `keyinput_conflict`,
`keyinput_chord_to_string` / `_from_string`, and `keyinput_save_to_string` /
`keyinput_load_from_string`.

<!-- FNS:BEGIN vangui/src/app/app_objects.rs vangui/src/app/shortcuts.rs vangui/src/app/command_palette.rs vangui/src/keyinput.rs -->

<details><summary>Reference: all 145 functions</summary>

**`vangui::app::app_objects`** · `Console`

| Function | What it does |
|---|---|
| `fn new() -> Console` |  |
| `fn clear()` |  |
| `fn add_log(level: LogLevel, text: &str)` | A line (C++ `add_log(level, fmt, ...)`: pass the formatted text; cut at 64 KiB then 4 KiB). |
| `fn add_log_text(level: LogLevel, line: &str)` |  |
| `fn line_count() -> usize` |  |
| `fn draw(ctx: &mut Context, title: &str, p_open: Option<&mut bool>)` | A window with the console in it. |
| `fn draw_contents(ctx: &mut Context)` | The console into the current window. |

**`vangui::app::app_objects`** · `Repl`

| Function | What it does |
|---|---|
| `fn new() -> Repl` |  |
| `fn add_output(text: &str)` | A line of output (C++ `add_output(fmt, ...)`: pass the formatted text). |
| `fn add_output_text(line: &str)` |  |
| `fn clear()` |  |
| `fn set_completions<S: AsRef<str>>(words: &[S])` | Words offered by Tab (copied; at most 4096, empty ones skipped). |
| `fn output_count() -> usize` |  |
| `fn history_count() -> usize` |  |
| `fn draw(ctx: &mut Context, id: &str, size: Vec2, on_exec: &mut dyn FnMut(&mut Repl, &mut Context, &str))` | Draws the REPL; `on_exec` receives each line the user enters (with the REPL itself, so it can print the answer). |

**`vangui::app::app_objects`** · `Toolbar`

| Function | What it does |
|---|---|
| `fn new(id: &str) -> Toolbar<'a>` |  |
| `fn button(label: &str, run: impl FnMut(&mut Context) + 'a)` |  |
| `fn toggle(label: &str, value: &'a mut bool)` |  |
| `fn text(text: &str)` |  |
| `fn sep()` |  |
| `fn item_count() -> usize` |  |
| `fn render(ctx: &mut Context)` |  |

**`vangui::app::app_objects`** · `HexEditor`

| Function | What it does |
|---|---|
| `fn draw_contents(ctx: &mut Context, mem: &mut [u8], base_display_addr: usize) -> bool` | The editor into the current window (fills the remaining space). |
| `fn draw(ctx: &mut Context, title: &str, mem: &mut [u8], p_open: Option<&mut bool>, base_display_addr: usize) -> bool` | A window with the editor in it. |

**`vangui::app::app_objects`** · `Context`

| Function | What it does |
|---|---|
| `fn data_grid_model(id: &str, cols: &[DataGridColumn], model: &dyn DataGridModel, size: Vec2, selected_row: Option<&mut i32>) -> i32` | A read-only grid over a model (C++ `data_grid(id, columns, model, ...)`): a filter box, sortable columns (numbers sort as numbers when a whole colu... |
| `fn is_chord_pressed(chord: KeyChord, repeat: bool) -> bool` | The chord was pressed this frame (C++ `is_key_chord_pressed(VgKeyChord, repeat)`). |
| `fn shortcut_str(chord: &str, flags: InputFlags) -> bool` | Routed shortcut from text: `if ctx.shortcut_str("Ctrl+S", InputFlags::NONE) { save(); }`. |
| `fn actions_register(action: Action) -> bool` | Adds the action, or replaces the one with the same id. |
| `fn actions_invoke(id: &str) -> bool` | Runs it. |
| `fn actions_set_enabled(id: &str, enabled: bool)` |  |
| `fn actions_find(id: &str) -> Option<Action>` | A copy of the action. |
| `fn actions_count() -> i32` |  |
| `fn actions_at(index: i32) -> Option<Action>` |  |
| `fn actions_clear()` |  |
| `fn actions_process_shortcuts()` | Runs every enabled action whose shortcut was pressed this frame. |
| `fn register_shortcut(chord: KeyChord, name: &str, action: AppFn) -> bool` | A chord bound to a callback; also listed in the command palette under `name`. |
| `fn clear_shortcuts()` |  |
| `fn dispatch_shortcuts()` | Runs the callbacks of the chords pressed this frame. |
| `fn chord_shortcut_count() -> i32` |  |
| `fn register_command(command: &Command)` |  |
| `fn clear_commands()` |  |
| `fn open_command_palette()` |  |
| `fn close_command_palette()` |  |
| `fn is_command_palette_open() -> bool` |  |
| `fn render_command_palette()` |  |
| `fn notify_files_dropped(paths: &[&str])` | Call from the platform's file-drop event with UTF-8 paths. |
| `fn has_pending_drop() -> bool` |  |
| `fn drop_zone_files(label: &str, out_paths: &mut Vec<String>) -> bool` | A dashed target area. |
| `fn drop_zone_files_with(label: &str, out_paths: &mut Vec<String>, size: Vec2) -> bool` | `drop_zone_files` with every argument. |
| `fn get_open_file_name() -> Result<String, DialogResult>` | An in-app open-file browser (no OS dialog). |
| `fn get_open_file_name_with(filters: &str) -> Result<String, DialogResult>` | `get_open_file_name` with every argument. |
| `fn get_save_file_name() -> Result<String, DialogResult>` | An in-app save-file browser (see `get_open_file_name`). |
| `fn get_save_file_name_with(default_name: &str, filters: &str) -> Result<String, DialogResult>` | `get_save_file_name` with every argument. |
| `fn rich_text_tagged(tagged: &str)` | One line of text with inline tags: `<b> <i> <u> <code> <c=RRGGBB>` and their closing forms (`</c>` restores the colour). |
| `fn calc_rich_text_size(tagged: &str) -> Vec2` | Size of the text with the tags removed. |
| `fn thread_pool_init()` | Starts the context's default pool (threads 0 = one per hardware thread). |
| `fn thread_pool_init_with(threads: u32)` | `thread_pool_init` with every argument. |
| `fn thread_pool_shutdown()` |  |
| `fn thread_pool() -> Option<&ThreadPool>` | The default pool, or None before thread_pool_init(). |
| `fn thread_pool_running() -> bool` |  |
| `fn thread_pool_size() -> i32` |  |
| `fn thread_pool_pending() -> i32` | Jobs waiting or running on the default pool. |
| `fn thread_async(work: impl FnOnce() + Send + 'static) -> bool` | Work on the default pool (started on first use). |
| `fn thread_async_then(work: impl FnOnce() + Send + 'static, on_complete: impl FnOnce(&mut Context) + Send + 'static) -> bool` | Work, then `on_complete` on the UI thread at a later new_frame(). |
| `fn thread_async_with<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, on_complete: impl FnOnce(&mut Context, T) + Send + 'static) -> bool` | Work producing a T, delivered to `on_complete` on the UI thread. |
| `fn thread_async_future<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Future<T>` | Work whose result is polled through a `Future` (an empty one when no pool could be started). |
| `fn post_to_main_thread(f: impl FnOnce(&mut Context) + Send + 'static)` | 1.x spelling of `thread_post`. |
| `fn drain_main_thread_queue()` | 1.x spelling of `thread_drain`. |
| `fn pending_main_thread_callbacks() -> i32` | 1.x spelling of `thread_pending`. |
| `fn new_frame_extras()` | 2.0 drains the task queue and advances theme transitions in new_frame(); what is left of the 1.x call is the file polling. |
| `fn render_extras()` | 2.0 draws toasts and snackbars itself at end_frame(); this draws the command palette. |
| `fn show_enhance_metrics()` | Tween pool, icon cache and thread-pool counters. |
| `fn show_enhance_metrics_with(p_open: Option<&mut bool>)` | `show_enhance_metrics` with every argument. |
| `fn enhance_wants_redraw() -> bool` | True while an animation runs or a completion is waiting: a backend that sleeps between events should draw another frame. |

**`vangui::app::app_objects`** · `KeyChord`

| Function | What it does |
|---|---|
| `const fn new(mods: ModFlags, key: Key) -> KeyChord` |  |
| `fn valid() -> bool` |  |
| `fn label() -> String` | "Ctrl+Shift+S" for display (1.x GetShortcutLabel). |

**`vangui::app::app_objects`**

| Function | What it does |
|---|---|
| `fn get_shortcut_label_chord(chord: KeyChord) -> String` | "Ctrl+Shift+S" for display (C++ `get_shortcut_label(VgKeyChord)`). |
| `fn parse_shortcut(text_value: &str) -> KeyChord` | "Ctrl+Shift+S", "Cmd+K", "Alt+F4", "Ctrl+PageUp" ... |

**`vangui::app::shortcuts`** · `Context`

| Function | What it does |
|---|---|
| `fn shortcut_register(id: &str, label: &str, mods: ModFlags, key: Key) -> bool` | Registers (or updates) an action's chord. |
| `fn shortcut_unregister(id: &str) -> bool` |  |
| `fn shortcut_rebind(id: &str, mods: ModFlags, key: Key) -> bool` |  |
| `fn shortcut_triggered(id: &str) -> bool` | The action's chord was pressed this frame (Ctrl / Shift / Alt must match exactly). |
| `fn shortcut_display(id: &str) -> String` | "Ctrl+Shift+P" for the action, or an empty string. |
| `fn shortcut_count() -> i32` |  |
| `fn shortcut_conflict(id: &str) -> String` | Id of another enabled shortcut using the same chord, or an empty string. |

**`vangui::app::command_palette`** · `Context`

| Function | What it does |
|---|---|
| `fn command_palette_register(id: &str, label: &str, func: CommandFn)` | Registers (or replaces, by id) a command shown by `command_palette_draw`. |
| `fn command_palette_register_with(id: &str, label: &str, func: CommandFn, category: &str, shortcut: &str)` | `command_palette_register` with every argument. |
| `fn command_palette_unregister(id: &str)` |  |
| `fn command_palette_clear()` |  |
| `fn command_palette_count() -> i32` |  |
| `fn command_palette_open()` | `command_palette_open` with the default arguments. |
| `fn command_palette_open_with(initial_query: &str)` | `command_palette_open` with every argument. |
| `fn command_palette_close()` |  |
| `fn command_palette_toggle()` |  |
| `fn command_palette_is_open() -> bool` |  |
| `fn command_palette_set_hotkey(mods: ModFlags, key: Key)` | Ctrl+Shift+P by default; `Key::None` disables it. |
| `fn command_palette_set_hotkey_enabled(enabled: bool)` |  |
| `fn command_palette_draw() -> bool` | Draws the palette (and handles its hotkey) when open. |

**`vangui::keyinput`** · `KeyInputBinding`

| Function | What it does |
|---|---|
| `fn has_key() -> bool` |  |
| `fn is_gamepad() -> bool` |  |
| `fn empty() -> bool` |  |

**`vangui::keyinput`**

| Function | What it does |
|---|---|
| `fn key_name(key: Key) -> String` | Name used in chords ("A", "5", "Space", "Right", "F12", "Kp0", ...). |
| `fn key_from_name(name: &str) -> Key` | Key from a chord name (case-insensitive, with a few aliases); `Key::None` when unknown. |
| `fn gamepad_button_name(button: GamepadButton) -> &'static str` | Gamepad button name used by bindings, menus and settings files. |
| `fn gamepad_button_from_string(name: &str) -> Option<GamepadButton>` | Gamepad button from a name or alias ("A", "Cross", "LB", "DPad Up", ...); `None` when unknown. |
| `fn keyinput_chord_to_string(key: Key, mods: ModFlags) -> String` | "Ctrl+Shift+S" for a key and modifiers. |
| `fn keyinput_chord_from_string(chord: &str) -> Option<(Key, ModFlags)>` | Parses "Ctrl+Shift+S" (a lone modifier such as "Shift" binds the modifier key). |

**`vangui::keyinput`** · `Context`

| Function | What it does |
|---|---|
| `fn keyinput_clear()` | Removes every binding and context (keeps the implicit global context). |
| `fn keyinput_bind(action: &str, key: Key) -> bool` | Binds (or updates) an action in `context`. |
| `fn keyinput_bind_with(action: &str, key: Key, mods: ModFlags, context: &str) -> bool` | `keyinput_bind` with every argument. |
| `fn keyinput_bind_gamepad(action: &str, button: GamepadButton) -> bool` | Binds an action to a controller button (kept beside its keyboard chord). |
| `fn keyinput_bind_gamepad_with(action: &str, button: GamepadButton, context: &str) -> bool` | `keyinput_bind_gamepad` with every argument. |
| `fn keyinput_bind_chord(action: &str, chord: &str) -> bool` | Parses "Ctrl+Shift+S" (or "Pad A") and binds it. |
| `fn keyinput_bind_chord_with(action: &str, chord: &str, context: &str) -> bool` | `keyinput_bind_chord` with every argument. |
| `fn keyinput_unbind(action: &str) -> bool` | Removes matching bindings. |
| `fn keyinput_unbind_with(action: &str, context: &str) -> bool` | `keyinput_unbind` with every argument. |
| `fn keyinput_unbind_gamepad(action: &str) -> bool` | Removes only the controller half of a binding. |
| `fn keyinput_unbind_gamepad_with(action: &str, context: &str) -> bool` | `keyinput_unbind_gamepad` with every argument. |
| `fn keyinput_set_repeat(action: &str, allow_repeat: bool) -> bool` | Keyboard repeat for keyinput_pressed() (on by default). |
| `fn keyinput_set_repeat_with(action: &str, allow_repeat: bool, context: &str) -> bool` | `keyinput_set_repeat` with every argument. |
| `fn keyinput_pressed(action: &str) -> bool` | True on the frame the chord or pad button was pressed. |
| `fn keyinput_released(action: &str) -> bool` |  |
| `fn keyinput_down(action: &str) -> bool` |  |
| `fn keyinput_axis(negative: &str, positive: &str) -> f32` | -1 / +1 from two bound actions plus one controller axis (`None`: keys only). |
| `fn keyinput_axis_with(negative: &str, positive: &str, stick: Option<GamepadAxis>) -> f32` | `keyinput_axis` with every argument. |
| `fn keyinput_gamepad_axis() -> f32` | Left stick X (vertical=false) or Y (vertical=true), deadzoned. |
| `fn keyinput_gamepad_axis_with(vertical: bool) -> f32` | `keyinput_gamepad_axis` with every argument. |
| `fn keyinput_gamepad_trigger() -> f32` | Left (right=false) or right trigger, 0..1. |
| `fn keyinput_gamepad_trigger_with(right: bool) -> f32` | `keyinput_gamepad_trigger` with every argument. |
| `fn keyinput_push_context(context: &str)` | Pushes a context (menus, modal dialogs, a game layer). |
| `fn keyinput_pop_context()` |  |
| `fn keyinput_context() -> &str` | The active context ("global" when none is pushed). |
| `fn keyinput_capture_next(action: &str) -> bool` | Starts rebinding capture from the next frame on. |
| `fn keyinput_capture_next_with(action: &str, context: &str) -> bool` | `keyinput_capture_next` with every argument. |
| `fn keyinput_cancel_capture()` |  |
| `fn keyinput_capturing() -> bool` |  |
| `fn keyinput_capturing_action() -> &str` |  |
| `fn keyinput_binding_chord(action: &str) -> String` | Display string: "Ctrl+S", "Pad A" or "Ctrl+S / Pad A"; "" when unbound. |
| `fn keyinput_binding_count() -> i32` |  |
| `fn keyinput_bindings() -> &[KeyInputBinding]` | Every binding (read-only). |
| `fn keyinput_conflict(action: &str) -> String` | Action id already using the same chord in an active context, or "". |
| `fn keyinput_save_to_string() -> String` | Persists every binding. |
| `fn keyinput_load_from_string(text: &str) -> i32` | Loads bindings saved by keyinput_save_to_string(); malformed lines are skipped. |
| `fn keyinput_load_from_string_with(text: &str, replace: bool) -> i32` | `keyinput_load_from_string` with every argument. |

</details>
<!-- FNS:END -->

---

## 19. Controller, audio, video

Gamepad input and rumble, an audio mixer with loaders for the common formats,
and a video player that hands each frame to your renderer as a texture.

```rust
let clip = vangui::audio::audio_load_file("click.wav")?;
let voice = ctx.audio_play_with(&clip, 0.8, 0.0, false);

let mut player = VideoPlayer::new();
player.open_file("intro.gif")?;
player.play();
// each frame:
player.update(ctx.delta_time());
let tex = video_texture.update(&mut renderer, &mut player);
ctx.video_image_with(tex, &player, Vec2::new(320.0, 0.0));
```

**Gamepad.** `gamepad_connected`, `gamepad_down`, `gamepad_pressed`,
`gamepad_released`, `gamepad_axis`, `gamepad_stick`, `gamepad_trigger`,
`gamepad_set_deadzone`, `gamepad_rumble(low, high)` / `gamepad_rumble_with(low, high, seconds)`,
`gamepad_state`, `gamepad_button_name`, `gamepad_button_from_string`. The
platform backends feed them: XInput on Windows, SDL gamepads, GLFW
joysticks, and Android and macOS controllers.

**Loading audio.** `audio_load(bytes)` and `audio_load_file(path)` choose
the decoder from the content. `audio_load_wav` reads PCM (8, 16, 24 and
32-bit), float, IMA ADPCM, Microsoft ADPCM, µ-law, A-law and MP3 inside WAV;
`audio_load_flac` reads FLAC (4- to 32-bit, every subframe type);
`audio_load_mp3` reads MPEG-1, 2 and 2.5 Layer III, with gapless trimming
when the file carries a LAME tag. Each returns `Result<AudioClip, String>`.
`audio_make_clip` wraps samples decoded elsewhere, and `audio_encode_wav`
writes a clip as 16-bit WAV.

**Playing audio.** `audio_play(clip)` / `audio_play_with(clip, gain, pan, looping)` returns a voice;
`audio_stop`, `audio_stop_all`, `audio_pause`, `audio_seek`,
`audio_is_playing`, `audio_set_voice_gain`, `audio_set_voice_pan`,
`audio_voice_position`, `audio_set_master_gain`, `audio_set_muted`,
`audio_info` and `audio_waveform` control and show it. `audio_mixer()` is the
thread-safe handle an audio backend pulls samples from (`AudioDeviceWin32`,
`AudioDeviceSdl3`).

**Video.** `VideoPlayer` plays AVI files (uncompressed or Motion-JPEG frames,
with a PCM, ADPCM or G.711 audio track) and animated GIFs (with their
per-frame timing): `open` / `open_file` recognise the format, and `open_avi`,
`open_gif` and `open_source` open a specific one. Then `play`, `pause`,
`seek`, `update`, `frame`, `frame_changed`, `info`, `duration`, `looping`,
`speed` and `audio_clip`. `VideoTexture` uploads new frames through your
renderer, and `video_image` draws them with the right aspect ratio.
`decode_jpeg` and `decode_gif` also load still images.

**Other formats.** Implement the `VideoSource` trait (`info`, `decode`,
`audio`) over any decoder and pass it to `open_source`. On Windows,
`vangui::backends::win32::MediaFoundationVideo::open(path)` is one: it plays
MP4 / H.264 and anything else Media Foundation can decode, with its audio
track.

<!-- FNS:BEGIN vangui/src/audio/mod.rs vangui/src/video/mod.rs vangui/src/video/jpeg.rs:- vangui/src/video/gif.rs:- -->

<details><summary>Reference: all 66 functions</summary>

**`vangui::audio`** · `AudioClip`

| Function | What it does |
|---|---|
| `fn valid() -> bool` | Also checks that the buffer really holds frames * channels samples, so a hand-built clip with a wrong frame count can never be read past its end. |
| `fn duration() -> f64` |  |

**`vangui::audio`**

| Function | What it does |
|---|---|
| `fn audio_make_clip(interleaved: Vec<f32>, channels: u32, sample_rate: u32) -> AudioClip` | Builds a clip from interleaved samples (non-finite samples become 0). |
| `fn audio_load_wav(bytes: &[u8]) -> Result<AudioClip, String>` | Loads RIFF/WAVE PCM (8/16/24/32-bit) or IEEE float32/float64, including WAVE_FORMAT_EXTENSIBLE; also (Rust addition) IMA ADPCM, Microsoft ADPCM, G.... |
| `fn audio_load_flac(bytes: &[u8]) -> Result<AudioClip, String>` | Loads a FLAC stream (native FLAC, optionally behind an ID3v2 tag): every subframe type, 4- to 32-bit samples, any channel count up to 8. |
| `fn audio_load_mp3(bytes: &[u8]) -> Result<AudioClip, String>` | Loads an MP3 (MPEG-1 / 2 / 2.5 audio Layer III; ID3v2 tags skipped, LAME gapless trimming applied). |
| `fn audio_load(bytes: &[u8]) -> Result<AudioClip, String>` | Loads WAV, FLAC or MP3, told apart by their content. |
| `fn audio_load_file(path: impl AsRef<std::path::Path>) -> Result<AudioClip, String>` | `audio_load` on a file. |
| `fn audio_load_wav_file(path: impl AsRef<std::path::Path>) -> Result<AudioClip, String>` | `audio_load_wav` on a file. |
| `fn audio_encode_wav(clip: &AudioClip) -> Vec<u8>` | Encodes 16-bit PCM WAV, useful for saving clips and for tests. |
| `fn audio_mix_mixer(mixer: Option<&AudioMixer>, output: &mut [f32], frames: u32, channels: u32, sample_rate: u32)` | Mixes through a mixer handle: this is the call for an audio thread. |

**`vangui::audio`** · `Context`

| Function | What it does |
|---|---|
| `fn audio_play(clip: &AudioClip) -> u64` | Starts a voice; returns its id (0 on an invalid clip). |
| `fn audio_play_with(clip: &AudioClip, gain: f32, pan: f32, looping: bool) -> u64` | `audio_play` with every argument. |
| `fn audio_stop(voice: u64)` |  |
| `fn audio_stop_all()` |  |
| `fn audio_is_playing(voice: u64) -> bool` |  |
| `fn audio_pause(voice: u64, paused: bool)` |  |
| `fn audio_set_voice_gain(voice: u64, gain: f32)` |  |
| `fn audio_set_voice_pan(voice: u64, pan: f32)` |  |
| `fn audio_voice_position(voice: u64) -> f64` | Playback position of a voice in seconds (0 when the voice is gone). |
| `fn audio_seek(voice: u64, seconds: f64)` |  |
| `fn audio_set_master_gain(gain: f32)` |  |
| `fn audio_master_gain() -> f32` |  |
| `fn audio_set_muted(muted: bool)` |  |
| `fn audio_mixer() -> AudioMixer` | The handle an audio thread mixes through. |
| `fn audio_mix(output: &mut [f32], frames: u32, channels: u32, sample_rate: u32)` | Pulls the mixer of this context (see `audio_mix_mixer`). |
| `fn audio_update()` | Reclaims finished voices (new_frame() calls it; safe to call any time). |
| `fn audio_info() -> AudioInfo` |  |
| `fn audio_waveform(clip: &AudioClip)` | Waveform preview (mono mix, min/max per column) in a framed area (C++ default size `{0, 80}`). |
| `fn audio_waveform_with(clip: &AudioClip, size: Vec2)` | `audio_waveform` with every argument. |

**`vangui::video`** · `VideoFrame`

| Function | What it does |
|---|---|
| `fn valid() -> bool` |  |

**`vangui::video`** · `VideoPlayer`

| Function | What it does |
|---|---|
| `fn new() -> VideoPlayer` |  |
| `fn open(bytes: &[u8]) -> Result<(), String>` | Opens an AVI or a GIF from memory, told apart by their signatures. |
| `fn open_file(path: impl AsRef<std::path::Path>) -> Result<(), String>` | `open` on a file. |
| `fn open_gif(bytes: &[u8]) -> Result<(), String>` | Opens an animated (or still) GIF from memory: frames are composited on demand (browser rules) and keep their own delays. |
| `fn open_gif_file(path: impl AsRef<std::path::Path>) -> Result<(), String>` | `open_gif` on a file. |
| `fn open_source(source: Box<dyn VideoSource>) -> Result<(), String>` | Plays frames another decoder delivers (see `VideoSource`). |
| `fn open_avi(bytes: &[u8]) -> Result<(), String>` | Parses an uncompressed AVI from memory. |
| `fn open_avi_file(path: impl AsRef<std::path::Path>) -> Result<(), String>` | `open_avi` on a file. |
| `fn close()` |  |
| `fn is_open() -> bool` |  |
| `fn info() -> VideoInfo` |  |
| `fn frame() -> &VideoFrame` |  |
| `fn frame_changed() -> bool` | True once after each newly decoded frame. |
| `fn frame_index() -> u32` |  |
| `fn time() -> f64` |  |
| `fn playing() -> bool` |  |
| `fn looping() -> bool` |  |
| `fn speed() -> f32` |  |
| `fn duration() -> f64` |  |
| `fn audio_clip() -> &AudioClip` | The file's PCM audio track (empty clip when there is none or it is compressed). |
| `fn play()` |  |
| `fn pause()` |  |
| `fn stop()` |  |
| `fn seek(seconds: f64)` |  |
| `fn set_loop(looping: bool)` |  |
| `fn set_speed(speed: f32)` |  |
| `fn update(dt: f32)` | Advances the clock and decodes the new frame when the index changes. |

**`vangui::video`** · `VideoTexture`

| Function | What it does |
|---|---|
| `fn new() -> VideoTexture` |  |
| `fn update<R: Renderer + ?Sized>(renderer: &mut R, player: &mut VideoPlayer) -> TextureId` |  |
| `fn release<R: Renderer + ?Sized>(renderer: &mut R)` |  |
| `fn texture() -> TextureId` |  |

**`vangui::video`** · `Context`

| Function | What it does |
|---|---|
| `fn video_image(texture: TextureId, player: &VideoPlayer)` | Draws the current frame of `player` using `texture`, fitted into `size` with the video's aspect ratio (size.y <= 0 derives the height from the widt... |
| `fn video_image_with(texture: TextureId, player: &VideoPlayer, size: Vec2)` | `video_image` with every argument. |

**`vangui::video`**

| Function | What it does |
|---|---|
| `fn decode_jpeg(bytes: &[u8]) -> Result<VideoFrame, String>` | Decodes a baseline JPEG to RGBA. |

**`vangui::video`**

| Function | What it does |
|---|---|
| `fn decode_gif(bytes: &[u8]) -> Result<Vec<(VideoFrame, f64)>, String>` | Decodes every frame of a GIF, composited: (RGBA frame, its delay in seconds). |

</details>
<!-- FNS:END -->

---

## 20. Layout boxes, views, forms, property rows, wizards

Higher-level layout: rows and columns that share space, model-driven list
and tree views, forms with validation, property rows, multi-step wizards, and
date and time pickers.

**Boxes.** `begin_hbox`, `begin_vbox`, `begin_grid(columns)`, `next_cell`,
`stretch()` / `stretch_with(weight)`, `end_box`; `scoped_box` is the guard form.

**Model views.** `ListModel` and `TreeModel` with `begin_list_view` /
`end_list_view` and `begin_tree_view` / `end_tree_view`. Only the visible
rows are drawn.

**Forms** (`vangui::widgets::forms`). `begin_form` / `end_form`, `form_row`,
`field_error`, `field_hint`, `push_invalid` / `pop_invalid`
(`scoped_invalid`), `valid_not_empty`, `valid_in_range`; and field helpers
`form_begin`, `form_input_text`, `form_input_int`, `form_input_float`,
`form_checkbox`, `form_combo`, `form_end`.

**Property rows.** `begin_property_grid` / `end_property_grid`,
`begin_property_category` / `end_property_category`, `property_float`,
`property_int`, `property_bool`, `property_color`, `property_text`,
`property_combo`, `property_label`.

**Wizards.** `WizardDialog` (`is_open`, `current_step`, `step_count`, with
validation per step), or inline with `wizard_begin` / `wizard_end`.

**Date and time.** `calendar_widget`, `date_combo`, `time_stepper`,
`date_picker`, `time_picker`, `datetime_picker`, `days_in_month`,
`day_of_week`.

**Small widgets.** `breadcrumb`, `stepper`, `search_box`,
`accordion_section` / `accordion_end`, `reorder_item`, `reorder_item_live`.

**Panels.** `panel_begin` / `panel_end`, `view_tabs`, `gallery`.

<!-- FNS:BEGIN vangui/src/widgets/layout_views.rs vangui/src/widgets/panels.rs -->

<details><summary>Reference: all 72 functions</summary>

**`vangui::widgets::layout_views`**

| Function | What it does |
|---|---|
| `fn valid_not_empty(s: &str) -> bool` | Non-empty text (`valid_not_empty`). |
| `fn valid_in_range<T: PartialOrd>(v: T, lo: T, hi: T) -> bool` | `lo <= v <= hi` (`valid_in_range`, both overloads). |
| `fn reorder_apply<T>(arr: &mut [T], from: i32, to: i32)` | Applies a move to a contiguous array (`reorder_apply`). |
| `fn days_in_month(year: i32, month: i32) -> i32` | Days of `month` (1-12) in `year`; 0 for a month out of range. |
| `fn day_of_week(year: i32, month: i32, day: i32) -> i32` | 0 = Sunday .. |

**`vangui::widgets::layout_views`** · `WizardDialog`

| Function | What it does |
|---|---|
| `fn new(id: &str, titles: &[&str]) -> WizardDialog` |  |
| `fn open()` |  |
| `fn is_open() -> bool` |  |
| `fn current_step() -> i32` |  |
| `fn step_count() -> i32` |  |
| `fn set_step_valid(valid: bool)` | Enables or disables Next / Finish for the current step. |
| `fn begin(ctx: &mut Context) -> bool` | Call every frame. |
| `fn end(ctx: &mut Context) -> WizardResult` | Draws Cancel / Back / Next / Finish; returns the outcome on the frame it happens. |

**`vangui::widgets::layout_views`** · `Context`

| Function | What it does |
|---|---|
| `fn begin_vbox(id: &str)` | Vertical box (spacing < 0 = the style's item spacing). |
| `fn begin_vbox_with(id: &str, spacing: f32)` | `begin_vbox` with every argument. |
| `fn begin_hbox(id: &str)` | Horizontal box. |
| `fn begin_hbox_with(id: &str, spacing: f32)` | `begin_hbox` with every argument. |
| `fn begin_grid(id: &str, columns: i32)` | Grid box of `columns` cells per row. |
| `fn begin_grid_with(id: &str, columns: i32, spacing: f32)` | `begin_grid` with every argument. |
| `fn end_box()` |  |
| `fn next_cell()` | Next grid cell (wraps every `columns` cells); in an hbox, stays on the line. |
| `fn stretch()` | Flexible spacer along the box axis: takes `weight` (0..1) of the remaining space. |
| `fn stretch_with(weight: f32)` | `stretch` with every argument. |
| `fn begin_list_view(id: &str, model: &mut dyn ListModel, selected: Option<&mut i32>) -> bool` | Virtualised list: only visible rows are drawn. |
| `fn begin_list_view_with(id: &str, model: &mut dyn ListModel, selected: Option<&mut i32>, size: Vec2) -> bool` | `begin_list_view` with every argument. |
| `fn end_list_view()` |  |
| `fn begin_tree_view(id: &str, model: &mut dyn TreeModel, selected: Option<&mut i32>) -> bool` | Tree over the model (depth-limited against cyclic models). |
| `fn begin_tree_view_with(id: &str, model: &mut dyn TreeModel, selected: Option<&mut i32>, size: Vec2) -> bool` | `begin_tree_view` with every argument. |
| `fn end_tree_view()` |  |
| `fn begin_form(id: &str)` | Validated form (label_width <= 0 = 35% of the available width). |
| `fn begin_form_with(id: &str, label_width: f32)` | `begin_form` with every argument. |
| `fn form_row(label: &str)` | Draws the label; the next item fills the rest of the row. |
| `fn end_form()` |  |
| `fn field_error(message: &str)` | Message under the current field, indented to the field column (red). |
| `fn field_hint(message: &str)` | Message under the current field, indented to the field column (dimmed). |
| `fn push_invalid()` | Tints the following fields as invalid (red frame and border). |
| `fn pop_invalid()` |  |
| `fn begin_property_grid(id: &str) -> bool` | Two-column label / editor grid (label_width <= 0 = 40%). |
| `fn begin_property_grid_with(id: &str, label_width: f32) -> bool` | `begin_property_grid` with every argument. |
| `fn end_property_grid()` |  |
| `fn begin_property_category(label: &str) -> bool` | Collapsible group header spanning both columns; emit rows when it returns true. |
| `fn begin_property_category_with(label: &str, default_open: bool) -> bool` | `begin_property_category` with every argument. |
| `fn end_property_category()` |  |
| `fn property_float(label: &str, v: &mut f32) -> bool` | mn == mx: unbounded drag; otherwise a slider. |
| `fn property_float_with(label: &str, v: &mut f32, mn: f32, mx: f32, fmt: &str) -> bool` | `property_float` with every argument. |
| `fn property_int(label: &str, v: &mut i32) -> bool` | `property_int` with the default arguments. |
| `fn property_int_with(label: &str, v: &mut i32, mn: i32, mx: i32) -> bool` | `property_int` with every argument. |
| `fn property_bool(label: &str, v: &mut bool) -> bool` |  |
| `fn property_color(label: &str, col: &mut [f32; 4]) -> bool` |  |
| `fn property_text(label: &str, value: &mut String) -> bool` |  |
| `fn property_combo(label: &str, current: &mut i32, items: &[&str]) -> bool` |  |
| `fn property_label(label: &str, value: Option<&str>)` | A read-only row (C++ takes a printf format; format the text first). |
| `fn reorder_item(payload_type: &str, index: i32) -> Option<(i32, i32)>` | Call right after submitting item `index`: Some((from, to)) when a drop happens. |
| `fn reorder_item_live(payload_type: &str, index: i32) -> Option<(i32, i32)>` | As `reorder_item`, but reports the move while dragging, so the list makes room. |
| `fn breadcrumb(items: &[&str]) -> i32` | "Home / Folder / File": returns the index clicked, else -1. |
| `fn stepper(label: &str, v: &mut i32) -> bool` | [-] value [+]; the result saturates at the limits. |
| `fn stepper_with(label: &str, v: &mut i32, step: i32, v_min: i32, v_max: i32) -> bool` | `stepper` with every argument. |
| `fn search_box(id: &str, text_value: &mut String) -> bool` | Search field with hint text and a clear button. |
| `fn search_box_with(id: &str, text_value: &mut String, hint: &str, width: f32) -> bool` | `search_box` with every argument. |
| `fn accordion_section(label: &str, open: Option<&mut bool>) -> bool` | Collapsible section with an indented body. |
| `fn accordion_end()` |  |
| `fn calendar_widget(id: &str, date: &mut Date) -> bool` | Inline month grid (1.x CalendarWidget). |
| `fn date_combo(label: &str, date: &mut Date) -> bool` | Button showing the date that opens the calendar in a popup (1.x DatePicker). |
| `fn time_stepper(label: &str, time: &mut Time) -> bool` | Hour / minute (/ second) steppers that wrap around (1.x TimePicker). |
| `fn time_stepper_with(label: &str, time: &mut Time, with_seconds: bool) -> bool` | `time_stepper` with every argument. |

**`vangui::widgets::panels`** · `GalleryItem`

| Function | What it does |
|---|---|
| `fn new(label: &str) -> GalleryItem` |  |

**`vangui::widgets::panels`** · `Context`

| Function | What it does |
|---|---|
| `fn panel_begin(id: &str, title: &str, size: Vec2) -> bool` | Framed, scrollable panel with a title row. |
| `fn panel_begin_with(id: &str, title: &str, size: Vec2, open: Option<&mut bool>) -> bool` | `panel_begin` with every argument. |
| `fn panel_end()` |  |
| `fn view_tabs(id: &str, names: &[&str], current: Option<&mut i32>) -> i32` | Tab strip of buttons; returns the newly chosen index or -1 (and writes it to `current`). |
| `fn gallery(id: &str, items: &[GalleryItem], selected: Option<&mut i32>) -> bool` | Thumbnail grid (tile minimum 24 x 24; width 0 = the item width). |
| `fn gallery_with(id: &str, items: &[GalleryItem], selected: Option<&mut i32>, tile: Vec2, width: f32) -> bool` | `gallery` with every argument. |

</details>
<!-- FNS:END -->

---

## 21. Tooling widgets

The components of editors and developer tools.

| Area | Module | Entry points |
|---|---|---|
| Console | `vangui::app::console` | `console_log(level, text)`, `console_log_text`, `console_add_command`, `console_execute`, `console_show()` / `console_show_with(Option<&mut bool>)`, `console_clear`, `console_set_max_lines`; as an object, `Console` (`add_log`, `draw`, filtering, auto-scroll) |
| REPL | `vangui::app::app_objects` | `Repl` (`add_output`, `set_completions`, `draw`), with history and Tab completion |
| Property grid | `vangui::widgets::property_grid` | `property_grid(id, &mut [Property])` with `PropData`; property rows are in §20 |
| Data grid | `vangui::widgets::data_grid` | `data_grid_begin(id, columns)` / `data_grid_begin_with(id, columns, size, DataGridFlags)`, `data_grid_begin_row`, `data_grid_cell_text` / `_input` / `_checkbox` / `_selectable`, `data_grid_end_row`, `data_grid_end`, `data_grid_sort`; `data_grid_model(id, columns, &mut impl DataGridModel)` drives a grid from a model, with filtering, sorting and selection |
| Node graph | `vangui::widgets::node_graph` | `create_node_graph_context`, `begin_node_graph(id, graph)`, `begin_node`, `node_title`, `node_pin`, `end_node`, `node_link`, `end_node_graph`, `is_link_created`, `is_link_deleted`, `is_node_selected`, `node_graph_zoom`, `node_graph_set_view`; or `node_graph()` over a retained graph |
| Curves and gradients | `vangui::widgets::plot`, `vangui::widgets::curve_editor` | `curve_editor`, `curve_value`, `gradient_editor`, `gradient_bar`, `gradient_sample`; the `Curve` editor with `curve_evaluate` |
| Timeline | `vangui::widgets::plot`, `vangui::widgets::curve_editor` | `begin_timeline(id, size, t_min, t_max, &mut time)`, `timeline_track`, `end_timeline` |
| Plots | `vangui::widgets::plot` | `begin_plot(id, size, x_min, x_max, y_min, y_max)`, `plot_xy`, `plot_values`, `plot_hline`, `end_plot`, `sparkline`, `gauge`, `heat_strip` |
| Charts | `vangui::widgets::charts` | `bar_chart`, `line_chart`, `pie_chart`, `scatter_chart` |
| Hex editor | `vangui::widgets::hex_editor` | `hex_editor(id, data)` / `hex_editor_with(id, data, view_size, Option<&mut HexEditorState>, HexEditorOptions)`; as an object, `HexEditor`, with an address column and highlighting |
| Markdown and rich text | `vangui::text::markdown` | `markdown(text)` / `markdown_with(text, wrap_width)` (with clickable links), `markdown_to_plain`, `rich_text(spans)`, `rich_text_tagged("<b>..</b> <c=RRGGBB>..</c>")`, `calc_rich_text_size` |
| Perf HUD | `vangui::app::perf_hud` | `perf_hud()` / `perf_hud_with(Option<&mut bool>)`, `perf_hud_contents`, `perf_stats`, `perf_hud_reset` |
| Inspector | `vangui::app::inspector` | `inspector()` / `inspector_with(Option<&mut bool>)` |
| Gallery | `vangui::app::gallery` | `show_enhance_gallery()` / `show_enhance_gallery_with(Option<&mut bool>)`, `show_gallery_section(section)` |
| Module metrics | `vangui::app::app_objects` | `show_enhance_metrics()` / `show_enhance_metrics_with(Option<&mut bool>)`, `enhance_wants_redraw()` |

<!-- FNS:BEGIN vangui/src/app/console.rs vangui/src/app/perf_hud.rs vangui/src/app/inspector.rs vangui/src/app/gallery.rs vangui/src/widgets/property_grid.rs vangui/src/widgets/data_grid.rs vangui/src/widgets/node_graph.rs vangui/src/widgets/curve_editor.rs vangui/src/widgets/plot.rs vangui/src/widgets/charts.rs vangui/src/widgets/hex_editor.rs vangui/src/text/markdown.rs -->

<details><summary>Reference: all 112 functions</summary>

**`vangui::app::console`** · `Context`

| Function | What it does |
|---|---|
| `fn console_log_text(level: ConsoleLevel, text: &str)` |  |
| `fn console_log(level: ConsoleLevel, text: &str)` | A log line (C++ printf-style; the text is cut at 2047 bytes like the C++ buffer). |
| `fn console_clear()` |  |
| `fn console_set_max_lines(max_lines: i32)` | At least 16. |
| `fn console_add_command(name: &str, help: &str, func: ConsoleFn)` | Registers (or replaces) a console command; `help` is shown by `help`. |
| `fn console_command_count() -> i32` |  |
| `fn console_execute(line: &str) -> bool` | Runs a command line exactly as if typed (false for unknown commands). |
| `fn console_is_open() -> bool` |  |
| `fn console_show()` | Draws the console window (with `p_open`, a close button). |
| `fn console_show_with(p_open: Option<&mut bool>)` | `console_show` with every argument. |

**`vangui::app::perf_hud`** · `Context`

| Function | What it does |
|---|---|
| `fn perf_stats() -> PerfStats` | Frame-time statistics over the last 180 frames (samples this frame). |
| `fn perf_hud()` | The HUD window (top-right; with `open`, a close button). |
| `fn perf_hud_with(open: Option<&mut bool>)` | `perf_hud` with every argument. |
| `fn perf_hud_contents()` | The HUD's numbers and frame-time plot into the current window (1.x PerfHUDContents). |
| `fn perf_hud_reset()` |  |

**`vangui::app::inspector`** · `Context`

| Function | What it does |
|---|---|
| `fn inspector()` | The inspector window (with `open`, a close button). |
| `fn inspector_with(open: Option<&mut bool>)` | `inspector` with every argument. |

**`vangui::app::gallery`**

| Function | What it does |
|---|---|
| `fn get_gallery_section_name(section: GallerySection) -> &'static str` | "" for an invalid section. |
| `fn is_gallery_section_available(section: GallerySection) -> bool` | Every module is always compiled in, so true for every valid section. |

**`vangui::app::gallery`** · `Context`

| Function | What it does |
|---|---|
| `fn show_gallery_section(section: GallerySection) -> bool` | One section into the current window. |
| `fn show_enhance_gallery()` | All sections in one window with a tab per section. |
| `fn show_enhance_gallery_with(p_open: Option<&mut bool>)` | `show_enhance_gallery` with every argument. |

**`vangui::widgets::property_grid`** · `PropData`

| Function | What it does |
|---|---|
| `fn prop_type() -> PropType` |  |
| `fn is_null() -> bool` |  |

**`vangui::widgets::property_grid`** · `Property`

| Function | What it does |
|---|---|
| `fn new(label: &str, data: PropData<'a>) -> Property<'a>` |  |
| `fn range(v_min: f32, v_max: f32) -> Self` |  |
| `fn speed(speed: f32) -> Self` |  |
| `fn items(items: &'a [&'a str]) -> Self` |  |
| `fn tooltip(tooltip: &str) -> Self` |  |
| `fn read_only(read_only: bool) -> Self` |  |
| `fn custom(editor: PropEditor<'a>) -> Self` |  |

**`vangui::widgets::property_grid`** · `Context`

| Function | What it does |
|---|---|
| `fn property_grid(id: &str, properties: &mut [Property<'_>]) -> bool` | Two-column property grid: labels on the left (label_width 0 = up to 180 px / 45%), editors on the right. |
| `fn property_grid_with(id: &str, properties: &mut [Property<'_>], label_width: f32) -> bool` | `property_grid` with every argument. |

**`vangui::widgets::data_grid`** · `DataGridColumn`

| Function | What it does |
|---|---|
| `fn new(label: &str, width: f32) -> DataGridColumn` |  |

**`vangui::widgets::data_grid`** · `Context`

| Function | What it does |
|---|---|
| `fn data_grid_begin(id: &str, columns: &[DataGridColumn]) -> bool` | Starts a grid; returns false when it is not visible. |
| `fn data_grid_begin_with(id: &str, columns: &[DataGridColumn], size: Vec2, flags: DataGridFlags) -> bool` | `data_grid_begin` with every argument. |
| `fn data_grid_begin_row() -> bool` | Starts a row (row_height 0 = the default). |
| `fn data_grid_begin_row_with(row_height: f32) -> bool` | `data_grid_begin_row` with every argument. |
| `fn data_grid_cell_text(text: &str)` | Text in the next cell (`COLOR_AUTO` = the text colour). |
| `fn data_grid_cell_text_with(text: &str, color: Color)` | `data_grid_cell_text` with every argument. |
| `fn data_grid_cell_input(text: &mut String) -> bool` | Text field filling the next cell; true when edited. |
| `fn data_grid_cell_checkbox(value: &mut bool) -> bool` | Checkbox in the next cell; true when toggled. |
| `fn data_grid_cell_selectable(text: &str, selected: bool) -> bool` | Selectable filling the next cell; true when clicked. |
| `fn data_grid_end_row()` |  |
| `fn data_grid_end()` |  |
| `fn data_grid_sort(id: &str) -> DataGridSort` | The sort the user chose for grid `id` (column -1 = none yet). |

**`vangui::widgets::node_graph`** · `Context`

| Function | What it does |
|---|---|
| `fn node_graph(id: &str, io: &mut NodeGraphIO) -> bool` | Draws and edits a node graph: drag nodes, pan (middle drag or empty space with PAN_WITH_LEFT_DRAG), zoom with the wheel, drag an output port onto a... |
| `fn node_graph_with(id: &str, io: &mut NodeGraphIO, size: Vec2, flags: NodeGraphFlags) -> bool` | `node_graph` with every argument. |
| `fn create_node_graph_context() -> Option<NodeGraphHandle>` | A new graph, owned by this context (None when 256 already exist). |
| `fn destroy_node_graph_context(graph: NodeGraphHandle)` | Frees a graph; an unknown handle or a second call is ignored. |
| `fn begin_node_graph(str_id: Option<&str>, graph: NodeGraphHandle) -> bool` | True when the canvas is visible: submit links and nodes, then call `end_node_graph` (not when it returns false). |
| `fn begin_node_graph_with(str_id: Option<&str>, graph: NodeGraphHandle, size: Vec2) -> bool` | `begin_node_graph` with every argument. |
| `fn end_node_graph()` | Ends the graph begun by `begin_node_graph`: draws the links and the link being dragged. |
| `fn begin_node(id: i32, pos: Option<Vec2>)` | Opens node `id` at `pos` (graph space; None = the origin). |
| `fn end_node() -> Option<Vec2>` | Closes the open node: draws its frame and handles the title-bar drag. |
| `fn node(id: i32, pos: &mut Vec2, body: impl FnOnce(&mut Context))` | `begin_node(id, pos)`, `body`, `end_node()`, writing the dragged position back to `pos` (the C++ `VgVec2* inout_pos`). |
| `fn node_title(title: &str)` | Title bar text: once after begin_node, before the pins. |
| `fn node_pin(pin_id: i32, is_output: bool, label: &str) -> bool` | A pin on the left (input) or right (output) edge. |
| `fn node_pin_with(pin_id: i32, is_output: bool, label: &str, color: Color) -> bool` | `node_pin` with every argument. |
| `fn node_link(from_node_id: i32, from_pin_id: i32, to_node_id: i32, to_pin_id: i32)` | A link from an output pin to an input pin, by node id and pin id; between begin_node_graph and end_node_graph, outside a node. |
| `fn node_link_with(from_node_id: i32, from_pin_id: i32, to_node_id: i32, to_pin_id: i32, color: Color)` | `node_link` with every argument. |
| `fn is_link_created() -> Option<(i32, i32, i32, i32)>` | The link completed in the graph that ended last: (from node, from pin, to node, to pin). |
| `fn is_link_deleted() -> Option<(i32, i32, i32, i32)>` | The link deleted (Delete over it) in the graph that ended last. |
| `fn is_node_selected(node_id: i32) -> bool` |  |
| `fn node_graph_scrolling(graph: NodeGraphHandle) -> Vec2` | The view's scrolling, in graph units. |
| `fn node_graph_zoom(graph: NodeGraphHandle) -> f32` | The view's zoom (0.1 .. |
| `fn node_graph_set_view(graph: NodeGraphHandle, scrolling: Vec2, zoom: f32)` |  |

**`vangui::widgets::curve_editor`**

| Function | What it does |
|---|---|
| `fn curve_evaluate(curve: &Curve, time: f32) -> f32` | Value of `curve` at `time`: the keys around it interpolated by the earlier key's mode; outside the keys, the nearest key's value; 0 without keys. |

**`vangui::widgets::curve_editor`** · `Context`

| Function | What it does |
|---|---|
| `fn curve_editor(id: &str, curve: &mut Curve, range: CurveEditorRange) -> bool` | Curve editor: drag keys (time + value), double-click to add, right-click to delete. |
| `fn curve_editor_with(id: &str, curve: &mut Curve, range: CurveEditorRange, size: Vec2, flags: CurveEditorFlags) -> bool` | `curve_editor` with every argument. |
| `fn timeline(id: &str, tl: &mut Timeline) -> bool` | Transport (play / pause / stop), a draggable playhead on a ruler and per-track keys (double-click adds, right-click deletes, drag changes the time). |
| `fn timeline_with(id: &str, tl: &mut Timeline, size: Vec2, flags: TimelineFlags) -> bool` | `timeline` with every argument. |

**`vangui::widgets::plot`** · `CurvePoint`

| Function | What it does |
|---|---|
| `const fn new(x: f32, y: f32) -> CurvePoint` |  |

**`vangui::widgets::plot`**

| Function | What it does |
|---|---|
| `fn gradient_sample(stops: &[GradientStop], t: f32) -> Vec4` | `gradient_sample`: the colour at `t` in `[0, 1]`; stops need not be sorted. |
| `fn curve_value(points: &[CurvePoint], x: f32) -> f32` | `curve_value`: piecewise-linear sample, clamped to the end points. |

**`vangui::widgets::plot`** · `Context`

| Function | What it does |
|---|---|
| `fn begin_plot(id: &str, size: Vec2, x_min: f32, x_max: f32, y_min: f32, y_max: f32) -> bool` | Framed plot with a grid, min / max labels and a hover crosshair with a value readout (size.x <= 0 fills the width, size.y <= 0 = 140 px). |
| `fn plot_hline(y: f32)` | A horizontal line at `y` across the active plot (auto colour = disabled text). |
| `fn plot_hline_with(y: f32, color: Color)` | `plot_hline` with every argument. |
| `fn plot_xy(_label: &str, xs: &[f32], ys: &[f32])` | A series at `(xs[i], ys[i])` in the active plot (count = the shorter slice). |
| `fn plot_xy_with(_label: &str, xs: &[f32], ys: &[f32], color: Color)` | `plot_xy` with every argument. |
| `fn plot_values(_label: &str, values: &[f32])` | A series with x = index. |
| `fn plot_values_with(_label: &str, values: &[f32], color: Color)` | `plot_values` with every argument. |
| `fn end_plot()` |  |
| `fn sparkline(_id: &str, values: &[f32], size: Vec2)` | Minimal line trace, auto-scaled to the data range. |
| `fn sparkline_with(_id: &str, values: &[f32], size: Vec2, color: Color)` | `sparkline` with every argument. |
| `fn bar_chart_colored(_id: &str, values: &[f32], size: Vec2, color: Color)` | Bars growing from a zero baseline (1.x BarChart; C++ `bar_chart(id, values, count, size, color)`; the 2.0 bar chart is `Context::bar_chart`). |
| `fn line_chart_range(_id: &str, values: &[f32], size: Vec2, v_min: f32, v_max: f32, color: Color)` | Framed line with an explicit range (auto when v_max <= v_min) (C++ `line_chart(id, values, count, size, v_min, v_max, color)`). |
| `fn gauge(_id: &str, fraction: f32, radius: f32)` | Radial gauge for a 0..1 fraction (270° sweep) with the percentage, or `center_label`, in the middle. |
| `fn gauge_with(_id: &str, fraction: f32, radius: f32, center_label: Option<&str>, color: Color)` | `gauge` with every argument. |
| `fn heat_strip(_id: &str, values: &[f32], size: Vec2)` | Horizontal strip, each value mapped cool (low) to warm (high). |
| `fn curve_editor_points(id: &str, size: Vec2, points: &mut [CurvePoint], count: &mut i32, x_min: f32, x_max: f32, y_min: f32, y_max: f32, color: Color) -> bool` | Editable piecewise-linear curve over `points[..*count]` (capacity = `points.len()`), kept sorted by x. |
| `fn gradient_bar(_id: &str, size: Vec2, stops: &[GradientStop])` | A gradient as a bar. |
| `fn gradient_editor(id: &str, size: Vec2, stops: &mut [GradientStop], count: &mut i32) -> bool` | Editable colour gradient over `stops[..*count]` (capacity = `stops.len()`). |
| `fn begin_timeline(id: &str, size: Vec2, t_min: f32, t_max: f32, current_time: Option<&mut f32>) -> bool` | Ruler + playhead; `current_time` is scrubbed by dragging the ruler (written at once). |
| `fn timeline_track(name: &str, keys: &mut [f32], count: &mut i32) -> bool` | One row of keyframes over `keys[..*count]` (capacity = `keys.len()`; times in [t_min, t_max]). |
| `fn end_timeline()` |  |

**`vangui::widgets::charts`** · `Context`

| Function | What it does |
|---|---|
| `fn bar_chart(_label: &str, values: &[f32])` | Vertical bars (max_value <= 0 = the largest value). |
| `fn bar_chart_with(_label: &str, values: &[f32], size: Vec2, max_value: f32)` | `bar_chart` with every argument. |
| `fn pie_chart(_label: &str, values: &[f32])` | Pie with a legend of up to 12 entries. |
| `fn pie_chart_with(_label: &str, values: &[f32], size: Vec2)` | `pie_chart` with every argument. |
| `fn scatter_chart(_label: &str, points: &[Vec2])` | Scatter plot: `points.x` in `[0, 1]`; `points.y` within min/max (auto when max <= min). |
| `fn scatter_chart_with(_label: &str, points: &[Vec2], size: Vec2, min_value: f32, max_value: f32)` | `scatter_chart` with every argument. |
| `fn line_chart(label: &str, values: &[f32])` | Line chart whose points ease toward new values, with the visible label, a min/max legend and a hover readout. |
| `fn line_chart_with(label: &str, values: &[f32], size: Vec2, animated: bool)` | `line_chart` with every argument. |

**`vangui::widgets::hex_editor`** · `Context`

| Function | What it does |
|---|---|
| `fn hex_editor(id: &str, data: &mut [u8]) -> bool` | Edits `data` in place. |
| `fn hex_editor_with(id: &str, data: &mut [u8], view_size: Vec2, out_state: Option<&mut HexEditorState>, options: HexEditorOptions) -> bool` | `hex_editor` with every argument. |

**`vangui::text::markdown`** · `Context`

| Function | What it does |
|---|---|
| `fn rich_text(spans: &[TextSpan])` | Word-wrapped run of styled spans (0 = the item width). |
| `fn rich_text_with(spans: &[TextSpan], wrap_width: f32)` | `rich_text` with every argument. |
| `fn markdown(text: &str)` | GitHub-flavoured subset: headings, paragraphs, lists, quotes, fenced code, rules and inline **bold**, *italic*, `code`, `[links](url)`. |
| `fn markdown_with(text: &str, wrap_width: f32)` | `markdown` with every argument. |
| `fn markdown_with_links(text: &str, on_link: MarkdownLinkFn<'_>, wrap_width: f32)` | As `Context::markdown`, with clickable links (1.x `Markdown(text, on_link)`): `on_link` gets the link's target when it is clicked. |

**`vangui::text::markdown`**

| Function | What it does |
|---|---|
| `fn markdown_to_plain(text: &str) -> String` | Strips block and inline markers (useful for search and accessibility). |

</details>
<!-- FNS:END -->

---

## 22. Loading, feedback and everyday widgets

Progress and loading indicators, tactile feedback, and the small widgets
nearly every application needs sooner or later.

**Loading.** `spinner(id)` / `spinner_with(id, radius, thickness, color, speed)`,
`spinner_classic`, `spinner_comet`, `spinner_dots`, `spinner_bars`,
`spinner_pulse`, `spinner_orbit`, `spinner_dual_ring`, `spinner_ring`,
`spinner_status`, `typing_dots`, `bounce_dots`, `pulse_dots`,
`indeterminate_bar`, `progress_ring(id, fraction)`, `progress_bar_smooth`,
`progress_bar_buffered`, `progress_segments`, `countdown_ring`,
`circular_progress`, `loading_bar`, `busy_button`, `skeleton`,
`skeleton_text`, `skeleton_circle`, `skeleton_rect`,
`begin_loading_overlay` / `end_loading_overlay` (or `loading_overlay`),
`splash_screen`. `get_loading_style()` sets their defaults.

**Feedback.** `animated_value`, `ripple_button`, `elevated_button`,
`reorderable_list`.

**Everyday extras.**

| Function | What it does |
|---|---|
| `copy_button(id, text)` | copies `text`; the icon turns into a check for a second |
| `keycap("Ctrl+Shift+P")` | key caps |
| `avatar_named(name)` / `avatar_named_with(name, size, image, ring)` | a round avatar with initials, on a colour chosen from the name |
| `empty_state(title)` / `empty_state_with(title, hint, action)` | the centred "nothing here yet" block |
| `password_input(label, text)` | a password field with a show / hide toggle |
| `text_ellipsis(text)` / `text_ellipsis_with(text, width)` | one line cut with "…", the full text in a tooltip |
| `key_value(key, value)` | a dimmed key and its value |
| `divider_text("OR")` | a separator with a centred label |
| `badge_dot()` / `badge_dot_with(count, color)` | a dot or a count on the last item |
| `rolling_number(id, value)` / `rolling_number_with(id, value, decimals, prefix, suffix, duration)` | odometer-style digits |
| `begin_cached(id)` / `begin_cached_with(id, dirty)` / `end_cached()` | replays the previous frame's drawing while nothing changed |
| `begin_lazy(id)` / `begin_lazy_with(id, height)` / `end_lazy()` | skips a section while it is off screen |
| `begin_auto_height(id)` / `end_auto_height()` | a region whose height eases to its content |
| `begin_loading_swap(id, ready)` / `begin_loading_swap_with(id, ready, lines)` / `end_loading_swap()` | a skeleton until the content is ready, then a fade |
| `prebake_glyphs(text)` / `prebake_glyph_range(a, b)` | bakes glyphs ahead of time |
| `slider_range` / `slider_range_int` | a slider with two handles |
| `tag_input(id, &mut Tags)` | chips with an input field |
| `stat_card(label, value, delta)` | a figure with a trend arrow |
| `text_highlight(text, query)` | text with search matches marked |

**Widget pack.** `segmented_control`, `rating`, `chip`, `stat_card`,
`key_value`, `empty_state`, `timeline_item`.

<!-- FNS:BEGIN vangui/src/widgets/loading.rs vangui/src/widgets/feedback.rs vangui/src/widgets/extras_1x.rs vangui/src/widgets/widgets_pack.rs -->

<details><summary>Reference: all 141 functions</summary>

**`vangui::widgets::loading`**

| Function | What it does |
|---|---|
| `fn progress_bar_prim(dl: &mut DrawList, p_min: Vec2, p_max: Vec2, fraction: f32, track_col: Color, fill_col: Color, rounding: f32)` | Plain track + fill bar used by several modules (toasts, banners, data grid). |

**`vangui::widgets::loading`** · `Context`

| Function | What it does |
|---|---|
| `fn get_loading_style() -> &mut LoadingStyle` | The loading kit's colours (`get_loading_style()`), per context. |
| `fn draw_spinner(target: DrawTarget, centre: Vec2, p: &SpinnerParams)` | Paints a spinner at `centre` without touching layout (for custom widgets). |
| `fn draw_spinner_with(target: DrawTarget, centre: Vec2, p: &SpinnerParams, alpha: f32)` | `draw_spinner` with every argument. |
| `fn spinner(id: &str)` | `spinner` with the default arguments. |
| `fn spinner_with(id: &str, radius: f32, thickness: f32, color: Color, speed: f32)` | `spinner` with every argument. |
| `fn spinner_classic(id: &str)` | `spinner_classic` with the default arguments. |
| `fn spinner_classic_with(id: &str, radius: f32, thickness: f32, color: Color, speed: f32)` | `spinner_classic` with every argument. |
| `fn spinner_comet(id: &str)` | `spinner_comet` with the default arguments. |
| `fn spinner_comet_with(id: &str, radius: f32, thickness: f32, color: Color, speed: f32)` | `spinner_comet` with every argument. |
| `fn spinner_dots(id: &str)` | `spinner_dots` with the default arguments. |
| `fn spinner_dots_with(id: &str, radius: f32, count: i32, color: Color)` | `spinner_dots` with every argument. |
| `fn spinner_bars(id: &str)` | `spinner_bars` with the default arguments. |
| `fn spinner_bars_with(id: &str, size: Vec2, color: Color)` | `spinner_bars` with every argument. |
| `fn spinner_pulse(id: &str)` | `spinner_pulse` with the default arguments. |
| `fn spinner_pulse_with(id: &str, radius: f32, color: Color)` | `spinner_pulse` with every argument. |
| `fn typing_dots(id: &str)` | `typing_dots` with the default arguments. |
| `fn typing_dots_with(id: &str, size: Vec2, color: Color)` | `typing_dots` with every argument. |
| `fn spinner_orbit(id: &str)` | `spinner_orbit` with the default arguments. |
| `fn spinner_orbit_with(id: &str, radius: f32, color: Color, color2: Color)` | `spinner_orbit` with every argument. |
| `fn spinner_dual_ring(id: &str)` | `spinner_dual_ring` with the default arguments. |
| `fn spinner_dual_ring_with(id: &str, radius: f32, thickness: f32, color: Color, color2: Color)` | `spinner_dual_ring` with every argument. |
| `fn spinner_ex(id: &str, busy: bool, p: &SpinnerParams) -> bool` | Fades / scales in while `busy`, out when it clears. |
| `fn indeterminate_bar(id: &str)` | `indeterminate_bar` with the default arguments. |
| `fn indeterminate_bar_with(id: &str, size: Vec2, color: Color)` | `indeterminate_bar` with every argument. |
| `fn progress_ring_ex(id: &str, fraction: f32, p: &ProgressRingParams)` | Progress ring with full parameters (`progress_ring(id, fraction, VgProgressRingParams)`). |
| `fn progress_ring(id: &str, fraction: f32)` | `progress_ring` with the default arguments. |
| `fn progress_ring_with(id: &str, fraction: f32, radius: f32, thickness: f32, color: Color)` | `progress_ring` with every argument. |
| `fn progress_bar_smooth(id: &str, fraction: f32)` | Eased progress bar with a moving sheen; an `overlay` label is centred on it. |
| `fn progress_bar_smooth_with(id: &str, fraction: f32, size: Vec2, overlay: Option<&str>, color: Color)` | `progress_bar_smooth` with every argument. |
| `fn progress_bar_buffered(id: &str, value: f32, buffer: f32)` | `progress_bar_buffered` with the default arguments. |
| `fn progress_bar_buffered_with(id: &str, value: f32, buffer: f32, size: Vec2, color: Color)` | `progress_bar_buffered` with every argument. |
| `fn progress_segments(id: &str, value: f32, segments: i32)` | `progress_segments` with the default arguments. |
| `fn progress_segments_with(id: &str, value: f32, segments: i32, size: Vec2, color: Color)` | `progress_segments` with every argument. |
| `fn countdown_ring(id: &str, remaining: f32, total: f32)` | `countdown_ring` with the default arguments. |
| `fn countdown_ring_with(id: &str, remaining: f32, total: f32, radius: f32, thickness: f32, color: Color)` | `countdown_ring` with every argument. |
| `fn spinner_status(id: &str, state: BusyState)` | `spinner_status` with the default arguments. |
| `fn spinner_status_with(id: &str, state: BusyState, radius: f32, color: Color)` | `spinner_status` with every argument. |
| `fn busy_button(label: &str, state: BusyState) -> bool` | A button that turns into a spinner / tick / cross. |
| `fn busy_button_with(label: &str, state: BusyState, size: Vec2) -> bool` | `busy_button` with every argument. |
| `fn skeleton()` | Shimmering placeholder (size 0 = the space left x one text line). |
| `fn skeleton_with(size: Vec2, rounding: f32)` | `skeleton` with every argument. |
| `fn skeleton_text(lines: i32)` | `lines` shimmering text lines (the last one shorter); line_height <= 0 = the text line height. |
| `fn skeleton_text_with(lines: i32, line_height: f32)` | `skeleton_text` with every argument. |
| `fn skeleton_circle()` | `skeleton_circle` with the default arguments. |
| `fn skeleton_circle_with(radius: f32)` | `skeleton_circle` with every argument. |
| `fn begin_loading_overlay(id: &str, busy: bool) -> bool` | Dims and disables the group that follows while busy; pair with end_loading_overlay(). |
| `fn end_loading_overlay()` | `end_loading_overlay` with the default arguments. |
| `fn end_loading_overlay_with(label: Option<&str>)` | `end_loading_overlay` with every argument. |
| `fn loading_overlay(id: &str, busy: bool) -> bool` | Dims the whole current window with a spinner while busy. |
| `fn loading_overlay_with(id: &str, busy: bool, label: Option<&str>) -> bool` | `loading_overlay` with every argument. |
| `fn splash_screen(id: &str, show: bool) -> bool` | Full-viewport splash. |
| `fn splash_screen_with(id: &str, show: bool, p: &SplashParams) -> bool` | `splash_screen` with every argument. |
| `fn pulse_dots(label: &str)` | Three pulsing dots (2.0 original; spinner_dots is the 1.x ring). |
| `fn pulse_dots_with(label: &str, dot_radius: f32, spacing: f32, color: Color)` | `pulse_dots` with every argument. |
| `fn loading_bar(label: &str)` | Indeterminate horizontal bar. |
| `fn loading_bar_with(label: &str, size: Vec2, bar_color: Color, bg_color: Color)` | `loading_bar` with every argument. |
| `fn circular_progress(label: &str, fraction: f32)` | Determinate ring with the percentage in the middle. |
| `fn circular_progress_with(label: &str, fraction: f32, radius: f32, thickness: f32, fg_color: Color, bg_color: Color)` | `circular_progress` with every argument. |
| `fn skeleton_rect(size: Vec2)` | Animated placeholder rectangle with a shimmer band. |
| `fn skeleton_rect_with(size: Vec2, rounding: f32)` | `skeleton_rect` with every argument. |
| `fn skeleton_circle_pulse(radius: f32)` |  |
| `fn skeleton_text_width(width: f32, lines: i32, line_height: f32)` | `skeleton_text(width, lines, line_height)` of the 2.0 set: `lines` rects of `width` (the last at 60%), each 60% of `line_height` tall. |
| `fn spinner_ring(label: &str)` | Thin rotating ring with a gap. |
| `fn spinner_ring_with(label: &str, radius: f32, thickness: f32, color: Color, bg_color: Color, speed: f32)` | `spinner_ring` with every argument. |
| `fn bounce_dots(label: &str)` | Dots that bounce up and down. |
| `fn bounce_dots_with(label: &str, dot_count: i32, dot_radius: f32, spacing: f32, color: Color, bounce_height: f32)` | `bounce_dots` with every argument. |
| `fn typing_indicator()` | Three dots with a wave animation on a pill. |
| `fn typing_indicator_with(dot_radius: f32, spacing: f32, color: Color)` | `typing_indicator` with every argument. |

**`vangui::widgets::feedback`** · `Context`

| Function | What it does |
|---|---|
| `fn animated_value(id: &str, value: f32)` | Text that eases to `value` (0.5 s cubic-out) each time it changes; `fmt` None = "%.0f". |
| `fn animated_value_with(id: &str, value: f32, fmt: Option<&str>)` | `animated_value` with every argument. |
| `fn ripple_button(label: &str) -> bool` | A button with an ink ripple spreading from the press point. |
| `fn ripple_button_with(label: &str, size: Vec2) -> bool` | `ripple_button` with every argument. |
| `fn elevated_button(label: &str) -> bool` | A button that rises with a soft shadow on hover and settles when pressed. |
| `fn elevated_button_with(label: &str, size: Vec2) -> bool` | `elevated_button` with every argument. |
| `fn reorderable_list(id: &str, labels: &[&str], order: &mut [i32]) -> bool` | Drag rows to reorder. |

**`vangui::widgets::extras_1x`** · `Tags`

| Function | What it does |
|---|---|
| `fn size() -> i32` |  |
| `fn get(i: i32) -> &str` | The tag at `i`, or "" when out of range. |
| `fn contains(s: &str) -> bool` |  |
| `fn add(s: &str) -> bool` | Trims spaces; false for an empty, duplicate or over-long tag or a full list. |
| `fn remove(i: i32)` |  |
| `fn clear()` |  |
| `fn items() -> &[String]` |  |

**`vangui::widgets::extras_1x`** · `Context`

| Function | What it does |
|---|---|
| `fn copy_button(id: &str, text_to_copy: &str) -> bool` | Copies `text_to_copy` to the clipboard when clicked; shows a check for about a second. |
| `fn copy_button_with(id: &str, text_to_copy: &str, size: f32) -> bool` | `copy_button` with every argument. |
| `fn keycap(keys: &str)` | keycap("Ctrl+Shift+P") draws each key in its own cap. |
| `fn avatar_named(name: &str)` | Round avatar: `image` clipped to a circle, or the initials of `name` on a colour derived from the name. |
| `fn avatar_named_with(name: &str, size: f32, image: TextureId, ring: Color)` | `avatar_named` with every argument. |
| `fn empty_state(title: &str) -> bool` | "Nothing here yet" block centred in the space left, with an action button. |
| `fn empty_state_with(title: &str, hint: &str, action: &str) -> bool` | `empty_state` with every argument. |
| `fn password_input(label: &str, text_value: &mut String) -> bool` | Password field with a show / hide button. |
| `fn password_input_with(label: &str, text_value: &mut String, flags: InputTextFlags) -> bool` | `password_input` with every argument. |
| `fn text_ellipsis(text_value: &str)` | One line cut to `width` (<= 0 = the space left) with an ellipsis; the whole text shows in a tooltip when it was cut. |
| `fn text_ellipsis_with(text_value: &str, width: f32)` | `text_ellipsis` with every argument. |
| `fn key_value(key: &str, value: &str)` | Dimmed key and its value in two columns (key_width <= 0 = 40% of the row). |
| `fn key_value_with(key: &str, value: &str, key_width: f32)` | `key_value` with every argument. |
| `fn key_value_f(key: &str, args: std::fmt::Arguments<'_>)` | key_value() with a formatted value (`key_value_f(key, fmt, ...)`): at most 511 bytes. |
| `fn divider_text(text_value: &str)` | Separator with a centred label: ------ OR ------ |
| `fn badge_dot()` | Notification badge on the corner of the last item: a dot when count <= 0, else the count in a pill ("99+" past 99). |
| `fn badge_dot_with(count: i32, color: Color)` | `badge_dot` with every argument. |
| `fn rolling_number(id: &str, value: f64)` | A number whose digits roll like an odometer to each new value over `duration` seconds. |
| `fn rolling_number_with(id: &str, value: f64, decimals: i32, prefix: &str, suffix: &str, duration: f32)` | `rolling_number` with every argument. |
| `fn begin_cached(id: &str) -> bool` | Cached region: while it is not hovered, not dirty and nothing around it changed, last frame's drawing is replayed and this returns false (skip the... |
| `fn begin_cached_with(id: &str, dirty: bool) -> bool` | `begin_cached` with every argument. |
| `fn end_cached()` |  |
| `fn clear_cached_regions()` |  |
| `fn get_cached_region_stats() -> (i32, i32)` | (cached regions, regions replayed this frame). |
| `fn begin_lazy(id: &str) -> bool` | Lazy section: off-screen (with half a window of margin) the contents are not built; their last height (or `estimated_height`) is reserved instead. |
| `fn begin_lazy_with(id: &str, estimated_height: f32) -> bool` | `begin_lazy` with every argument. |
| `fn end_lazy()` |  |
| `fn begin_auto_height(id: &str)` | Auto-height panel: the region's height eases to its contents'; what does not fit yet is clipped. |
| `fn begin_auto_height_with(id: &str, duration: f32)` | `begin_auto_height` with every argument. |
| `fn end_auto_height()` |  |
| `fn begin_loading_swap(id: &str, ready: bool) -> bool` | While `ready` is false a skeleton of `skeleton_lines` lines is drawn and this returns false. |
| `fn begin_loading_swap_with(id: &str, ready: bool, skeleton_lines: i32) -> bool` | `begin_loading_swap` with every argument. |
| `fn end_loading_swap()` |  |
| `fn prebake_glyphs(_text: &str) -> i32` | 2.0 bakes every glyph of a font when the font is added, so there is nothing to pre-bake: these exist for 1.x source compatibility and return 0. |
| `fn prebake_glyphs_with(_text: &str, _size: f32) -> i32` | `prebake_glyphs` with every argument. |
| `fn prebake_glyph_range(_first: u32, _last: u32) -> i32` | `prebake_glyph_range` with the default arguments. |
| `fn prebake_glyph_range_with(_first: u32, _last: u32, _size: f32) -> i32` | `prebake_glyph_range` with every argument. |
| `fn slider_range(label: &str, lo: &mut f32, hi: &mut f32, v_min: f32, v_max: f32) -> bool` | Two-handle slider: lo <= hi within [v_min, v_max]; the nearer handle is picked. |
| `fn slider_range_with(label: &str, lo: &mut f32, hi: &mut f32, v_min: f32, v_max: f32, format: &str) -> bool` | `slider_range` with every argument. |
| `fn slider_range_int(label: &str, lo: &mut i32, hi: &mut i32, v_min: i32, v_max: i32) -> bool` |  |
| `fn tag_input(id: &str, tags: &mut Tags) -> bool` | Tags as chips followed by an input: Enter or a comma adds, a chip's x or Backspace in the empty input removes. |
| `fn tag_input_with(id: &str, tags: &mut Tags, hint: &str) -> bool` | `tag_input` with every argument. |
| `fn stat_card(label: &str, value: &str, delta: f32)` | Statistic with a change arrow: green when it goes the good way. |
| `fn stat_card_with(label: &str, value: &str, delta: f32, delta_suffix: &str, up_is_good: bool, width: f32)` | `stat_card` with every argument. |
| `fn text_highlight(text_value: &str, query: &str) -> bool` | Text with every ASCII case-insensitive match of `query` marked. |
| `fn text_highlight_with(text_value: &str, query: &str, highlight: Color) -> bool` | `text_highlight` with every argument. |
| `fn virtual_list(count: i32, row_height: f32, draw_row: impl FnMut(&mut Context, i32))` | Long lists: `draw_row(ctx, i)` is called for the rows in view only. |
| `fn get_window_draw_data(window_name: &str) -> Option<(DrawData<'_>, Rect)>` | After `render()`: the draw data of one top-level window and its child windows (in submission order, as `render()` does), positioned so the window's... |

**`vangui::widgets::widgets_pack`** · `Context`

| Function | What it does |
|---|---|
| `fn segmented_control(label: &str, current: &mut i32, items: &[&str]) -> bool` | Row of small buttons, one selected; true when the selection changed. |
| `fn rating(label: &str, value: &mut i32) -> bool` | Star rating 1..=max_value (max_value clamped to 1..=10); true when clicked. |
| `fn rating_with(label: &str, value: &mut i32, max_value: i32) -> bool` | `rating` with every argument. |
| `fn stat_card_text(label: &str, value: &str, delta: &str, positive: bool)` | Card (180 px) with a value and an optional coloured delta line (2.0 `stat_card(label, value, delta, positive)`; empty delta = none). |
| `fn key_value_pair(key: &str, value: &str)` | Key, then the value at x = 140 (2.0 `key_value(key, value)`). |
| `fn empty_state_message(title: Option<&str>, message: Option<&str>)` | Centred title and dimmed message between spacings (2.0 `empty_state(title, message)`; None = skip the line). |
| `fn chip(text: &str)` | Pill with text (`COLOR_AUTO`/transparent = the button colour); with `removed`, a small x that sets it when clicked. |
| `fn chip_with(text: &str, color: Color, removed: Option<&mut bool>)` | `chip` with every argument. |
| `fn timeline_item(title: &str, time: &str, body: &str)` | Timeline entry: a dot on a vertical line, the title, the time on the right and an optional wrapped body. |
| `fn timeline_item_with(title: &str, time: &str, body: &str, _last: bool)` | `timeline_item` with every argument. |

</details>
<!-- FNS:END -->

---

## 23. Touch

Gestures for touch screens and trackpads.

`pull_to_refresh(id, &mut refreshing)` / `pull_to_refresh_with(id, &mut refreshing, threshold)`; swipe rows with
`begin_swipe_row(id)` / `begin_swipe_row_with(id, leading, trailing)` / `end_swipe_row`
(`SwipeAction`); `is_item_long_pressed()` / `is_item_long_pressed_with(seconds)` and
`begin_popup_context_item_touch`; a pannable, zoomable canvas with
`begin_canvas(id, &mut view)` / `begin_canvas_with(id, &mut view, size, min_zoom, max_zoom, grid)` /
`end_canvas` and `CanvasView` (`to_screen`, `to_canvas`);
`add_pinch_event(scale, centre)` and `touch_poll`. Touch scrolling, flicks
and overscroll bounce are built into every window (`MotionConfig`, §14).

<!-- FNS:BEGIN vangui/src/widgets/touch.rs -->

<details><summary>Reference: all 16 functions</summary>

**`vangui::widgets::touch`** · `SwipeAction`

| Function | What it does |
|---|---|
| `fn new(label: &'a str) -> SwipeAction<'a>` |  |

**`vangui::widgets::touch`** · `CanvasView`

| Function | What it does |
|---|---|
| `fn to_screen(p: Vec2) -> Vec2` |  |
| `fn to_canvas(s: Vec2) -> Vec2` |  |

**`vangui::widgets::touch`** · `Context`

| Function | What it does |
|---|---|
| `fn pull_to_refresh(id: &str, refreshing: &mut bool) -> bool` | Call first inside a scrollable window or child. |
| `fn pull_to_refresh_with(id: &str, refreshing: &mut bool, threshold: f32) -> bool` | `pull_to_refresh` with every argument. |
| `fn begin_swipe_row(id: &str)` | A row that can be swiped. |
| `fn begin_swipe_row_with(id: &str, leading: SwipeAction<'_>, trailing: SwipeAction<'_>)` | `begin_swipe_row` with every argument. |
| `fn end_swipe_row() -> Swipe` | Ends a swipe row: past 40% of the width on release it returns which side fired (the row springs back either way). |
| `fn is_item_long_pressed() -> bool` | The last item has been held for `seconds` (<= 0 = 0.5) without moving: true once, and its press is cancelled so letting go does not also click it. |
| `fn is_item_long_pressed_with(seconds: f32) -> bool` | `is_item_long_pressed` with every argument. |
| `fn begin_popup_context_item_touch() -> bool` | begin_popup_context_item() that a long press opens too. |
| `fn begin_popup_context_item_touch_with(str_id: Option<&str>) -> bool` | `begin_popup_context_item_touch` with every argument. |
| `fn add_pinch_event(scale: f32, centre: Vec2)` | A two-finger pinch reported by the platform: the scale since the previous event, about `centre` (screen). |
| `fn begin_canvas(id: &str, view: &mut CanvasView) -> bool` | A canvas of `size` (0 = the space left): drag to pan (it keeps drifting after a flick), wheel or pinch to zoom about the pointer. |
| `fn begin_canvas_with(id: &str, view: &mut CanvasView, size: Vec2, min_zoom: f32, max_zoom: f32, grid: bool) -> bool` | `begin_canvas` with every argument. |
| `fn end_canvas()` |  |

</details>
<!-- FNS:END -->

---

## 24. Drop zones and reordering

Accept files dropped from the operating system, build drop targets for
in-app drags, and let users reorder lists by dragging.

`drop_zone(id, size, payload_type)` (`drop_zone_with` adds the output) returns a `DropEvent`, and
`reorder_list` reorders a slice in place. For files dropped on the window,
the platform backend calls `notify_files_dropped(paths)`; read them with
`has_pending_drop` and `drop_zone_files`. Drag-to-reorder for any list:
`reorder_item(type, index, &mut from, &mut to)`, `reorder_item_live` and
`reorder_apply` (§20).

<!-- FNS:BEGIN vangui/src/widgets/dropzone.rs -->

<details><summary>Reference: all 4 functions</summary>

**`vangui::widgets::dropzone`** · `Context`

| Function | What it does |
|---|---|
| `fn drop_zone(id: &str, size: Vec2, payload_type: Option<&str>) -> bool` | A drop area for drag-and-drop payloads of `payload_type` (None = any, labelled "drop"); the accepted payload is copied into `out`. |
| `fn drop_zone_with(id: &str, size: Vec2, payload_type: Option<&str>, out: Option<&mut DropEvent>) -> bool` | `drop_zone` with every argument. |
| `fn reorder_list(id: &str, items: &mut Vec<String>, size: Vec2) -> bool` | Framed list whose rows are dragged to reorder `items` (size 0 = item width x up to 8 rows). |
| `fn reorder_list_with(id: &str, items: &mut Vec<String>, size: Vec2, selected: Option<&mut i32>) -> bool` | `reorder_list` with every argument. |

</details>
<!-- FNS:END -->

---

## 25. Drawing modules

Drawing beyond the draw-list primitives: vector strokes with real joins and
caps, SVG, effects such as shadows, gradients and blur, and a set of 256
drawn icons.

**Vector graphics** (`vangui::draw::vector`). `stroke_path(dl, points,
&Stroke, closed)`, `stroke_line`, `stroke_rect`, `stroke_circle`,
`stroke_ellipse`, `stroke_arc`, `stroke_bezier_cubic`,
`stroke_bezier_quadratic`, `stroke_fillet`, `fillet_points`,
`stroke_dashed`, `fill_path`, `fill_contours` (with holes), `path_length`,
`point_at_length`, `glow_path`, `breathe`, `hue_cycle`. `VectorPath` with
`path_parse_svg`, `path_draw` and `path_bounds`. Whole SVG documents:
`svg_parse` returns an `SvgDocument` (paths, gradients, transforms, text, CSS
selectors, cached geometry) that `svg_draw` draws.

**SVG images** (`vangui::draw::svg`). `parse_svg(text, &mut Svg)`,
`parse_svg_path`, `append_svg_path`, `draw_svg(dl, svg, pos, size)`,
`svg_image`.

**Effects** (`vangui::effects`). Shadows (`draw_shadow_rect`,
`draw_shadow_circle`, `draw_drop_shadow`, `draw_inner_shadow_rect`,
`draw_glow_rect`), gradients (`fill_rect_gradient`, `fill_circle_gradient`,
`fill_convex_gradient`, `gradient_color_at`, `Gradient::linear` / `radial` /
`conic`), group opacity (`push_opacity` / `pop_opacity`,
`scoped_opacity`), transforms (`push_transform`, `push_rotation`,
`push_scale`, `pop_transform`, `scoped_transform`), clip shapes
(`push_clip_rounded_rect`, `push_clip_circle`, `push_clip_convex`,
`pop_clip_shape`), and `draw_shimmer_rect`, `draw_glass_panel`,
`draw_backdrop_blur`, `trigger_ripple` / `draw_ripple`, `draw_badge`,
`draw_underline`, `draw_rect_dashed`. The software, OpenGL 3, Direct3D 9 to 12
and Vulkan renderers blur on the GPU; elsewhere a blur is drawn as a tint.

**Icons** (`vangui::draw::icons`, `vangui::draw::icon_set`). 256 drawn line
icons (`Icon`, `find_icon("save")`, `get_icon_name`) in outline, duotone and
filled styles: `draw_icon(dl, icon, centre, size)` / `draw_icon_with(dl, icon, centre, size, color, thickness)`,
`draw_icon_ex`, `draw_icon_morph`, `draw_icon_transition`, `icon`,
`icon_button`, `icon_label_button`, `icon_text`, `icon_toggle_button`,
`animated_icon`, `register_icon` (draw your own with an `IconPen`),
`register_icon_svg`, `add_icon_font`, `get_icon_utf8`, and a mesh cache
(`set_icon_cache_enabled`, `clear_icon_cache`). Icon fonts:
`icon_font_add`, `icon_font_lookup`, `icon_glyph`
(`vangui::draw::icon_font`).

<!-- FNS:BEGIN vangui/src/draw/vector.rs vangui/src/draw/path.rs vangui/src/draw/svg.rs vangui/src/effects/draw.rs vangui/src/effects/mod.rs vangui/src/draw/icons.rs vangui/src/draw/icon_set.rs vangui/src/draw/icon_font.rs -->

<details><summary>Reference: all 256 functions</summary>

**`vangui::draw::vector`** · `Stroke`

| Function | What it does |
|---|---|
| `fn new(color: Color, thickness: f32) -> Stroke` |  |
| `fn with(color: Color, thickness: f32, cap: VectorCap, join: VectorJoin) -> Stroke` |  |

**`vangui::draw::vector`**

| Function | What it does |
|---|---|
| `fn stroke_path(dl: &mut DrawList, points: &[Vec2], s: &Stroke, closed: bool)` | Strokes a polyline (`closed` joins the last point to the first). |
| `fn stroke_line(dl: &mut DrawList, a: Vec2, b: Vec2, s: &Stroke)` |  |
| `fn stroke_arc(dl: &mut DrawList, centre: Vec2, radius: f32, a_min: f32, a_max: f32, s: &Stroke, segments: i32)` | Angles in radians, clockwise from +X (like `DrawList::path_arc_to`); `segments <= 0` = automatic. |
| `fn stroke_circle(dl: &mut DrawList, centre: Vec2, radius: f32, s: &Stroke, segments: i32)` | A ring starting at 12 o'clock, clockwise (so a trimmed ring grows like a clock hand). |
| `fn stroke_ellipse(dl: &mut DrawList, centre: Vec2, radius: Vec2, s: &Stroke, rotation: f32)` |  |
| `fn stroke_rect(dl: &mut DrawList, a: Vec2, b: Vec2, rounding: f32, s: &Stroke)` | Rounded rectangle outline (a trimmed one draws on from the middle of its top edge). |
| `fn stroke_bezier_cubic(dl: &mut DrawList, p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2, s: &Stroke)` |  |
| `fn stroke_bezier_quadratic(dl: &mut DrawList, p0: Vec2, p1: Vec2, p2: Vec2, s: &Stroke)` |  |
| `fn fillet_points(points: &[Vec2], radius: f32, closed: bool, out: &mut [Vec2]) -> usize` | The filleted outline itself; returns the number of points written to `out`. |
| `fn stroke_fillet(dl: &mut DrawList, points: &[Vec2], radius: f32, s: &Stroke, closed: bool)` | A polyline whose corners are rounded by `radius` before stroking. |
| `fn stroke_dashed(dl: &mut DrawList, points: &[Vec2], dash: f32, gap: f32, s: &Stroke, closed: bool, offset: f32)` | A dashed run along a path; `offset` slides the pattern (animate it for marching ants). |
| `fn fill_contours(dl: &mut DrawList, contours: &[&[Vec2]], col: Color, rule: FillRule)` | Several contours filled together; nested contours become holes. |
| `fn fill_path(dl: &mut DrawList, points: &[Vec2], col: Color)` | A simple polygon (concave allowed, any winding), anti-aliased. |
| `fn path_length(points: &[Vec2], closed: bool) -> f32` | Length of a polyline. |
| `fn point_at_length(points: &[Vec2], distance: f32, closed: bool) -> (Vec2, Vec2)` | The point `distance` along the path (clamped; closed paths wrap) and the direction there. |
| `fn glow_path(dl: &mut DrawList, points: &[Vec2], s: &Stroke, glow_color: Color, spread: f32, passes: i32, closed: bool)` | A stroke with a soft light around it. |
| `fn mix_color_rgb(a: Color, b: Color, t: f32) -> Color` | `a` to `b` by `t`, per channel (sRGB). |

**`vangui::draw::vector`** · `Context`

| Function | What it does |
|---|---|
| `fn breathe() -> f32` | A smooth 0..1 rise and fall at `hz`, never below `floor_value` (reads the anim clock). |
| `fn breathe_with(hz: f32, floor_value: f32) -> f32` | `breathe` with every argument. |
| `fn hue_cycle() -> Color` | A hue sweep at `hz`, as a colour (reads the anim clock). |
| `fn hue_cycle_with(hz: f32, saturation: f32, value: f32, alpha: f32) -> Color` | `hue_cycle` with every argument. |

**`vangui::draw::vector`** · `VectorPath`

| Function | What it does |
|---|---|
| `fn new() -> VectorPath` |  |
| `fn clear()` |  |
| `fn move_to(p: Vec2) -> &mut VectorPath` |  |
| `fn line_to(p: Vec2) -> &mut VectorPath` |  |
| `fn quad_to(c: Vec2, p: Vec2) -> &mut VectorPath` |  |
| `fn cubic_to(c1: Vec2, c2: Vec2, p: Vec2) -> &mut VectorPath` |  |
| `fn arc_to(centre: Vec2, radius: f32, a0: f32, a1: f32) -> &mut VectorPath` | Arc around `centre` from a0 to a1 (radians, clockwise from +X, y down). |
| `fn svg_arc_to(rx: f32, ry: f32, rot_deg: f32, large_arc: bool, sweep: bool, p: Vec2) -> &mut VectorPath` | SVG elliptical arc from the current point to `p`. |
| `fn close() -> &mut VectorPath` |  |
| `fn rect(a: Vec2, b: Vec2, rounding: f32) -> &mut VectorPath` |  |
| `fn circle(centre: Vec2, radius: f32) -> &mut VectorPath` |  |
| `fn ellipse(centre: Vec2, radius: Vec2) -> &mut VectorPath` |  |
| `fn polygon(pts: &[Vec2], closed: bool) -> &mut VectorPath` |  |
| `fn transform(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32)` | p' = (a*x + c*y + e, b*x + d*y + f) for every point (SVG matrix order). |
| `fn translate(t: Vec2)` |  |
| `fn scale(sx: f32, sy: f32)` |  |
| `fn contour_count() -> i32` |  |
| `fn contour_size(i: i32) -> i32` |  |
| `fn contour(i: i32) -> &[Vec2]` |  |
| `fn length() -> f32` |  |
| `fn empty() -> bool` |  |
| `fn stroke(dl: &mut DrawList, s: &Stroke)` | Stroke every contour (trim spans the whole path, contour by contour). |
| `fn fill(dl: &mut DrawList, col: Color, rule: FillRule)` | Fill the contours together, so inner contours become holes. |

**`vangui::draw::path`**

| Function | What it does |
|---|---|
| `fn path_parse_svg(d: &str, out: &mut Path) -> bool` | Parses an SVG path `d` string (M L H V C S Q T Z, absolute and relative). |
| `fn path_bounds(path: &Path) -> Rect` | Bounds of a path's flattened points. |
| `fn svg_parse(svg: &str, out: &mut SvgDocument) -> bool` | Parses a small SVG subset: svg, path, rect, circle, ellipse, line, polyline, polygon and text, with fill / stroke / stroke-width, linear gradients... |

**`vangui::draw::path`** · `Context`

| Function | What it does |
|---|---|
| `fn path_draw(path: &Path)` | Draws a path at the current cursor without advancing layout. |
| `fn path_draw_with(path: &Path, scale: f32)` | `path_draw` with every argument. |
| `fn svg_draw(document: &SvgDocument)` | Draws the document scaled into `size`, advancing the layout by that size. |
| `fn svg_draw_with(document: &SvgDocument, size: Vec2)` | `svg_draw` with every argument. |

**`vangui::draw::svg`** · `Svg`

| Function | What it does |
|---|---|
| `fn empty() -> bool` |  |
| `fn clear()` |  |
| `fn contour_size(c: i32) -> i32` |  |

**`vangui::draw::svg`**

| Function | What it does |
|---|---|
| `fn append_svg_path(d: &str, path: &mut VectorPath) -> bool` | Appends path data to a `VectorPath` (in path units). |
| `fn parse_svg_path(d: &str, out: &mut Svg, style: &SvgShape, view_box: Vec4) -> bool` | Parse bare path data ("M4 4 L20 20 ...") as one shape in a viewBox; the style comes from `style`. |
| `fn parse_svg(text: &str, out: &mut Svg) -> bool` | Parse a whole SVG document. |
| `fn draw_svg(dl: &mut DrawList, svg: &Svg, pos: Vec2, size: Vec2, params: &SvgDrawParams)` | Draw into the rectangle [pos, pos + size], fitted (aspect kept, centred). |

**`vangui::draw::svg`** · `Context`

| Function | What it does |
|---|---|
| `fn svg_image(svg: &Svg, size: Vec2)` | Widget: reserve `size` at the cursor and draw the SVG tinted with `tint` (`Color(0)` = the current text colour). |
| `fn svg_image_with(svg: &Svg, size: Vec2, tint: Color)` | `svg_image` with every argument. |

**`vangui::effects::draw`**

| Function | What it does |
|---|---|
| `fn vadd(a: Vec2, b: Vec2) -> Vec2` |  |
| `fn vsub(a: Vec2, b: Vec2) -> Vec2` |  |
| `fn vmul(a: Vec2, s: f32) -> Vec2` |  |
| `fn vdot(a: Vec2, b: Vec2) -> f32` |  |
| `fn vcross(a: Vec2, b: Vec2) -> f32` |  |
| `fn vlen(a: Vec2) -> f32` |  |
| `fn vlerp(a: Vec2, b: Vec2, t: f32) -> Vec2` |  |
| `fn vnorm(a: Vec2) -> Vec2` |  |
| `fn transform_vertices(dl: &mut DrawList, vtx_begin: i32, m: &Transform)` | Apply `m` to vertices [vtx_begin, end) of `dl` right now. |
| `fn scale_vertex_alpha(dl: &mut DrawList, vtx_begin: i32, alpha: f32)` | Scale the alpha of vertices [vtx_begin, end). |
| `fn tint_vertices(dl: &mut DrawList, vtx_begin: i32, multiply: Color)` | Multiply the colour of vertices [vtx_begin, end). |
| `fn draw_shadow_rect(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32, s: &Shadow, quality: Quality)` | Soft (Gaussian profile) drop shadow of a rounded rectangle. |
| `fn draw_shadow_circle(dl: &mut DrawList, centre: Vec2, radius: f32, s: &Shadow, quality: Quality)` | Soft drop shadow of a circle. |
| `fn draw_glow_rect(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32, quality: Quality)` | A glow is a centred, hollow shadow in a light colour. |
| `fn draw_inner_shadow_rect(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32, offset: Vec2, quality: Quality)` | Shading that falls inward from the edge of a rounded rectangle (inset fields, wells). |
| `fn gradient_color_at(g: &Gradient, p: Vec2) -> Color` | The gradient's colour at a point (match strokes or text to a fill). |
| `fn fill_rect_gradient(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32, g: &Gradient)` | Rounded rectangle filled with a gradient. |
| `fn fill_circle_gradient(dl: &mut DrawList, centre: Vec2, radius: f32, g: &Gradient)` | Circle filled with a gradient. |
| `fn fill_convex_gradient(dl: &mut DrawList, points: &[Vec2], g: &Gradient)` | Convex polygon (any winding) filled with a gradient. |
| `fn draw_backdrop_blur_quality(dl: &mut DrawList, min: Vec2, max: Vec2, radius: f32, rounding: f32, tint: Color, saturation: f32, q: Quality)` | Frosted glass behind [min, max] with the effects quality applied (the `VgDrawList*` form of C++ `draw_backdrop_blur`). |

**`vangui::effects::draw`** · `Transform`

| Function | What it does |
|---|---|
| `fn apply(p: Vec2) -> Vec2` |  |
| `fn mul(o: &Transform) -> Transform` | `self` after `o`: (self * o).apply(p) == self.apply(o.apply(p)). |
| `fn translation(t: Vec2) -> Transform` |  |
| `fn rotation(r: f32, pivot: Vec2) -> Transform` |  |
| `fn scaling(s: Vec2, pivot: Vec2) -> Transform` |  |
| `fn skewing(xr: f32, yr: f32, pivot: Vec2) -> Transform` |  |

**`vangui::effects::draw`** · `Gradient`

| Function | What it does |
|---|---|
| `fn add(pos: f32, col: Color) -> &mut Gradient` |  |
| `fn linear(a: Vec2, b: Vec2, c0: Color, c1: Color) -> Gradient` |  |
| `fn radial(centre: Vec2, r: f32, inner: Color, outer: Color) -> Gradient` |  |
| `fn conic(centre: Vec2, start_angle: f32, c0: Color, c1: Color) -> Gradient` |  |

**`vangui::effects::draw`** · `Context`

| Function | What it does |
|---|---|
| `fn push_opacity(alpha: f32)` | Fade everything drawn into `target` (`None`: the current window) until pop_opacity() as one. |
| `fn push_opacity_with(alpha: f32, target: Option<DrawTarget>)` | `push_opacity` with every argument. |
| `fn pop_opacity()` |  |
| `fn push_transform(m: &Transform)` | Rotate, scale, move or skew everything drawn into `target` until pop_transform(). |
| `fn push_transform_with(m: &Transform, target: Option<DrawTarget>)` | `push_transform` with every argument. |
| `fn pop_transform()` |  |
| `fn push_rotation(radians: f32, pivot: Vec2)` | `push_rotation` with the default arguments. |
| `fn push_rotation_with(radians: f32, pivot: Vec2, target: Option<DrawTarget>)` | `push_rotation` with every argument. |
| `fn push_scale(s: f32, pivot: Vec2)` | `push_scale` with the default arguments. |
| `fn push_scale_with(s: f32, pivot: Vec2, target: Option<DrawTarget>)` | `push_scale` with every argument. |
| `fn push_clip_rounded_rect(min: Vec2, max: Vec2, rounding: f32)` | Everything drawn into `target` until pop_clip_shape() is clipped to the rounded rectangle with an anti-aliased edge. |
| `fn push_clip_rounded_rect_with(min: Vec2, max: Vec2, rounding: f32, target: Option<DrawTarget>)` | `push_clip_rounded_rect` with every argument. |
| `fn push_clip_circle(centre: Vec2, radius: f32)` | Clip to a circle (avatar circles). |
| `fn push_clip_circle_with(centre: Vec2, radius: f32, target: Option<DrawTarget>)` | `push_clip_circle` with every argument. |
| `fn push_clip_convex(points: &[Vec2])` | Clip to a convex polygon (fewer than three points still pushes, so the pop balances). |
| `fn push_clip_convex_with(points: &[Vec2], target: Option<DrawTarget>)` | `push_clip_convex` with every argument. |
| `fn pop_clip_shape()` |  |
| `fn draw_shadow_rect(target: DrawTarget, min: Vec2, max: Vec2, rounding: f32)` | `draw_shadow_rect` with the default arguments. |
| `fn draw_shadow_rect_with(target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, s: &Shadow)` | `draw_shadow_rect` with every argument. |
| `fn draw_shadow_circle(target: DrawTarget, centre: Vec2, radius: f32)` | `draw_shadow_circle` with the default arguments. |
| `fn draw_shadow_circle_with(target: DrawTarget, centre: Vec2, radius: f32, s: &Shadow)` | `draw_shadow_circle` with every argument. |
| `fn draw_glow_rect(target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32)` |  |
| `fn draw_inner_shadow_rect(target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32)` | `draw_inner_shadow_rect` with the default arguments. |
| `fn draw_inner_shadow_rect_with(target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, color: Color, blur: f32, offset: Vec2)` | `draw_inner_shadow_rect` with every argument. |
| `fn draw_shimmer_rect(target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, base: Color, highlight: Color)` | One highlight band sweeping across the display every `period` seconds, in screen space, so every call shimmers in step. |
| `fn draw_shimmer_rect_with(target: DrawTarget, min: Vec2, max: Vec2, rounding: f32, base: Color, highlight: Color, period: f32)` | `draw_shimmer_rect` with every argument. |
| `fn set_blur_handler(handler: Option<BlurHandler>)` | Installs the blur hook for renderers without native blur (`None` removes it). |
| `fn has_blur_handler() -> bool` |  |
| `fn take_blur_handler() -> Option<BlurHandler>` | Moves the blur handler out (to hand it to a renderer while the draw data borrows the context); put it back with `Context::set_blur_handler`. |
| `fn run_blur_handler(list: &DrawList, cmd: &DrawCmd) -> bool` | Renderers without native blur call this for each blur command; it runs the handler from set_blur_handler(), if any. |
| `fn draw_backdrop_blur_q(target: DrawTarget, min: Vec2, max: Vec2, radius: f32, rounding: f32, tint: Color, saturation: f32)` | Frosted glass behind [min, max]. |

**`vangui::effects`**

| Function | What it does |
|---|---|
| `fn draw_shadow(dl: &mut DrawList, min: Vec2, max: Vec2, color: Color, radius: f32, offset: Vec2, rounding: f32)` | Multi-layer soft drop shadow (a transparent `color` means black at 80). |
| `fn draw_drop_shadow(dl: &mut DrawList, min: Vec2, max: Vec2, rounding: f32)` | Drop shadow with the default settings. |
| `fn draw_inner_shadow(dl: &mut DrawList, min: Vec2, max: Vec2, color: Color, thickness: f32, rounding: f32)` | Inset shadow inside a rectangle (a transparent `color` means black at 90). |
| `fn draw_glow_with(dl: &mut DrawList, min: Vec2, max: Vec2, glow_color: Color, intensity: f32, rounding: f32)` | Glow layers around a rectangle in an explicit colour. |
| `fn draw_gradient_v(dl: &mut DrawList, min: Vec2, max: Vec2, top: Color, bottom: Color)` | Vertical gradient. |
| `fn draw_gradient_h(dl: &mut DrawList, min: Vec2, max: Vec2, left: Color, right: Color)` | Horizontal gradient. |
| `fn draw_gradient_quad(dl: &mut DrawList, min: Vec2, max: Vec2, tl: Color, tr: Color, br: Color, bl: Color)` | Four-corner gradient. |
| `fn draw_backdrop_blur(dl: &mut DrawList, min: Vec2, max: Vec2, radius: f32, rounding: f32, tint: Color, saturation: f32)` | Blur what is already drawn behind [min, max] and tint it. |
| `fn draw_glass_panel(dl: &mut DrawList, min: Vec2, max: Vec2, tint: Color, rounding: f32, opacity: f32, blur_radius: f32)` | Frosted glass: blurs what is behind the panel and lays a translucent tint and edge on top (a transparent `tint` means white). |
| `fn draw_underline_with(dl: &mut DrawList, min: Vec2, max: Vec2, color: Color, thickness: f32, rounding: f32)` | Underline / highlight bar in an explicit colour. |
| `fn draw_rect_dashed_with(dl: &mut DrawList, min: Vec2, max: Vec2, color: Color, thickness: f32, dash_length: f32, gap_length: f32)` | Dashed rectangle in an explicit colour. |

**`vangui::effects`** · `Context`

| Function | What it does |
|---|---|
| `fn draw_glow(target: DrawTarget, min: Vec2, max: Vec2)` | Glow around a rectangle (`COLOR_AUTO` = the hovered-button colour). |
| `fn draw_glow_with(target: DrawTarget, min: Vec2, max: Vec2, color: Color, intensity: f32, rounding: f32)` | `draw_glow` with every argument. |
| `fn trigger_ripple(id: Id, center: Vec2, max_radius: f32, color: Color)` | Starts a ripple for `id` (material design style). |
| `fn trigger_ripple_with(id: Id, center: Vec2, max_radius: f32, color: Color, duration: f32)` | `trigger_ripple` with every argument. |
| `fn draw_ripple(target: DrawTarget, id: Id)` | Draws (and advances, once per frame) the ripple of `id`. |
| `fn pulse() -> f32` | Pulsing value between `min_val` and `max_val`, `speed` cycles per second. |
| `fn pulse_with(speed: f32, min_val: f32, max_val: f32) -> f32` | `pulse` with every argument. |
| `fn draw_badge(target: DrawTarget, pos: Vec2, size: f32, color: Color)` | Badge / notification dot with optional centred text (`COLOR_AUTO` = red). |
| `fn draw_badge_with(target: DrawTarget, pos: Vec2, size: f32, color: Color, text: Option<&str>)` | `draw_badge` with every argument. |
| `fn draw_underline(target: DrawTarget, min: Vec2, max: Vec2)` | Underline / highlight bar (`COLOR_AUTO` = the check-mark colour). |
| `fn draw_underline_with(target: DrawTarget, min: Vec2, max: Vec2, color: Color, thickness: f32, rounding: f32)` | `draw_underline` with every argument. |
| `fn draw_rect_dashed(target: DrawTarget, min: Vec2, max: Vec2)` | Dashed rectangle (`COLOR_AUTO` = the border colour). |
| `fn draw_rect_dashed_with(target: DrawTarget, min: Vec2, max: Vec2, color: Color, thickness: f32, dash_length: f32, gap_length: f32)` | `draw_rect_dashed` with every argument. |
| `fn effects_clear_all()` | Drops every ripple. |

**`vangui::draw::icons`**

| Function | What it does |
|---|---|
| `fn icon_arrow_right(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color)` |  |
| `fn icon_arrow_left(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color)` |  |
| `fn icon_arrow_up(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color)` |  |
| `fn icon_arrow_down(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color)` |  |
| `fn icon_chevron_right(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_chevron_left(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_chevron_up(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_chevron_down(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_close(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_plus(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_minus(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_check(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_search(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_gear(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_menu(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_more_vert(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color)` |  |
| `fn icon_more_horiz(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color)` |  |
| `fn icon_home(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_star(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, filled: bool)` |  |
| `fn icon_heart(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, filled: bool)` |  |
| `fn icon_eye(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_trash(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_edit(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_copy(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_lock(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_unlock(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_warning(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_info(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_refresh(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_download(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_upload(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_file(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_folder(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_user(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |
| `fn icon_power(dl: &mut DrawList, pos: Vec2, sz: f32, col: Color, thickness: f32)` |  |

**`vangui::draw::icons`** · `Context`

| Function | What it does |
|---|---|
| `fn icon_default_size() -> f32` | Icon size for `sz <= 0`: the current font size. |
| `fn icon_button(label: &str, draw_fn: IconDrawFn) -> bool` | Icon button: draws an icon as a clickable button (`sz <= 0`: font size). |
| `fn icon_button_with(label: &str, draw_fn: IconDrawFn, sz: f32) -> bool` | `icon_button` with every argument. |

**`vangui::draw::icon_set`**

| Function | What it does |
|---|---|
| `fn with_icon_pen<R>(dl: &mut DrawList, origin: Vec2, u: f32, s: Stroke, f: impl FnOnce(&IconPen<'_, '_>) -> R) -> R` | Draws with a pen made by hand: marks go straight into `dl` with the pen's own stroke (Outline), as a C++ `VgIconPen` built without a recorder does. |
| `fn get_builtin_icon_codepoint(icon: Icon) -> u32` | The code point of a built-in icon's glyph (U+E000 + id; 0 when not built in). |
| `fn get_builtin_icon_name(icon: Icon) -> &'static str` | Name of a built-in icon ("" when not built in). |
| `fn add_icon_font(atlas: &mut FontAtlas, size_pixels: f32, font_index: Option<usize>, style: IconStyle) -> i32` | Adds the icon set to a font of the atlas as private-use glyphs at U+E000 + icon id. |

**`vangui::draw::icon_set`** · `IconPen`

| Function | What it does |
|---|---|
| `fn at(x: f32, y: f32) -> Vec2` | Grid point to pixels. |
| `fn line(x0: f32, y0: f32, x1: f32, y1: f32)` |  |
| `fn path(xy: &[f32], closed: bool, fillet: f32)` | Open or closed run of (x, y) pairs, corners rounded by `fillet` grid units. |
| `fn rect(x0: f32, y0: f32, x1: f32, y1: f32, r: f32)` |  |
| `fn circle(cx: f32, cy: f32, r: f32)` |  |
| `fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32)` |  |
| `fn arc(cx: f32, cy: f32, r: f32, a0: f32, a1: f32)` |  |
| `fn ellipse_arc(cx: f32, cy: f32, rx: f32, ry: f32, a0: f32, a1: f32)` |  |
| `fn curve(x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32)` |  |
| `fn dashed(x0: f32, y0: f32, x1: f32, y1: f32, dash: f32, gap: f32)` |  |
| `fn dashed_ring(cx: f32, cy: f32, r: f32, dash: f32, gap: f32)` |  |
| `fn dot(cx: f32, cy: f32, weights: f32)` | A solid dot sized in stroke widths, so it carries the lines' weight. |
| `fn disc(cx: f32, cy: f32, r: f32)` | A solid disc of radius `r` grid units. |
| `fn fill(xy: &[f32])` | A solid polygon of (x, y) pairs. |
| `fn fill_rect(x0: f32, y0: f32, x1: f32, y1: f32, r: f32)` | Covers exactly what rect() with the same arguments would outline. |
| `fn begin()` | Composite path: begin(), then to() / arc_to() / curve_to(), then end(). |
| `fn to(x: f32, y: f32)` |  |
| `fn arc_to(cx: f32, cy: f32, r: f32, a0: f32, a1: f32)` |  |
| `fn curve_to(c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32)` |  |
| `fn end(closed: bool, fillet: f32)` |  |
| `fn figure(cx: f32, cy: f32, k: f32)` | A head over a pair of shoulders at scale k. |
| `fn figure_half(cx: f32, cy: f32, k: f32, keep_right: bool)` | The shoulders cut short on one side, so a second figure can stand there. |
| `fn chevron(cx: f32, cy: f32, reach: f32, span: f32, dx: f32, dy: f32)` | A chevron pointing along (dx, dy). |
| `fn arrow(x0: f32, y0: f32, x1: f32, y1: f32, head: f32)` |  |
| `fn arrow_head(x: f32, y: f32, angle: f32, head: f32)` | A head of barb length `head` on (x, y) pointing along `angle`. |
| `fn check(cx: f32, cy: f32, k: f32)` |  |
| `fn ex(cx: f32, cy: f32, r: f32)` |  |
| `fn plus(cx: f32, cy: f32, r: f32)` |  |
| `fn star(cx: f32, cy: f32, r: f32, filled: bool)` |  |
| `fn scaled(k: f32) -> IconPen<'s, 'd>` | The same pen on a grid shrunk about the icon's centre; the stroke keeps its weight. |

**`vangui::draw::icon_set`** · `Context`

| Function | What it does |
|---|---|
| `fn draw_icon(target: DrawTarget, icon: Icon, centre: Vec2, size: f32)` | Draws an icon in a square of `size` centred on `centre`. |
| `fn draw_icon_with(target: DrawTarget, icon: Icon, centre: Vec2, size: f32, col: Color, thickness: f32)` | `draw_icon` with every argument. |
| `fn draw_icon_ex(target: DrawTarget, icon: Icon, centre: Vec2, size: f32, p: &IconParams)` | Draws an icon with every parameter. |
| `fn draw_icon_morph(target: DrawTarget, morph: IconMorph, t: f32, centre: Vec2, size: f32)` | A two-state morph between related icons at `t` (0..1). |
| `fn draw_icon_morph_with(target: DrawTarget, morph: IconMorph, t: f32, centre: Vec2, size: f32, p: &IconParams)` | `draw_icon_morph` with every argument. |
| `fn draw_icon_transition(target: DrawTarget, from: Icon, to: Icon, t: f32, centre: Vec2, size: f32)` | Any icon to any other: the old one turns and shrinks away as the new one turns in. |
| `fn draw_icon_transition_with(target: DrawTarget, from: Icon, to: Icon, t: f32, centre: Vec2, size: f32, p: &IconParams)` | `draw_icon_transition` with every argument. |
| `fn get_icon_name(icon: Icon) -> String` | Name of an icon ("" when unknown). |
| `fn find_icon(name: &str) -> Icon` | Icon by name (case-insensitive, `_` and `-` ignored; "VgIcon::" / "VanIcon_" prefixes accepted). |
| `fn get_icon_count() -> i32` | Built-in + registered icons. |
| `fn get_icon_by_index(index: i32) -> Icon` | Icon by index (for pickers and galleries). |
| `fn register_icon(name: &str, draw: Option<IconDrawFn>) -> Icon` | Registers a drawing. |
| `fn register_icon_svg(name: &str, svg_or_path_data: &str) -> Icon` | Registers an SVG document or bare path data ("M4 4 L20 20 ..." on a 24 grid, stroked 2 wide with round caps and joins like the built-in set). |
| `fn icon(id: Icon)` | An inline icon (size 0 = the font size; `Color(0)` = text colour). |
| `fn icon_with(id: Icon, size: f32, col: Color)` | `icon` with every argument. |
| `fn icon_button_ex(str_id: &str, id: Icon, size: f32, tooltip: Option<&str>) -> bool` | Icon button (the `VgIcon` overload of C++ `icon_button`). |
| `fn icon_label_button(id: Icon, label: Option<&str>) -> bool` | A button with an icon before its label. |
| `fn icon_label_button_with(id: Icon, label: Option<&str>, size: Vec2) -> bool` | `icon_label_button` with every argument. |
| `fn icon_text(id: Icon, text: &str)` | An icon followed by text on the same line. |
| `fn icon_toggle_button(str_id: &str, morph: IconMorph, state: &mut bool) -> bool` | A button whose icon morphs as `state` flips (menu/close, play/pause ...). |
| `fn icon_toggle_button_with(str_id: &str, morph: IconMorph, state: &mut bool, size: f32) -> bool` | `icon_toggle_button` with every argument. |
| `fn animated_icon(str_id: &str, id: Icon, motion: IconMotion)` | An inline icon with a motion preset. |
| `fn animated_icon_with(str_id: &str, id: Icon, motion: IconMotion, size: f32, col: Color, active: bool)` | `animated_icon` with every argument. |
| `fn add_icon_font() -> i32` | Adds the built-in and registered icons to a font of the context's atlas (see `add_icon_font`). |
| `fn add_icon_font_with(size_pixels: f32, font_index: Option<usize>, style: IconStyle) -> i32` | `add_icon_font` with every argument. |
| `fn add_icon_font_to(atlas: &mut FontAtlas, size_pixels: f32, font_index: Option<usize>, style: IconStyle) -> i32` | Adds the built-in and this context's registered icons to a font of another atlas: the C++ `add_icon_font(VgFontAtlas*, ...)`, which reads the curre... |
| `fn get_icon_codepoint(icon: Icon) -> u32` | Code point of an icon's glyph (U+E000 + id; 0 when unknown). |
| `fn get_icon_utf8(icon: Icon) -> String` | UTF-8 of an icon's glyph ("" when unknown). |
| `fn set_icon_cache_enabled(enabled: bool)` |  |
| `fn clear_icon_cache()` |  |
| `fn get_icon_cache_size() -> i32` |  |

**`vangui::draw::icon_font`** · `Context`

| Function | What it does |
|---|---|
| `fn icon_font_add(name: &str, codepoint: u32)` | Adds (or replaces) a named glyph. |
| `fn icon_font_lookup(name: &str) -> Option<u32>` | The code point of a named glyph. |
| `fn icon_glyph(name: &str) -> String` | UTF-8 glyph for `name`, or an empty string when unknown. |
| `fn icon_font_count() -> i32` |  |
| `fn icon_font_clear()` |  |

</details>
<!-- FNS:END -->

---

## 26. Transform gizmo

A 3D transform gizmo and view cube for editors, and a 2D gizmo for canvases.

```rust
fn gizmo(&mut self, id: &str, view: &[f32; 16], projection: &[f32; 16], matrix: &mut [f32; 16]) -> bool; // translate
fn gizmo_with(&mut self, id: &str, view: &[f32; 16], projection: &[f32; 16], matrix: &mut [f32; 16],
              ops: GizmoOp, options: &GizmoOptions) -> bool;
fn gizmo_2d(&mut self, str_id: &str, t: &mut GizmoTransform2D) -> bool;
fn gizmo_2d_with(&mut self, str_id: &str, t: &mut GizmoTransform2D, ops: GizmoOp,
                 canvas: Option<&CanvasView>, options: &GizmoOptions) -> bool;
fn view_cube(&mut self, str_id: &str, view: &mut [f32; 16], projection: &[f32; 16],
             pivot_distance: f32, pos: Vec2) -> bool;
fn view_cube_with(&mut self, str_id: &str, view: &mut [f32; 16], projection: &[f32; 16],
                  pivot_distance: f32, pos: Vec2, size: f32, flags: ViewCubeFlags) -> bool;
```

Matrices are 16 floats with the translation in elements 12 to 14, the layout
of `glm::mat4` and `XMFLOAT4X4`. Right- or left-handed coordinates, OpenGL or
Direct3D depth, and perspective or orthographic projection are all read from
the projection matrix. `GizmoOp`: `TRANSLATE*`, `ROTATE*`, `SCALE*`,
`BOUNDS`, `UNIVERSAL`.

**State.** `is_gizmo_over`, `is_gizmo_using`, `get_gizmo_part`,
`is_gizmo_drag_started`, `is_gizmo_drag_ended`, `is_gizmo_cancelled`
(Escape restores the matrix), `get_gizmo_drag_matrices`, `get_gizmo_delta`,
`gizmo_push_undo`.

**Tools.** `gizmo_toolbar`, `gizmo_shortcuts` (W, E, R, T and X),
`get_gizmo_style`.

**Matrix helpers.** `gizmo_identity`, `gizmo_multiply`, `gizmo_inverse`,
`gizmo_compose`, `gizmo_decompose`, `gizmo_look_at`, `gizmo_perspective`,
`gizmo_orthographic`, `gizmo_world_to_screen`.

<!-- FNS:BEGIN vangui/src/widgets/gizmo.rs vangui/src/widgets/gizmo3d.rs -->

<details><summary>Reference: all 33 functions</summary>

**`vangui::widgets::gizmo`** · `GizmoPart`

| Function | What it does |
|---|---|
| `fn from_i32(v: i32) -> GizmoPart` |  |

**`vangui::widgets::gizmo`** · `GizmoOptions`

| Function | What it does |
|---|---|
| `fn set_viewport(min: Vec2, max: Vec2)` |  |
| `fn set_bounds(min: [f32; 3], max: [f32; 3])` |  |

**`vangui::widgets::gizmo`** · `Context`

| Function | What it does |
|---|---|
| `fn gizmo_screen(id: &str, mode: GizmoMode, position: &mut Vec2, rotation: Option<&mut f32>, scale: Option<&mut Vec2>, size: f32, snap: bool) -> GizmoResult` | Screen-space gizmo at `position` (C++ `gizmo(id, VgGizmoMode, ...)`): X red, Y green. |

**`vangui::widgets::gizmo3d`** · `Context`

| Function | What it does |
|---|---|
| `fn gizmo(id: &str, view: &[f32; 16], projection: &[f32; 16], matrix: &mut [f32; 16]) -> bool` | Draws the handles for `ops` at `matrix` (the object's) and edits it while one is dragged. |
| `fn gizmo_with(id: &str, view: &[f32; 16], projection: &[f32; 16], matrix: &mut [f32; 16], ops: GizmoOp, options: &GizmoOptions) -> bool` | `gizmo` with every argument. |
| `fn gizmo_2d(str_id: &str, t: &mut GizmoTransform2D) -> bool` | The same handles for a flat transform on a canvas (None = canvas units are screen pixels): the X, Y and XY translate handles, the Z (or screen) rin... |
| `fn gizmo_2d_with(str_id: &str, t: &mut GizmoTransform2D, ops_in: GizmoOp, canvas: Option<&CanvasView>, options: &GizmoOptions) -> bool` | `gizmo_2d` with every argument. |
| `fn is_gizmo_over() -> bool` | The pointer is on a handle of any gizmo (this frame or the last). |
| `fn is_gizmo_using() -> bool` | A handle of any gizmo is being dragged. |
| `fn get_gizmo_part() -> GizmoPart` | Hovered or dragged part of the last gizmo call. |
| `fn is_gizmo_drag_started() -> bool` | This frame a drag began (take an undo snapshot here). |
| `fn is_gizmo_drag_ended() -> bool` | This frame a drag was let go: the change is final. |
| `fn is_gizmo_cancelled() -> bool` | This frame Escape ended a drag and the matrix went back. |
| `fn get_gizmo_drag_matrices() -> ([f32; 16], [f32; 16])` | Start and end of the current or last drag. |
| `fn get_gizmo_delta() -> [f32; 16]` | This frame's change: new = old * delta. |
| `fn get_gizmo_style() -> &mut GizmoStyle` | The context's gizmo colours and sizes. |
| `fn gizmo_push_undo<F: Fn(&[f32; 16]) + Clone + 'static>(stack: &mut CommandStack, apply: F) -> bool` | One undo step per drag: when a drag ends, calls `stack.perform(redo, undo)` with closures that hand `apply` the matrix after and before the drag. |
| `fn view_cube(str_id: &str, view: &mut [f32; 16], projection: &[f32; 16], pivot_distance: f32, pos: Vec2) -> bool` | A cube (or axis compass) turned like the camera. |
| `fn view_cube_with(str_id: &str, view: &mut [f32; 16], projection: &[f32; 16], pivot_distance: f32, pos: Vec2, size: f32, flags_in: ViewCubeFlags) -> bool` | `view_cube` with every argument. |
| `fn gizmo_toolbar(str_id: &str, ops: Option<&mut GizmoOp>) -> bool` | Mode buttons (move / rotate / scale / universal / bounds), world / local and snap toggles; None leaves a group out. |
| `fn gizmo_toolbar_with(str_id: &str, ops: Option<&mut GizmoOp>, space: Option<&mut GizmoSpace>, snap: Option<&mut bool>, vertical: bool) -> bool` | `gizmo_toolbar` with every argument. |
| `fn gizmo_shortcuts(ops: Option<&mut GizmoOp>) -> bool` | W move, E rotate, R scale, T bounds, X world/local; ignored while typing or with Ctrl / Alt / Super held. |
| `fn gizmo_shortcuts_with(ops: Option<&mut GizmoOp>, space: Option<&mut GizmoSpace>) -> bool` | `gizmo_shortcuts` with every argument. |

**`vangui::widgets::gizmo3d`**

| Function | What it does |
|---|---|
| `fn gizmo_identity() -> [f32; 16]` | The identity matrix. |
| `fn gizmo_multiply(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16]` | `a` first, then `b`. |
| `fn gizmo_inverse(m: &[f32; 16]) -> Option<[f32; 16]>` | The inverse (computed in double), or None when singular. |
| `fn gizmo_compose(t: &[f32; 3], r_deg: &[f32; 3], s: &[f32; 3]) -> [f32; 16]` | Translation, rotation (degrees; X, then Y, then Z) and scale to a matrix. |
| `fn gizmo_decompose(m: &[f32; 16]) -> ([f32; 3], [f32; 3], [f32; 3])` | A matrix back to (translation, rotation in degrees, scale); a mirrored matrix carries the mirror on X. |
| `fn gizmo_look_at(eye: &[f32; 3], target: &[f32; 3], up: &[f32; 3], right_handed: bool) -> [f32; 16]` | A view matrix looking from `eye` at `target`. |
| `fn gizmo_perspective(fov_y_deg: f32, aspect: f32, n: f32, f: f32, right_handed: bool, zero_to_one: bool) -> [f32; 16]` | A perspective projection (`zero_to_one_depth`: Direct3D / Vulkan depth range). |
| `fn gizmo_orthographic(l: f32, r: f32, b: f32, t: f32, n: f32, f: f32, right_handed: bool, zero_to_one: bool) -> [f32; 16]` | An orthographic projection. |
| `fn gizmo_world_to_screen(view: &[f32; 16], projection: &[f32; 16], world: &[f32; 3], viewport_min: Vec2, viewport_max: Vec2) -> Option<Vec2>` | Where a world point lands in a view rectangle; None when it is behind the camera. |

</details>
<!-- FNS:END -->

---

## 27. Declarative UI (`.vui`) and localisation

Describe an interface in a `.vui` file that reloads while the application
runs, and translate its text.

**Documents.** `load_vui(path, &mut VuiDoc)`, `load_vui_from_memory`,
`render_vui(&doc, &mut VuiContext)` (bound values by name: `find_bool`,
`find_float`, `find_int`, `find`, `clicked`), and hot reload with
`watch_vui` and `poll_vui_changes`.

**Line form.** `vui_load(source)`, `vui_draw`, `vui_error`,
`vui_register`, `vui_define`, `vui_bind_bool` / `_float` / `_int` /
`_string`, `vui_get_bool` / `_float` / `_int` / `_string`, `vui_open`,
`vui_close`, `vui_clear`.

**Localisation.** `i18n_set_locale`, `i18n_locale`, `i18n_add(locale, key,
text)`, `i18n_has`, `i18n_clear`, `i18n_language_count` and `tr(key)`; or a
`StringCatalog` (`set`, `tr`, `has`, `load_from_memory`).

<!-- FNS:BEGIN vangui/src/vui/doc.rs vangui/src/vui/mod.rs vangui/src/text/i18n.rs -->

<details><summary>Reference: all 46 functions</summary>

**`vangui::vui::doc`** · `VuiDoc`

| Function | What it does |
|---|---|
| `fn new() -> VuiDoc` |  |
| `fn loaded() -> bool` |  |
| `fn error() -> String` | "line N: message" of the last failed load, or empty. |

**`vangui::vui::doc`** · `VuiContext`

| Function | What it does |
|---|---|
| `fn bind_bool(name: &str, value: Rc<Cell<bool>>)` |  |
| `fn bind_float(name: &str, value: Rc<Cell<f32>>)` |  |
| `fn bind_int(name: &str, value: Rc<Cell<i32>>)` |  |
| `fn clear_bindings()` |  |
| `fn clicked(id: &str) -> bool` | True when the button with this #id was clicked in the last render_vui(). |
| `fn find_bool(name: &str) -> Option<Rc<Cell<bool>>>` |  |
| `fn find_float(name: &str) -> Option<Rc<Cell<f32>>>` |  |
| `fn find_int(name: &str) -> Option<Rc<Cell<i32>>>` |  |

**`vangui::vui::doc`**

| Function | What it does |
|---|---|
| `fn load_vui_from_memory(source: &str, out: &mut VuiDoc) -> Result<(), String>` | Parses a document. |
| `fn load_vui(path: impl AsRef<std::path::Path>, out: &mut VuiDoc) -> Result<(), String>` | `load_vui_from_memory` on a file. |

**`vangui::vui::doc`** · `Context`

| Function | What it does |
|---|---|
| `fn render_vui(doc: &mut VuiDoc, vc: &mut VuiContext)` | Draws the document. |
| `fn watch_vui(path: &str, doc: &VuiDoc)` | Hot reload: `poll_vui_changes` once a frame reloads `doc` when the file's modification time changes (a file that no longer parses keeps the old tree). |
| `fn poll_vui_changes() -> bool` |  |

**`vangui::vui`** · `Context`

| Function | What it does |
|---|---|
| `fn vui_register(id: &str, action: VuiAction)` | Binds an action id used by `button "Label" -> id` and friends. |
| `fn vui_bind_bool(id: &str, value: Option<Rc<Cell<bool>>>)` | Binds a value id to application state (`None` removes the binding). |
| `fn vui_bind_float(id: &str, value: Option<Rc<Cell<f32>>>)` |  |
| `fn vui_bind_int(id: &str, value: Option<Rc<Cell<i32>>>)` |  |
| `fn vui_bind_string(id: &str, value: Option<Rc<RefCell<String>>>)` |  |
| `fn vui_define(name: &str, source: &str)` | Named source used by `include "name"`; evaluated recursively with a depth and cycle check. |
| `fn vui_open(id: &str)` | Opens the modal whose `-> id` is given. |
| `fn vui_close()` | Closes the modal with that id, or every popup when `id` is empty. |
| `fn vui_close_with(id: &str)` | `vui_close` with every argument. |
| `fn vui_get_bool(id: &str) -> bool` | Reads the current value, whether bound or vui-owned. |
| `fn vui_get_bool_with(id: &str, fallback: bool) -> bool` | `vui_get_bool` with every argument. |
| `fn vui_get_float(id: &str) -> f32` | `vui_get_float` with the default arguments. |
| `fn vui_get_float_with(id: &str, fallback: f32) -> f32` | `vui_get_float` with every argument. |
| `fn vui_get_int(id: &str) -> i32` | `vui_get_int` with the default arguments. |
| `fn vui_get_int_with(id: &str, fallback: i32) -> i32` | `vui_get_int` with every argument. |
| `fn vui_get_string(id: &str) -> String` | `vui_get_string` with the default arguments. |
| `fn vui_get_string_with(id: &str, fallback: &str) -> String` | `vui_get_string` with every argument. |
| `fn vui_clear()` |  |
| `fn vui_load(source: &str) -> bool` | Loads the small vui language; false leaves the previous tree untouched (see `vui_error`). |
| `fn vui_error() -> String` | "line N: message" of the last failed load, or empty. |
| `fn vui_draw()` | Draws the loaded window (the first, or the one titled `id`); call once per frame. |
| `fn vui_draw_with(id: &str)` | `vui_draw` with every argument. |

**`vangui::text::i18n`** · `Context`

| Function | What it does |
|---|---|
| `fn i18n_set_locale(locale: &str)` |  |
| `fn i18n_locale() -> &str` |  |
| `fn i18n_add(locale: &str, key: &str, text: &str)` |  |
| `fn i18n_clear()` |  |
| `fn i18n_has(key: &str) -> bool` |  |
| `fn tr(key: &str) -> String` | Translated text for the current locale, falling back to English, then `key`. |
| `fn i18n_language_count() -> i32` |  |
| `fn touch_poll(id: &str, area: Rect) -> TouchState` | Tap / drag / double-tap derived from the pointer over `area`. |

</details>
<!-- FNS:END -->

---

## 28. Per-frame drivers

The modules advance on their own: `new_frame()` and `render()` drive
animations, transitions, background work and toasts. Two optional calls add
file watching and the command palette.

```rust
ctx.new_frame();                         // animations, theme transitions, thread results
ctx.new_frame_extras();                  // reload watched theme files and style sheets
// ... your UI ...
ctx.show_enhance_metrics();          // optional: tween pool, icon cache, thread pool
ctx.render_extras();                     // the command palette
ctx.render();                            // toasts are drawn here
let redraw = ctx.enhance_wants_redraw(); // true while something animates or work is pending
```

An application that sleeps between input events should keep drawing frames
while `enhance_wants_redraw()` (or `ctx.anim().is_animating()`) is true.

---

## 29. Backends

`vangui::backends` connects a `Context` to a window system and a GPU, and
`vangui::software` renders without either. `vangui::run` picks a pair for you
(§1); a program with its own loop picks one platform backend and one renderer.

A platform backend implements `vangui::platform::Platform`: `init`,
`shutdown`, `new_frame`, `poll_events`, `display_size`,
`framebuffer_scale`, `time_seconds`, `set_cursor`, `set_clipboard_text`,
`clipboard_text`. A renderer implements `vangui::platform::Renderer`:
`init`, `shutdown`, `new_frame`, `create_texture`, `destroy_texture`,
`render_draw_data`. Each backend opens the libraries it needs (SDL, GLFW,
freeglut, Allegro, wgpu-native, Vulkan, OpenGL, Direct3D) at run time, so a
missing library is an error the application can handle.

A typical loop:

```rust
platform.new_frame();
ctx.feed_events(platform.poll_events());  // everything since the last poll
ctx.set_display_size(platform.display_size());
ctx.new_frame();
// ... UI ...
ctx.render();
renderer.new_frame();
renderer.render_draw_data(&ctx.draw_data());
```

Input that arrives between frames, from the application's own event loop,
window callbacks or a host window, is queued until the next `poll_events()`
(up to `vangui::backends::MAX_PENDING_EVENTS` events), whichever order the
frame calls come in.

| Backend | Module | Types |
|---|---|---|
| Win32, with XInput, waveOut audio and Media Foundation video | `vangui::backends::win32` | `PlatformWin32`, `AudioDeviceWin32`, `MediaFoundationVideo` |
| GLFW | `vangui::backends::glfw` | `PlatformGlfw` |
| SDL 2 / SDL 3 | `vangui::backends::sdl2`, `sdl3` | `PlatformSdl2`, `PlatformSdl3`, `AudioDeviceSdl3` |
| GLUT (freeglut) | `vangui::backends::glut` | `PlatformGlut` |
| macOS (AppKit) | `vangui::backends::osx` | `PlatformOsx` |
| Android | `vangui::backends::android` | `PlatformAndroid` |
| Direct3D 9 / 10 / 11 / 12 | `dx9`, `dx10`, `dx11`, `dx12` | `RendererDx9` … `RendererDx12` |
| OpenGL 2 / OpenGL 3 (and OpenGL ES 3) | `opengl2`, `opengl3` | `RendererOpenGl2`, `RendererOpenGl3` |
| Vulkan / WebGPU | `vulkan`, `webgpu` | `RendererVulkan`, `RendererWebGpu` |
| Metal | `metal` | `RendererMetal` |
| SDL renderers | `sdlrenderer2`, `sdlrenderer3`, `sdlgpu3` | `RendererSdlRenderer2` / `3`, `RendererSdlGpu3` |
| Allegro 5 | `allegro5` | `PlatformAllegro5`, `RendererAllegro5` |
| Software (CPU) | `vangui::software` | `SoftwareRenderer`; PNG encoding and decoding, `capture_frame`, `capture_screen`, `ImageCache` |
| Null | `vangui::platform::null` | `PlatformNull`, `RendererNull`, for headless servers and tests |

<!-- FNS:BEGIN vangui/src/platform/null.rs vangui/src/software/renderer.rs vangui/src/software/image.rs vangui/src/software/image_tools.rs vangui/src/software/png.rs vangui/src/software/zlib.rs vangui/src/backends/win32/mod.rs vangui/src/backends/win32/audio.rs vangui/src/backends/win32/media.rs vangui/src/backends/glfw.rs vangui/src/backends/sdl2.rs vangui/src/backends/sdl3.rs vangui/src/backends/glut.rs vangui/src/backends/osx.rs vangui/src/backends/android.rs vangui/src/backends/allegro5.rs vangui/src/backends/dx9.rs vangui/src/backends/dx10/mod.rs vangui/src/backends/dx10/blur.rs vangui/src/backends/dx11/mod.rs vangui/src/backends/dx11/blur.rs vangui/src/backends/dx12.rs vangui/src/backends/opengl2.rs vangui/src/backends/opengl3/mod.rs vangui/src/backends/opengl3/loader.rs vangui/src/backends/vulkan.rs vangui/src/backends/metal.rs vangui/src/backends/webgpu.rs vangui/src/backends/sdlrenderer2.rs vangui/src/backends/sdlrenderer3.rs vangui/src/backends/sdlgpu3/mod.rs -->

<details><summary>Reference: all 259 functions</summary>

**`vangui::platform::null`** · `PlatformNull`

| Function | What it does |
|---|---|
| `fn push_event(e: Event)` | Scripted input: queued events are returned by the next `poll_events()` (at most 4096). |
| `fn cursor() -> MouseCursor` | The cursor last set by the application. |

**`vangui::platform::null`** · `RendererNull`

| Function | What it does |
|---|---|
| `fn triangles() -> u64` | Triangles the last frames' commands would have drawn (since `new_frame`). |
| `fn commands() -> u64` | Draw commands seen (callbacks excluded). |
| `fn invalid_commands() -> u64` | Draw commands that referenced bad indices / vertices / textures. |
| `fn texture_count() -> usize` |  |
| `fn render_draw_data_with_blur(dd: &DrawData<'_>, blur: Option<&mut BlurHandler>)` | `Renderer::render_draw_data` that also runs `blur` for each blur command (the C++ `run_blur_handler`). |

**`vangui::software::renderer`** · `SoftwareRenderer`

| Function | What it does |
|---|---|
| `fn new() -> SoftwareRenderer` | A renderer with no framebuffer yet (call `resize`). |
| `fn init() -> bool` | Always succeeds (nothing to acquire). |
| `fn shutdown()` | Frees the textures and the framebuffer. |
| `fn resize(w: u32, h: u32)` | Sets the framebuffer size (clamped to `MAX_SIDE`) and clears it to transparent black. |
| `fn new_frame()` | Clears the framebuffer to the clear colour and resets the counters. |
| `fn create_texture(w: u32, h: u32, rgba: &[u8]) -> TextureId` | Creates a texture from RGBA8 pixels; `TextureId::NONE` when the arguments do not describe one. |
| `fn destroy_texture(id: TextureId)` | Frees a texture (unknown ids are ignored). |
| `fn register_texture(id: TextureId, w: u32, h: u32, rgba: &[u8]) -> bool` | Stores pixels under an id chosen by the caller (replacing any texture with that id). |
| `fn texture_count() -> usize` | Number of live textures. |
| `fn set_clear_color(c: Color)` | Colour `new_frame` clears to (default `(20, 22, 28, 255)`). |
| `fn upload_font_atlas(atlas: &mut FontAtlas)` | Builds the atlas if needed, uploads it and assigns its texture id. |
| `fn width() -> u32` |  |
| `fn height() -> u32` |  |
| `fn pixels() -> &[u8]` | The framebuffer: RGBA8, row-major. |
| `fn pixel(x: u32, y: u32) -> Color` | One framebuffer pixel (transparent black outside). |
| `fn triangles_drawn() -> u64` | Triangles with a non-empty bounding box drawn since `new_frame`. |
| `fn blurs_drawn() -> u64` | Backdrop blurs applied since `new_frame`. |
| `fn set_blur_enabled(on: bool)` | Backdrop blur is on by default; turn it off to get the tint-only look. |
| `fn encode_png() -> Vec<u8>` | The framebuffer as PNG bytes. |
| `fn write_png(path: impl AsRef<Path>) -> Result<(), PngError>` | Writes the framebuffer as a PNG file. |
| `fn to_image() -> Image` | A copy of the framebuffer (1.x `CaptureFrame` / `RasterizeDrawData` result). |
| `fn render_draw_data(dd: &DrawData<'_>)` | Draws a frame's lists into the framebuffer (call `new_frame` first to clear it). |

**`vangui::software::image`** · `Image`

| Function | What it does |
|---|---|
| `fn new(width: u32, height: u32, fill: Color) -> Image` | A `width` x `height` image filled with `fill`. |
| `fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<Image>` | Wraps pixels; `None` when `rgba` is shorter than `width * height * 4`. |
| `fn is_empty() -> bool` | True when either side is zero. |
| `fn is_well_formed() -> bool` | True when the pixel buffer covers the declared size. |
| `fn at(x: u32, y: u32) -> Color` | The pixel at (x, y); transparent black outside the image. |
| `fn set(x: u32, y: u32, c: Color)` | Sets the pixel at (x, y); ignored outside the image. |

**`vangui::software::image`**

| Function | What it does |
|---|---|
| `fn crop_image(src: &Image, x: i32, y: i32, w: i32, h: i32) -> Image` | The part of `src` inside the rectangle (clipped; empty when outside). |
| `fn compare_images(a: &Image, b: &Image, tolerance: i32) -> ImageDiff` | Compares two images channel by channel (C++ `compare_images`, default tolerance 8). |

**`vangui::software::image`** · `ImageDiff`

| Function | What it does |
|---|---|
| `fn is_match() -> bool` | True when no pixel is over the tolerance. |

**`vangui::software::image_tools`**

| Function | What it does |
|---|---|
| `fn rasterize_draw_data(dd: &DrawData<'_>, atlas: Option<&FontAtlas>, background: Color) -> Image` | Rasterizes draw data on the CPU. |
| `fn rasterize_draw_data_into(dd: &DrawData<'_>, atlas: Option<&FontAtlas>, out: &mut Image, options: &RasterOptions<'_>) -> bool` | Rasterizes into `out` (resized to the frame). |
| `fn rasterize_draw_list(list: &DrawList, atlas: Option<&FontAtlas>, out: &mut Image, width: u32, height: u32, origin: Vec2, scale: f32, options: &RasterOptions<'_>) -> bool` | One draw list into a `width` x `height` image: `origin` is the list coordinate that lands on the image's top-left pixel, `scale` the pixels per uni... |
| `fn rasterize_coverage(list: &DrawList, idx_begin: u32, dst: &mut [u8], w: i32, h: i32, pitch: i32, origin: Vec2, scale: f32)` | Coverage (0..255, vertex alpha only, 4 x 4 samples a pixel) of the list's triangles from index `idx_begin` on, composited with "over" into a `w` x... |
| `fn capture_frame(ctx: &Context, out: &mut Image, options: &RasterOptions<'_>) -> bool` | After `render()`: the frame as an image (1.x `CaptureFrame`). |
| `fn capture_screen(ctx: &Context, png_path: impl AsRef<Path>, background: Color) -> Result<(), PngError>` | After `render()`: the whole frame as a PNG file. |
| `fn capture_window(ctx: &Context, window_name: &str, png_path: impl AsRef<Path>, background: Color) -> Result<(), PngError>` | After `render()`: one window with its child windows as a PNG file. |

**`vangui::software::image_tools`** · `ImageCache`

| Function | What it does |
|---|---|
| `fn new(create: CreateTexture, destroy: DestroyTexture) -> ImageCache` |  |
| `fn clear()` | Frees every texture and forgets every file. |
| `fn new_frame(unused_frames: u64)` | Call once per frame: frees images not asked for in `unused_frames` frames (600 in C++; checked every 64 frames). |
| `fn get(path: &str) -> ImageFile` | The image for `path`, loading it on first use. |
| `fn image(ctx: &mut Context, path: &str, size: Vec2, rounding: f32) -> bool` | Draws the image at `path` at the cursor of the current window of `ctx` (a size component of 0 keeps the aspect ratio; both 0 = natural size), clipp... |
| `fn len() -> usize` | Number of cached files (loaded or failed). |
| `fn is_empty() -> bool` |  |

**`vangui::software::png`**

| Function | What it does |
|---|---|
| `fn encode_png_rgba(rgba: &[u8], width: u32, height: u32) -> Vec<u8>` | Encodes `width` x `height` RGBA8 pixels; empty when the arguments do not describe an image. |
| `fn encode_png(img: &Image) -> Vec<u8>` | Encodes an image as PNG bytes (empty for an empty image). |
| `fn write_png(path: impl AsRef<Path>, img: &Image) -> Result<(), PngError>` | Writes an image as a PNG file. |
| `fn decode_png(data: &[u8]) -> Result<Image, PngError>` | Decodes PNG bytes into an RGBA8 image. |
| `fn read_png(path: impl AsRef<Path>) -> Result<Image, PngError>` | Reads a PNG file. |

**`vangui::software::zlib`**

| Function | What it does |
|---|---|
| `fn crc32(data: &[u8], crc: u32) -> u32` | CRC-32 (IEEE, as PNG uses it), continuing from `crc` (0 to start). |
| `fn adler32(data: &[u8]) -> u32` | Adler-32 of `data` (the zlib trailer). |
| `fn compress(input: &[u8]) -> Vec<u8>` | Compresses `input` into a zlib stream (one fixed-Huffman block). |
| `fn inflate_into(data: &[u8], limit: usize, out: &mut Vec<u8>) -> bool` | Inflates a zlib stream into `out` (appending), producing at most `limit` bytes in total. |
| `fn inflate(data: &[u8], limit: usize) -> Option<Vec<u8>>` | Inflates a zlib stream, producing at most `limit` bytes. |

**`vangui::backends::win32`**

| Function | What it does |
|---|---|
| `fn translate_vk(vk: i32, lparam: LPARAM) -> Key` | Virtual key (+ lparam for the extended bit / scan code) → `Key`. |

**`vangui::backends::win32`** · `PlatformWin32`

| Function | What it does |
|---|---|
| `fn new() -> PlatformWin32` |  |
| `fn hwnd() -> HWND` |  |
| `fn should_close() -> bool` |  |
| `fn gamepad_available() -> bool` |  |
| `fn gamepad_slot() -> i32` | The XInput slot mapped to the VanGUI pad, or -1. |
| `fn dpi_scale() -> f32` | The monitor's scale for the window (96 DPI = 1.0). |
| `fn attach(game_hwnd: HWND) -> bool` | Attach to an existing HWND instead of creating a window (overlays, tools inside an engine). |
| `fn feed_message(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT` | Feeds one window message from an external window procedure (subclass hook); returns VanGUI's result, or DefWindowProc's when unhandled. |
| `fn set_title(text: &str)` |  |
| `fn set_size(w: i32, h: i32)` |  |
| `fn request_close()` | Request a quit (as if the window's close button was pressed). |
| `fn sync_context(ctx: &mut Context)` | The context-dependent half of a frame; call once a frame after `poll_events()` and before `ctx.new_frame()`: reports the backend's capabilities, mo... |
| `fn install_viewport_callbacks(ctx: &mut Context)` | Installs the platform callbacks so windows dragged out of the main window become OS windows. |
| `fn enable_opengl_viewports(ctx: &mut Context) -> bool` | For OpenGL apps: secondary windows get the main window's pixel format and are rendered with the main WGL context (made current on their DC), so eve... |
| `fn shutdown_viewports(ctx: &mut Context)` | Removes the viewport callbacks (destroying the viewport windows first). |

**`vangui::backends::win32::audio`** · `AudioDeviceWin32`

| Function | What it does |
|---|---|
| `fn open(mixer: AudioMixer, sample_rate: u32, channels: u32, buffer_frames: u32) -> bool` | Opens the default output and starts pulling `mixer`. |
| `fn close()` |  |
| `fn is_open() -> bool` |  |
| `fn sample_rate() -> u32` |  |
| `fn underruns() -> u64` | Times every buffer had run dry before the thread refilled it. |

**`vangui::backends::win32::media`** · `MediaFoundationVideo`

| Function | What it does |
|---|---|
| `fn open(path: impl AsRef<Path>) -> Result<MediaFoundationVideo, String>` | Opens a video file; its first video stream plays, decoded to RGBA. |

**`vangui::backends::glfw`** · `PlatformGlfw`

| Function | What it does |
|---|---|
| `fn new(glfw: Rc<Glfw>) -> PlatformGlfw` |  |
| `fn glfw() -> &Rc<Glfw>` | The GLFW this backend was made with. |
| `fn should_close() -> bool` | `glfwWindowShouldClose` of the window. |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn on_mouse_button(button: c_int, action: c_int, mods: c_int)` |  |
| `fn on_cursor_pos(x: f64, y: f64)` |  |
| `fn on_scroll(x: f64, y: f64)` |  |
| `fn on_key(key: c_int, scancode: c_int, action: c_int, mods: c_int)` |  |
| `fn on_char(codepoint: u32)` |  |
| `fn on_focus(focused: c_int)` |  |
| `fn on_cursor_enter(entered: c_int)` |  |
| `fn on_size(w: c_int, h: c_int)` |  |
| `fn sync_context(ctx: &mut Context)` | The context-dependent half of a frame; call once a frame after `poll_events()` and before `ctx.new_frame()`: reports the backend's capabilities, mo... |
| `fn install_viewport_callbacks(ctx: &mut Context)` | Installs the platform callbacks so windows dragged out of the main window become GLFW windows sharing the main OpenGL context's objects. |
| `fn shutdown_viewports(ctx: &mut Context)` | Destroys the viewport windows and removes the callbacks (the C++ `shutdown()` does this through the current context); call before `shutdown()` when... |
| `fn update_monitors(ctx: &mut Context)` | Refreshes `PlatformIO::monitors` (relative to the main window's client origin). |

**`vangui::backends::sdl2`** · `PlatformSdl2`

| Function | What it does |
|---|---|
| `fn new(sdl: Rc<Sdl2>) -> PlatformSdl2` |  |
| `fn sdl() -> &Rc<Sdl2>` | The SDL this backend was made with. |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn sync_context(ctx: &mut Context)` | The context-dependent half of a frame (the C++ `new_frame()` part that goes through the current context); call once a frame after `poll_events()` a... |
| `fn process_event(ev: &SDL_Event) -> bool` | Translates one SDL event (true if VanGUI used it). |
| `fn update_text_input(want_text: bool)` | Starts / stops OS text input (IME, on-screen keyboards) when VanGUI wants text. |
| `fn install_viewport_callbacks(ctx: &mut Context)` | Installs the platform callbacks so windows dragged out of the main window become SDL windows. |
| `fn shutdown_viewports(ctx: &mut Context)` | Destroys the viewport windows and removes the callbacks (the C++ `shutdown()` does this through the current context); call before `shutdown()` when... |
| `fn update_monitors(ctx: &mut Context)` | Refreshes `PlatformIO::monitors` (relative to the main window's origin). |

**`vangui::backends::sdl3`** · `PlatformSdl3`

| Function | What it does |
|---|---|
| `fn new(sdl: Rc<Sdl3>) -> PlatformSdl3` |  |
| `fn sdl() -> &Rc<Sdl3>` | The SDL this backend was made with. |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn sync_context(ctx: &mut Context)` | The context-dependent half of a frame (the C++ `new_frame()` part that goes through the current context); call once a frame after `poll_events()` a... |
| `fn process_event(ev: &SDL_Event) -> bool` | Translates one SDL event (true if VanGUI used it). |
| `fn update_text_input(want_text: bool)` | Starts / stops OS text input (IME, on-screen keyboards) when VanGUI wants text. |
| `fn update_rumble(ctx: &Context)` | Forwards `gamepad_rumble()` requests to the open gamepad (`sync_context` calls this; call it yourself after `ctx.new_frame()` for lower latency). |
| `fn install_viewport_callbacks(ctx: &mut Context)` | Installs the platform callbacks so windows dragged out of the main window become SDL windows. |
| `fn shutdown_viewports(ctx: &mut Context)` | Destroys the viewport windows and removes the callbacks (the C++ `shutdown()` does this through the current context); call before `shutdown()` when... |
| `fn update_monitors(ctx: &mut Context)` | Refreshes `PlatformIO::monitors` (relative to the main window's client origin). |

**`vangui::backends::sdl3`** · `AudioDeviceSdl3`

| Function | What it does |
|---|---|
| `fn new(sdl: Rc<Sdl3>) -> AudioDeviceSdl3` |  |
| `fn open(mixer: AudioMixer, sample_rate: u32, channels: u32) -> bool` | Opens the default playback device (float32, 1 or 2 channels, 8–192 kHz) and starts pulling from `mixer`. |
| `fn close()` | Stops the callback, then lets the mixer go. |
| `fn is_open() -> bool` |  |

**`vangui::backends::glut`** · `PlatformGlut`

| Function | What it does |
|---|---|
| `fn new(glut: Rc<Glut>) -> PlatformGlut` |  |
| `fn sync_context(ctx: &mut Context)` | The context-dependent half of a frame (C++ `new_frame` read it through the current context): reports the backend's capabilities and applies `NoMous... |
| `fn on_reshape(w: c_int, h: c_int)` |  |
| `fn on_motion(x: c_int, y: c_int)` |  |
| `fn on_entry(state: c_int)` |  |
| `fn on_mouse(button: c_int, state: c_int, x: c_int, y: c_int)` |  |
| `fn on_wheel(wheel: c_int, dir: c_int, x: c_int, y: c_int)` |  |
| `fn on_keyboard(c: u8, _x: c_int, _y: c_int)` |  |
| `fn on_keyboard_up(c: u8, _x: c_int, _y: c_int)` |  |
| `fn on_special(key: c_int, _x: c_int, _y: c_int)` |  |
| `fn on_special_up(key: c_int, _x: c_int, _y: c_int)` |  |

**`vangui::backends::osx`** · `PlatformOsx`

| Function | What it does |
|---|---|
| `fn new() -> PlatformOsx` |  |
| `fn sync_context(ctx: &mut Context)` | The context-dependent part of a frame: what VanGUI captures (the responder's "consumed" answer), `NoMouseCursorChange`, and the pen mouse source of... |
| `fn update_text_input(want_text: bool, ime_x: f32, ime_y: f32)` | Where the IME candidate window should appear (text cursor, view coordinates). |

**`vangui::backends::android`** · `PlatformAndroid`

| Function | What it does |
|---|---|
| `fn new() -> PlatformAndroid` |  |
| `fn push_char(codepoint: u32)` | Characters from the Java side (soft keyboard / InputConnection). |
| `fn sync_context(ctx: &mut Context)` | The context-dependent part of a frame: the mouse source of the last pointer event (C++ `add_mouse_source_event` during decoding). |
| `unsafe fn process_event(e: *const AInputEvent) -> bool` | Returns true when VanGUI consumed the event (the input queue's `handled` flag). |

**`vangui::backends::allegro5`** · `PlatformAllegro5`

| Function | What it does |
|---|---|
| `fn new(al: Rc<Allegro5>) -> PlatformAllegro5` |  |
| `fn sync_context(ctx: &mut Context)` | The context-dependent half of `new_frame()`: reports the backend's capabilities and reads `NoMouseCursorChange`. |
| `fn process_event(ev: &ALLEGRO_EVENT) -> bool` | Feed every `ALLEGRO_EVENT` from your queue; true if VanGUI used it. |

**`vangui::backends::allegro5`** · `RendererAllegro5`

| Function | What it does |
|---|---|
| `fn new(al: Rc<Allegro5>) -> RendererAllegro5` |  |
| `fn texture_count() -> usize` |  |
| `fn render_draw_data_with_blur(dd: &DrawData<'_>, blur: Option<&mut BlurHandler>)` | `Renderer::render_draw_data` that runs `blur` (the application's handler, C++ `set_blur_handler`) for each backdrop-blur command; without one, blur... |

**`vangui::backends::dx9`**

| Function | What it does |
|---|---|
| `fn to_argb(c: u32) -> D3DCOLOR` | `Color` is RGBA in memory (0xAABBGGRR); `D3DCOLOR` is 0xAARRGGBB. |
| `fn projection(display_pos: Vec2, display_size: Vec2, framebuffer_scale: Vec2) -> D3DMATRIX` | Orthographic projection over the display rect, with Direct3D 9's half-texel offset expressed in display units. |

**`vangui::backends::dx9`** · `RendererDx9`

| Function | What it does |
|---|---|
| `fn set_device(device: VoidPtr)` | The application's device (a borrowed `IDirect3DDevice9*`); AddRef'd by `init()`, released by `shutdown()`. |
| `fn invalidate_device_objects()` | Releases every `D3DPOOL_DEFAULT` resource. |
| `fn create_device_objects() -> bool` | Recreates what `invalidate_device_objects()` released. |
| `fn set_blur_enabled(on: bool)` |  |
| `fn blur_supported() -> bool` |  |
| `fn blurs_drawn() -> u64` |  |
| `fn uses_32bit_indices() -> bool` |  |
| `fn texture_count() -> usize` |  |
| `fn device() -> VoidPtr` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn install_viewport_callbacks(ctx: &mut Context)` | One additional swap chain per OS window. |
| `fn shutdown_viewports(ctx: &mut Context)` | Releases the viewport swap chains and removes the callbacks (the C++ did this in `shutdown()` through the current context). |

**`vangui::backends::dx10`** · `RendererDx10`

| Function | What it does |
|---|---|
| `fn set_device(device: VoidPtr)` | The application's device (a borrowed `ID3D10Device*`); AddRef'd by `init()`, released by `shutdown()`. |
| `fn create_device_objects() -> bool` | Creates the shaders, buffers and states (1.x CreateDeviceObjects). |
| `fn invalidate_device_objects()` | Releases them (1.x InvalidateDeviceObjects; e.g. |
| `fn set_blur_enabled(on: bool)` |  |
| `fn blur_supported() -> bool` |  |
| `fn blurs_drawn() -> u64` |  |
| `fn texture_count() -> usize` |  |
| `fn device() -> VoidPtr` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn install_viewport_callbacks(ctx: &mut Context)` | Pair with the Win32 platform's `install_viewport_callbacks()`. |
| `fn shutdown_viewports(ctx: &mut Context)` | Releases the viewport swap chains and removes the callbacks. |

**`vangui::backends::dx10::blur`** · `BlurDx10`

| Function | What it does |
|---|---|
| `fn init(device: VoidPtr) -> bool` | Creates the shaders and states on `device` (a borrowed `ID3D10Device*`). |
| `fn shutdown()` |  |
| `fn ready() -> bool` |  |
| `fn apply(req: &BlurRequest, dd: &DrawData<'_>) -> bool` | Blurs the region behind `req` in the render target bound on the device. |

**`vangui::backends::dx11`** · `RendererDx11`

| Function | What it does |
|---|---|
| `fn new() -> RendererDx11` |  |
| `fn set_hwnd(hwnd: HWND)` | Renderer-owned device: `init()` creates the device and a swap chain for this window; `new_frame()` clears and `render_draw_data()` presents. |
| `fn set_device(device: VoidPtr, context: VoidPtr)` | Application-owned device (the 1.x model): the renderer draws into whatever render target is bound when `render_draw_data()` runs, restores every pi... |
| `fn set_clear_color(r: f32, g: f32, b: f32, a: f32)` | Clear colour of `new_frame()` (renderer-owned device only; C++ default alpha 1). |
| `fn set_vsync(on: bool)` | Present with vsync (default) or immediately (renderer-owned device only). |
| `fn device() -> VoidPtr` |  |
| `fn device_context() -> VoidPtr` |  |
| `fn swap_chain() -> VoidPtr` |  |
| `fn render_target_view() -> VoidPtr` |  |
| `fn owns_device() -> bool` |  |
| `fn is_software_device() -> bool` | True when the device is the WARP software rasterizer (no usable GPU). |
| `fn texture_count() -> usize` |  |
| `fn external_texture(srv: VoidPtr) -> TextureId` | An application texture: the id is the `ID3D11ShaderResourceView*` with the top bit set; drawn as it is and never released here. |
| `fn set_blur_enabled(on: bool)` | Backdrop blur on / off (on by default when the device supports it). |
| `fn blur_supported() -> bool` |  |
| `fn handle_resize(width: u32, height: u32)` | Resizes the swap chain's buffers (on a `WindowResize` event). |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn render_to(target: VoidPtr, draw_data: &DrawData<'_>)` | Renders into any render target view (no present). |
| `fn install_viewport_callbacks(ctx: &mut Context)` | Installs the renderer half of multi-viewport (one swap chain per OS window). |
| `fn shutdown_viewports(ctx: &mut Context)` | Releases the viewport swap chains and removes the callbacks (the C++ `shutdown()` does this through the current context). |

**`vangui::backends::dx11::blur`** · `BlurDx11`

| Function | What it does |
|---|---|
| `fn init(device: VoidPtr) -> bool` | Creates the shaders and states on `device` (a borrowed `ID3D11Device*`). |
| `fn shutdown()` |  |
| `fn ready() -> bool` |  |
| `fn apply(ctx: VoidPtr, req: &BlurRequest, dd: &DrawData<'_>) -> bool` | Blurs the region behind `req` in the render target bound on `ctx` (a borrowed `ID3D11DeviceContext*`). |

**`vangui::backends::dx12`** · `RendererDx12`

| Function | What it does |
|---|---|
| `fn new() -> RendererDx12` |  |
| `fn set_render_target(target: VoidPtr, rtv: D3D12_CPU_DESCRIPTOR_HANDLE, dsv: Option<D3D12_CPU_DESCRIPTOR_HANDLE>)` | Backdrop blur needs the render target VanGUI is drawn into, because D3D12 cannot be asked what is bound. |
| `fn set_blur_enabled(on: bool)` | Backdrop blur on / off (on by default when the device supports it). |
| `fn external_texture(gpu: D3D12_GPU_DESCRIPTOR_HANDLE) -> TextureId` | An application texture: `gpu` is its shader-visible descriptor in `app_srv_heap`; drawn as it is, never freed here. |
| `fn blur_supported() -> bool` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn texture_count() -> usize` | Textures created and not destroyed. |
| `fn pending_upload_count() -> usize` | Texture uploads waiting for a command list. |
| `fn deferred_release_count() -> usize` | Resources waiting until the GPU can no longer read them. |
| `fn sync_font_atlas(font: &mut FontAtlas)` | Syncs the font atlas texture: creates it on WantCreate, re-uploads on WantUpdates and destroys it on WantDestroy. |
| `fn update_texture(tex_id: TextureId, width: u32, height: u32, pixels: &[u8])` | Replaces the pixels of a texture (`width` x `height` RGBA, at most the texture's size). |

**`vangui::backends::opengl2`** · `Functions`

| Function | What it does |
|---|---|
| `fn load(get_proc: Option<&mut dyn FnMut(&str) -> *const c_void>) -> Result<Functions, i32>` | On failure, the number of required functions that could not be resolved (-1 without a get-proc-address function). |

**`vangui::backends::opengl2`**

| Function | What it does |
|---|---|
| `fn win32_get_proc_address(name: &str) -> *const c_void` | get_proc_address for WGL: `wglGetProcAddress`, then the exports of opengl32.dll (which is where every OpenGL 1.1 function lives). |

**`vangui::backends::opengl2`** · `RendererOpenGl2`

| Function | What it does |
|---|---|
| `fn new() -> RendererOpenGl2` |  |
| `fn ready() -> bool` |  |
| `fn texture_count() -> usize` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn render_draw_data_with_blur(dd: &DrawData<'_>, blur: Option<&mut BlurHandler>)` | `Renderer::render_draw_data` that runs `blur` (the application's handler, C++ `set_blur_handler`) for each backdrop-blur command; without one, blur... |

**`vangui::backends::opengl3`** · `RendererOpenGl3`

| Function | What it does |
|---|---|
| `fn new() -> RendererOpenGl3` |  |
| `fn ready() -> bool` |  |
| `fn functions() -> Option<Functions>` | The entry points `init()` loaded (for an application drawing through the same table). |
| `fn blur_supported() -> bool` | Backdrop blur needs framebuffer objects (GL 3.0 / ES 3.0). |
| `fn set_blur_enabled(on: bool)` |  |
| `fn blurs_drawn() -> u64` | Blur passes drawn since `new_frame()`. |
| `fn texture_count() -> usize` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn install_viewport_callbacks(ctx: &mut Context)` | Installs the renderer half of multi-viewport. |
| `fn shutdown_viewports(ctx: &mut Context)` | Removes the callback `install_viewport_callbacks` set, when it is ours (the C++ `shutdown()` does this through the current context). |

**`vangui::backends::opengl3::loader`**

| Function | What it does |
|---|---|
| `fn load(get_proc: Option<&mut dyn FnMut(&str) -> *const c_void>) -> Result<Functions, i32>` | Loads every entry point (call again after a context switch). |

**`vangui::backends::vulkan`** · `RendererVulkan`

| Function | What it does |
|---|---|
| `fn new() -> RendererVulkan` |  |
| `fn texture_count() -> usize` | Texture slots in use. |
| `fn deferred_release_count() -> usize` | Resources waiting until the GPU can no longer read them. |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn render_draw_data_with_blur(dd: &DrawData<'_>, blur: Option<&mut BlurHandler>)` | `Renderer::render_draw_data` that runs `blur` (the application's handler, C++ `set_blur_handler`) for each backdrop-blur command; without one, blur... |

**`vangui::backends::metal`** · `RendererMetal`

| Function | What it does |
|---|---|
| `fn new() -> RendererMetal` |  |
| `fn texture_count() -> usize` |  |
| `fn ready() -> bool` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn render_draw_data_with_blur(dd: &DrawData<'_>, blur: Option<&mut BlurHandler>)` | `Renderer::render_draw_data` that runs `blur` (the application's handler, C++ `set_blur_handler`) for each backdrop-blur command; without one, blur... |

**`vangui::backends::webgpu`** · `RendererWebGpu`

| Function | What it does |
|---|---|
| `fn new(wgpu: Rc<WebGpu>) -> RendererWebGpu` |  |
| `fn texture_count() -> usize` |  |
| `fn ready() -> bool` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn render_draw_data_with_blur(dd: &DrawData<'_>, blur: Option<&mut BlurHandler>)` | `Renderer::render_draw_data` that runs `blur` (the application's handler, C++ `set_blur_handler`) for each backdrop-blur command; without one, blur... |

**`vangui::backends::sdlrenderer2`** · `RendererSdlRenderer2`

| Function | What it does |
|---|---|
| `fn new(sdl: Rc<Sdl2>) -> RendererSdlRenderer2` |  |
| `fn texture_count() -> usize` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn render_draw_data_with_blur(dd: &DrawData<'_>, blur: Option<&mut BlurHandler>)` | `Renderer::render_draw_data` that runs `blur` (the application's handler, C++ `set_blur_handler`) for each backdrop-blur command; without one, blur... |

**`vangui::backends::sdlrenderer3`** · `RendererSdlRenderer3`

| Function | What it does |
|---|---|
| `fn new(sdl: Rc<Sdl3>) -> RendererSdlRenderer3` |  |
| `fn texture_count() -> usize` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn render_draw_data_with_blur(dd: &DrawData<'_>, blur: Option<&mut BlurHandler>)` | `Renderer::render_draw_data` that runs `blur` (the application's handler, C++ `set_blur_handler`) for each backdrop-blur command; without one, blur... |

**`vangui::backends::sdlgpu3`** · `RendererSdlGpu3`

| Function | What it does |
|---|---|
| `fn new(sdl: Rc<Sdl3>) -> RendererSdlGpu3` |  |
| `fn ready() -> bool` |  |
| `fn pipeline() -> SdlGpuGraphicsPipeline` |  |
| `fn texture_count() -> usize` |  |
| `fn take_log() -> Vec<String>` | Messages the C++ backend wrote to the context's debug log. |
| `fn prepare_draw_data(dd: &DrawData<'_>)` | Uploads vertices / indices with a copy pass on `command_buffer`. |
| `fn render_draw_data_with_blur(dd: &DrawData<'_>, blur: Option<&mut BlurHandler>)` | `Renderer::render_draw_data` that runs `blur` (the application's handler, C++ `set_blur_handler`) for each backdrop-blur command; without one, blur... |

</details>
<!-- FNS:END -->

---

## Appendix: system bindings (`vangui::backends::sys`)

The bindings the backends are built on: Win32, Direct3D 9 to 12, DXGI, Media
Foundation, OpenGL loading, Vulkan, WebGPU, SDL 2 and 3, GLFW, freeglut,
Allegro 5, the Objective-C runtime and AppKit, Metal, and the Android NDK.
Applications rarely need them; they are public so that an application can
share a device or a window with a backend. Their struct layouts and constants
are verified against the system headers by the test suite.

<!-- FNS:BEGIN vangui/src/backends/sys/mod.rs vangui/src/backends/sys/win32.rs vangui/src/backends/sys/d3d.rs vangui/src/backends/sys/d3d9.rs vangui/src/backends/sys/d3d10.rs vangui/src/backends/sys/d3d11.rs vangui/src/backends/sys/d3d12.rs vangui/src/backends/sys/mf.rs vangui/src/backends/sys/dxgi.rs vangui/src/backends/sys/vulkan.rs vangui/src/backends/sys/webgpu.rs vangui/src/backends/sys/sdl2.rs vangui/src/backends/sys/sdl3.rs vangui/src/backends/sys/glfw.rs vangui/src/backends/sys/glut.rs vangui/src/backends/sys/allegro5.rs vangui/src/backends/sys/objc.rs vangui/src/backends/sys/appkit.rs vangui/src/backends/sys/metal.rs vangui/src/backends/sys/android.rs -->

<details><summary>Reference: all 480 functions</summary>

**`vangui::backends::sys`** · `Library`

| Function | What it does |
|---|---|
| `fn open_any(names: &[&str]) -> Option<Library>` | Opens the first library of `names` that loads. |
| `fn open(name: &str) -> Option<Library>` | Opens a library by file name (searched the OS way). |
| `fn loaded(name: &str) -> Option<LibraryRef>` | A library already loaded in the process (not freed on drop). |
| `fn symbol(symbol: &str) -> VoidPtr` | The address of `symbol`, or null. |
| `unsafe fn get<F: Copy>(symbol: &str) -> Option<F>` | The function `symbol` as a typed function pointer. |
| `fn raw() -> VoidPtr` |  |
| `fn keep_loaded()` | Never unload the library (not even when this value drops): for libraries whose worker threads can outlive every object the application released (wg... |

**`vangui::backends::sys`** · `LibraryRef`

| Function | What it does |
|---|---|
| `fn symbol(symbol: &str) -> VoidPtr` |  |
| `unsafe fn get<F: Copy>(symbol: &str) -> Option<F>` | # Safety As `Library::get`. |

**`vangui::backends::sys`**

| Function | What it does |
|---|---|
| `fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void` |  |
| `fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void` |  |
| `fn dlclose(handle: *mut c_void) -> c_int` |  |
| `fn wide(s: &str) -> Vec<u16>` | UTF-16, NUL-terminated (for the W functions of Win32). |
| `fn cstr(s: &str) -> std::ffi::CString` | A NUL-terminated C string (interior NULs cut the string). |
| `unsafe fn from_cstr(p: *const core::ffi::c_char) -> String` | A C string from a pointer (empty for null; invalid UTF-8 replaced). |
| `fn succeeded(hr: HRESULT) -> bool` |  |
| `fn failed(hr: HRESULT) -> bool` |  |
| `fn out_ptr(p: &mut VoidPtr) -> *mut VoidPtr` | A raw out-pointer for COM creation functions. |
| `unsafe fn release(p: &mut VoidPtr)` | Releases an optional raw COM pointer and nulls it. |

**`vangui::backends::sys`** · `GUID`

| Function | What it does |
|---|---|
| `const fn new(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> GUID` |  |

**`vangui::backends::sys`** · `ComPtr`

| Function | What it does |
|---|---|
| `unsafe fn from_raw(p: VoidPtr) -> Option<ComPtr>` | Takes ownership of one reference (null gives None). |
| `unsafe fn from_borrowed(p: VoidPtr) -> Option<ComPtr>` | Wraps a borrowed pointer, adding a reference. |
| `fn as_ptr() -> VoidPtr` |  |
| `fn into_raw() -> VoidPtr` | Gives the reference back to the caller. |
| `fn cast(iid: &GUID) -> Option<ComPtr>` | `QueryInterface` for `iid`. |

**`vangui::backends::sys::win32`**

| Function | What it does |
|---|---|
| `fn GetModuleHandleW(name: LPCWSTR) -> HMODULE` |  |
| `fn LoadLibraryW(name: LPCWSTR) -> HMODULE` |  |
| `fn GetProcAddress(module: HMODULE, name: *const c_char) -> *mut c_void` |  |
| `fn FreeLibrary(module: HMODULE) -> BOOL` |  |
| `fn GetLastError() -> DWORD` |  |
| `fn QueryPerformanceCounter(count: *mut i64) -> BOOL` |  |
| `fn QueryPerformanceFrequency(freq: *mut i64) -> BOOL` |  |
| `fn GlobalAlloc(flags: UINT, bytes: usize) -> HGLOBAL` |  |
| `fn GlobalLock(mem: HGLOBAL) -> *mut c_void` |  |
| `fn GlobalUnlock(mem: HGLOBAL) -> BOOL` |  |
| `fn GlobalFree(mem: HGLOBAL) -> HGLOBAL` |  |
| `fn MultiByteToWideChar(cp: UINT, flags: DWORD, src: *const c_char, src_len: c_int, dst: LPWSTR, dst_len: c_int) -> c_int` |  |
| `fn WideCharToMultiByte(cp: UINT, flags: DWORD, src: LPCWSTR, src_len: c_int, dst: *mut c_char, dst_len: c_int, default_char: *const c_char, used_default: *mut BOOL) -> c_int` |  |
| `fn CreateEventW(attrs: *mut c_void, manual_reset: BOOL, initial: BOOL, name: LPCWSTR) -> HANDLE` |  |
| `fn SetEvent(event: HANDLE) -> BOOL` |  |
| `fn CloseHandle(h: HANDLE) -> BOOL` |  |
| `fn WaitForSingleObject(h: HANDLE, ms: DWORD) -> DWORD` |  |
| `fn Sleep(ms: DWORD)` |  |
| `fn RegisterClassExW(wc: *const WNDCLASSEXW) -> ATOM` |  |
| `fn UnregisterClassW(class: LPCWSTR, inst: HINSTANCE) -> BOOL` |  |
| `fn CreateWindowExW(ex_style: DWORD, class: LPCWSTR, name: LPCWSTR, style: DWORD, x: c_int, y: c_int, w: c_int, h: c_int, parent: HWND, menu: HMENU, inst: HINSTANCE, param: *mut c_void) -> HWND` |  |
| `fn DestroyWindow(hwnd: HWND) -> BOOL` |  |
| `fn DefWindowProcW(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT` |  |
| `fn ShowWindow(hwnd: HWND, cmd: c_int) -> BOOL` |  |
| `fn UpdateWindow(hwnd: HWND) -> BOOL` |  |
| `fn PeekMessageW(msg: *mut MSG, hwnd: HWND, min: UINT, max: UINT, remove: UINT) -> BOOL` |  |
| `fn TranslateMessage(msg: *const MSG) -> BOOL` |  |
| `fn DispatchMessageW(msg: *const MSG) -> LRESULT` |  |
| `fn PostQuitMessage(code: c_int)` |  |
| `fn GetClientRect(hwnd: HWND, rect: *mut RECT) -> BOOL` |  |
| `fn AdjustWindowRectEx(rect: *mut RECT, style: DWORD, menu: BOOL, ex_style: DWORD) -> BOOL` |  |
| `fn SetWindowPos(hwnd: HWND, after: HWND, x: c_int, y: c_int, cx: c_int, cy: c_int, flags: UINT) -> BOOL` |  |
| `fn SetWindowTextW(hwnd: HWND, text: LPCWSTR) -> BOOL` |  |
| `fn LoadCursorW(inst: HINSTANCE, name: LPCWSTR) -> HCURSOR` |  |
| `fn SetCursor(cursor: HCURSOR) -> HCURSOR` |  |
| `fn GetCursorPos(pt: *mut POINT) -> BOOL` |  |
| `fn SetCursorPos(x: c_int, y: c_int) -> BOOL` |  |
| `fn ClientToScreen(hwnd: HWND, pt: *mut POINT) -> BOOL` |  |
| `fn ScreenToClient(hwnd: HWND, pt: *mut POINT) -> BOOL` |  |
| `fn WindowFromPoint(pt: POINT) -> HWND` |  |
| `fn SetCapture(hwnd: HWND) -> HWND` |  |
| `fn ReleaseCapture() -> BOOL` |  |
| `fn GetCapture() -> HWND` |  |
| `fn TrackMouseEvent(tme: *mut TRACKMOUSEEVENT) -> BOOL` |  |
| `fn GetKeyState(vk: c_int) -> SHORT` |  |
| `fn MapVirtualKeyW(code: UINT, map_type: UINT) -> UINT` |  |
| `fn OpenClipboard(hwnd: HWND) -> BOOL` |  |
| `fn CloseClipboard() -> BOOL` |  |
| `fn EmptyClipboard() -> BOOL` |  |
| `fn GetClipboardData(format: UINT) -> HANDLE` |  |
| `fn SetClipboardData(format: UINT, mem: HANDLE) -> HANDLE` |  |
| `fn SetWindowLongPtrW(hwnd: HWND, index: c_int, value: isize) -> isize` |  |
| `fn GetWindowLongPtrW(hwnd: HWND, index: c_int) -> isize` |  |
| `fn SetWindowLongW(hwnd: HWND, index: c_int, value: LONG) -> LONG` |  |
| `fn GetDC(hwnd: HWND) -> HDC` |  |
| `fn ReleaseDC(hwnd: HWND, dc: HDC) -> c_int` |  |
| `fn BringWindowToTop(hwnd: HWND) -> BOOL` |  |
| `fn SetForegroundWindow(hwnd: HWND) -> BOOL` |  |
| `fn SetFocus(hwnd: HWND) -> HWND` |  |
| `fn GetForegroundWindow() -> HWND` |  |
| `fn IsIconic(hwnd: HWND) -> BOOL` |  |
| `fn IsWindow(hwnd: HWND) -> BOOL` |  |
| `fn SetLayeredWindowAttributes(hwnd: HWND, key: DWORD, alpha: BYTE, flags: DWORD) -> BOOL` |  |
| `fn EnumDisplayMonitors(dc: HDC, clip: *const RECT, proc_: MONITORENUMPROC, data: LPARAM) -> BOOL` |  |
| `fn GetMonitorInfoW(mon: HMONITOR, info: *mut MONITORINFO) -> BOOL` |  |
| `fn MessageBoxW(hwnd: HWND, text: LPCWSTR, caption: LPCWSTR, kind: UINT) -> c_int` |  |
| `fn ChoosePixelFormat(dc: HDC, pfd: *const PIXELFORMATDESCRIPTOR) -> c_int` |  |
| `fn SetPixelFormat(dc: HDC, format: c_int, pfd: *const PIXELFORMATDESCRIPTOR) -> BOOL` |  |
| `fn GetPixelFormat(dc: HDC) -> c_int` |  |
| `fn DescribePixelFormat(dc: HDC, format: c_int, bytes: UINT, pfd: *mut PIXELFORMATDESCRIPTOR) -> c_int` |  |
| `fn SwapBuffers(dc: HDC) -> BOOL` |  |
| `fn waveOutOpen(out: *mut HWAVEOUT, device: UINT, fmt: *const WAVEFORMATEX, callback: usize, instance: usize, flags: DWORD) -> MMRESULT` |  |
| `fn waveOutPrepareHeader(out: HWAVEOUT, hdr: *mut WAVEHDR, size: UINT) -> MMRESULT` |  |
| `fn waveOutUnprepareHeader(out: HWAVEOUT, hdr: *mut WAVEHDR, size: UINT) -> MMRESULT` |  |
| `fn waveOutWrite(out: HWAVEOUT, hdr: *mut WAVEHDR, size: UINT) -> MMRESULT` |  |
| `fn waveOutReset(out: HWAVEOUT) -> MMRESULT` |  |
| `fn waveOutClose(out: HWAVEOUT) -> MMRESULT` |  |
| `fn wglCreateContext(dc: HDC) -> HGLRC` |  |
| `fn wglDeleteContext(rc: HGLRC) -> BOOL` |  |
| `fn wglMakeCurrent(dc: HDC, rc: HGLRC) -> BOOL` |  |
| `fn wglGetCurrentContext() -> HGLRC` |  |
| `fn wglGetCurrentDC() -> HDC` |  |
| `fn wglGetProcAddress(name: *const c_char) -> *mut c_void` |  |
| `fn loword(v: usize) -> u16` |  |
| `fn hiword(v: usize) -> u16` |  |
| `fn get_x_lparam(lp: LPARAM) -> i32` |  |
| `fn get_y_lparam(lp: LPARAM) -> i32` |  |
| `fn get_wheel_delta_wparam(wp: WPARAM) -> i16` |  |
| `fn get_xbutton_wparam(wp: WPARAM) -> u16` |  |
| `fn instance() -> HINSTANCE` | The module handle of the executable. |
| `fn to_wide(s: &str) -> Vec<u16>` | UTF-8 → UTF-16 with a terminating NUL. |
| `fn from_wide(w: &[u16]) -> String` | UTF-16 (NUL-terminated or not) → UTF-8 (lossy). |

**`vangui::backends::sys::d3d`**

| Function | What it does |
|---|---|
| `fn D3DCompile(src: *const c_void, src_size: usize, source_name: *const c_char, defines: *const D3D_SHADER_MACRO, include: VoidPtr, entry: *const c_char, target: *const c_char, flags1: u32, flags2: u32, code: *mut VoidPtr, errors: *mut VoidPtr) -> HRESULT` |  |
| `fn compile(source: &str, name: &str, entry: &str, profile: &str) -> Result<Blob, String>` | Compiles HLSL `source` (`entry`, `profile`) at optimization level 3; the error text on failure. |
| `fn compile_with(source: &str, name: Option<&str>, entry: &str, profile: &str, flags: u32) -> Result<Blob, String>` | `compile` with the compile `flags` and an optional source name, for C++ callers that pass their own flags (0 = the default optimization level) or n... |

**`vangui::backends::sys::d3d`** · `Blob`

| Function | What it does |
|---|---|
| `fn bytes() -> &[u8]` |  |

**`vangui::backends::sys::d3d9`**

| Function | What it does |
|---|---|
| `const fn make_d3dhresult(code: u32) -> HRESULT` | `MAKE_D3DHRESULT(code)`: facility 0x876, severity error. |
| `const fn d3dcolor_argb(a: u32, r: u32, g: u32, b: u32) -> D3DCOLOR` | `D3DCOLOR_ARGB`. |
| `fn Direct3DCreate9(sdk_version: u32) -> VoidPtr` | Returns a new `IDirect3D9*` (null on failure). |
| `unsafe fn texture_lock_rect(tex: P, level: u32, out: &mut D3DLOCKED_RECT, flags: u32) -> HRESULT` | `IDirect3DTexture9::LockRect` over the whole level. |
| `unsafe fn texture_unlock_rect(tex: P, level: u32) -> HRESULT` | `IDirect3DTexture9::UnlockRect`. |
| `unsafe fn texture_get_surface_level(tex: P, level: u32, out: *mut P) -> HRESULT` | `IDirect3DTexture9::GetSurfaceLevel` (new reference). |
| `unsafe fn vertex_buffer_lock(vb: P, offset: u32, size: u32, out: *mut P, flags: u32) -> HRESULT` | `IDirect3DVertexBuffer9::Lock`. |
| `unsafe fn vertex_buffer_unlock(vb: P) -> HRESULT` | `IDirect3DVertexBuffer9::Unlock`. |
| `unsafe fn index_buffer_lock(ib: P, offset: u32, size: u32, out: *mut P, flags: u32) -> HRESULT` | `IDirect3DIndexBuffer9::Lock`. |
| `unsafe fn index_buffer_unlock(ib: P) -> HRESULT` | `IDirect3DIndexBuffer9::Unlock`. |
| `unsafe fn surface_lock_rect(surface: P, out: &mut D3DLOCKED_RECT, rect: *const RECT, flags: u32) -> HRESULT` | `IDirect3DSurface9::LockRect` (whole surface when `rect` is null). |
| `unsafe fn surface_unlock_rect(surface: P) -> HRESULT` | `IDirect3DSurface9::UnlockRect`. |
| `unsafe fn surface_get_desc(surface: P, out: &mut D3DSURFACE_DESC) -> HRESULT` | `IDirect3DSurface9::GetDesc`. |
| `unsafe fn state_block_capture(sb: P) -> HRESULT` | `IDirect3DStateBlock9::Capture`. |
| `unsafe fn state_block_apply(sb: P) -> HRESULT` | `IDirect3DStateBlock9::Apply`. |
| `unsafe fn swap_chain_get_back_buffer(sc: P, index: u32, kind: u32, out: *mut P) -> HRESULT` | `IDirect3DSwapChain9::GetBackBuffer` (new reference). |
| `unsafe fn swap_chain_present(sc: P, flags: u32) -> HRESULT` | `IDirect3DSwapChain9::Present` of the whole back buffer. |

**`vangui::backends::sys::d3d9`** · `Direct3D9`

| Function | What it does |
|---|---|
| `unsafe fn check_device_format(adapter: u32, dev_type: u32, adapter_format: D3DFORMAT, usage: u32, rtype: u32, check_format: D3DFORMAT) -> HRESULT` |  |
| `unsafe fn create_device(adapter: u32, dev_type: u32, focus: HWND, flags: u32, pp: &mut D3DPRESENT_PARAMETERS, out: *mut P) -> HRESULT` |  |

**`vangui::backends::sys::d3d9`** · `Device`

| Function | What it does |
|---|---|
| `unsafe fn add_ref() -> u32` |  |
| `unsafe fn release() -> u32` |  |
| `unsafe fn get_back_buffer(swap_chain: u32, index: u32, kind: u32, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_offscreen_plain_surface(w: u32, h: u32, format: D3DFORMAT, pool: u32, out: *mut P) -> HRESULT` |  |
| `unsafe fn get_render_target_data(render_target: P, dst: P) -> HRESULT` |  |
| `unsafe fn get_render_state(state: u32, value: &mut u32) -> HRESULT` |  |
| `unsafe fn test_cooperative_level() -> HRESULT` |  |
| `unsafe fn get_direct3d(out: *mut P) -> HRESULT` |  |
| `unsafe fn get_device_caps(caps: &mut D3DCAPS9) -> HRESULT` |  |
| `unsafe fn get_display_mode(swap_chain: u32, mode: &mut D3DDISPLAYMODE) -> HRESULT` |  |
| `unsafe fn get_creation_parameters(p: &mut D3DDEVICE_CREATION_PARAMETERS) -> HRESULT` |  |
| `unsafe fn create_additional_swap_chain(pp: &mut D3DPRESENT_PARAMETERS, out: *mut P) -> HRESULT` |  |
| `unsafe fn reset(pp: &mut D3DPRESENT_PARAMETERS) -> HRESULT` |  |
| `unsafe fn present() -> HRESULT` |  |
| `unsafe fn create_texture(w: u32, h: u32, levels: u32, usage: u32, format: D3DFORMAT, pool: u32, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_vertex_buffer(length: u32, usage: u32, fvf: u32, pool: u32, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_index_buffer(length: u32, usage: u32, format: D3DFORMAT, pool: u32, out: *mut P) -> HRESULT` |  |
| `unsafe fn stretch_rect(src: P, src_rect: *const RECT, dst: P, dst_rect: *const RECT, filter: u32) -> HRESULT` |  |
| `unsafe fn set_render_target(index: u32, surface: P) -> HRESULT` |  |
| `unsafe fn get_render_target(index: u32, out: *mut P) -> HRESULT` |  |
| `unsafe fn set_depth_stencil_surface(surface: P) -> HRESULT` |  |
| `unsafe fn get_depth_stencil_surface(out: *mut P) -> HRESULT` |  |
| `unsafe fn begin_scene() -> HRESULT` |  |
| `unsafe fn end_scene() -> HRESULT` |  |
| `unsafe fn clear(flags: u32, color: D3DCOLOR, z: f32, stencil: u32) -> HRESULT` |  |
| `unsafe fn set_transform(state: u32, m: &D3DMATRIX) -> HRESULT` |  |
| `unsafe fn get_transform(state: u32, m: &mut D3DMATRIX) -> HRESULT` |  |
| `unsafe fn set_viewport(vp: &D3DVIEWPORT9) -> HRESULT` |  |
| `unsafe fn set_render_state(state: u32, value: u32) -> HRESULT` |  |
| `unsafe fn create_state_block(kind: u32, out: *mut P) -> HRESULT` |  |
| `unsafe fn set_texture(stage: u32, tex: P) -> HRESULT` |  |
| `unsafe fn set_texture_stage_state(stage: u32, kind: u32, value: u32) -> HRESULT` |  |
| `unsafe fn set_sampler_state(sampler: u32, kind: u32, value: u32) -> HRESULT` |  |
| `unsafe fn set_scissor_rect(r: &RECT) -> HRESULT` |  |
| `unsafe fn draw_indexed_primitive(kind: u32, base_vertex: i32, min_vertex: u32, num_vertices: u32, start_index: u32, prim_count: u32) -> HRESULT` |  |
| `unsafe fn draw_primitive_up(kind: u32, prim_count: u32, data: *const c_void, stride: u32) -> HRESULT` |  |
| `unsafe fn set_fvf(fvf: u32) -> HRESULT` |  |
| `unsafe fn set_vertex_shader(s: P) -> HRESULT` |  |
| `unsafe fn set_pixel_shader(s: P) -> HRESULT` |  |
| `unsafe fn set_stream_source(stream: u32, vb: P, offset: u32, stride: u32) -> HRESULT` |  |
| `unsafe fn set_indices(ib: P) -> HRESULT` |  |

**`vangui::backends::sys::d3d10`**

| Function | What it does |
|---|---|
| `fn D3D10CreateDevice(adapter: VoidPtr, driver_type: u32, software: HMODULE, flags: u32, sdk_version: u32, device: *mut VoidPtr) -> HRESULT` |  |
| `fn D3D10CreateDeviceAndSwapChain(adapter: VoidPtr, driver_type: u32, software: HMODULE, flags: u32, sdk_version: u32, swap_desc: *const DXGI_SWAP_CHAIN_DESC, swap_chain: *mut VoidPtr, device: *mut VoidPtr) -> HRESULT` |  |
| `unsafe fn texture2d_map(tex: P, sub: u32, kind: u32, flags: u32, out: &mut D3D10_MAPPED_TEXTURE2D) -> HRESULT` | `ID3D10Texture2D::Map`. |
| `unsafe fn texture2d_unmap(tex: P, sub: u32)` | `ID3D10Texture2D::Unmap`. |
| `unsafe fn buffer_map(b: P, kind: u32, out: &mut P) -> HRESULT` | `ID3D10Buffer::Map`. |
| `unsafe fn buffer_unmap(b: P)` | `ID3D10Buffer::Unmap`. |
| `unsafe fn view_get_resource(view: P) -> P` | `ID3D10View::GetResource` (new reference). |
| `unsafe fn rtv_get_desc(rtv: P) -> D3D10_RENDER_TARGET_VIEW_DESC` | `ID3D10RenderTargetView::GetDesc`. |
| `unsafe fn texture2d_get_desc(tex: P) -> D3D10_TEXTURE2D_DESC` | `ID3D10Texture2D::GetDesc`. |

**`vangui::backends::sys::d3d10`** · `Device`

| Function | What it does |
|---|---|
| `unsafe fn vs_set_constant_buffers(slot: u32, b: &[P])` |  |
| `unsafe fn ps_set_shader_resources(slot: u32, v: &[P])` |  |
| `unsafe fn ps_set_shader(s: P)` |  |
| `unsafe fn ps_set_samplers(slot: u32, s: &[P])` |  |
| `unsafe fn vs_set_shader(s: P)` |  |
| `unsafe fn draw_indexed(count: u32, start: u32, base: i32)` |  |
| `unsafe fn draw(count: u32, start: u32)` |  |
| `unsafe fn ps_set_constant_buffers(slot: u32, b: &[P])` |  |
| `unsafe fn ia_set_input_layout(l: P)` |  |
| `unsafe fn ia_set_vertex_buffers(slot: u32, b: &[P], strides: &[u32], offsets: &[u32])` |  |
| `unsafe fn ia_set_index_buffer(b: P, format: DXGI_FORMAT, offset: u32)` |  |
| `unsafe fn gs_set_shader(s: P)` |  |
| `unsafe fn ia_set_primitive_topology(t: u32)` |  |
| `unsafe fn om_set_render_targets(rtvs: &[P], dsv: P)` |  |
| `unsafe fn om_set_blend_state(s: P, factor: &[f32; 4], mask: u32)` |  |
| `unsafe fn om_set_depth_stencil_state(s: P, r: u32)` |  |
| `unsafe fn rs_set_state(s: P)` |  |
| `unsafe fn rs_set_viewports(v: &[D3D10_VIEWPORT])` |  |
| `unsafe fn rs_set_scissor_rects(r: &[D3D10_RECT])` |  |
| `unsafe fn copy_subresource_region(dst: P, dst_sub: u32, x: u32, y: u32, z: u32, src: P, src_sub: u32, b: &D3D10_BOX)` |  |
| `unsafe fn clear_render_target_view(rtv: P, color: &[f32; 4])` |  |
| `unsafe fn resolve_subresource(dst: P, dst_sub: u32, src: P, src_sub: u32, format: DXGI_FORMAT)` |  |
| `unsafe fn ps_get_shader_resources(slot: u32, out: &mut P)` |  |
| `unsafe fn ps_get_shader(out: &mut P)` |  |
| `unsafe fn ps_get_samplers(slot: u32, out: &mut P)` |  |
| `unsafe fn vs_get_shader(out: &mut P)` |  |
| `unsafe fn ps_get_constant_buffers(slot: u32, out: &mut P)` |  |
| `unsafe fn ia_get_input_layout(out: &mut P)` |  |
| `unsafe fn ia_get_vertex_buffers(slot: u32, b: &mut P, stride: &mut u32, offset: &mut u32)` |  |
| `unsafe fn ia_get_index_buffer(b: &mut P, format: &mut u32, offset: &mut u32)` |  |
| `unsafe fn vs_get_constant_buffers(slot: u32, out: &mut P)` |  |
| `unsafe fn gs_get_shader(out: &mut P)` |  |
| `unsafe fn ia_get_primitive_topology(out: &mut u32)` |  |
| `unsafe fn om_get_render_targets(rtv: &mut P, dsv: &mut P)` |  |
| `unsafe fn om_get_blend_state(s: &mut P, factor: &mut [f32; 4], mask: &mut u32)` |  |
| `unsafe fn om_get_depth_stencil_state(s: &mut P, r: &mut u32)` |  |
| `unsafe fn rs_get_state(out: &mut P)` |  |
| `unsafe fn rs_get_viewports(n: &mut u32, out: *mut D3D10_VIEWPORT)` |  |
| `unsafe fn rs_get_scissor_rects(n: &mut u32, out: *mut D3D10_RECT)` |  |
| `unsafe fn create_buffer(d: &D3D10_BUFFER_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_texture_2d(d: &D3D10_TEXTURE2D_DESC, init: Option<&D3D10_SUBRESOURCE_DATA>, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_shader_resource_view(res: P, d: Option<&D3D10_SHADER_RESOURCE_VIEW_DESC>, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_render_target_view(res: P, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_input_layout(e: &[D3D10_INPUT_ELEMENT_DESC], code: &[u8], out: *mut P) -> HRESULT` |  |
| `unsafe fn create_vertex_shader(code: &[u8], out: *mut P) -> HRESULT` |  |
| `unsafe fn create_pixel_shader(code: &[u8], out: *mut P) -> HRESULT` |  |
| `unsafe fn create_blend_state(d: &D3D10_BLEND_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_depth_stencil_state(d: &D3D10_DEPTH_STENCIL_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_rasterizer_state(d: &D3D10_RASTERIZER_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_sampler_state(d: &D3D10_SAMPLER_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn query_interface(iid: &GUID, out: *mut P) -> HRESULT` |  |
| `unsafe fn copy_resource(dst: P, src: P)` |  |
| `unsafe fn clear_state()` |  |
| `unsafe fn flush()` |  |

**`vangui::backends::sys::d3d11`**

| Function | What it does |
|---|---|
| `fn D3D11CreateDeviceAndSwapChain(adapter: VoidPtr, driver_type: u32, software: HMODULE, flags: u32, levels: *const u32, num_levels: u32, sdk_version: u32, swap_desc: *const DXGI_SWAP_CHAIN_DESC, swap_chain: *mut VoidPtr, device: *mut VoidPtr, level: *mut u32, context: *mut VoidPtr) -> HRESULT` |  |
| `fn D3D11CreateDevice(adapter: VoidPtr, driver_type: u32, software: HMODULE, flags: u32, levels: *const u32, num_levels: u32, sdk_version: u32, device: *mut VoidPtr, level: *mut u32, context: *mut VoidPtr) -> HRESULT` |  |
| `unsafe fn view_get_resource(view: P) -> P` | `ID3D11View::GetResource` (new reference). |
| `unsafe fn rtv_get_desc(rtv: P) -> D3D11_RENDER_TARGET_VIEW_DESC` | `ID3D11RenderTargetView::GetDesc`. |
| `unsafe fn texture2d_get_desc(tex: P) -> D3D11_TEXTURE2D_DESC` | `ID3D11Texture2D::GetDesc`. |

**`vangui::backends::sys::d3d11`** · `Device`

| Function | What it does |
|---|---|
| `unsafe fn create_buffer(d: &D3D11_BUFFER_DESC, init: Option<&D3D11_SUBRESOURCE_DATA>, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_texture_2d(d: &D3D11_TEXTURE2D_DESC, init: Option<&D3D11_SUBRESOURCE_DATA>, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_shader_resource_view(res: P, d: Option<&D3D11_SHADER_RESOURCE_VIEW_DESC>, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_render_target_view(res: P, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_input_layout(e: &[D3D11_INPUT_ELEMENT_DESC], code: &[u8], out: *mut P) -> HRESULT` |  |
| `unsafe fn create_vertex_shader(code: &[u8], out: *mut P) -> HRESULT` |  |
| `unsafe fn create_pixel_shader(code: &[u8], out: *mut P) -> HRESULT` |  |
| `unsafe fn create_blend_state(d: &D3D11_BLEND_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_depth_stencil_state(d: &D3D11_DEPTH_STENCIL_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_rasterizer_state(d: &D3D11_RASTERIZER_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_sampler_state(d: &D3D11_SAMPLER_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn query_interface(iid: &GUID, out: *mut P) -> HRESULT` |  |

**`vangui::backends::sys::d3d11`** · `DeviceContext`

| Function | What it does |
|---|---|
| `unsafe fn ps_set_shader_resources(slot: u32, views: &[P])` |  |
| `unsafe fn ps_set_shader(ps: P)` |  |
| `unsafe fn ps_set_samplers(slot: u32, s: &[P])` |  |
| `unsafe fn vs_set_shader(vs: P)` |  |
| `unsafe fn draw_indexed(count: u32, start: u32, base: i32)` |  |
| `unsafe fn draw(count: u32, start: u32)` |  |
| `unsafe fn map(res: P, sub: u32, kind: u32, flags: u32, out: &mut D3D11_MAPPED_SUBRESOURCE) -> HRESULT` |  |
| `unsafe fn unmap(res: P, sub: u32)` |  |
| `unsafe fn ps_set_constant_buffers(slot: u32, b: &[P])` |  |
| `unsafe fn ia_set_input_layout(l: P)` |  |
| `unsafe fn ia_set_vertex_buffers(slot: u32, b: &[P], strides: &[u32], offsets: &[u32])` |  |
| `unsafe fn ia_set_index_buffer(b: P, format: DXGI_FORMAT, offset: u32)` |  |
| `unsafe fn gs_set_shader(s: P)` |  |
| `unsafe fn ia_set_primitive_topology(t: u32)` |  |
| `unsafe fn vs_set_constant_buffers(slot: u32, b: &[P])` |  |
| `unsafe fn om_set_render_targets(rtvs: &[P], dsv: P)` |  |
| `unsafe fn om_set_blend_state(s: P, factor: Option<&[f32; 4]>, mask: u32)` |  |
| `unsafe fn om_set_depth_stencil_state(s: P, stencil_ref: u32)` |  |
| `unsafe fn rs_set_state(s: P)` |  |
| `unsafe fn rs_set_viewports(v: &[D3D11_VIEWPORT])` |  |
| `unsafe fn rs_set_scissor_rects(r: &[D3D11_RECT])` |  |
| `unsafe fn copy_subresource_region(dst: P, dst_sub: u32, x: u32, y: u32, z: u32, src: P, src_sub: u32, b: &D3D11_BOX)` |  |
| `unsafe fn clear_render_target_view(rtv: P, color: &[f32; 4])` |  |
| `unsafe fn resolve_subresource(dst: P, dst_sub: u32, src: P, src_sub: u32, format: DXGI_FORMAT)` |  |
| `unsafe fn hs_set_shader(s: P)` |  |
| `unsafe fn ds_set_shader(s: P)` |  |
| `unsafe fn ps_get_shader_resources(slot: u32, out: &mut [P])` |  |
| `unsafe fn ps_get_shader(out: &mut P)` |  |
| `unsafe fn ps_get_samplers(slot: u32, out: &mut [P])` |  |
| `unsafe fn vs_get_shader(out: &mut P)` |  |
| `unsafe fn vs_get_constant_buffers(slot: u32, out: &mut [P])` |  |
| `unsafe fn ia_get_input_layout(out: &mut P)` |  |
| `unsafe fn ia_get_vertex_buffers(slot: u32, b: &mut P, stride: &mut u32, offset: &mut u32)` |  |
| `unsafe fn ia_get_index_buffer(b: &mut P, format: &mut u32, offset: &mut u32)` |  |
| `unsafe fn gs_get_shader(out: &mut P)` |  |
| `unsafe fn ia_get_primitive_topology(out: &mut u32)` |  |
| `unsafe fn om_get_render_targets(rtv: &mut P, dsv: &mut P)` |  |
| `unsafe fn om_get_blend_state(s: &mut P, factor: &mut [f32; 4], mask: &mut u32)` |  |
| `unsafe fn om_get_depth_stencil_state(s: &mut P, stencil_ref: &mut u32)` |  |
| `unsafe fn rs_get_state(out: &mut P)` |  |
| `unsafe fn rs_get_viewports(n: &mut u32, out: *mut D3D11_VIEWPORT)` |  |
| `unsafe fn rs_get_scissor_rects(n: &mut u32, out: *mut D3D11_RECT)` |  |
| `unsafe fn copy_resource(dst: P, src: P)` |  |
| `unsafe fn clear_state()` |  |
| `unsafe fn flush()` |  |

**`vangui::backends::sys::d3d12`** · `D3D12_TEXTURE_COPY_LOCATION`

| Function | What it does |
|---|---|
| `fn subresource(resource: VoidPtr, index: u32) -> Self` | Subresource `index` of `resource`. |
| `fn placed(resource: VoidPtr, footprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT) -> Self` | A buffer `resource` laid out as `footprint`. |

**`vangui::backends::sys::d3d12`** · `D3D12_RESOURCE_BARRIER`

| Function | What it does |
|---|---|
| `fn transition(resource: VoidPtr, before: u32, after: u32) -> Self` | Every subresource of `resource` from `before` to `after`. |

**`vangui::backends::sys::d3d12`** · `D3D12_ROOT_PARAMETER`

| Function | What it does |
|---|---|
| `fn constants(register: u32, count: u32, visibility: u32) -> Self` | `count` 32-bit root constants at register b`register` (space 0). |
| `fn table(ranges: &[D3D12_DESCRIPTOR_RANGE], visibility: u32) -> Self` | A descriptor table of `ranges` (which must outlive the serialization). |

**`vangui::backends::sys::d3d12`** · `D3D12_SHADER_BYTECODE`

| Function | What it does |
|---|---|
| `fn of(code: &[u8]) -> Self` | Borrows compiled shader bytes (which must outlive the pipeline creation). |

**`vangui::backends::sys::d3d12`** · `D3D12_SHADER_RESOURCE_VIEW_DESC`

| Function | What it does |
|---|---|
| `fn texture2d(format: DXGI_FORMAT, mip_levels: u32) -> Self` | A 2D texture view of `mip_levels` levels, default component mapping. |

**`vangui::backends::sys::d3d12`**

| Function | What it does |
|---|---|
| `fn D3D12CreateDevice(adapter: VoidPtr, minimum_feature_level: u32, riid: *const GUID, device: *mut VoidPtr) -> HRESULT` |  |
| `fn D3D12SerializeRootSignature(desc: *const D3D12_ROOT_SIGNATURE_DESC, version: u32, blob: *mut VoidPtr, error_blob: *mut VoidPtr) -> HRESULT` |  |
| `fn D3D12GetDebugInterface(riid: *const GUID, debug: *mut VoidPtr) -> HRESULT` |  |
| `unsafe fn command_allocator_reset(allocator: P) -> HRESULT` | `ID3D12CommandAllocator::Reset`. |
| `unsafe fn resource_map(resource: P, subresource: u32, read_range: Option<&D3D12_RANGE>, out: *mut *mut c_void) -> HRESULT` | `ID3D12Resource::Map` (`read_range` None: the whole resource may be read). |
| `unsafe fn resource_unmap(resource: P, subresource: u32, written_range: Option<&D3D12_RANGE>)` | `ID3D12Resource::Unmap` (`written_range` None: all of it may have been written). |
| `unsafe fn resource_get_desc(resource: P) -> D3D12_RESOURCE_DESC` | `ID3D12Resource::GetDesc` (structure result through the hidden pointer). |
| `unsafe fn resource_gpu_virtual_address(resource: P) -> u64` | `ID3D12Resource::GetGPUVirtualAddress`. |
| `unsafe fn heap_cpu_start(h: P) -> D3D12_CPU_DESCRIPTOR_HANDLE` | `ID3D12DescriptorHeap::GetCPUDescriptorHandleForHeapStart`. |
| `unsafe fn heap_gpu_start(h: P) -> D3D12_GPU_DESCRIPTOR_HANDLE` | `ID3D12DescriptorHeap::GetGPUDescriptorHandleForHeapStart`. |
| `unsafe fn fence_completed_value(f: P) -> u64` | `ID3D12Fence::GetCompletedValue`. |
| `unsafe fn fence_set_event_on_completion(f: P, value: u64, event: HANDLE) -> HRESULT` | `ID3D12Fence::SetEventOnCompletion`. |
| `unsafe fn debug_enable_debug_layer(debug: P)` | `ID3D12Debug::EnableDebugLayer` (affects devices created afterwards). |
| `unsafe fn info_queue_take_messages(queue: P) -> Vec<(u32, u32, String)>` | The messages stored in an `ID3D12InfoQueue` as (severity, message id, text), oldest first; the queue is cleared. |

**`vangui::backends::sys::d3d12`** · `Device`

| Function | What it does |
|---|---|
| `unsafe fn create_command_queue(d: &D3D12_COMMAND_QUEUE_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_command_allocator(kind: u32, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_graphics_pipeline_state(d: &D3D12_GRAPHICS_PIPELINE_STATE_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_command_list(node_mask: u32, kind: u32, allocator: P, initial: P, out: *mut P) -> HRESULT` | An `ID3D12GraphicsCommandList`, open for recording. |
| `unsafe fn create_descriptor_heap(d: &D3D12_DESCRIPTOR_HEAP_DESC, out: *mut P) -> HRESULT` |  |
| `unsafe fn get_descriptor_handle_increment_size(kind: u32) -> u32` |  |
| `unsafe fn create_root_signature(node_mask: u32, blob: &[u8], out: *mut P) -> HRESULT` |  |
| `unsafe fn create_shader_resource_view(resource: P, d: Option<&D3D12_SHADER_RESOURCE_VIEW_DESC>, dest: D3D12_CPU_DESCRIPTOR_HANDLE)` |  |
| `unsafe fn create_render_target_view(resource: P, dest: D3D12_CPU_DESCRIPTOR_HANDLE)` | A render-target view of the resource's own format (no view description). |
| `unsafe fn create_committed_resource(heap_props: &D3D12_HEAP_PROPERTIES, heap_flags: u32, d: &D3D12_RESOURCE_DESC, state: u32, clear: Option<&D3D12_CLEAR_VALUE>, out: *mut P) -> HRESULT` |  |
| `unsafe fn create_fence(initial: u64, flags: u32, out: *mut P) -> HRESULT` |  |
| `unsafe fn get_device_removed_reason() -> HRESULT` |  |
| `unsafe fn get_copyable_footprints(d: &D3D12_RESOURCE_DESC, first: u32, count: u32, base_offset: u64, layouts: *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT, num_rows: *mut u32, row_sizes: *mut u64, total_bytes: *mut u64)` | Any of the out pointers may be null. |

**`vangui::backends::sys::d3d12`** · `GraphicsCommandList`

| Function | What it does |
|---|---|
| `unsafe fn close() -> HRESULT` |  |
| `unsafe fn reset(allocator: P, initial: P) -> HRESULT` |  |
| `unsafe fn draw_instanced(vertices: u32, instances: u32, start_vertex: u32, start_instance: u32)` |  |
| `unsafe fn draw_indexed_instanced(indices: u32, instances: u32, start_index: u32, base_vertex: i32, start_instance: u32)` |  |
| `unsafe fn copy_texture_region(dst: &D3D12_TEXTURE_COPY_LOCATION, x: u32, y: u32, z: u32, src: &D3D12_TEXTURE_COPY_LOCATION, src_box: Option<&D3D12_BOX>)` |  |
| `unsafe fn ia_set_primitive_topology(t: u32)` |  |
| `unsafe fn rs_set_viewports(v: &[D3D12_VIEWPORT])` |  |
| `unsafe fn rs_set_scissor_rects(r: &[D3D12_RECT])` |  |
| `unsafe fn om_set_blend_factor(factor: &[f32; 4])` |  |
| `unsafe fn set_pipeline_state(pso: P)` |  |
| `unsafe fn resource_barrier(b: &[D3D12_RESOURCE_BARRIER])` |  |
| `unsafe fn set_descriptor_heaps(heaps: &[P])` |  |
| `unsafe fn set_graphics_root_signature(rs: P)` |  |
| `unsafe fn set_graphics_root_descriptor_table(index: u32, base: D3D12_GPU_DESCRIPTOR_HANDLE)` |  |
| `unsafe fn set_graphics_root_32bit_constants(index: u32, count: u32, data: *const c_void, dest_offset: u32)` | `count` 32-bit values from `data` into root parameter `index`. |
| `unsafe fn ia_set_index_buffer(v: &D3D12_INDEX_BUFFER_VIEW)` |  |
| `unsafe fn ia_set_vertex_buffers(start_slot: u32, v: &[D3D12_VERTEX_BUFFER_VIEW])` |  |
| `unsafe fn om_set_render_targets(rtvs: &[D3D12_CPU_DESCRIPTOR_HANDLE], single_range: bool, dsv: Option<&D3D12_CPU_DESCRIPTOR_HANDLE>)` |  |
| `unsafe fn clear_render_target_view(rtv: D3D12_CPU_DESCRIPTOR_HANDLE, color: &[f32; 4], rects: &[D3D12_RECT])` |  |

**`vangui::backends::sys::d3d12`** · `CommandQueue`

| Function | What it does |
|---|---|
| `unsafe fn execute_command_lists(lists: &[P])` |  |
| `unsafe fn signal(fence: P, value: u64) -> HRESULT` |  |

**`vangui::backends::sys::mf`**

| Function | What it does |
|---|---|
| `fn mf_api() -> Option<&'static MfApi>` | Media Foundation, or None when this Windows has none. |

**`vangui::backends::sys::dxgi`**

| Function | What it does |
|---|---|
| `fn CreateDXGIFactory(riid: *const GUID, factory: *mut VoidPtr) -> HRESULT` |  |
| `fn CreateDXGIFactory1(riid: *const GUID, factory: *mut VoidPtr) -> HRESULT` |  |
| `unsafe fn swap_chain_present(swap_chain: VoidPtr, sync_interval: u32, flags: u32) -> HRESULT` | `IDXGISwapChain::Present`. |
| `unsafe fn swap_chain_resize_buffers(swap_chain: VoidPtr, count: u32, width: u32, height: u32, format: DXGI_FORMAT, flags: u32) -> HRESULT` | `IDXGISwapChain::ResizeBuffers` (release every reference to the buffers first). |
| `unsafe fn swap_chain_get_buffer(swap_chain: VoidPtr, index: u32, iid: &GUID, out: *mut VoidPtr) -> HRESULT` | `IDXGISwapChain::GetBuffer` (new reference to buffer `index` as `iid`). |

**`vangui::backends::sys::vulkan`** · `VulkanLoader`

| Function | What it does |
|---|---|
| `fn open() -> Option<VulkanLoader>` | Opens the system's Vulkan loader; None when Vulkan is not installed. |
| `fn from_proc_addr(get_instance_proc_addr: PFN_vkGetInstanceProcAddr) -> VulkanLoader` | The application's own `vkGetInstanceProcAddr` (a loader it linked or opened). |
| `unsafe fn proc(instance: VkInstance, name: &str) -> *const c_void` | `vkGetInstanceProcAddr(instance, name)` (null instance: global functions). |
| `fn global_fns() -> Result<VkGlobalFns, i32>` | The global entry points (`vkCreateInstance`, enumeration). |
| `unsafe fn instance_fns(instance: VkInstance) -> Result<VkInstanceFns, i32>` | The instance-level entry points of `instance`. |
| `unsafe fn device_fns(instance_fns: &VkInstanceFns, device: VkDevice) -> Result<VkDeviceFns, i32>` | Device entry points through `vkGetDeviceProcAddr` (direct driver calls). |

**`vangui::backends::sys::vulkan`**

| Function | What it does |
|---|---|
| `fn c_name(bytes: &[c_char]) -> String` | A fixed-size C string field as a Rust string. |

**`vangui::backends::sys::webgpu`** · `WGPUStringView`

| Function | What it does |
|---|---|
| `fn of(s: &'static core::ffi::CStr) -> WGPUStringView` | A view of a static string. |
| `unsafe fn to_string_lossy() -> String` | The text (lossy), or "" for a null view. |

**`vangui::backends::sys::webgpu`** · `WebGpu`

| Function | What it does |
|---|---|
| `fn open() -> Option<Rc<WebGpu>>` | Opens wgpu-native by its usual file names; None when it is not installed. |
| `fn from_library(lib: Library) -> Option<Rc<WebGpu>>` | Uses a library the application opened (Dawn's webgpu_dawn, another path). |

**`vangui::backends::sys::sdl2`** · `Sdl2`

| Function | What it does |
|---|---|
| `fn open() -> Option<Rc<Sdl2>>` | Opens SDL 2 by its usual file names; None when it is not installed (or older than 2.26: an entry point is missing). |
| `fn from_library(lib: Library) -> Option<Rc<Sdl2>>` | Uses a library the application opened (another path or name). |
| `fn error() -> String` | `SDL_GetError()` as a string. |

**`vangui::backends::sys::sdl3`** · `Sdl3`

| Function | What it does |
|---|---|
| `fn open() -> Option<Rc<Sdl3>>` | Opens SDL 3 by its usual file names; None when it is not installed (or too old: an entry point is missing). |
| `fn from_library(lib: Library) -> Option<Rc<Sdl3>>` | Uses a library the application opened (another path or name). |
| `fn error() -> String` | `SDL_GetError()` as a string. |

**`vangui::backends::sys::glfw`** · `Glfw`

| Function | What it does |
|---|---|
| `fn open() -> Option<Rc<Glfw>>` | Opens GLFW by its usual file names; None when it is not installed (or older than 3.3: an entry point is missing). |
| `fn from_library(lib: Library) -> Option<Rc<Glfw>>` | Uses a library the application opened (another path or name). |
| `fn is_3_4_or_later() -> bool` | True for GLFW 3.4 or later (the newer cursor shapes and mouse passthrough). |
| `fn get_proc_address(name: &str) -> *const c_void` | `glfwGetProcAddress` for the current context (an OpenGL renderer's loader). |

**`vangui::backends::sys::glut`** · `Glut`

| Function | What it does |
|---|---|
| `fn open() -> Option<Rc<Glut>>` | Opens freeglut / GLUT by its usual file names; None when it is not installed. |
| `fn from_library(lib: Library) -> Option<Rc<Glut>>` | Uses a library the application opened (another path or name). |
| `fn is_freeglut() -> bool` | True for freeglut (it has the extensions VanGUI uses). |
| `fn library() -> &Library` | The library handle (for symbols beyond these tables). |

**`vangui::backends::sys::allegro5`** · `Allegro5`

| Function | What it does |
|---|---|
| `fn open() -> Option<Rc<Allegro5>>` | Opens Allegro 5.2 by its usual file names; None when it is not installed. |
| `fn from_libraries(core: Library, prim: Library) -> Option<Rc<Allegro5>>` | Uses libraries the application opened. |
| `fn init() -> bool` | `al_init()` (a macro in C: `al_install_system(ALLEGRO_VERSION_INT, atexit)`), with the loaded library's own version and no atexit hook. |
| `unsafe fn free(p: *mut c_void)` | `al_free()` (a macro in C over `al_free_with_context`). |

**`vangui::backends::sys::objc`**

| Function | What it does |
|---|---|
| `fn is_yes(b: BOOL) -> bool` | `BOOL` → `bool`. |
| `fn is_yes(b: BOOL) -> bool` |  |
| `fn to_bool(b: bool) -> BOOL` | `bool` → `BOOL`. |
| `fn objc_getClass(name: *const c_char) -> Class` |  |
| `fn objc_getProtocol(name: *const c_char) -> Protocol` |  |
| `fn sel_registerName(name: *const c_char) -> Sel` |  |
| `fn objc_msgSend()` | Declared without a signature: always called through a cast (`msg_send!`). |
| `fn objc_msgSendSuper()` | `objc_msgSendSuper(struct objc_super*, SEL, ...)`, called through a cast. |
| `fn objc_msgSend_stret()` |  |
| `fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra_bytes: usize) -> Class` |  |
| `fn objc_registerClassPair(cls: Class)` |  |
| `fn class_addMethod(cls: Class, name: Sel, imp: Imp, types: *const c_char) -> BOOL` |  |
| `fn class_addProtocol(cls: Class, protocol: Protocol) -> BOOL` |  |
| `fn class_addIvar(cls: Class, name: *const c_char, size: usize, alignment: u8, types: *const c_char) -> BOOL` |  |
| `fn class_getInstanceVariable(cls: Class, name: *const c_char) -> Ivar` |  |
| `fn class_getSuperclass(cls: Class) -> Class` |  |
| `fn ivar_getOffset(v: Ivar) -> isize` |  |
| `fn object_getClass(obj: Id) -> Class` |  |
| `fn objc_storeWeak(location: *mut Id, obj: Id) -> Id` |  |
| `fn objc_loadWeakRetained(location: *mut Id) -> Id` |  |
| `fn objc_destroyWeak(location: *mut Id)` |  |
| `fn objc_autoreleasePoolPush() -> *mut c_void` |  |
| `fn objc_autoreleasePoolPop(pool: *mut c_void)` |  |
| `fn sel(name: &CStr) -> Sel` | `@selector(name)`. |
| `fn class(name: &CStr) -> Class` | `objc_getClass(name)` (null when the class is not loaded). |
| `unsafe fn retain(obj: Id) -> Id` | `[obj retain]` (null-safe). |
| `unsafe fn release(obj: Id)` | `[obj release]` (null-safe). |
| `unsafe fn clear(obj: &mut Id)` | Releases `*obj` and clears it (`obj = nil` under ARC). |
| `fn autoreleasepool<R>(f: impl FnOnce() -> R) -> R` | `@autoreleasepool { f() }`. |
| `unsafe fn nsstring(s: &str) -> Id` | `[NSString stringWithUTF8String:]` (autoreleased; null for an interior NUL or invalid input). |
| `unsafe fn nsstring_to_string(s: Id) -> String` | The UTF-8 text of an `NSString` (empty for nil). |
| `unsafe fn ivar_slot(obj: Id, name: &CStr) -> *mut *mut c_void` | The address of instance variable `name` of `obj` (a `void*` slot). |

**`vangui::backends::sys::objc`** · `ClassBuilder`

| Function | What it does |
|---|---|
| `unsafe fn new(name: &CStr, superclass: Class) -> Option<ClassBuilder>` | None when the class already exists (use `class`) or `superclass` is not loaded. |
| `unsafe fn method(name: &CStr, imp: Imp, types: &CStr) -> &mut Self` | `class_addMethod`: `imp` must have the C signature `types` describes (`self`, `_cmd`, then the arguments). |
| `fn protocol(name: &CStr) -> &mut Self` | `class_addProtocol` (skipped when the protocol is not loaded). |
| `fn pointer_ivar(name: &CStr) -> &mut Self` | A pointer-sized instance variable (`void*`). |
| `fn register() -> Class` | `objc_registerClassPair`. |

**`vangui::backends::sys::objc`** · `WeakRef`

| Function | What it does |
|---|---|
| `fn new() -> WeakRef` |  |
| `unsafe fn set(obj: Id)` | `slot = obj`. |
| `fn load_retained() -> Id` | A new (+1) reference to the object, or null when it is gone: release it. |

**`vangui::backends::sys::objc`** · `GlobalBlock`

| Function | What it does |
|---|---|
| `unsafe fn new(invoke: Imp, descriptor: &'static BlockDescriptor, context: T) -> Box<GlobalBlock<T>>` | `invoke` receives `*mut GlobalBlock<T>` first, then the block's arguments; `descriptor` gives the size and the Objective-C type signature (e.g. |
| `fn as_id() -> Id` | The block as an object pointer (what a `^(...)` parameter takes). |

**`vangui::backends::sys::objc`** · `BlockDescriptor`

| Function | What it does |
|---|---|
| `const fn new<T>(signature: &'static CStr) -> BlockDescriptor` | A descriptor for a `GlobalBlock<T>` with Objective-C type signature `signature`. |

**`vangui::backends::sys::appkit`**

| Function | What it does |
|---|---|
| `const fn event_mask(t: NSUInteger) -> u64` | `NSEventMaskFromType(type)`. |

**`vangui::backends::sys::metal`**

| Function | What it does |
|---|---|
| `fn MTLCreateSystemDefaultDevice() -> Id` | The system's default GPU (for applications; the renderer takes the device it is given). |
| `const fn region_2d(x: NSUInteger, y: NSUInteger, width: NSUInteger, height: NSUInteger) -> MTLRegion` | `MTLRegionMake2D`. |

**`vangui::backends::sys::android`**

| Function | What it does |
|---|---|
| `fn AInputEvent_getType(event: *const AInputEvent) -> i32` |  |
| `fn AKeyEvent_getAction(key_event: *const AInputEvent) -> i32` |  |
| `fn AKeyEvent_getKeyCode(key_event: *const AInputEvent) -> i32` |  |
| `fn AKeyEvent_getMetaState(key_event: *const AInputEvent) -> i32` |  |
| `fn AKeyEvent_getRepeatCount(key_event: *const AInputEvent) -> i32` |  |
| `fn AMotionEvent_getAction(motion_event: *const AInputEvent) -> i32` |  |
| `fn AMotionEvent_getButtonState(motion_event: *const AInputEvent) -> i32` |  |
| `fn AMotionEvent_getPointerCount(motion_event: *const AInputEvent) -> usize` |  |
| `fn AMotionEvent_getToolType(motion_event: *const AInputEvent, pointer_index: usize) -> i32` |  |
| `fn AMotionEvent_getX(motion_event: *const AInputEvent, pointer_index: usize) -> f32` |  |
| `fn AMotionEvent_getY(motion_event: *const AInputEvent, pointer_index: usize) -> f32` |  |
| `fn AMotionEvent_getAxisValue(motion_event: *const AInputEvent, axis: i32, pointer_index: usize) -> f32` |  |
| `fn AInputQueue_attachLooper(queue: *mut AInputQueue, looper: *mut ALooper, ident: c_int, callback: Option<unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int>, data: *mut c_void)` |  |
| `fn AInputQueue_detachLooper(queue: *mut AInputQueue)` |  |
| `fn AInputQueue_getEvent(queue: *mut AInputQueue, out_event: *mut *mut AInputEvent) -> i32` |  |
| `fn AInputQueue_preDispatchEvent(queue: *mut AInputQueue, event: *mut AInputEvent) -> i32` |  |
| `fn AInputQueue_finishEvent(queue: *mut AInputQueue, event: *mut AInputEvent, handled: c_int)` |  |
| `fn ALooper_prepare(opts: c_int) -> *mut ALooper` |  |
| `fn ALooper_pollOnce(timeout_millis: c_int, out_fd: *mut c_int, out_events: *mut c_int, out_data: *mut *mut c_void) -> c_int` |  |
| `fn ALooper_addFd(looper: *mut ALooper, fd: c_int, ident: c_int, events: c_int, callback: Option<unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int>, data: *mut c_void) -> c_int` |  |
| `fn ANativeWindow_getWidth(window: *mut ANativeWindow) -> i32` |  |
| `fn ANativeWindow_getHeight(window: *mut ANativeWindow) -> i32` |  |
| `fn AConfiguration_new() -> *mut AConfiguration` |  |
| `fn AConfiguration_delete(config: *mut AConfiguration)` |  |
| `fn AConfiguration_fromAssetManager(out: *mut AConfiguration, am: *mut AAssetManager)` |  |
| `fn AConfiguration_getDensity(config: *mut AConfiguration) -> i32` |  |
| `fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int` | `__android_log_write` (the non-variadic `__android_log_print`). |
| `fn eglGetDisplay(display_id: *mut c_void) -> EGLDisplay` |  |
| `fn eglInitialize(dpy: EGLDisplay, major: *mut EGLint, minor: *mut EGLint) -> EGLBoolean` |  |
| `fn eglChooseConfig(dpy: EGLDisplay, attrib_list: *const EGLint, configs: *mut EGLConfig, config_size: EGLint, num_config: *mut EGLint) -> EGLBoolean` |  |
| `fn eglCreateWindowSurface(dpy: EGLDisplay, config: EGLConfig, win: *mut ANativeWindow, attrib_list: *const EGLint) -> EGLSurface` |  |
| `fn eglCreateContext(dpy: EGLDisplay, config: EGLConfig, share_context: EGLContext, attrib_list: *const EGLint) -> EGLContext` |  |
| `fn eglMakeCurrent(dpy: EGLDisplay, draw: EGLSurface, read: EGLSurface, ctx: EGLContext) -> EGLBoolean` |  |
| `fn eglDestroyContext(dpy: EGLDisplay, ctx: EGLContext) -> EGLBoolean` |  |
| `fn eglDestroySurface(dpy: EGLDisplay, surface: EGLSurface) -> EGLBoolean` |  |
| `fn eglTerminate(dpy: EGLDisplay) -> EGLBoolean` |  |
| `fn eglSwapBuffers(dpy: EGLDisplay, surface: EGLSurface) -> EGLBoolean` |  |
| `fn eglGetProcAddress(procname: *const c_char) -> *mut c_void` |  |

</details>
<!-- FNS:END -->

---

*Built and maintained by [TsyVM](https://github.com/TsyVM) · [TeamVanilla](https://www.teamvanilla.org/)*
