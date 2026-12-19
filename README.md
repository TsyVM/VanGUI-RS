<p align="center">
<a href="https://teamvanilla.dev/libraries/vangui.html"><img src="banner.png" alt="VanGUI-RS: VanGUI for Rust" width="100%"></a>
</p>

<p align="center">
<a href="https://teamvanilla.dev/libraries/vangui.html"><img src="https://img.shields.io/badge/Product_page-12382B?style=for-the-badge&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0iIzNERTM5QSIgZmlsbC1ydWxlPSJldmVub2RkIj48cGF0aCBkPSJNMy41IDMuNWgxN0ExLjUgMS41IDAgMCAxIDIyIDV2MTRhMS41IDEuNSAwIDAgMS0xLjUgMS41aC0xN0ExLjUgMS41IDAgMCAxIDIgMTlWNWExLjUgMS41IDAgMCAxIDEuNS0xLjV6TTQuNSA5djloMTVWOXpNNSA1LjN2MS42aDEuNlY1LjN6bTMgMHYxLjZoMS42VjUuM3oiLz48L3N2Zz4%3D" alt="Product page"></a>
<a href="VanGUI-RS_Functions_Guide.md"><img src="https://img.shields.io/badge/Functions_guide-12382B?style=for-the-badge&amp;logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0iIzNERTM5QSIgZmlsbC1ydWxlPSJldmVub2RkIj48cGF0aCBkPSJNNiAxLjhoOC4yTDIwIDcuNnYxMy4xYTEuNSAxLjUgMCAwIDEtMS41IDEuNUg2YTEuNSAxLjUgMCAwIDEtMS41LTEuNVYzLjNBMS41IDEuNSAwIDAgMSA2IDEuOHpNMTMuMiAzLjZ2NWg1ek03LjggMTEuNXYxLjhoOC44di0xLjh6bTAgNHYxLjhoOC44di0xLjh6Ii8%2BPC9zdmc%2B" alt="Functions guide"></a>
<a href="https://github.com/TsyVM/VanGUI"><img src="https://img.shields.io/badge/C%2B%2B_edition-12382B?style=for-the-badge&amp;logo=cplusplus&amp;logoColor=3DE39A" alt="C++ edition"></a>
<a href="https://discord.gg/SjUA2rJz4c"><img src="https://img.shields.io/badge/Discord-12382B?style=for-the-badge&amp;logo=discord&amp;logoColor=3DE39A" alt="Discord"></a>
</p>

# VanGUI-RS

VanGUI-RS is an immediate-mode GUI library for Rust with the application layer built in. You describe the
interface every frame in plain code, and it turns each frame into a vertex stream for your renderer, or
opens the window and runs the loop for you in one call.

