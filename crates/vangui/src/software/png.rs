//! PNG encoder and decoder with no dependencies (port of `encode_png`,
//! `write_png`, `decode_png` and `read_png` from
//! `backends/software/vg_renderer_software.vg`; 1.x `misc/vangui_raster`).
//!
//! The encoder writes 8-bit RGBA, filter "Up" on every row but the first,
//! one fixed-Huffman DEFLATE block: the same bytes as the C++ encoder. The
//! decoder takes 8-bit grey, grey+alpha, RGB, RGBA and palette images (not
//! interlaced), up to 16384 x 16384, and rejects malformed or oversized data.

use crate::software::image::Image;
use crate::software::zlib;
use std::io::Read;
use std::path::Path;

/// Largest side accepted by the decoder.
pub const MAX_DIMENSION: u32 = 16384;
/// Largest file (and compressed data) the readers accept.
pub const MAX_FILE_BYTES: usize = 1 << 30;

const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// Why a PNG could not be read or written.
#[derive(Debug)]
pub enum PngError {
    /// Reading or writing the file failed.
    Io(std::io::Error),
    /// The image has no pixels, or fewer bytes than its size needs.
    EmptyImage,
    /// Not a PNG, or a damaged one.
    Malformed(&'static str),
    /// A valid PNG this decoder does not read (16-bit, interlaced, ...).
    Unsupported(&'static str),
    /// Larger than [`MAX_DIMENSION`] or [`MAX_FILE_BYTES`].
    TooLarge,
}

impl core::fmt::Display for PngError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PngError::Io(e) => write!(f, "I/O error: {e}"),
            PngError::EmptyImage => f.write_str("empty image"),
            PngError::Malformed(w) => write!(f, "malformed PNG: {w}"),
            PngError::Unsupported(w) => write!(f, "unsupported PNG: {w}"),
            PngError::TooLarge => f.write_str("image too large"),
        }
    }
}

impl std::error::Error for PngError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PngError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for PngError {
    fn from(e: std::io::Error) -> Self { PngError::Io(e) }
}

fn put_chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let c = zlib::crc32(&png[start..], 0);
    png.extend_from_slice(&c.to_be_bytes());
}

/// Encodes `width` x `height` RGBA8 pixels; empty when the arguments do not
/// describe an image.
pub fn encode_png_rgba(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let stride = width as usize * 4;
    if width == 0 || height == 0 || rgba.len() < stride * height as usize {
        return Vec::new();
    }
    let mut png = SIGNATURE.to_vec();
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    put_chunk(&mut png, b"IHDR", &ihdr);
    // Filter "Up" for every row but the first (great for flat UI imagery).
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for y in 0..height as usize {
        let row = &rgba[y * stride..(y + 1) * stride];
        if y == 0 {
            raw.push(0);
            raw.extend_from_slice(row);
            continue;
        }
        raw.push(2);
        let up = &rgba[(y - 1) * stride..y * stride];
        raw.extend(row.iter().zip(up).map(|(&c, &u)| c.wrapping_sub(u)));
    }
    put_chunk(&mut png, b"IDAT", &zlib::compress(&raw));
    put_chunk(&mut png, b"IEND", &[]);
    png
}

/// Encodes an image as PNG bytes (empty for an empty image).
pub fn encode_png(img: &Image) -> Vec<u8> {
    if img.is_empty() || !img.is_well_formed() {
        return Vec::new();
    }
    encode_png_rgba(&img.rgba, img.width, img.height)
}

/// Writes an image as a PNG file.
pub fn write_png(path: impl AsRef<Path>, img: &Image) -> Result<(), PngError> {
    let png = encode_png(img);
    if png.is_empty() {
        return Err(PngError::EmptyImage);
    }
    std::fs::write(path, png)?;
    Ok(())
}

#[inline]
fn be32(p: &[u8]) -> u32 { u32::from_be_bytes([p[0], p[1], p[2], p[3]]) }

#[inline]
fn paeth(a: i32, b: i32, c: i32) -> u8 {
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    (if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }) as u8
}

