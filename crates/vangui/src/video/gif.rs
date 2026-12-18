//! GIF decoder (GIF87a / GIF89a), written from the specification, for
//! animated GIF playback and GIF images. Rust addition: the C++ player reads
//! only AVI.
//!
//! What it does: parses the stream once (screen descriptor, global and local
//! colour tables, graphic control extensions, NETSCAPE loop count) and
//! composites frames on demand onto an RGBA canvas the way browsers do: the
//! canvas starts transparent; disposal 2 clears the frame's rectangle to
//! transparent, disposal 3 restores what was under it; the transparent
//! index leaves the canvas as it is; interlaced images are de-interlaced.
//! Delays under 20 ms play as 100 ms, as browsers do.
//!
//! What it refuses: anything without a GIF signature or with no image.
//! LZW data that is cut short or corrupt draws the pixels decoded so far
//! (the rest of the frame stays as it was), as browsers do.

use super::{VideoFrame, VIDEO_MAX_DIMENSION, VIDEO_MAX_PIXELS};

/// One image of the stream, still LZW-coded.
#[derive(Clone, Debug)]
struct Image {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    interlaced: bool,
    palette: Option<Vec<[u8; 3]>>,
    min_code_size: u8,
    data: Vec<u8>,  // the sub-blocks joined
    delay_cs: u32, // hundredths of a second
    disposal: u8,
    transparent: Option<u8>,
}

/// A parsed GIF.
#[derive(Clone, Debug)]
pub(crate) struct Gif {
    pub width: u32,
    pub height: u32,
    /// NETSCAPE2.0 loop count (0 = forever), when the file has one.
    pub loop_count: Option<u16>,
    palette: Vec<[u8; 3]>,
    images: Vec<Image>,
}

const MAX_IMAGES: usize = 1 << 16;

