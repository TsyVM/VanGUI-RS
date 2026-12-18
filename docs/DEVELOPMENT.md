# VanGUI-RS — Developer Guide

This guide is for working on VanGUI-RS itself: how the repository is laid out,
how to build and test it, the rules the code follows, and how its output is
verified against the C++ VanGUI 2.0 and against the codecs that ship with
Windows. To *use* the library, start with the [README](../README.md) and the
[Functions Guide](../VanGUI-RS_Functions_Guide.md).

---

## Contents

- [Repository layout](#repository-layout)
- [Building and testing](#building-and-testing)
- [Code rules](#code-rules)
- [Verification against VanGUI 2.0](#verification-against-vangui-20)
- [Verification of the media decoders](#verification-of-the-media-decoders)
- [System bindings](#system-bindings)
- [Generated files](#generated-files)
- [Documentation](#documentation)

---

## Repository layout

```
VanGUI-RS/
├── crates/
│   └── vangui/                 the crate: everything a program uses
│       ├── src/                core/ draw/ text/ widgets/ anim/ app/ style/ audio/ video/ …
│       │   ├── backends/       the platform and renderer backends, and the vangui::run runner
│       │   │   └── sys/        system bindings: Win32, Direct3D, Media Foundation, OpenGL, Vulkan, SDL, …
│       │   └── software/       CPU renderer, PNG, image tools
│       ├── tests/              public API, golden scenes, the ported C++ suite, media decoders,
│       │                       soak test, and runtime tests that open real windows and devices
│       └── examples/           Win32 with Direct3D 9, 10 and 11; Android; headless_demo (the screenshots)
├── tests/
│   ├── golden/                 reference frames, draw data and FreeType atlases from the C++ library
│   └── media/                  test audio, images and video made with Windows' codecs, and Windows' decodes
├── tools/                      checks and code generators (below)
├── docs/                       this guide and the screenshots
├── misc/fonts/                 TrueType fonts used by the tests
└── third_party/                where the runtime tests look for third-party libraries
```

---

## Building and testing

```powershell
cargo build --workspace
cargo test --workspace
```

The test suite contains:

| Tests | Where |
|---|---|
| Unit tests of every module | next to the code, in `#[cfg(test)]` modules |
| The C++ VanGUI 2.0 test suites, ported test for test | `crates/vangui/src/cpp_tests`, `crates/vangui/tests/cpp_suite.rs` |
| Golden scenes compared with the C++ library | `crates/vangui/tests/golden.rs` |
| FreeType atlases compared with the C++ library | `crates/vangui/tests/freetype.rs` |
| Media decoders compared with Windows' codecs | `crates/vangui/tests/media_audio.rs`, `media_video.rs`, `crates/vangui/tests/win32_media.rs` |
| A soak test: memory over thousands of busy frames, context leaks, ID collection, API misuse | `crates/vangui/tests/soak.rs` |
| Backend runtime tests | `crates/vangui/tests/*_runtime.rs`, and the runner's tests in `src/backends/app.rs` |

A backend runtime test opens a real window or device, drives input through the
platform backend, renders a frame and compares it with the CPU renderer. The
SDL, GLFW, freeglut, Allegro, WebGPU and FreeType tests load their library from
`third_party/bin` (see [`third_party/README.md`](../third_party/README.md) for
the versions used); a test whose library is not there returns early, so the
suite passes on a machine that has none of them.

---

## Code rules

- **No third-party crates.** The crate depends only on `std`. Backends
  bind their system APIs by hand and open the libraries at run time.
- **Warnings are errors.** The workspace lint table in `Cargo.toml` denies
  every compiler warning, the rustdoc link checks and every clippy warning, on
  every target. All of these must stay clean:

  ```powershell
  cargo build --workspace --all-targets
  cargo clippy --workspace --all-targets
  cargo doc --workspace --no-deps
  cargo clippy --workspace --all-targets --target aarch64-apple-darwin
  cargo clippy --workspace --all-targets --target x86_64-apple-darwin
  cargo clippy --workspace --all-targets --target aarch64-apple-ios
  cargo clippy --workspace --all-targets --target aarch64-linux-android
  ```

- **Float results match the C++ library bit for bit.** Code ported from C++
  keeps the C++ order of floating-point operations and the C++ constants.
  Where a clippy suggestion would change a result (a named constant in place
  of the C++ literal `3.14159f`, say), the C++ form stays and the lint is
  allowed at that line with the reason.
- **`unsafe` stays in the bindings.** Unsafe code lives in the system bindings
  and a few documented operating-system calls; `unsafe_op_in_unsafe_fn` is
  denied, and each `unsafe` block explains why it is sound in a `// SAFETY:`
  comment.
- **Doc comments are user-facing.** The first sentence of a public function's
  doc comment appears in the Functions Guide's reference lists, so it says
  what the function does.
- **Short calls and `_with`.** A public function whose C++ counterpart has
  default arguments comes in two forms: the C++ name takes only the required
  arguments and passes the C++ defaults, and `name_with` takes every argument
  in the C++ order. The short form's doc comment names the defaults it uses.
  Keep the default values exactly the C++ ones (a C++ `VgColor{}` is opaque
  white; `k_color_auto` is `Color(0)`): the golden scenes call both forms.

---

## Verification against VanGUI 2.0

VanGUI-RS is a statement-by-statement port of the C++ VanGUI 2.0, and the
tests hold it to the C++ library's exact output.

| Check | What it compares |
|---|---|
| **Golden scenes** | The default font atlas and eight scripted scenes (every draw-list primitive, widgets, interaction, sliders and inputs, tables, menus, text editing, themes) rendered by the C++ library and by VanGUI-RS. The draw data must be identical, every float compared bit for bit, and so must the framebuffer. |
| **FreeType** | Eight font atlases built with the C++ library's FreeType rasterizer (every hinting and style flag, merged fonts, shading, unsnapped offsets): every glyph's metrics bit for bit and every atlas pixel. |
| **Number formatting** | 4,175 `printf` and `from_chars` cases recorded from the MSVC runtime, matched exactly. |
| **API coverage** | Every function the C++ public headers declare has a Rust counterpart. |
| **Test suites** | The C++ test suites, ported test for test. |

The reference data in `tests/golden` comes from the C++ library itself, built
with the same scenes. A new scene goes into the C++ reference and, with the
same calls, into `crates/vangui/tests/golden.rs`.

---

## Verification of the media decoders

The audio and video decoders written in Rust are checked against Windows' own
codecs. The test signals and images in `tests/media` were encoded with ACM,
Media Foundation and WIC, and Windows' decode of each file is stored next to it
(`reference.txt` describes every file).

| Decoder | Compared with | Requirement |
|---|---|---|
| IMA ADPCM, Microsoft ADPCM, µ-law, A-law | the ACM codecs' decode | identical samples |
| FLAC | the source the FLAC encoder was given | identical samples |
| MP3 (MPEG-1, 2, 2.5; mid/side and intensity stereo) | the MP3 Decoder MFT | within one 16-bit step (Windows' own output precision) |
| JPEG (4:2:0, 4:2:2, 4:4:4, greyscale) and Motion-JPEG | WIC's decode | identical pixels |
| Animated GIF | frames encoded by WIC, composited | identical pixels |
| MP4 / H.264 and AAC through Media Foundation | the synthetic frames and tones encoded | every frame identified, both tones present |

---

## System bindings

The backends' bindings in `crates/vangui/src/backends/sys` are written by hand,
and two tools keep them honest. Both need Visual Studio and the Windows SDK.

- **`tools/check_ffi_layout.py`** compiles every `#[repr(C)]` struct of the
  bindings against the real headers (the Windows SDK, and the SDL, GLFW,
  Allegro, WebGPU and FreeType headers in `third_party/`) and writes Rust tests
  that assert the same size, every field offset and the value of every
  constant: `sys/layout_tests.rs`, `sys/layout_third_party.rs` and
  `crates/vangui/src/text/freetype_layout.rs`.
- **`tools/gen_com_vtables.py`** reads the vtable slot of every COM method the
  backends call (Direct3D, DXGI, Media Foundation) from the SDK's IDL files
  into `sys/vtbl.rs`, so no method index is ever written by hand.

Run them after changing a binding; `cargo test` then fails on any mismatch.

---

## Generated files

| File | Generator | From |
|---|---|---|
| The reference lists in `VanGUI-RS_Functions_Guide.md` | `tools/gen_functions_guide.py` (`--check` verifies them) | the doc comments of every public function |
| `crates/vangui/src/text/default_font_data.rs` | `tools/gen_default_font.py` | the C++ library's embedded Inter |
| `crates/vangui/src/text/glyph_ranges_data.rs` | `tools/gen_glyph_ranges.py` | the C++ library's CJK glyph ranges |
| `crates/vangui/src/audio/mp3_tables.rs` | `tools/gen_mp3_tables.py` (`--check`) | the ISO/IEC 11172-3 Huffman trees and synthesis window, via PDMP3 |
| `crates/vangui/src/backends/sdlgpu3/shaders.rs` | `tools/gen_sdlgpu3_shaders.py` | the C++ library's precompiled SDL GPU shaders |
| `crates/vangui/src/backends/sys/vtbl.rs` | `tools/gen_com_vtables.py` | the Windows SDK IDL files |
| The FFI layout tests | `tools/check_ffi_layout.py` | the system and third-party headers |

Generated files say so in their first lines; edit the generator, not the
output.

---

## Documentation

### API reference

The API reference is generated by rustdoc from the doc comments, so it always
matches the code and is not checked in. `.github/workflows/docs.yml` builds it
on every push to `main` and publishes it with GitHub Pages at
<https://teamvanilla.github.io/VanGUI-RS/>. It is built for Windows, so it
covers the Win32 and Direct3D backends too. Turn it on once in the repository
settings: Pages > Build and deployment > Source: GitHub Actions.

To build it locally and open it in your browser:

```powershell
cargo doc --workspace --no-deps --open
```

It is written to `target/doc/vangui/index.html`, with a search box over every
type, function and signature; the backends are under `vangui::backends` and the
CPU renderer under `vangui::software`. Rustdoc warnings are errors here, so a
broken link in a doc comment fails the build.

### Guides and comments

- The **README** presents the library; the **Functions Guide** documents the
  public API area by area. Each guide section ends with a reference list
  between `<!-- FNS:BEGIN ... -->` and `<!-- FNS:END -->` markers, written by
  `py tools/gen_functions_guide.py`; the hand-written text around the markers
  is free to edit. `py tools/gen_functions_guide.py --check` fails when a list
  is stale or a public function belongs to no section.
- **Module documentation** (`//!`) opens every source file: what the module
  does, how it is used, and what input it refuses.

---

*Built and maintained by [TsyVM](https://github.com/TsyVM) · [TeamVanilla](https://www.teamvanilla.org/)*