/// Decodes PNG bytes into an RGBA8 image.
pub fn decode_png(data: &[u8]) -> Result<Image, PngError> {
    if data.len() < 8 || data[..8] != SIGNATURE {
        return Err(PngError::Malformed("no PNG signature"));
    }
    let size = data.len();
    let mut pos = 8usize;
    let (mut w, mut h, mut depth, mut ctype, mut interlace) = (0u32, 0u32, 0u8, 0u8, 0u8);
    let mut have_header = false;
    let mut idat: Vec<u8> = Vec::new();
    let mut palette = [[0u8; 4]; 256];
    let mut palette_size = 0usize;
    while pos + 12 <= size {
        let len = be32(&data[pos..]) as usize;
        if len > size - pos - 12 {
            return Err(PngError::Malformed("chunk runs past the end"));
        }
        let kind = &data[pos + 4..pos + 8];
        let body = &data[pos + 8..pos + 8 + len];
        match kind {
            b"IHDR" => {
                if len < 13 {
                    return Err(PngError::Malformed("short IHDR"));
                }
                w = be32(body);
                h = be32(&body[4..]);
                depth = body[8];
                ctype = body[9];
                interlace = body[12];
                have_header = true;
            }
            b"PLTE" => {
                palette_size = core::cmp::min(len / 3, 256);
                for (i, e) in palette.iter_mut().enumerate().take(palette_size) {
                    *e = [body[i * 3], body[i * 3 + 1], body[i * 3 + 2], 255];
                }
            }
            b"tRNS" if ctype == 3 => {
                for (i, &a) in body.iter().enumerate().take(256) {
                    palette[i][3] = a;
                }
            }
            b"IDAT" => {
                if idat.len() + len > MAX_FILE_BYTES {
                    return Err(PngError::TooLarge);
                }
                idat.extend_from_slice(body);
            }
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    if !have_header || w == 0 || h == 0 {
        return Err(PngError::Malformed("missing or empty IHDR"));
    }
    if w > MAX_DIMENSION || h > MAX_DIMENSION {
        return Err(PngError::TooLarge);
    }
    if depth != 8 {
        return Err(PngError::Unsupported("bit depth other than 8"));
    }
    if interlace != 0 {
        return Err(PngError::Unsupported("interlaced"));
    }
    let channels: usize = match ctype {
        6 => 4,
        2 => 3,
        4 => 2,
        0 | 3 => 1,
        _ => return Err(PngError::Unsupported("colour type")),
    };
    if ctype == 3 && palette_size == 0 {
        return Err(PngError::Malformed("palette image without PLTE"));
    }
    let stride = w as usize * channels;
    let expected = (stride + 1) * h as usize;
    let mut raw = Vec::with_capacity(expected);
    if !zlib::inflate_into(&idat, expected, &mut raw) || raw.len() < expected {
        return Err(PngError::Malformed("bad or short image data"));
    }
    let mut img = Image { width: w, height: h, rgba: vec![0u8; w as usize * h as usize * 4] };
    let mut prior = vec![0u8; stride];
    let mut cur = vec![0u8; stride];
    for y in 0..h as usize {
        let src = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let ft = src[0];
        if ft > 4 {
            return Err(PngError::Malformed("unknown row filter"));
        }
        for i in 0..stride {
            let a = if i >= channels { cur[i - channels] as i32 } else { 0 };
            let b = prior[i] as i32;
            let c = if i >= channels { prior[i - channels] as i32 } else { 0 };
            let pred = match ft {
                1 => a,
                2 => b,
                3 => (a + b) >> 1,
                4 => paeth(a, b, c) as i32,
                _ => 0,
            };
            cur[i] = src[1 + i].wrapping_add(pred as u8);
        }
        let dst_row = &mut img.rgba[y * w as usize * 4..(y + 1) * w as usize * 4];
        for (x, dst) in dst_row.chunks_exact_mut(4).enumerate() {
            let p = &cur[x * channels..x * channels + channels];
            if ctype == 3 {
                let e = palette[if (p[0] as usize) < palette_size { p[0] as usize } else { 0 }];
                dst.copy_from_slice(&e);
            } else if channels >= 3 {
                dst[..3].copy_from_slice(&p[..3]);
                dst[3] = if channels == 4 { p[3] } else { 255 };
            } else {
                dst[0] = p[0];
                dst[1] = p[0];
                dst[2] = p[0];
                dst[3] = if channels == 2 { p[1] } else { 255 };
            }
        }
        core::mem::swap(&mut prior, &mut cur);
    }
    Ok(img)
}

/// Reads at most `limit` bytes of a file; `TooLarge` past it.
pub(crate) fn read_file_limited(path: &Path, limit: usize) -> Result<Vec<u8>, PngError> {
    let f = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    f.take(limit as u64 + 1).read_to_end(&mut buf)?;
    if buf.len() > limit {
        return Err(PngError::TooLarge);
    }
    Ok(buf)
}

/// Reads a PNG file.
pub fn read_png(path: impl AsRef<Path>) -> Result<Image, PngError> {
    decode_png(&read_file_limited(path.as_ref(), MAX_FILE_BYTES)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangui::Color;

    fn gradient(w: u32, h: u32) -> Image {
        let mut img = Image::new(w, h, Color::TRANSPARENT);
        for y in 0..h {
            for x in 0..w {
                img.set(x, y, Color::rgba((x * 7) as u8, (y * 13) as u8, ((x + y) * 3) as u8, (255 - x % 256) as u8));
            }
        }
        img
    }

    #[test]
    fn round_trip() {
        for (w, h) in [(1, 1), (7, 3), (64, 40), (300, 2)] {
            let img = gradient(w, h);
            let png = encode_png(&img);
            assert_eq!(&png[..8], &SIGNATURE);
            assert_eq!(decode_png(&png).expect("decodes"), img);
        }
        assert!(encode_png(&Image::default()).is_empty());
    }

    #[test]
    fn decodes_other_colour_types_and_filters() {
        // Build an RGB (type 2) image with every filter type by hand.
        let (w, h) = (5u32, 5u32);
        let mut raw = Vec::new();
        let mut rows: Vec<Vec<u8>> = Vec::new();
        for y in 0..h {
            rows.push((0..w * 3).map(|i| (i * 11 + y * 29) as u8).collect());
        }
        for y in 0..h as usize {
            let ft = y as u8; // 0 none, 1 sub, 2 up, 3 average, 4 paeth
            raw.push(ft);
            let row = &rows[y];
            let prior: Vec<u8> = if y > 0 { rows[y - 1].clone() } else { vec![0; row.len()] };
            for i in 0..row.len() {
                let a = if i >= 3 { row[i - 3] as i32 } else { 0 };
                let b = prior[i] as i32;
                let c = if i >= 3 { prior[i - 3] as i32 } else { 0 };
                let pred = match ft {
                    1 => a,
                    2 => b,
                    3 => (a + b) >> 1,
                    4 => paeth(a, b, c) as i32,
                    _ => 0,
                };
                raw.push(row[i].wrapping_sub(pred as u8));
            }
        }
        let mut png = SIGNATURE.to_vec();
        let mut ihdr = [0u8; 13];
        ihdr[0..4].copy_from_slice(&w.to_be_bytes());
        ihdr[4..8].copy_from_slice(&h.to_be_bytes());
        ihdr[8] = 8;
        ihdr[9] = 2;
        put_chunk(&mut png, b"IHDR", &ihdr);
        put_chunk(&mut png, b"IDAT", &zlib::compress(&raw));
        put_chunk(&mut png, b"IEND", &[]);
        let img = decode_png(&png).expect("decodes");
        for y in 0..h {
            for x in 0..w {
                let r = &rows[y as usize][(x * 3) as usize..(x * 3 + 3) as usize];
                assert_eq!(img.at(x, y), Color::rgba(r[0], r[1], r[2], 255), "({x},{y})");
            }
        }

        // Palette (type 3) with transparency.
        let mut png = SIGNATURE.to_vec();
        ihdr[0..4].copy_from_slice(&2u32.to_be_bytes());
        ihdr[4..8].copy_from_slice(&1u32.to_be_bytes());
        ihdr[9] = 3;
        put_chunk(&mut png, b"IHDR", &ihdr);
        put_chunk(&mut png, b"PLTE", &[255, 0, 0, 0, 0, 255]);
        put_chunk(&mut png, b"tRNS", &[128]);
        put_chunk(&mut png, b"IDAT", &zlib::compress(&[0, 0, 1]));
        put_chunk(&mut png, b"IEND", &[]);
        let img = decode_png(&png).expect("palette decodes");
        assert_eq!(img.at(0, 0), Color::rgba(255, 0, 0, 128));
        assert_eq!(img.at(1, 0), Color::rgba(0, 0, 255, 255));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(matches!(decode_png(b"not a png"), Err(PngError::Malformed(_))));
        let good = encode_png(&gradient(8, 8));
        // Truncated anywhere inside the image data.
        for n in [8, 20, 33, 40, good.len() - 13] {
            assert!(decode_png(&good[..n]).is_err(), "truncated at {n}");
        }
        // Oversized header.
        let mut big = good.clone();
        big[16..20].copy_from_slice(&20000u32.to_be_bytes());
        assert!(matches!(decode_png(&big), Err(PngError::TooLarge)));
        // 16-bit depth.
        let mut deep = good.clone();
        deep[24] = 16;
        assert!(matches!(decode_png(&deep), Err(PngError::Unsupported(_))));
    }

    #[test]
    fn file_round_trip() {
        let dir = std::env::temp_dir().join(format!("vangui_png_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.png");
        let img = gradient(16, 9);
        write_png(&path, &img).unwrap();
        assert_eq!(read_png(&path).unwrap(), img);
        assert!(matches!(write_png(&path, &Image::default()), Err(PngError::EmptyImage)));
        assert!(matches!(read_png(dir.join("missing.png")), Err(PngError::Io(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