impl Gif {
    pub(crate) fn parse(b: &[u8]) -> Result<Gif, String> {
        let fail = |m: &str| Err(format!("GIF: {m}"));
        if b.len() < 13 || (&b[..6] != b"GIF87a" && &b[..6] != b"GIF89a") {
            return fail("not a GIF file");
        }
        let width = u16::from_le_bytes([b[6], b[7]]) as u32;
        let height = u16::from_le_bytes([b[8], b[9]]) as u32;
        let flags = b[10];
        let mut p = 13;
        let mut palette = Vec::new();
        if flags & 0x80 != 0 {
            let n = 2usize << (flags & 7);
            if p + 3 * n > b.len() {
                return fail("truncated colour table");
            }
            palette = b[p..p + 3 * n].chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            p += 3 * n;
        }
        let mut gif = Gif { width, height, loop_count: None, palette, images: Vec::new() };
        // The pending graphic control extension: (delay, disposal, transparent).
        let mut gce: (u16, u8, Option<u8>) = (0, 0, None);
        let sub_blocks = |p: &mut usize, out: Option<&mut Vec<u8>>| -> bool {
            let mut out = out;
            loop {
                let Some(&n) = b.get(*p) else { return false };
                *p += 1;
                if n == 0 {
                    return true;
                }
                let n = n as usize;
                if *p + n > b.len() {
                    if let Some(o) = out.as_deref_mut() {
                        o.extend_from_slice(&b[*p..]); // a cut file: keep what is there
                    }
                    *p = b.len();
                    return false;
                }
                if let Some(o) = out.as_deref_mut() {
                    o.extend_from_slice(&b[*p..*p + n]);
                }
                *p += n;
            }
        };
        while p < b.len() {
            match b[p] {
                0x3B => break, // trailer
                0x21 => {
                    let Some(&label) = b.get(p + 1) else { break };
                    p += 2;
                    if label == 0xF9 && p + 6 <= b.len() && b[p] >= 4 {
                        let f = b[p + 1];
                        gce = (u16::from_le_bytes([b[p + 2], b[p + 3]]), (f >> 2) & 7, (f & 1 != 0).then_some(b[p + 4]));
                        p += 1 + b[p] as usize;
                        if !sub_blocks(&mut p, None) {
                            break;
                        }
                    } else if label == 0xFF && p + 12 <= b.len() && b[p] == 11 && (&b[p + 1..p + 12] == b"NETSCAPE2.0" || &b[p + 1..p + 12] == b"ANIMEXTS1.0") {
                        p += 12;
                        let mut data = Vec::new();
                        let complete = sub_blocks(&mut p, Some(&mut data));
                        if data.len() >= 3 && data[0] == 1 {
                            gif.loop_count = Some(u16::from_le_bytes([data[1], data[2]]));
                        }
                        if !complete {
                            break;
                        }
                    } else if !sub_blocks(&mut p, None) {
                        break;
                    }
                }
                0x2C => {
                    if p + 10 > b.len() {
                        break;
                    }
                    let d = &b[p + 1..p + 10];
                    let rd = |i: usize| u16::from_le_bytes([d[i], d[i + 1]]) as u32;
                    let (left, top, w, h, f) = (rd(0), rd(2), rd(4), rd(6), d[8]);
                    p += 10;
                    let mut local = None;
                    if f & 0x80 != 0 {
                        let n = 2usize << (f & 7);
                        if p + 3 * n > b.len() {
                            break;
                        }
                        local = Some(b[p..p + 3 * n].chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect());
                        p += 3 * n;
                    }
                    let Some(&mcs) = b.get(p) else { break };
                    p += 1;
                    let mut data = Vec::new();
                    let complete = sub_blocks(&mut p, Some(&mut data));
                    if gif.images.len() >= MAX_IMAGES {
                        return fail("too many frames");
                    }
                    let delay_cs = if gce.0 < 2 { 10 } else { gce.0 as u32 };
                    gif.images.push(Image {
                        left,
                        top,
                        width: w,
                        height: h,
                        interlaced: f & 0x40 != 0,
                        palette: local,
                        min_code_size: mcs,
                        data,
                        delay_cs,
                        disposal: gce.1,
                        transparent: gce.2,
                    });
                    gce = (0, 0, None);
                    if !complete {
                        break;
                    }
                }
                _ => break, // garbage after the last block: stop there, as browsers do
            }
        }
        if gif.images.is_empty() {
            return fail("no image");
        }
        // A zero logical screen takes the first image's extent.
        if gif.width == 0 || gif.height == 0 {
            let first = &gif.images[0];
            gif.width = first.left + first.width;
            gif.height = first.top + first.height;
        }
        if gif.width == 0 || gif.height == 0 || gif.width > VIDEO_MAX_DIMENSION || gif.height > VIDEO_MAX_DIMENSION
            || gif.width as u64 * gif.height as u64 > VIDEO_MAX_PIXELS {
            return fail("invalid canvas size");
        }
        Ok(gif)
    }

    pub(crate) fn frame_count(&self) -> usize { self.images.len() }
    /// Frame `i`'s delay in seconds.
    pub(crate) fn delay(&self, i: usize) -> f64 { self.images[i].delay_cs as f64 / 100.0 }
    /// When frame `i` starts, in seconds (summed in whole hundredths, so
    /// 0.1 + 0.2 is exactly 0.3).
    pub(crate) fn start(&self, i: usize) -> f64 { self.images[..i].iter().map(|im| im.delay_cs as u64).sum::<u64>() as f64 / 100.0 }

    /// LZW-decodes image `i`: its colour indices in display order, None
    /// for pixels the (cut-short) data never reached.
    fn indices(&self, i: usize) -> Vec<Option<u8>> {
        let im = &self.images[i];
        let (w, h) = (im.width as usize, im.height as usize);
        let mut raw = vec![0u8; w * h];
        let decoded = lzw_decode(&im.data, im.min_code_size, &mut raw);
        let mut out = vec![None; w * h];
        if !im.interlaced {
            for (o, &v) in out.iter_mut().zip(&raw[..decoded]) {
                *o = Some(v);
            }
            return out;
        }
        // Rows arrive in four passes: every 8th from 0, every 8th from 4, every 4th from 2, every 2nd from 1.
        let rows = [(0, 8), (4, 8), (2, 4), (1, 2)].into_iter().flat_map(|(start, step)| (start..h).step_by(step));
        for (k, row) in rows.enumerate() {
            for x in 0..w {
                let src = k * w + x;
                if src < decoded {
                    out[row * w + x] = Some(raw[src]);
                }
            }
        }
        out
    }
}

