# third_party — libraries for the runtime-loaded backends' tests

The SDL / GLFW / GLUT / Allegro / WebGPU backends and the FreeType rasterizer
load their libraries at run time (no link-time dependency, no crates). Their
runtime tests look for the DLLs in `third_party/bin/` (added to the DLL search
path by the tests, or loaded by full path) and skip when a library is missing.
Nothing here is needed to build the workspace.

Downloaded 2026-12-17 from each project's official GitHub release, size and
SHA-256 checked against the digests GitHub publishes for the release assets:

| File | Source | SHA-256 |
|---|---|---|
| `SDL2-2.32.10-win32-x64.zip` | github.com/libsdl-org/SDL release-2.32.10 | `6cf9706eefd0a4a06dc764007934d428afaf029fabdd408a9e646048c91e18fb` |
| `SDL3-3.4.22-win32-x64.zip` | github.com/libsdl-org/SDL release-3.4.22 | `274a51d063f1e66dc4a529af80e52e5f9de382be3f045b84f0560d76b277f417` |
| `glfw-3.5.1.bin.WIN64.zip` | github.com/glfw/glfw 3.5.1 | `34c6766043e09ad9c6e88b5636a5f34d1f2857aae828768c5bf2016dc8821a93` |
| `freeglut-3.8.0.tar.gz` (source) | github.com/freeglut/freeglut v3.8.0 | `674dcaff25010e09e450aec458b8870d9e98c46f99538db457ab659b321d9989` |
| `allegro-x86_64-w64-mingw32-gcc-15.2.0-posix-seh-dynamic-5.2.11.3.zip` | github.com/liballeg/allegro5 5.2.11.3 | `f9a02e841d956b05f032f8dca70dab3972ffd0972a94ea0c4453e0190c0429a0` |
| `wgpu-windows-x86_64-msvc-release.zip` | github.com/gfx-rs/wgpu-native v29.0.1.1 | `7e67d7445c42aeb85e30f88930fd8d7d83ee769e3390aeb1ada75ebf3cf78132` |
| `SDL2-devel-2.32.10-VC.zip` (headers) | github.com/libsdl-org/SDL release-2.32.10 | `af347939395a58b365846aaea27391e69f9ec9d4dd650d6ac40802159b418a6e` |
| `SDL3-devel-3.4.22-VC.zip` (headers) | github.com/libsdl-org/SDL release-3.4.22 | `8e2abf2c6a0d91593b1cc9af6da5368f916da7fc8defae1bb1921247ba30954b` |
| `freetype-2.15.0.tar.xz` (source) | download.savannah.gnu.org/releases/freetype | `93cd47eb719c325107f2d3cf087d06299e944c3b48a40b55537302304dea1dd5` |
| `pdmp3/pdmp3.c` (source) | raw.githubusercontent.com/technosaurus/PDMP3/master/pdmp3.c | `3fa7df3b90d47696e656cb0d277296f19048832432c4b2a0584b64c71bfc1ff7` |

The two SDL development packages (downloaded with the user's approval after
the first six) are used only for their headers: the SDL structure layouts of
the Rust declarations are checked against them with MSVC.

FreeType 2.15.0 (downloaded 2026-12-18 with the user's approval, for the
run-time FreeType rasterizer): the archive's GPG signature
(`freetype-2.15.0.tar.xz.sig`) is good for key
`E306 7470 7856 409F F194 8010 BE6C 3AAC 63AD 8E3F` (Werner Lemberg, the FreeType
maintainer; key from keyserver.ubuntu.com), and the
archive is byte-identical to the copy on FreeType's SourceForge project.

Layout: `downloads/<name>/` holds each archive as downloaded; `<name>/` its
extracted contents; `bin/` the DLLs the tests load:

- `SDL2.dll`, `SDL3.dll` — from the SDL zips.
- `freetype.dll` — built here from the FreeType source with CMake 4.2 and
  MSVC: `cmake -S freetype-2.15.0 -B freetype-build -A x64
  -DBUILD_SHARED_LIBS=ON -DFT_DISABLE_ZLIB=ON -DFT_DISABLE_BZIP2=ON
  -DFT_DISABLE_PNG=ON -DFT_DISABLE_HARFBUZZ=ON -DFT_DISABLE_BROTLI=ON`, then
  `cmake --build freetype-build --config Release` (no dependencies of its
  own). `freetype-build/` keeps the import library and the generated config
  headers for the C++ reference build and the FFI layout check
  (`tools/check_ffi_layout.py`). `crates/vangui/tests/freetype.rs` loads
  this DLL.
- `glfw3.dll` — `glfw-3.5.1.bin.WIN64/lib-vc2022/`.
- `freeglut.dll` — built here from the freeglut source with CMake 4.2 and
  MSVC (Visual Studio 18): `cmake -S freeglut/freeglut-3.8.0 -B freeglut/build
  -A x64 -DFREEGLUT_BUILD_SHARED_LIBS=ON -DFREEGLUT_BUILD_STATIC_LIBS=OFF
  -DFREEGLUT_BUILD_DEMOS=OFF -DFREEGLUT_REPLACE_GLUT=OFF`, then
  `cmake --build freeglut/build --config Release`.
- `allegro-5.2.dll`, `allegro_primitives-5.2.dll` — `allegro/bin/` of the
  Allegro zip (a MinGW build).
- `libgcc_s_seh-1.dll`, `libstdc++-6.dll`, `libwinpthread-1.dll` — the MinGW
  runtime the Allegro DLLs import (not in Allegro's package); copied from Git
  for Windows (`C:\Program Files\Git\mingw64\bin`), which Allegro loads with.
- `wgpu_native.dll` — `lib/` of the wgpu-native zip (its `include/webgpu/`
  headers are the reference for the WebGPU declarations).

The SDL runtime zips carry no headers; the SDL declarations follow the
headers of the SDL development packages above.

PDMP3 (downloaded 2026-12-18 with the user's approval, for the MP3 decoder's
tables): a public-domain (The Unlicense) MPEG audio Layer III decoder by
Krister Lagerstrom. Only its data tables are used — the Huffman code trees and
the synthesis window of ISO/IEC 11172-3, which cannot be computed — read by
`tools/gen_mp3_tables.py` (which checks the SHA-256 above and that every tree
is a complete prefix code) into `crates/vangui/src/audio/mp3_tables.rs`. The
decoder (`crates/vangui/src/audio/mp3.rs`) is VanGUI-RS code written from the
standard.
