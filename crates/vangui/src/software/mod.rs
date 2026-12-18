//! # VanGUI-RS — software renderer and image tools
//!
//! Port of the C++ `backends/software` folder:
//!
//! | C++                          | Rust                                   |
//! |------------------------------|----------------------------------------|
//! | `VgRendererSoftware`         | [`SoftwareRenderer`]                   |
//! | `VgImage`                    | [`Image`]                              |
//! | `encode_png` / `write_png`   | [`png::encode_png`] / [`png::write_png`] |
//! | `decode_png` / `read_png`    | [`png::decode_png`] / [`png::read_png`]  |
//! | `crop_image`, `compare_images` | [`crop_image`], [`compare_images`]   |
//! | `rasterize_draw_data` (+ options), `rasterize_draw_list`, `rasterize_coverage` | [`image_tools`] |
//! | `capture_frame`, `capture_screen`, `capture_window` | [`image_tools`] |
//! | `VgImageCache`, `VgImageFile` | [`ImageCache`], [`ImageFile`]         |
//!
//! No dependencies besides the core crate: the PNG codec and its zlib
//! implementation ([`zlib`]) are written here. The renderer produces the same
//! pixels as the C++ one for the same draw data (see `tests/golden.rs`).

#![forbid(unsafe_code)]
#![allow(clippy::too_many_arguments)]

pub mod image;
pub mod image_tools;
pub mod png;
pub mod renderer;
pub mod zlib;

pub use image::{compare_images, crop_image, Image, ImageDiff};
pub use image_tools::{
    capture_frame, capture_screen, capture_window, rasterize_coverage, rasterize_draw_data, rasterize_draw_data_into,
    rasterize_draw_list, ImageCache, ImageFile, RasterOptions, TextureResolver,
};
pub use png::{decode_png, encode_png, read_png, write_png, PngError};
pub use renderer::SoftwareRenderer;