/// GIF LZW: fills `out` from the front; the number of pixels decoded.
fn lzw_decode(data: &[u8], min_code_size: u8, out: &mut [u8]) -> usize {
    if !(1..=11).contains(&min_code_size) {
        return 0;
    }
    let clear = 1usize << min_code_size;
    let eoi = clear + 1;
    let mut prefix = [0u16; 4096];
    let mut suffix = [0u8; 4096];
    let mut first = [0u8; 4096];
    let mut len = [0u16; 4096];
    for c in 0..clear.min(4096) {
        suffix[c] = c as u8;
        first[c] = c as u8;
        len[c] = 1;
    }
    let (mut code_size, mut next) = (min_code_size as u32 + 1, clear + 2);
    let mut prev: Option<usize> = None;
    let (mut acc, mut nbits, mut pos, mut n) = (0u32, 0u32, 0usize, 0usize);
    while n < out.len() {
        while nbits < code_size {
            let Some(&byte) = data.get(pos) else { return n };
            acc |= (byte as u32) << nbits;
            nbits += 8;
            pos += 1;
        }
        let code = (acc & ((1 << code_size) - 1)) as usize;
        acc >>= code_size;
        nbits -= code_size;
        if code == clear {
            code_size = min_code_size as u32 + 1;
            next = clear + 2;
            prev = None;
            continue;
        }
        if code == eoi {
            break;
        }
        let (emit, add) = match prev {
            None => {
                if code >= clear {
                    return n; // must start with a root code
                }
                (code, None)
            }
            Some(p) if code < next => (code, Some((p, first[code]))),
            Some(p) if code == next => (p, Some((p, first[p]))), // KwKwK: the string of p plus its first byte
            Some(_) => return n, // corrupt
        };
        // Write the string of `emit` (backwards through the prefixes).
        let l = len[emit] as usize;
        let room = out.len() - n;
        let mut c = emit;
        let mut k = l;
        while k > 0 {
            k -= 1;
            if k < room {
                out[n + k] = suffix[c];
            }
            c = prefix[c] as usize;
        }
        n += l.min(room);
        if code == next && prev.is_some() && n < out.len() {
            out[n] = first[emit]; // the KwKwK case adds the first byte once more
            n += 1;
        }
        if let Some((p, f)) = add {
            if next < 4096 {
                prefix[next] = p as u16;
                suffix[next] = f;
                first[next] = first[p];
                len[next] = len[p] + 1;
                next += 1;
                if next == 1 << code_size && code_size < 12 {
                    code_size += 1;
                }
            }
        }
        prev = Some(code);
    }
    n
}

/// Composites a GIF's frames in order (browser rules).
#[derive(Clone, Debug)]
pub(crate) struct Compositor {
    canvas: Vec<u8>,
    saved: Vec<u8>, // the canvas before the last disposal-3 frame
    next: usize,    // the frame `step` draws next
    pending: Option<usize>, // the frame whose disposal applies before the next draw
}

impl Compositor {
    pub(crate) fn new(gif: &Gif) -> Compositor {
        Compositor { canvas: vec![0; gif.width as usize * gif.height as usize * 4], saved: Vec::new(), next: 0, pending: None }
    }

    pub(crate) fn next_index(&self) -> usize { self.next }

