<div align="center">

<img src="vangui-logo.png" width="600" alt="VanGUI-RS"/>

<p><em>An immediate-mode GUI for Rust, with the application layer built in</em></p>

<a href="#">
<img src="https://readme-typing-svg.demolab.com/?lines=Immediate-mode+GUI+for+Rust.;Application+layer+built+in.;No+global+state.+Every+context+stands+alone.;Zero+third-party+crates.;22+backends+on+hand-written+bindings.;Same+pixels+as+VanGUI+2.0.&font=Fira%20Code&center=true&width=700&height=45&color=E4C694&vCenter=true&size=20&pause=1800"/>
</a>

<br/>

[![License: MIT](https://img.shields.io/badge/License-MIT-E4C694?style=for-the-badge&labelColor=3F2B16)](LICENSE)
[![Rust 1.85+](https://img.shields.io/badge/Rust-1.85%2B-E4C694?style=for-the-badge&labelColor=3F2B16&logo=rust&logoColor=E4C694)](https://www.rust-lang.org/)
[![Platforms](https://img.shields.io/badge/Platforms-Windows%20%C2%B7%20macOS%20%C2%B7%20iOS%20%C2%B7%20Android-E4C694?style=for-the-badge&labelColor=3F2B16)](#️-requirements)
[![TeamVanilla](https://img.shields.io/badge/Team-TeamVanilla-E4C694?style=for-the-badge&labelColor=3F2B16)](https://www.teamvanilla.org/)

<br/>

[![Immediate mode](https://img.shields.io/badge/Paradigm-immediate%20mode-E4C694?style=flat-square&labelColor=3F2B16)](#-why-vangui-rs)
[![Dependencies](https://img.shields.io/badge/Dependencies-none-E4C694?style=flat-square&labelColor=3F2B16)](#-installation)
[![Backends](https://img.shields.io/badge/Backends-22-E4C694?style=flat-square&labelColor=3F2B16)](#️-backends)
[![State](https://img.shields.io/badge/State-per%20context-E4C694?style=flat-square&labelColor=3F2B16)](#-why-vangui-rs)
[![Errors](https://img.shields.io/badge/Errors-Result-E4C694?style=flat-square&labelColor=3F2B16)](#️-reliability)
[![Docs](https://img.shields.io/badge/Docs-Functions%20Guide-E4C694?style=flat-square&labelColor=3F2B16)](VanGUI-RS_Functions_Guide.md)

</div>

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

VanGUI-RS is an immediate-mode GUI library for Rust. You describe the interface every frame, in plain code, next to the data it shows; there is no widget tree to build, keep in sync or tear down. VanGUI-RS turns each frame into a vertex stream that your renderer draws, so it fits into a game, a tool, an editor or a plain desktop window alike.

It is the Rust edition of TeamVanilla's **VanGUI 2.0**: the same widgets, the same modules and the same backends, rebuilt with Rust ownership, closures and `Result`. For the same calls it produces the same vertices and the same pixels as the C++ library.

<div align="center">

### 📑 Contents

[Why VanGUI-RS](#-why-vangui-rs) · [Features](#-features) · [Installation](#-installation) · [Quick Start](#-quick-start) · [Screenshots](#-screenshots)

[Modules](#-modules) · [The Frame](#-the-frame) · [Backends](#️-backends) · [Text, Audio and Video](#-text-audio-and-video) · [Reliability](#️-reliability)

[Requirements](#️-requirements) · [Coming From C++](#-coming-from-c) · [VanGUI-RS and egui](#-vangui-rs-and-egui) · [Documentation](#-documentation) · [License](#-license)

</div>

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 💡 Why VanGUI-RS

- **A whole program in one call.** `vangui::run("Hello", |ui| { ... })` opens the window, sets up the renderer and runs the frame loop, and it sleeps while nothing changes. One crate, one line in `Cargo.toml`.
- **Short calls, every option one step away.** Optional arguments are left out: `ui.button("Save")`, `ui.slider("Volume", &mut v, 0.0, 1.0)`, `ui.input_text("Name", &mut name)`. When you need them, the `_with` form of the same function takes them all, in the C++ order: `ui.button_with("Save", Vec2::new(120.0, 0.0))`.
- **One context, passed explicitly.** `Context::new()` owns every piece of UI state. There is no global or "current" context, so several UIs, tests or threads can each own one, and dropping the context frees everything.
- **Scopes that close themselves.** Every `begin` / `end` pair is also a closure (`ui.window("Stats", |ui| { ... })`) or a guard that ends the block when it goes out of scope.
- **Errors you can handle.** Dialogs, files, fonts, media and style sheets return `Result`. A cancelled dialog is a value, not a panic.
- **No dependencies.** One crate that depends on nothing but `std`. The backends are written directly against the system APIs and open their libraries at run time, so nothing links against SDL, GLFW or Vulkan.
- **More than widgets.** Animation, theming, notifications, dialogs, undo, key bindings, a command palette, a thread pool, audio and video ship in the same crate, with their state in the same context.
- **Proven against the original.** The test suite renders fixed scenes with both the C++ VanGUI 2.0 and VanGUI-RS and requires identical draw data, float for float, and identical pixels.

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## ✨ Features

**The core**
- Windows, child windows, menus, popups and modals, tabs, trees, tables (sorting, resizing, reordering, frozen columns, angled headers), multi-select with box-select, drag and drop, docking and multiple viewports.
- Buttons, checkboxes, sliders, drags, knobs, text input with word wrap, combos, list boxes, colour pickers, plots, and list clipping for very long lists.
- Keyboard and gamepad navigation, shortcuts with routing, and a settings file that remembers window positions, table columns and the dock layout.
- Deterministic frames with `set_fixed_delta_time()`, so UI behaviour can be unit-tested with scripted input.

**Three ways to write UI, mixable in one program**
- **Classic:** `if ctx.begin("Tools") { if ctx.button("Save") { save(); } } ctx.end();`
- **Closures:** `ui.window("Tools", |ui| { if ui.button("Save") { save(); } });`
- **The fluent `van` facade:** `van::button(ctx, "Save").on_click(save).tooltip(ctx, "Write to disk");`

**Application layer**
- Animation: tweens, springs, easing curves, keyframe clips, appear and transition scopes, reduced-motion support, idle sleep and a low-power mode.
- Toasts, banners and snackbars; file and message dialogs; forms with validation; wizards; date and time pickers.
- Signals and slots, undo stacks, typed settings and reflection-driven inspectors.
- An actions registry, rebindable keyboard and controller bindings, and a command palette for your own application.
- A thread pool whose results are delivered back on the UI thread.

**Theming**
- Dark, Light, Classic, Dracula, Nord, Monokai and Gruvbox presets, and themes generated from a single accent colour.
- A theme engine with semantic tokens and themes that cross-fade instead of snapping.
- `.vss` style sheets with selectors, scopes and live reload, and a theme editor inside the running application.

**Tooling widgets**
- Log console · REPL · property grid · data grid · node graph · curve, gradient and keyframe editors · timeline · hex editor · real-time plots and charts · markdown and rich text · perf HUD · inspector · 3D transform gizmo and view cube

**Drawing**
- Vector strokes with real caps and joins, SVG with gradients, transforms, text and CSS, 256 drawn icons with morphs and an icon font, shadows, gradients, group opacity, transforms, clip shapes, shimmer and backdrop blur.

**Text and media**
- An embedded font (Inter), TrueType fonts with merging and glyph ranges, and an optional FreeType rasterizer for hinting and OpenType / CFF fonts.
- Audio: a thread-safe mixer and loaders for WAV, FLAC and MP3. Video: AVI (uncompressed and Motion-JPEG) and animated GIF everywhere, and MP4 / H.264 on Windows.

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 📦 Installation

VanGUI-RS is one crate, distributed as source. Add it from git:

```toml
[dependencies]
vangui = { git = "https://github.com/TeamVanilla/VanGUI-RS" }
```

Or from a local clone: `vangui = { path = "../VanGUI-RS/crates/vangui" }`.

Everything is in it: the core and every module, the backends in `vangui::backends`, and the CPU renderer with PNG and image tools in `vangui::software`. The crate root re-exports the core types, flags and enums; module-specific types stay in their module:

```rust
use vangui::{Context, Vec2, Color, WindowFlags};   // core types
use vangui::tables::TableFlags;                     // a module's own types
use vangui::van;                                    // the fluent facade
use vangui::backends::win32::PlatformWin32;         // a backend, for your own loop
```

There are no Cargo features to configure: every module is always available.

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## ⚡ Quick Start

A complete program:

```rust
fn main() -> Result<(), String> {
    let (mut volume, mut vsync) = (0.5f32, true);
    vangui::run("Settings", move |ui| {
        ui.checkbox("V-Sync", &mut vsync);
        ui.slider("Volume", &mut volume, 0.0, 1.0);
        if ui.button("Reset") { volume = 0.5; }
    })
}
```

`run` opens the window (Win32 with Direct3D 11 on Windows, GLFW with OpenGL 3 on macOS and Linux), loads the embedded font, runs the frame loop and sleeps while nothing changes. The closure draws into a window that fills the application window; `ui.window(...)` adds floating windows on top of it. `App` sets the window size and runs a setup step before the first frame:

```rust
use vangui::style::presets::ThemeId;

vangui::App::new("Inspector")
    .size(640, 480)
    .setup(|ui| ui.load_theme(ThemeId::Light))     // fonts and themes go here
    .run(|ui| {
        ui.text("Hello");
        if ui.button("Quit") { ui.close_app(); }
    })?;
```

**Your own loop.** Games, engines and tools that live inside another window keep their own loop and drive a platform backend and a renderer directly:

```rust
use vangui::backends::dx11::RendererDx11;
use vangui::backends::win32::PlatformWin32;
use vangui::platform::{Platform, Renderer};
use vangui::{Context, EventType};

fn main() {
    let mut platform = PlatformWin32::new();
    let mut renderer = RendererDx11::new();
    if !platform.init() { return; }
    renderer.set_hwnd(platform.hwnd());
    if !renderer.init() { return; }

    let mut ctx = Context::new();                          // owns all UI state; freed when dropped
    ctx.font_atlas_mut().build().expect("font atlas");     // the embedded font; add your own before build()
    let font = {
        let atlas = ctx.font_atlas();
        renderer.create_texture(atlas.tex_width(), atlas.tex_height(), atlas.pixel_data())
    };
    ctx.font_atlas_mut().set_tex_id(font);

    let mut volume = 0.5f32;
    while !platform.should_close() {
        platform.new_frame();
        renderer.new_frame();
        let events = platform.poll_events().to_vec();
        for ev in &events {
            if ev.kind == EventType::WindowResize {
                renderer.handle_resize(ev.delta.x as u32, ev.delta.y as u32);
            }
        }
        platform.sync_context(&mut ctx);
        ctx.set_display_size(platform.display_size());
        ctx.feed_events(&events);
        ctx.new_frame();

        ctx.window("Settings", |ui| {
            ui.slider("Volume", &mut volume, 0.0, 1.0);
            if ui.button("Reset") { volume = 0.5; }
        });

        ctx.render();
        renderer.render_draw_data(&ctx.draw_data());
    }
    renderer.shutdown();
    platform.shutdown();
}
```

The same window with the fluent facade:

```rust
use vangui::van;

let mut w = van::window(&mut ctx, "Settings");
if w.is_open() {
    van::heading(&mut w, "Display");
    van::row(&mut w, |ctx| {
        van::button(ctx, "Save").on_click(save).tooltip(ctx, "Write to disk");
        van::button(ctx, "Cancel").on_click(|| open = false);
    });
    van::checkbox(&mut w, "V-Sync", &mut cfg.vsync);
    van::slider_fmt(&mut w, "Volume", &mut cfg.volume, 0.0, 100.0, "%.0f%%");
}
```

Options go in a struct, through the `_with` form: `van::button_with(ctx, "Save", ButtonOpts { primary: true, ..Default::default() })`.

And with the classic calls:

```rust
if ctx.begin("Hello") {
    ctx.text("world");
    if ctx.button("Save") { save(); }
}
ctx.end();
```

No window is needed to render: the CPU renderer draws the same frame into an image, which is how tools, servers and tests produce screenshots.

```rust
let mut renderer = vangui::software::SoftwareRenderer::new();
renderer.resize(800, 600);
renderer.upload_font_atlas(ctx.font_atlas_mut());
// ... ctx.new_frame(), the UI, ctx.render() ...
renderer.new_frame();
renderer.render_draw_data(&ctx.draw_data());
renderer.write_png("frame.png")?;
```

More complete programs are in [`crates/vangui/examples`](crates/vangui/examples).

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 📸 Screenshots

Every image below is rendered by VanGUI-RS itself, with the CPU renderer (`cargo run -p vangui --example headless_demo -- out`).

<div align="center">

<img src="docs/screenshots/scene_01_studio.png" width="800" alt="A docked application with a menu bar, a sortable table, a form and an inspector"/>

<img src="docs/screenshots/scene_06_demo_window.png" width="400" alt="The demo window"/> <img src="docs/screenshots/scene_08_light_theme.png" width="400" alt="The light theme"/>

</div>

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 🧩 Modules

Every module lives in the `vangui` crate and keeps its state in the context. Its functions are methods of `Context` or of the module's own types.

**Running the UI**

| Area | Module |
|---|---|
| A window, a renderer and the frame loop in one call | `vangui::run`, `vangui::App` |
| Platform and renderer backends, for your own loop | `vangui::backends` |
| CPU renderer, PNG encoding and decoding, image comparison, capture | `vangui::software` |

**Application building blocks**

| Area | Module |
|---|---|
| Animation: tweens, springs, easing, transitions, idle sleep, low power | `vangui::anim::motion`, `vangui::anim::easing` |
| Keyframe clips and the clip editor | `vangui::anim::keyframes` |
| Spinners, progress rings, skeletons, overlays, splash screens | `vangui::widgets::loading` |
| Toasts | `vangui::app::notify` |
| Banners and snackbars | `vangui::app::banners` |
| File and message dialogs, forms, wizards, date and time pickers | `vangui::widgets::forms` |
| Layout boxes, list and tree views, property rows, calendar | `vangui::widgets::layout_views` |
| Panels and view tabs | `vangui::widgets::panels` |
| Signals, undo, string helpers | `vangui::util::signals`, `vangui::util::objects`, `vangui::util::strings` |
| Actions, shortcuts, command palette | `vangui::app::app_objects`, `vangui::app::shortcuts`, `vangui::app::command_palette` |
| Keyboard and controller bindings | `vangui::keyinput` |
| Drop zones and drag-to-reorder | `vangui::widgets::dropzone` |
| Declarative UI (`.vui`) | `vangui::vui` |
| Thread pool | `vangui::util::thread` |
| Settings store | `vangui::util::settings` |
| Audio and video | `vangui::audio`, `vangui::video` |
| Localisation | `vangui::text::i18n` |

**Theming**

| Area | Module |
|---|---|
| Presets, theme engine, tokens, transitions, `.vss` style sheets | `vangui::style::theme`, `vangui::style::engine`, `vangui::style::presets` |
| Theme editor | `vangui::style::editor` |

**Tooling widgets**

| Area | Module |
|---|---|
| Toggles, segmented controls, chips, ratings, stat cards | `vangui::widgets::widgets_pack` |
| Copy buttons, key caps, avatars, cached and lazy regions, tag input | `vangui::widgets::extras_1x` |
| Charts | `vangui::widgets::charts` |
| Real-time plot, sparkline, gauge, curve and gradient editors, timeline | `vangui::widgets::plot`, `vangui::widgets::curve_editor` |
| Node graph | `vangui::widgets::node_graph` |
| Console and REPL | `vangui::app::console`, `vangui::app::app_objects` |
| Property grid and data grid | `vangui::widgets::property_grid`, `vangui::widgets::data_grid` |
| Hex editor | `vangui::widgets::hex_editor` |
| Markdown and rich text | `vangui::text::markdown` |
| Perf HUD and inspector | `vangui::app::perf_hud`, `vangui::app::inspector` |
| 3D transform gizmo, 2D gizmo, view cube | `vangui::widgets::gizmo3d`, `vangui::widgets::gizmo` |
| Touch gestures | `vangui::widgets::touch` |
| A gallery of every module | `vangui::app::gallery` |

**Drawing**

| Area | Module |
|---|---|
| Draw lists | `vangui::draw::draw_list`, `vangui::draw::primitives` |
| Vector strokes and fills, SVG | `vangui::draw::vector`, `vangui::draw::svg`, `vangui::draw::path` |
| Shadows, gradients, opacity, transforms, clip shapes, blur | `vangui::effects`, `vangui::draw::blur` |
| Icons and the icon font | `vangui::draw::icons`, `vangui::draw::icon_set`, `vangui::draw::icon_font` |

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 🔁 The Frame

`vangui::run` drives the frame for you. In your own loop, modules never need to be updated one by one: `new_frame()` advances animations and theme transitions and runs the results that worker threads posted; toasts and snackbars are drawn by `render()`. Two optional calls cover the rest:

```rust
ctx.new_frame();
ctx.new_frame_extras();     // reload watched theme files and style sheets
// ... your UI ...
ctx.render_extras();        // draw the command palette
ctx.render();

if !ctx.enhance_wants_redraw() {
    // nothing is animating: sleep until the next input event
}
```

On Windows, `van::wait_for_input(&mut ctx)` does the sleeping for you.

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 🎛️ Backends

`vangui::run` picks a pair for you. For your own loop, pick one platform backend and one renderer from `vangui::backends`. Each is a single module written directly against its system API. The libraries a backend needs are opened at run time, so a missing library is an error you can handle rather than a program that fails to start.

| | |
|---|---|
| **Platform** | `win32` (with XInput, waveOut audio and Media Foundation video) · `glfw` · `sdl2` · `sdl3` (with gamepads and audio) · `glut` · `osx` · `android` · `allegro5` · `null` |
| **Renderer** | `dx9` · `dx10` · `dx11` · `dx12` · `opengl2` · `opengl3` (and OpenGL ES 3) · `vulkan` · `metal` · `webgpu` · `sdlrenderer2` · `sdlrenderer3` · `sdlgpu3` · `allegro5` · `software` (CPU, PNG output) · `null` |

Typical pairings:

```
PlatformWin32   + RendererDx11      // a Windows tool or game overlay
PlatformAndroid + RendererOpenGl3   // an Android app (OpenGL ES 3)
PlatformGlfw    + RendererVulkan    // a portable desktop app
```

Backends implement the `vangui::platform::Platform` and `Renderer` traits, so writing your own is a matter of implementing two traits; the compiler names any method you miss. Input that arrives between frames, from your own event loop, window callbacks or a host window, is queued until the next `poll_events()`, so nothing is lost whichever order the frame calls come in.

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 🎞️ Text, Audio and Video

**Fonts.** Inter is embedded, so text works with no font files at all. Add TrueType fonts, merge icon fonts into them and choose glyph ranges for any script. When a FreeType 2 library is present, `FontAtlas::set_rasterizer(FontRasterizer::FreeType)` adds hinting, synthetic bold and oblique, monochrome rendering and OpenType / CFF fonts.

**Audio.** A software mixer plays any number of voices with gain, pan, looping and seeking; the audio backends (`AudioDeviceWin32`, `AudioDeviceSdl3`) pull from it on their own thread. Clips load from:

| Format | Decoded |
|---|---|
| WAV | 8 / 16 / 24 / 32-bit PCM, 32 / 64-bit float, IMA ADPCM, Microsoft ADPCM, µ-law, A-law, MP3 in WAV |
| FLAC | 4- to 32-bit, every subframe type, up to 8 channels |
| MP3 | MPEG-1, 2 and 2.5 Layer III, joint stereo, gapless trimming |

`audio_load` picks the decoder from the file's content.

**Video.** `VideoPlayer` keeps the clock, seeking, looping and playback speed, and `VideoTexture` uploads each new frame through your renderer.

| Format | Where |
|---|---|
| AVI (uncompressed or Motion-JPEG, with its audio track) | every platform |
| Animated GIF, with per-frame timing | every platform |
| MP4 / H.264 and anything else Windows can decode | Windows, through Media Foundation |

`decode_jpeg` and `decode_gif` also load still images. To play another format, implement the `VideoSource` trait over any decoder and hand it to the player.

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 🛡️ Reliability

**Errors are values.** Anything that can fail for outside reasons returns `Result`:

```rust
use vangui::widgets::forms::DialogResult;

// Call every frame while the dialog is up.
match ctx.get_open_file_name_with("*.png") {
    Ok(path) => load_image(&path),
    Err(DialogResult::None) => {}            // still open
    Err(_) => {}                             // the user backed out
}

if let Err(e) = ctx.load_style_sheet("app.vss") {
    ctx.toast_error(&e);                     // the message names the line
}
```

- **Misuse is repaired.** A missing `end()`, `pop_id()`, `pop_style_color()` or `end_table()` is fixed at the end of the frame and reported in the debug log; debug builds also assert, so the bug is easy to find.
- **Untrusted input is safe to load.** Every parser (fonts, WAV, FLAC, MP3, AVI, JPEG, GIF, SVG, settings, dock layouts, key bindings) is bounds-checked and returns an error or skips what it cannot read. A damaged audio frame plays as silence; a damaged image shows what could be decoded.
- **Memory stays bounded.** State for windows, tables and IDs that are no longer submitted is collected, and a context leaves nothing behind when it is dropped.
- **Safe by default.** `unsafe` code is confined to the system bindings and a few documented operating-system calls.
- **Thread-aware.** The audio mixer and the task queues can be used from other threads; the `Context` itself stays on the UI thread.

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 🛠️ Requirements

| | |
|---|---|
| **Rust** | 1.85 or newer (edition 2021) |
| **Dependencies** | None: the crate uses only `std` |
| **Windows** | x64 |
| **macOS / iOS** | Apple silicon and Intel Macs, iOS on arm64 |
| **Android** | arm64 (the example builds with the NDK) |
| **At run time** | Nothing for the library. Each backend opens its own system library (SDL, GLFW, freeglut, Allegro, wgpu-native, Vulkan, OpenGL); the FreeType rasterizer and MP4 playback use FreeType 2 and Media Foundation when present |

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 🔄 Coming From C++

Every function of the C++ VanGUI 2.0 public headers has a Rust counterpart, with the same name wherever Rust allows. Rust has no default arguments, so a C++ function with defaults becomes two: the short call takes what C++ requires, and the `_with` form takes every argument in the C++ order.

| C++ VanGUI 2.0 | VanGUI-RS |
|---|---|
| `auto ctx = vg::create_context();` | `let mut ctx = Context::new();` (freed when dropped) |
| `vg::button("Save")` | `ui.button("Save")` (`ui` is the context your code is handed; there is no current context) |
| `vg::button("Save", {120, 0})` | `ui.button_with("Save", Vec2::new(120.0, 0.0))` |
| `vg::begin("Tools", &open, VgWindowFlags::NoTitleBar)` | `ui.begin_with("Tools", Some(&mut open), WindowFlags::NO_TITLE_BAR)` |
| `vg::VgVec2`, `vg::VgWindowFlags::NoTitleBar` | `Vec2`, `WindowFlags::NO_TITLE_BAR` |
| `bool* p_open` | `Option<&mut bool>` |
| `vg::expected<T, E>` | `Result<T, E>` |
| `vg::window("Tools", [&] { ... })` | `ui.window("Tools", \|ui\| { ... })` |
| `if (auto w = van::window("Settings"))` | `let mut w = van::window(ui, "Settings"); if w.is_open() { ... }` |
| `vg::text("%d fps", fps)` | `ui.text(format!("{fps} fps"))` |
| `#include "vg_platform_win32.vg"` | `use vangui::backends::win32::PlatformWin32;` |

The [Functions Guide](VanGUI-RS_Functions_Guide.md) explains the naming rules area by area.

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 🆚 VanGUI-RS and egui

[egui](https://github.com/emilk/egui) is a popular immediate-mode GUI written in Rust. Both libraries rebuild the interface from your code every frame. The same everyday code in each:

| | VanGUI-RS | egui |
|---|---|---|
| **Open a window** | `vangui::run("Tools", \|ui\| { ... })`, in the same crate | Through `eframe`, a separate crate |
| **Button** | `if ui.button("Save") { save(); }` | `if ui.button("Save").clicked() { save(); }` |
| **Slider** | `ui.slider("Volume", &mut volume, 0.0, 1.0);` | `ui.add(egui::Slider::new(&mut volume, 0.0..=1.0).text("Volume"));` |
| **Text field with a label** | `ui.input_text("Name", &mut name);` | `ui.horizontal(\|ui\| { ui.label("Name"); ui.text_edit_singleline(&mut name); });` |
| **Floating window** | `ui.window("Tools", \|ui\| { ... });` | `egui::Window::new("Tools").show(ctx, \|ui\| { ... });` |

What each one includes:

| | VanGUI-RS | egui |
|---|---|---|
| **Dependencies** | None: one crate that uses only `std` | `egui` has 11 required dependencies (`accesskit`, `epaint`, `ahash`, …); `eframe` adds winit, glow or wgpu and more |
| **Platforms** | Windows, macOS, iOS, Android | Web (WebAssembly), Windows, macOS, Linux, Android |
| **Windows and graphics** | 22 backends included: Win32, GLFW, SDL 2 and 3, GLUT, Allegro 5, macOS, Android; Direct3D 9–12, OpenGL 2 and 3, Vulkan, Metal, WebGPU, SDL renderers, a CPU renderer | `eframe` on winit with glow (OpenGL) or wgpu; community crates for other engines |
| **Docking** | Built in, with a saved layout | Separate crates (`egui_dock`, `egui_tiles`) |
| **Native multi-window** | Built in (viewports) | Built in (viewports; not on the web) |
| **Tables** | Built in: sorting, resizing, reordering, frozen columns, angled headers | `Grid` in egui; `TableBuilder` in `egui_extras` |
| **Plots and charts** | Built in | Separate crate (`egui_plot`) |
| **Editor tooling** | Built in: node graph, 3D gizmo and view cube, curve and gradient editors, timeline, hex editor, property and data grids, console | Community crates |
| **Theming** | Seven presets, themes from one accent colour, cross-fades, `.vss` style sheets with live reload, an in-app theme editor | Dark and light `Visuals`, a `Style` struct and a style editor |
| **Animation** | Tweens, springs, easing curves, keyframe clips, appear and transition scopes, reduced motion | Animated values (`animate_bool`, `animate_value_with_time`) |
| **Application layer** | Toasts, banners, file and message dialogs, forms, undo, signals, settings, key bindings, command palette, thread pool | Community crates (file dialogs, toasts, …) |
| **Audio and video** | A mixer; WAV, FLAC and MP3; AVI, GIF, and MP4 on Windows | Not included; images load through `egui_extras` |
| **Screen readers** | Not supported | AccessKit on Windows and macOS, on by default in `eframe`; an experimental reader on the web |
| **Fonts** | Inter embedded; TrueType with merging and glyph ranges; optional FreeType (hinting, OpenType / CFF) | Default fonts include emoji; your own TTF / OTF for other scripts |
| **Testing** | Deterministic frames, scripted input, headless CPU rendering to PNG | `egui_kittest` (tests that find widgets through AccessKit) |
| **`unsafe` code** | Only in the system bindings and a few operating-system calls | None in the `egui` crate |
| **Version** | 1.0.0 | 0.38, before 1.0: "New releases will have breaking changes" |
| **Distribution** | One crate, as source from git | crates.io and docs.rs, with a large ecosystem of community crates |
| **License** | MIT | MIT or Apache-2.0 |
| **Origin** | The Rust edition of the C++ VanGUI 2.0, with the same output | Written in Rust from the start |

Choose egui when the application must run in a browser or work with screen readers, or when you want its ecosystem on crates.io. Choose VanGUI-RS for shorter code and one dependency-free crate with docking, tables, plots, editor widgets, theming, animation, media and the application layer built in, running on the graphics API your program already uses, or for the same output as the C++ library.

<sub>egui details are from its README, crate metadata and API documentation for version 0.38.1 (December 2026).</sub>

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 📖 Documentation

| | |
|---|---|
| **[Functions Guide](VanGUI-RS_Functions_Guide.md)** | The whole public API, area by area, with examples and a reference list of every function |
| **[API reference](https://teamvanilla.github.io/VanGUI-RS/vangui/)** | Every type and signature, searchable; offline: `cargo doc --workspace --no-deps --open` |
| **[Developer Guide](docs/DEVELOPMENT.md)** | Building from source, the test suite, and how VanGUI-RS is verified against the C++ library |
| **[Build Information](BUILD-INFO.md)** | Toolchain, supported targets and the verification summary of this release |

<img width="100%" src="https://capsule-render.vercel.app/api?type=rect&color=0:3F2B16,50:E4C694,100:3F2B16&height=3"/>

## 📜 License

VanGUI-RS is released under the [MIT License](LICENSE). The embedded Inter font and the other third-party material it includes are listed in [`NOTICE`](NOTICE).

<div align="center">

<sub>Built and maintained by <a href="https://github.com/TsyVM">TsyVM</a> · <a href="https://www.teamvanilla.org/">TeamVanilla</a></sub>

<img width="100%" src="https://capsule-render.vercel.app/api?type=waving&color=0:E4C694,100:3F2B16&height=80&section=footer"/>

</div>
