//! # VanGUI-RS backends
//!
//! Platform and renderer backends for [`vangui`] (port of the C++ `backends/`
//! tree). Every backend implements [`vangui::platform::Platform`] or
//! [`vangui::platform::Renderer`] (some add methods that take the context,
//! where the C++ backend used the current context).
//!
//! | C++ backend | Rust module |
//! |---|---|
//! | `win32/vg_platform_win32.vg`, `win32/vg_audio_win32.h` | [`win32`], [`win32::audio`] |
//! | `dx9/vg_renderer_dx9.vg` | [`dx9`] |
//! | `dx10/vg_renderer_dx10.vg`, `dx10/vg_blur_dx10.h` | [`dx10`], [`dx10::blur`] |
//! | `dx11/vg_renderer_dx11.vg`, `dx11/vg_blur_dx11.h` | [`dx11`], [`dx11::blur`] |
//! | `dx12/vg_renderer_dx12.vg` | [`dx12`] |
//! | `opengl3/vg_renderer_opengl3.vg`, `opengl3/vg_gl3_loader.h` | [`opengl3`], [`opengl3::loader`] |
//! | `opengl2/vg_renderer_opengl2.vg` | [`opengl2`] |
//! | `vulkan/vg_renderer_vulkan.vg` | [`vulkan`] |
//! | `webgpu/vg_renderer_webgpu.vg` | [`webgpu`] |
//! | `osx/vg_platform_osx.h`, `osx/vg_platform_osx.mm` | `osx` (macOS) |
//! | `metal/vg_renderer_metal.vg` | `metal` (macOS, iOS) |
//! | `glfw/vg_platform_glfw.vg` | [`glfw`] |
//! | `glut/vg_platform_glut.vg` | [`glut`] |
//! | `allegro5/vg_backend_allegro5.vg` | [`allegro5`] |
//! | `android/vg_platform_android.vg` | `android` (Android) |
//! | `sdl2/vg_platform_sdl2.vg` | [`sdl2`] |
//! | `sdlrenderer2/vg_renderer_sdlrenderer2.vg` | [`sdlrenderer2`] |
//! | `sdl3/vg_platform_sdl3.vg` | [`sdl3`] (+ [`sdl3::AudioDeviceSdl3`]) |
//! | `sdlrenderer3/vg_renderer_sdlrenderer3.vg` | [`sdlrenderer3`] |
//! | `sdlgpu3/vg_renderer_sdlgpu3.vg`, `vg_sdlgpu3_shaders.h` | [`sdlgpu3`], [`sdlgpu3::shaders`] |
//!
//! No third-party crates: the OS and graphics APIs are declared by hand in
//! [`sys`]. Windows system DLLs are bound with `raw-dylib`; optional libraries
//! are loaded at run time, so a missing one makes `init()` return false.

#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

pub mod app;
pub mod sys;

/// Most input events a platform backend keeps between two `poll_events()`
/// calls (an application that never polls cannot make the queue grow without
/// bound); the C++ macOS / Android backends cap their queues the same way.
/// The oldest events are kept: later ones are dropped until the next poll.
pub const MAX_PENDING_EVENTS: usize = 8192;

#[cfg(windows)]
pub mod win32;
#[cfg(windows)]
pub mod dx9;
#[cfg(windows)]
pub mod dx10;
#[cfg(windows)]
pub mod dx11;
#[cfg(windows)]
pub mod dx12;
pub mod glfw;
pub mod allegro5;
#[cfg(any(target_os = "android", test))]
pub mod android;
pub mod glut;
pub mod opengl2;
pub mod opengl3;
#[cfg(any(target_os = "macos", test))]
pub mod osx;
#[cfg(any(target_os = "macos", target_os = "ios", test))]
pub mod metal;
pub mod sdl2;
pub mod sdl3;
pub mod sdlgpu3;
pub mod sdlrenderer2;
pub mod sdlrenderer3;
pub mod vulkan;
pub mod webgpu;