    /// Draws the next frame; the canvas then shows it.
    pub(crate) fn step(&mut self, gif: &Gif) {
        let (cw, ch) = (gif.width as usize, gif.height as usize);
        if let Some(prev) = self.pending.take() {
            let im = &gif.images[prev];
            match im.disposal {
                2 => {
                    for y in im.top as usize..(im.top as usize + im.height as usize).min(ch) {
                        let (x0, x1) = (im.left as usize, (im.left as usize + im.width as usize).min(cw));
                        if x0 < x1 {
                            self.canvas[(y * cw + x0) * 4..(y * cw + x1) * 4].fill(0);
                        }
                    }
                }
                3 if !self.saved.is_empty() => self.canvas.copy_from_slice(&self.saved),
                _ => {}
            }
        }
        let i = self.next;
        let im = &gif.images[i];
        if im.disposal == 3 {
            self.saved.clone_from(&self.canvas);
        }
        let palette = im.palette.as_deref().unwrap_or(&gif.palette);
        let w = im.width as usize;
        for (k, c) in gif.indices(i).into_iter().enumerate() {
            // Undecoded, transparent and out-of-palette pixels leave the canvas alone.
            let Some(c) = c.filter(|&c| Some(c) != im.transparent && (c as usize) < palette.len()) else { continue };
            let (x, y) = (im.left as usize + k % w, im.top as usize + k / w);
            if x < cw && y < ch {
                let px = &mut self.canvas[(y * cw + x) * 4..(y * cw + x) * 4 + 4];
                let rgb = palette[c as usize];
                px.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
        self.pending = Some(i);
        self.next = i + 1;
    }

    pub(crate) fn frame(&self, gif: &Gif) -> VideoFrame { VideoFrame { width: gif.width, height: gif.height, rgba: self.canvas.clone() } }
}

/// Decodes every frame of a GIF, composited: (RGBA frame, its delay in
/// seconds). A still GIF is one frame.
pub fn decode_gif(bytes: &[u8]) -> Result<Vec<(VideoFrame, f64)>, String> {
    let gif = Gif::parse(bytes)?;
    let mut comp = Compositor::new(&gif);
    let mut frames = Vec::with_capacity(gif.frame_count());
    for i in 0..gif.frame_count() {
        comp.step(&gif);
        frames.push((comp.frame(&gif), gif.delay(i)));
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GIF LZW encoder (no table resets past 4096: clears instead), for tests.
    fn lzw_encode(px: &[u8], mcs: u8) -> Vec<u8> {
        let clear = 1u32 << mcs;
        let mut out = Vec::new();
        let (mut acc, mut nbits) = (0u64, 0u32);
        let mut put = |code: u32, size: u32, out: &mut Vec<u8>| {
            acc |= (code as u64) << nbits;
            nbits += size;
            while nbits >= 8 {
                out.push(acc as u8);
                acc >>= 8;
                nbits -= 8;
            }
        };
        let mut dict = std::collections::HashMap::<(u32, u8), u32>::new();
        let (mut size, mut next) = (mcs as u32 + 1, clear + 2);
        put(clear, size, &mut out);
        let mut cur: Option<u32> = None;
        for &p in px {
            let Some(c) = cur else { cur = Some(p as u32); continue };
            if let Some(&code) = dict.get(&(c, p)) {
                cur = Some(code);
                continue;
            }
            put(c, size, &mut out);
            if next < 4096 {
                dict.insert((c, p), next);
                next += 1;
                if next > 1 << size && size < 12 {
                    size += 1;
                }
            } else {
                put(clear, size, &mut out);
                dict.clear();
                size = mcs as u32 + 1;
                next = clear + 2;
            }
            cur = Some(p as u32);
        }
        if let Some(c) = cur {
            put(c, size, &mut out);
        }
        put(clear + 1, size, &mut out);
        if nbits > 0 {
            out.push(acc as u8);
        }
        out
    }

    #[test]
    fn lzw_round_trips_including_table_growth() {
        for mcs in [2u8, 4, 8] {
            let n = 30_000;
            let px: Vec<u8> = (0..n).map(|i| ((i * 7 + i / 13) % (1 << mcs)) as u8).collect();
            let coded = lzw_encode(&px, mcs);
            let mut out = vec![0u8; n];
            assert_eq!(lzw_decode(&coded, mcs, &mut out), n);
            assert_eq!(out, px, "mcs {mcs}");
            // Cut short: a prefix comes back, never a panic.
            let mut part = vec![0u8; n];
            let got = lzw_decode(&coded[..coded.len() / 3], mcs, &mut part);
            assert!(got < n && part[..got] == px[..got]);
        }
    }
}