It is the Rust edition of [VanGUI 2.0](https://github.com/TsyVM/VanGUI): the same widgets, modules and
backends, rebuilt with ownership, closures and `Result`. For the same calls it produces the same vertices
and the same pixels as the C++ library, and the test suite checks both, float for float.

<p align="center"><img src="docs/screenshots/scene_01_studio.png" width="820" alt="A docked application with a menu bar, a sortable table, a form, an inspector and a log, rendered by VanGUI-RS"></p>

## Quick start

Add the crate from git. It needs Rust 1.85 or later and nothing else: one crate, no dependencies, every module included.

```toml
[dependencies]
vangui = { git = "https://github.com/TsyVM/VanGUI-RS" }
```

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

`run` opens the window, loads the embedded font, runs the frame loop and sleeps while nothing changes. On
Windows it uses Win32 with Direct3D 11. Elsewhere it uses GLFW with OpenGL 3 and needs the GLFW 3.3 or
later library on the system (`libglfw.3.dylib` or `libglfw.so.3`). `App` sets the size and runs a setup
step before the first frame:

```rust
use vangui::style::presets::ThemeId;

vangui::App::new("Inspector")
    .size(640, 480)
    .setup(|ui| ui.load_theme(ThemeId::Light))
    .run(|ui| {
        ui.text("Hello");
        if ui.button("Quit") { ui.close_app(); }
    })?;
```

Programs that already own a window, such as games, engines and overlays, keep their own loop and drive a
platform backend and a renderer directly. `crates/vangui/examples/example_basic_dx11.rs` is a complete
Win32 and Direct3D 11 version. No window is needed at all to render: the CPU renderer draws the same frame
into an image, which is how the screenshots on this page were made.

```rust
let mut renderer = vangui::software::SoftwareRenderer::new();
renderer.resize(800, 600);
renderer.upload_font_atlas(ctx.font_atlas_mut());
// ctx.new_frame(), your UI, ctx.render()
renderer.new_frame();
renderer.render_draw_data(&ctx.draw_data());
renderer.write_png("frame.png")?;
```

The same UI can be written three ways, and they mix in one program:

```rust
// Classic calls
if ctx.begin("Tools") { if ctx.button("Save") { save(); } }
ctx.end();

// Closures that close their own scope
ui.window("Tools", |ui| { if ui.button("Save") { save(); } });

// The fluent van facade
van::button(ctx, "Save").on_click(save).tooltip(ctx, "Write to disk");
```

Short calls leave optional arguments out. The `_with` form of the same function takes all of them, in
the C++ order: `ui.button_with("Save", Vec2::new(120.0, 0.0))`.

<p align="center"><img src="docs/screenshots/scene_06_demo_window.png" width="405" alt="The demo window"> <img src="docs/screenshots/scene_08_light_theme.png" width="405" alt="The same application in the light theme"></p>

## What is in the crate

Every module keeps its state in the `Context`. There is no global or current context, so several UIs,
tests or threads can each own one, and dropping the context frees everything.

| Area | Contents | Modules |
| --- | --- | --- |
| Running the UI | A window, a renderer and the frame loop in one call; the backends for your own loop; the CPU renderer with PNG encoding and image comparison | `vangui::run`, `vangui::App`, `vangui::backends`, `vangui::software` |
| Core widgets | Windows, menus, popups and modals, tabs, trees, tables (sorting, resizing, reordering, frozen columns, angled headers), multi-select with box-select, drag and drop, docking and multiple viewports, sliders, drags, knobs, text input, combos, colour pickers | crate root, `vangui::tables` |
| Application | Toasts, banners and snackbars, file and message dialogs, forms, wizards, date and time pickers, signals, undo, settings, actions, rebindable keyboard and controller bindings, a command palette, a thread pool, declarative `.vui` files, localisation | `vangui::app`, `vangui::widgets::forms`, `vangui::util`, `vangui::keyinput`, `vangui::vui`, `vangui::text::i18n` |
| Animation | Tweens, springs, easing, keyframe clips and their editor, appear and transition scopes, reduced motion, idle sleep and a low-power mode | `vangui::anim` |
| Theming | Dark, Light, Classic, Dracula, Nord, Monokai and Gruvbox, themes from one accent colour, cross-fades, `.vss` style sheets with live reload, a theme editor | `vangui::style` |
| Tooling widgets | Charts, real-time plot, sparkline, gauge, curve and gradient editors, timeline, node graph, console and REPL, property grid, data grid, hex editor, markdown, perf HUD, inspector, 3D gizmo and view cube, touch gestures, a gallery of every module | `vangui::widgets`, `vangui::app`, `vangui::text::markdown` |
| Drawing | Draw lists, vector strokes and fills, SVG, shadows, gradients, clip shapes, blur, icons and the icon font | `vangui::draw`, `vangui::effects` |
| Media | Audio mixer, WAV, FLAC and MP3; AVI, animated GIF, and MP4 on Windows | `vangui::audio`, `vangui::video` |

`ctx.new_frame()` advances animations and theme transitions and runs results posted by worker threads.
`ctx.new_frame_extras()` reloads watched theme files and style sheets, and `ctx.render_extras()` draws the
command palette. When `ctx.enhance_wants_redraw()` is false nothing is animating, and on Windows
`van::wait_for_input(&mut ctx)` sleeps until the next input event.

## Backends

`vangui::run` picks a pair for you. For your own loop, take one platform backend and one renderer from
`vangui::backends`. Each is written directly against its system API, and the library it needs is opened at
run time, so a missing library is an error you can handle rather than a program that will not start.

| Kind | Backends |
| --- | --- |
| Platform | `win32` (with XInput, waveOut audio and Media Foundation video), `glfw`, `sdl2`, `sdl3`, `glut`, `osx`, `android`, `allegro5`, `null` |
| Renderer | `dx9`, `dx10`, `dx11`, `dx12`, `opengl2`, `opengl3` (and OpenGL ES 3), `vulkan`, `metal`, `webgpu`, `sdlrenderer2`, `sdlrenderer3`, `sdlgpu3`, `allegro5`, `software`, `null` |

Each runtime test opens a real window or device, drives input through the platform backend, renders a
frame and compares it with the CPU renderer:

| Backend | Pixels within tolerance of the CPU renderer |
| --- | --- |
| Win32 with Direct3D 9, 10, 11 and 12 | 99.29% |
| OpenGL 2, OpenGL 3.3 core | 99.77% |
| Vulkan | 99.44% |
| GLFW with OpenGL 3, GLUT with OpenGL 2 | 99.29% |
| SDL 2 with SDL_Renderer | 99.16% |
| SDL 3 with SDL_Renderer, SDL GPU on Direct3D 12 and Vulkan | 99.16%, 99.29% |
| Allegro 5 | 99.29% |
| WebGPU through wgpu-native | 99.29% |

The libraries those tests load (SDL 2.32.10, SDL 3.4.22, GLFW 3.5.1, freeglut 3.8.0, Allegro 5.2.11,
wgpu-native 29.0.1.1, FreeType 2.15.0) are not in the repository. `third_party/README.md` lists where each
came from and its SHA-256.

Backends implement the `vangui::platform::Platform` and `Renderer` traits, so a backend of your own is two
traits, and the compiler names any method you miss.

## Text, audio and video

Inter is embedded, so text works with no font files. TrueType fonts can be added, merged with icon fonts
and limited to glyph ranges. With a FreeType 2 library present,
`FontAtlas::set_rasterizer(FontRasterizer::FreeType)` adds hinting, synthetic bold and oblique and OpenType
CFF fonts.

| Format | Decoded | Checked against |
| --- | --- | --- |
| WAV | 8, 16, 24 and 32-bit PCM, 32 and 64-bit float, IMA ADPCM, Microsoft ADPCM, µ-law, A-law, MP3 in WAV | Windows ACM, bit for bit |
| FLAC | 4 to 32-bit, every subframe type, up to 8 channels | The FLAC Encoder MFT's source, bit for bit |
| MP3 | MPEG-1, 2 and 2.5 Layer III, joint stereo, gapless trimming | The MP3 Decoder MFT, within one 16-bit step |
| JPEG, Motion-JPEG AVI | 4:2:0, 4:2:2, 4:4:4 and grey | WIC, bit for bit |
| Animated GIF | Per-frame timing | WIC, identical |
| MP4 (H.264 and AAC) | Through Media Foundation, Windows only | Every test frame and tone found |

`VideoPlayer` keeps the clock, seeking, looping and speed; implement the `VideoSource` trait to play
another format.

## Errors and misuse

Anything that can fail for outside reasons returns `Result`. A cancelled dialog is a value, not a panic:

```rust
use vangui::widgets::forms::DialogResult;

match ctx.get_open_file_name_with("*.png") {     // call every frame while the dialog is up
    Ok(path) => load_image(&path),
    Err(DialogResult::None) => {}                // still open
    Err(_) => {}                                 // the user backed out
}

if let Err(e) = ctx.load_style_sheet("app.vss") {
    ctx.toast_error(&e);                         // the message names the line
}
```

- A missing `end()`, `pop_id()`, `pop_style_color()` or `end_table()` is repaired at the end of the frame
  and reported in the debug log. Debug builds also assert.
- Every parser (fonts, WAV, FLAC, MP3, AVI, JPEG, GIF, SVG, settings, dock layouts, key bindings) is
  bounds-checked. A damaged audio frame plays as silence; a damaged image shows what could be decoded.
- `unsafe` code is confined to the system bindings and a few documented operating-system calls.
- The audio mixer and the task queues can be used from other threads. The `Context` stays on the UI
  thread.

## Coming from C++

Every function in the C++ VanGUI 2.0 headers has a Rust counterpart, with the same name wherever Rust
allows. A C++ function with default arguments becomes two: the short call, and the `_with` form that
takes every argument.

| C++ VanGUI 2.0 | VanGUI-RS |
| --- | --- |
| `auto ctx = vg::create_context();` | `let mut ctx = Context::new();` freed when dropped |
| `vg::button("Save")` | `ui.button("Save")`, on the context your code is handed |
| `vg::button("Save", {120, 0})` | `ui.button_with("Save", Vec2::new(120.0, 0.0))` |
| `vg::begin("Tools", &open, VgWindowFlags::NoTitleBar)` | `ui.begin_with("Tools", Some(&mut open), WindowFlags::NO_TITLE_BAR)` |
| `bool* p_open` | `Option<&mut bool>` |
| `vg::expected<T, E>` | `Result<T, E>` |
| `vg::window("Tools", [&] { ... })` | `ui.window("Tools", \|ui\| { ... })` |
| `vg::text("%d fps", fps)` | `ui.text(format!("{fps} fps"))` |
| `#include "vg_platform_win32.vg"` | `use vangui::backends::win32::PlatformWin32;` |

## Good to know

| Item | State |
| --- | --- |
| Linux | The GLFW, SDL and OpenGL backends are written for it, but no Linux target has been built or run |
| Run-time testing | Done on Windows only. macOS, iOS and Android pass `cargo clippy`; they have not been run |
| Distribution | Git only. The crate is not on crates.io |
| Online API reference | Not published. `.github/workflows/docs.yml` is ready; GitHub Pages has to be switched on for this repository. Until then: `cargo doc --workspace --no-deps --open` |

## Layout

```
crates/vangui/src/        the crate: core, widgets, app, anim, style, draw, text, audio, video,
                          backends, software
crates/vangui/examples/   Win32 with Direct3D 9, 10 and 11, Android, and the headless demo
crates/vangui/tests/      golden frames against the C++ library, runtime backend tests, media tests
docs/                     DEVELOPMENT.md and the screenshots
third_party/              where the runtime-test libraries come from, with checksums
```

## Documentation

- [VanGUI-RS_Functions_Guide.md](VanGUI-RS_Functions_Guide.md): the whole public API area by area, with
  examples and a list of every function.
- [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md): building from source, the test suite, and how the crate is
  checked against the C++ library.
- [BUILD-INFO.md](BUILD-INFO.md): toolchain, targets and the verification record for 1.0.0.

## Licence

MIT, copyright 2026 TeamVanilla. See [LICENSE](LICENSE). The embedded font is Inter by Rasmus Andersson
(SIL Open Font License 1.1). The MP3 Huffman tables and synthesis window come from PDMP3 by Krister
Lagerstrom, released into the public domain. [NOTICE](NOTICE) lists these and the test fonts.
