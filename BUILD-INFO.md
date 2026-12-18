# VanGUI-RS 1.0.0 — build record

Source only. Nothing in this repository is prebuilt: Cargo builds the crate
when you use it, and it needs nothing but `std`.

## Toolchain

| | |
|---|---|
| Rust | rustc 1.94.0 (4a4ef493e 2026-03-02), cargo 1.94.0 |
| Minimum Rust | 1.85 (`rust-version` in `Cargo.toml`) |
| Edition | 2021 |
| Dependencies | none (no third-party crates, no build scripts) |
| Lints | compiler, rustdoc and clippy warnings denied (workspace lint table) |
| Host | Windows 11 x64; Intel Arc 140V GPU (Direct3D 9–12, OpenGL 4.6, Vulkan) |
| Date | 2026-12-18 |

## Target matrix

| Target | Checked with | Result |
|---|---|---|
| `x86_64-pc-windows-msvc` | `cargo build`, `cargo clippy`, `cargo doc`, `cargo test --workspace` | clean; 28 test suites, 562 tests passed, 35 ignored (doc examples marked `ignore`) |
| `aarch64-apple-darwin` | `cargo clippy --workspace --all-targets` | clean |
| `x86_64-apple-darwin` | `cargo clippy --workspace --all-targets` | clean |
| `aarch64-apple-ios` | `cargo clippy --workspace --all-targets` | clean |
| `aarch64-linux-android` | `cargo clippy --workspace --all-targets` | clean |

No Linux target was installed.

## Backends run on this machine

Each runtime test opens a real window or device, drives input through the
platform backend, renders a frame and compares it with the software renderer.

| Backend | Result vs. software |
|---|---|
| Win32 + Direct3D 9, 10, 11, 12 | 99.29% of pixels within tolerance (D3D12 with the debug layer on: no errors) |
| OpenGL 2, OpenGL 3 (3.3 core) | 99.77% |
| Vulkan | 99.44% |
| GLFW + OpenGL 3, GLUT + OpenGL 2 | 99.29% |
| SDL 2 + SDL_Renderer | 99.16% |
| SDL 3 + SDL_Renderer, SDL GPU (Direct3D 12, Vulkan) | 99.16%, 99.29% |
| Allegro 5 | 99.29% |
| WebGPU (wgpu-native: default, Vulkan, Direct3D 12) | 99.29% |

The libraries the runtime tests loaded, from each project's official release:
SDL 2.32.10, SDL 3.4.22, GLFW 3.5.1, freeglut 3.8.0 (built from source),
Allegro 5.2.11, wgpu-native 29.0.1.1, FreeType 2.15.0 (built from source, the
same build the C++ reference used). They are not part of this repository;
[`third_party/README.md`](third_party/README.md) has the download sources and
checksums. A runtime test skips a backend whose library is missing. Media
Foundation, ACM and WIC are part of Windows.

## Media decoders against Windows

| Decoder | Reference (tests/media, made with Windows' codecs) | Result |
|---|---|---|
| IMA ADPCM, MS ADPCM, µ-law, A-law WAV | ACM's decode | bit for bit (6 files) |
| FLAC | the source the FLAC Encoder MFT encoded | bit for bit (2 files) |
| MP3 (MPEG-1, 2, 2.5; mid/side, intensity) | the MP3 Decoder MFT | within one 16-bit step (8 files) |
| JPEG (4:2:0, 4:2:2, 4:4:4, grey), Motion-JPEG AVI | WIC's decode | bit for bit (4 stills, 4 frames) |
| Animated GIF | frames WIC decodes as written, composited | identical |
| MP4 (H.264 + AAC) through Media Foundation | the synthetic frames and tones encoded | every frame identified, both tones found |

## Verified

```
cargo test --workspace                          28 suites, 562 passed
cargo clippy --workspace --all-targets          clean (and on the four cross targets)
cargo doc --workspace --no-deps                 clean
C++ API coverage                                2,114 / 2,114 C++ API names covered
py tools/gen_functions_guide.py --check         3,722 / 3,722 public functions listed
py tools/gen_mp3_tables.py --check              MP3 tables match their checked source
```

The golden tests compare the draw data of eight scenes with the C++ library's,
every float bit for bit, and the software framebuffer pixel for pixel; the
FreeType test compares eight FreeType atlases with the C++ library's the same
way. A copy of the delivered folder built and tested on its own, with no
third-party libraries present, passed the same 562 tests (the tests that need
a missing library return early).

## What ships

The crate with its tests and examples, the golden reference data
(`tests/golden/`), the test media and Windows' decodes of them
(`tests/media/`), the fonts the tests load (`misc/fonts/`), the tools, and the
documentation. No binaries and no third-party libraries.

## Other targets

Linux needs a build on a Linux machine.
