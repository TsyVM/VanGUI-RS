//! Baseline JPEG decoder (ITU-T T.81, JFIF / Adobe), written from the
//! specification, for Motion-JPEG AVI frames and JPEG images. Rust addition:
//! the C++ player reads only uncompressed AVI.
//!
//! What it does: sequential DCT JPEG with 8-bit samples (SOF0 / SOF1),
//! Huffman coding, 1 (grey) or 3 (YCbCr, or RGB per Adobe APP14) components
//! with any sampling factors, interleaved and non-interleaved scans, restart
//! intervals, 8- and 16-bit quantization tables. Motion-JPEG frames that
//! leave out DHT get the standard tables (T.81 Annex K.3), as decoders must.
//! The inverse DCT is the accurate integer one of the IJG library; chroma is
//! upsampled with its triangle ("fancy") filter for 2:1 factors.
//!
//! What it refuses: progressive, lossless, hierarchical and arithmetic-coded
//! JPEG, 12-bit samples, 2 or 4 components, frames over the video size caps.
//! Entropy data that ends early (a cut-off frame) leaves the rest grey.

use super::{VideoFrame, VIDEO_MAX_DIMENSION, VIDEO_MAX_PIXELS};

/// Zig-zag index -> natural (row-major) index.
const NATURAL: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61,
    54, 47, 55, 62, 63,
];

// T.81 Annex K.3: the tables Motion-JPEG frames without DHT use.
const STD_DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const STD_DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const STD_DC_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const STD_AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D];
const STD_AC_LUMA_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14,
    0x32, 0x81, 0x91, 0xA1, 0x08, 0x23, 0x42, 0xB1, 0xC1, 0x15, 0x52, 0xD1, 0xF0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09,
    0x0A, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3A,
    0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x65,
    0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88,
    0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7, 0xA8, 0xA9,
    0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8, 0xC9, 0xCA,
    0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE1, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9, 0xEA,
    0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
];
const STD_AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const STD_AC_CHROMA_VALUES: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32,
    0x81, 0x08, 0x14, 0x42, 0x91, 0xA1, 0xB1, 0xC1, 0x09, 0x23, 0x33, 0x52, 0xF0, 0x15, 0x62, 0x72, 0xD1, 0x0A, 0x16,
    0x24, 0x34, 0xE1, 0x25, 0xF1, 0x17, 0x18, 0x19, 0x1A, 0x26, 0x27, 0x28, 0x29, 0x2A, 0x35, 0x36, 0x37, 0x38, 0x39,
    0x3A, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x63, 0x64,
    0x65, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7A, 0x82, 0x83, 0x84, 0x85, 0x86,
    0x87, 0x88, 0x89, 0x8A, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9A, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7,
    0xA8, 0xA9, 0xAA, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xC2, 0xC3, 0xC4, 0xC5, 0xC6, 0xC7, 0xC8,
    0xC9, 0xCA, 0xD2, 0xD3, 0xD4, 0xD5, 0xD6, 0xD7, 0xD8, 0xD9, 0xDA, 0xE2, 0xE3, 0xE4, 0xE5, 0xE6, 0xE7, 0xE8, 0xE9,
    0xEA, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA,
];

/// A Huffman table: a 9-bit lookup for the short codes, canonical limits for the rest.
#[derive(Clone)]
struct Huffman {
    lut: Box<[u16; 512]>, // (length << 8) | symbol, 0 = longer than 9 bits
    max_code: [i32; 17],  // per length, -1 = none
    val_ptr: [i32; 17],
    min_code: [i32; 17],
    values: Vec<u8>,
}

impl Huffman {
    fn new(bits: &[u8; 16], values: &[u8]) -> Option<Huffman> {
        let total: usize = bits.iter().map(|&b| b as usize).sum();
        if total > 256 || total > values.len() {
            return None;
        }
        let mut h = Huffman { lut: Box::new([0; 512]), max_code: [-1; 17], val_ptr: [0; 17], min_code: [0; 17], values: values[..total].to_vec() };
        let (mut code, mut k) = (0i32, 0usize);
        for len in 1..=16 {
            let n = bits[len - 1] as usize;
            h.val_ptr[len] = k as i32;
            h.min_code[len] = code;
            for _ in 0..n {
                if code >= 1 << len {
                    return None; // over-subscribed
                }
                if len <= 9 {
                    let shift = 9 - len;
                    for fill in 0..(1 << shift) {
                        h.lut[((code << shift) | fill) as usize] = ((len as u16) << 8) | h.values[k] as u16;
                    }
                }
                code += 1;
                k += 1;
            }
            if n > 0 {
                h.max_code[len] = code - 1;
            }
            code <<= 1;
        }
        Some(h)
    }
}

/// Entropy-coded data reader: byte stuffing removed; at a marker it feeds zeros.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u32,
    n: u32,
    marker: Option<u8>,
    ran_out: bool,
}

impl<'a> Bits<'a> {
    fn fill(&mut self) {
        while self.n <= 24 {
            let mut byte = 0u8;
            if self.marker.is_none() {
                if self.pos < self.data.len() {
                    byte = self.data[self.pos];
                    if byte == 0xFF {
                        let next = self.data.get(self.pos + 1).copied().unwrap_or(0xD9);
                        if next == 0 {
                            self.pos += 2;
                        } else {
                            self.marker = Some(next);
                            byte = 0;
                        }
                    } else {
                        self.pos += 1;
                    }
                } else {
                    self.marker = Some(0xD9);
                    self.ran_out = true;
                }
            }
            self.acc |= (byte as u32) << (24 - self.n);
            self.n += 8;
        }
    }

    fn get(&mut self, n: u32) -> i32 {
        if n == 0 {
            return 0;
        }
        self.fill();
        let v = self.acc >> (32 - n);
        self.acc <<= n;
        self.n -= n;
        v as i32
    }

    fn decode(&mut self, h: &Huffman) -> u8 {
        self.fill();
        let e = h.lut[(self.acc >> 23) as usize];
        if e != 0 {
            let len = (e >> 8) as u32;
            self.acc <<= len;
            self.n -= len;
            return e as u8;
        }
        for len in 10..=16usize {
            let code = (self.acc >> (32 - len)) as i32;
            if code <= h.max_code[len] {
                self.acc <<= len;
                self.n -= len as u32;
                let i = (h.val_ptr[len] + code - h.min_code[len]) as usize;
                return h.values.get(i).copied().unwrap_or(0);
            }
        }
        self.acc <<= 16; // invalid code: skip it
        self.n -= 16;
        0
    }

    /// RECEIVE + EXTEND: `s` bits as a signed coefficient.
    fn receive_extend(&mut self, s: u32) -> i32 {
        if s == 0 || s > 16 {
            return 0;
        }
        let v = self.get(s);
        if v < 1 << (s - 1) { v - (1 << s) + 1 } else { v }
    }

    /// Skips to after the RSTn marker that ends a restart interval (the
    /// interval's last bits are padding).
    fn restart(&mut self) {
        self.acc = 0;
        self.n = 0;
        while self.marker.is_none() && self.pos + 1 < self.data.len() {
            if self.data[self.pos] == 0xFF && self.data[self.pos + 1] != 0 && self.data[self.pos + 1] != 0xFF {
                self.marker = Some(self.data[self.pos + 1]);
            } else {
                self.pos += 1;
            }
        }
        if matches!(self.marker, Some(0xD0..=0xD7)) {
            self.pos += 2;
            self.marker = None;
        }
    }
}

struct Component {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    blocks_w: usize, // blocks per line, padded to whole MCUs
    blocks_h: usize,
    plane: Vec<u8>, // blocks_w*8 x blocks_h*8 samples
    dc_pred: i32,
}

/// The accurate integer inverse DCT of the IJG library (jidctint.c):
/// dequantized coefficients (natural order) to 8x8 samples, level-shifted and clamped.
fn idct_islow(coef: &[i32; 64], out: &mut [u8], stride: usize) {
    const CB: i32 = 13;
    const P1: i32 = 2;
    const F0_298: i64 = 2446;
    const F0_390: i64 = 3196;
    const F0_541: i64 = 4433;
    const F0_765: i64 = 6270;
    const F0_899: i64 = 7373;
    const F1_175: i64 = 9633;
    const F1_501: i64 = 12299;
    const F1_847: i64 = 15137;
    const F1_961: i64 = 16069;
    const F2_053: i64 = 16819;
    const F2_562: i64 = 20995;
    const F3_072: i64 = 25172;
    let descale = |x: i64, n: i32| ((x + (1 << (n - 1))) >> n) as i32;
    let mut ws = [0i32; 64];
    // Pass 1: columns.
    for c in 0..8 {
        let col = |r: usize| coef[r * 8 + c] as i64;
        if (1..8).all(|r| coef[r * 8 + c] == 0) {
            let dc = coef[c] << P1;
            for r in 0..8 {
                ws[r * 8 + c] = dc;
            }
            continue;
        }
        let (z2, z3) = (col(2), col(6));
        let z1 = (z2 + z3) * F0_541;
        let tmp2 = z1 + z3 * -F1_847;
        let tmp3 = z1 + z2 * F0_765;
        let (z2, z3) = (col(0), col(4));
        let tmp0 = (z2 + z3) << CB;
        let tmp1 = (z2 - z3) << CB;
        let (t10, t13, t11, t12) = (tmp0 + tmp3, tmp0 - tmp3, tmp1 + tmp2, tmp1 - tmp2);
        let (mut o0, mut o1, mut o2, mut o3) = (col(7), col(5), col(3), col(1));
        let (z1, z2, z3, z4) = (o0 + o3, o1 + o2, o0 + o2, o1 + o3);
        let z5 = (z3 + z4) * F1_175;
        o0 *= F0_298;
        o1 *= F2_053;
        o2 *= F3_072;
        o3 *= F1_501;
        let (z1, z2) = (z1 * -F0_899, z2 * -F2_562);
        let (z3, z4) = (z3 * -F1_961 + z5, z4 * -F0_390 + z5);
        o0 += z1 + z3;
        o1 += z2 + z4;
        o2 += z2 + z3;
        o3 += z1 + z4;
        let n = CB - P1;
        ws[c] = descale(t10 + o3, n);
        ws[56 + c] = descale(t10 - o3, n);
        ws[8 + c] = descale(t11 + o2, n);
        ws[48 + c] = descale(t11 - o2, n);
        ws[16 + c] = descale(t12 + o1, n);
        ws[40 + c] = descale(t12 - o1, n);
        ws[24 + c] = descale(t13 + o0, n);
        ws[32 + c] = descale(t13 - o0, n);
    }
    // Pass 2: rows.
    let clamp = |v: i32| (v as i64 + 128).clamp(0, 255) as u8;
    for r in 0..8 {
        let row = &ws[r * 8..r * 8 + 8];
        let dst = &mut out[r * stride..r * stride + 8];
        if row[1..].iter().all(|&v| v == 0) {
            let dc = clamp(descale(row[0] as i64, P1 + 3));
            dst.fill(dc);
            continue;
        }
        let x = |i: usize| row[i] as i64;
        let (z2, z3) = (x(2), x(6));
        let z1 = (z2 + z3) * F0_541;
        let tmp2 = z1 + z3 * -F1_847;
        let tmp3 = z1 + z2 * F0_765;
        let tmp0 = (x(0) + x(4)) << CB;
        let tmp1 = (x(0) - x(4)) << CB;
        let (t10, t13, t11, t12) = (tmp0 + tmp3, tmp0 - tmp3, tmp1 + tmp2, tmp1 - tmp2);
        let (mut o0, mut o1, mut o2, mut o3) = (x(7), x(5), x(3), x(1));
        let (z1, z2, z3, z4) = (o0 + o3, o1 + o2, o0 + o2, o1 + o3);
        let z5 = (z3 + z4) * F1_175;
        o0 *= F0_298;
        o1 *= F2_053;
        o2 *= F3_072;
        o3 *= F1_501;
        let (z1, z2) = (z1 * -F0_899, z2 * -F2_562);
        let (z3, z4) = (z3 * -F1_961 + z5, z4 * -F0_390 + z5);
        o0 += z1 + z3;
        o1 += z2 + z4;
        o2 += z2 + z3;
        o3 += z1 + z4;
        let n = CB + P1 + 3;
        dst[0] = clamp(descale(t10 + o3, n));
        dst[7] = clamp(descale(t10 - o3, n));
        dst[1] = clamp(descale(t11 + o2, n));
        dst[6] = clamp(descale(t11 - o2, n));
        dst[2] = clamp(descale(t12 + o1, n));
        dst[5] = clamp(descale(t12 - o1, n));
        dst[3] = clamp(descale(t13 + o0, n));
        dst[4] = clamp(descale(t13 - o0, n));
    }
}

fn be16(d: &[u8], at: usize) -> usize { (d[at] as usize) << 8 | d[at + 1] as usize }

/// Decodes a baseline JPEG to RGBA.
pub fn decode_jpeg(bytes: &[u8]) -> Result<VideoFrame, String> {
    let fail = |m: &str| Err(format!("JPEG: {m}"));
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return fail("not a JPEG image");
    }
    let mut qt = [[0u16; 64]; 4];
    let mut dc: [Option<Huffman>; 4] = Default::default();
    let mut ac: [Option<Huffman>; 4] = Default::default();
    let mut restart_interval = 0usize;
    let mut comps: Vec<Component> = Vec::new();
    let (mut width, mut height) = (0usize, 0usize);
    let (mut hmax, mut vmax) = (1usize, 1usize);
    let mut adobe_transform: Option<u8> = None;
    let mut frame_seen = false;
    let mut pos = 2usize;
    let mut scans = 0;
    loop {
        // Next marker (fill bytes allowed).
        while pos < bytes.len() && bytes[pos] != 0xFF {
            pos += 1;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        match marker {
            0xD9 => break,
            0xD0..=0xD7 | 0x01 => continue,
            _ => {}
        }
        if pos + 2 > bytes.len() {
            return fail("truncated segment");
        }
        let len = be16(bytes, pos);
        if len < 2 || pos + len > bytes.len() {
            return fail("truncated segment");
        }
        let seg = &bytes[pos + 2..pos + len];
        pos += len;
        match marker {
            0xDB => {
                let mut p = 0;
                while p < seg.len() {
                    let (pq, tq) = (seg[p] >> 4, (seg[p] & 3) as usize);
                    p += 1;
                    let n = if pq == 0 { 64 } else { 128 };
                    if p + n > seg.len() {
                        return fail("bad DQT");
                    }
                    for k in 0..64 {
                        qt[tq][k] = if pq == 0 { seg[p + k] as u16 } else { be16(seg, p + 2 * k) as u16 };
                    }
                    p += n;
                }
            }
            0xC4 => {
                let mut p = 0;
                while p + 17 <= seg.len() {
                    let (tc, th) = (seg[p] >> 4, (seg[p] & 3) as usize);
                    let bits: [u8; 16] = seg[p + 1..p + 17].try_into().expect("16 bytes");
                    let n: usize = bits.iter().map(|&b| b as usize).sum();
                    if p + 17 + n > seg.len() {
                        return fail("bad DHT");
                    }
                    let h = Huffman::new(&bits, &seg[p + 17..p + 17 + n]).ok_or("JPEG: bad DHT")?;
                    if tc == 0 { dc[th] = Some(h) } else { ac[th] = Some(h) }
                    p += 17 + n;
                }
            }
            0xDD => {
                if seg.len() < 2 {
                    return fail("bad DRI");
                }
                restart_interval = be16(seg, 0);
            }
            0xEE if seg.len() >= 12 && &seg[..5] == b"Adobe" => adobe_transform = Some(seg[11]),
            0xC0 | 0xC1 => {
                if frame_seen || seg.len() < 6 {
                    return fail("bad SOF");
                }
                frame_seen = true;
                if seg[0] != 8 {
                    return fail("only 8-bit samples are supported");
                }
                height = be16(seg, 1);
                width = be16(seg, 3);
                let n = seg[5] as usize;
                if width == 0 || height == 0 {
                    return fail("missing dimensions (DNL is unsupported)");
                }
                if width > VIDEO_MAX_DIMENSION as usize || height > VIDEO_MAX_DIMENSION as usize
                    || (width * height) as u64 > VIDEO_MAX_PIXELS {
                    return fail("image too large");
                }
                if (n != 1 && n != 3) || seg.len() < 6 + 3 * n {
                    return fail("only grey and 3-component images are supported");
                }
                for i in 0..n {
                    let c = &seg[6 + 3 * i..9 + 3 * i];
                    let (h, v) = ((c[1] >> 4) as usize, (c[1] & 15) as usize);
                    if !(1..=4).contains(&h) || !(1..=4).contains(&v) || c[2] > 3 {
                        return fail("bad sampling factors");
                    }
                    comps.push(Component { id: c[0], h, v, tq: c[2] as usize, blocks_w: 0, blocks_h: 0, plane: Vec::new(), dc_pred: 0 });
                }
                if n == 1 {
                    // A single component is never interleaved: one block per MCU.
                    comps[0].h = 1;
                    comps[0].v = 1;
                }
                hmax = comps.iter().map(|c| c.h).max().unwrap_or(1);
                vmax = comps.iter().map(|c| c.v).max().unwrap_or(1);
                let (mcux, mcuy) = (width.div_ceil(8 * hmax), height.div_ceil(8 * vmax));
                for c in comps.iter_mut() {
                    c.blocks_w = mcux * c.h;
                    c.blocks_h = mcuy * c.v;
                    c.plane = vec![128u8; c.blocks_w * 8 * c.blocks_h * 8];
                }
            }
            0xC2 | 0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return fail("progressive, lossless, hierarchical and arithmetic-coded JPEG are unsupported");
            }
            0xDA => {
                if !frame_seen || seg.is_empty() {
                    return fail("scan before frame header");
                }
                let ns = seg[0] as usize;
                if ns == 0 || ns > comps.len() || seg.len() < 1 + 2 * ns + 3 {
                    return fail("bad SOS");
                }
                let mut scan: Vec<(usize, usize, usize)> = Vec::with_capacity(ns); // (component, dc table, ac table)
                for i in 0..ns {
                    let (id, t) = (seg[1 + 2 * i], seg[2 + 2 * i]);
                    let ci = comps.iter().position(|c| c.id == id).ok_or("JPEG: scan names an unknown component")?;
                    scan.push((ci, (t >> 4) as usize & 3, (t & 3) as usize));
                }
                // Motion-JPEG: no DHT means the standard tables.
                for &(_, td, ta) in &scan {
                    if dc[td].is_none() {
                        let (bits, vals) = if td == 0 { (&STD_DC_LUMA_BITS, &STD_DC_VALUES[..]) } else { (&STD_DC_CHROMA_BITS, &STD_DC_VALUES[..]) };
                        dc[td] = Huffman::new(bits, vals);
                    }
                    if ac[ta].is_none() {
                        let (bits, vals) = if ta == 0 { (&STD_AC_LUMA_BITS, &STD_AC_LUMA_VALUES[..]) } else { (&STD_AC_CHROMA_BITS, &STD_AC_CHROMA_VALUES[..]) };
                        ac[ta] = Huffman::new(bits, vals);
                    }
                }
                for c in comps.iter_mut() {
                    c.dc_pred = 0;
                }
                let mut bits = Bits { data: bytes, pos, acc: 0, n: 0, marker: None, ran_out: false };
                decode_scan(&mut bits, &mut comps, &scan, &dc, &ac, &qt, restart_interval, width, height, hmax, vmax);
                // Resume after the entropy-coded data (at the marker it stopped on).
                pos = bits.pos;
                scans += 1;
                if bits.ran_out {
                    break;
                }
            }
            _ => {} // APPn, COM, DNL and the like
        }
    }
    if !frame_seen || scans == 0 {
        return fail("no image data");
    }
    Ok(to_rgba(&comps, width, height, hmax, vmax, adobe_transform))
}

#[allow(clippy::too_many_arguments)]
fn decode_scan(bits: &mut Bits<'_>, comps: &mut [Component], scan: &[(usize, usize, usize)], dc: &[Option<Huffman>; 4],
               ac: &[Option<Huffman>; 4], qt: &[[u16; 64]; 4], restart_interval: usize, width: usize, height: usize,
               hmax: usize, vmax: usize) {
    let mut coef = [0i32; 64];
    let mut decode_block = |bits: &mut Bits<'_>, c: &mut Component, dct: &Huffman, act: &Huffman, bx: usize, by: usize| {
        coef.fill(0);
        let q = &qt[c.tq];
        let t = bits.decode(dct) as u32;
        c.dc_pred = c.dc_pred.wrapping_add(bits.receive_extend(t));
        coef[0] = c.dc_pred.wrapping_mul(q[0] as i32);
        let mut k = 1;
        while k < 64 {
            let rs = bits.decode(act);
            let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
            if s == 0 {
                if r != 15 {
                    break;
                }
                k += 16;
                continue;
            }
            k += r;
            if k > 63 {
                break;
            }
            coef[NATURAL[k]] = bits.receive_extend(s).wrapping_mul(q[k] as i32);
            k += 1;
        }
        let stride = c.blocks_w * 8;
        let at = by * 8 * stride + bx * 8;
        idct_islow(&coef, &mut c.plane[at..], stride);
    };
    let mut until_restart = restart_interval;
    let mut restart = |bits: &mut Bits<'_>, comps: &mut [Component]| {
        if restart_interval == 0 {
            return;
        }
        if until_restart == 0 {
            bits.restart();
            for c in comps.iter_mut() {
                c.dc_pred = 0;
            }
            until_restart = restart_interval;
        }
        until_restart -= 1;
    };
    if scan.len() == 1 {
        // Non-interleaved: every block of the component that covers the image.
        let (ci, td, ta) = scan[0];
        let (Some(dct), Some(act)) = (&dc[td], &ac[ta]) else { return };
        let c = &comps[ci];
        let bw = (width * c.h).div_ceil(hmax * 8);
        let bh = (height * c.v).div_ceil(vmax * 8);
        for by in 0..bh {
            for bx in 0..bw {
                if bits.ran_out {
                    return;
                }
                restart(bits, comps);
                decode_block(bits, &mut comps[ci], dct, act, bx, by);
            }
        }
        return;
    }
    let (mcux, mcuy) = (width.div_ceil(8 * hmax), height.div_ceil(8 * vmax));
    for my in 0..mcuy {
        for mx in 0..mcux {
            if bits.ran_out {
                return;
            }
            restart(bits, comps);
            for &(ci, td, ta) in scan {
                let (Some(dct), Some(act)) = (&dc[td], &ac[ta]) else { return };
                let (h, v) = (comps[ci].h, comps[ci].v);
                for y in 0..v {
                    for x in 0..h {
                        decode_block(bits, &mut comps[ci], dct, act, mx * h + x, my * v + y);
                    }
                }
            }
        }
    }
}

/// One component's samples at full resolution for image row `y`: the IJG
/// triangle filters (jdsample.c h2v1 / h2v2 "fancy" upsampling: 3/4 of the
/// nearer sample, 1/4 of the farther, edges replicated) for 2:1 factors,
/// replication for every other ratio.
fn upsample_row(c: &Component, y: usize, width: usize, height: usize, hmax: usize, vmax: usize, out: &mut [i32]) {
    let stride = c.blocks_w * 8;
    let cw = (width * c.h).div_ceil(hmax).max(1); // samples that hold image data
    let ch = (height * c.v).div_ceil(vmax).max(1);
    let s = |row: usize, x: usize| c.plane[row * stride + x.min(cw - 1)] as i32;
    let last = cw - 1;
    if hmax == 2 * c.h && vmax == c.v {
        let row = y.min(ch - 1);
        for (i, o) in out[..width].iter_mut().enumerate() {
            let (x, cur) = (i / 2, s(row, i / 2));
            *o = if i % 2 == 0 {
                if x == 0 { cur } else { (3 * cur + s(row, x - 1) + 1) >> 2 }
            } else if x >= last {
                cur
            } else {
                (3 * cur + s(row, x + 1) + 2) >> 2
            };
        }
    } else if hmax == 2 * c.h && vmax == 2 * c.v {
        let row = (y / 2).min(ch - 1);
        let other = if y % 2 == 0 { row.saturating_sub(1) } else { (row + 1).min(ch - 1) };
        let col = |x: usize| 3 * s(row, x) + s(other, x);
        for (i, o) in out[..width].iter_mut().enumerate() {
            let (x, cur) = (i / 2, col(i / 2));
            *o = if i % 2 == 0 {
                if x == 0 { (cur * 4 + 8) >> 4 } else { (3 * cur + col(x - 1) + 8) >> 4 }
            } else if x >= last {
                (cur * 4 + 7) >> 4
            } else {
                (3 * cur + col(x + 1) + 7) >> 4
            };
        }
    } else {
        let row = (y * c.v / vmax).min(ch - 1);
        for (i, o) in out[..width].iter_mut().enumerate() {
            *o = s(row, i * c.h / hmax);
        }
    }
}

fn to_rgba(comps: &[Component], width: usize, height: usize, hmax: usize, vmax: usize, adobe: Option<u8>) -> VideoFrame {
    let mut rgba = vec![255u8; width * height * 4];
    let mut rows = vec![vec![0i32; width]; comps.len()];
    let rgb_ids = comps.len() == 3 && comps[0].id == b'R' && comps[1].id == b'G' && comps[2].id == b'B';
    let is_rgb = rgb_ids || (comps.len() == 3 && adobe == Some(0));
    for y in 0..height {
        for (c, row) in comps.iter().zip(rows.iter_mut()) {
            upsample_row(c, y, width, height, hmax, vmax, row);
        }
        let dst = &mut rgba[y * width * 4..(y + 1) * width * 4];
        for (x, px) in dst.chunks_exact_mut(4).enumerate() {
            if comps.len() == 1 {
                let g = rows[0][x].clamp(0, 255) as u8;
                px[..3].fill(g);
            } else if is_rgb {
                for k in 0..3 {
                    px[k] = rows[k][x].clamp(0, 255) as u8;
                }
            } else {
                // JFIF YCbCr -> RGB, 16-bit fixed point (jdcolor.c).
                let (yy, cb, cr) = (rows[0][x], rows[1][x] - 128, rows[2][x] - 128);
                px[0] = (yy + ((91881 * cr + 32768) >> 16)).clamp(0, 255) as u8;
                px[1] = (yy + ((-22554 * cb - 46802 * cr + 32768) >> 16)).clamp(0, 255) as u8;
                px[2] = (yy + ((116130 * cb + 32768) >> 16)).clamp(0, 255) as u8;
            }
        }
    }
    VideoFrame { width: width as u32, height: height as u32, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_tables_are_complete_prefix_codes() {
        for (bits, vals) in [(&STD_AC_LUMA_BITS, &STD_AC_LUMA_VALUES[..]), (&STD_AC_CHROMA_BITS, &STD_AC_CHROMA_VALUES[..])] {
            assert_eq!(bits.iter().map(|&b| b as usize).sum::<usize>(), 162);
            // Every (run, size) pair once, plus EOB and ZRL.
            let mut seen = [false; 256];
            for &v in vals {
                assert!(!seen[v as usize]);
                seen[v as usize] = true;
                assert!(v == 0 || v == 0xF0 || (v & 15) >= 1 && (v & 15) <= 10);
            }
            assert!(Huffman::new(bits, vals).is_some());
        }
        assert!(Huffman::new(&STD_DC_LUMA_BITS, &STD_DC_VALUES).is_some());
        assert!(Huffman::new(&STD_DC_CHROMA_BITS, &STD_DC_VALUES).is_some());
        // Over-subscribed lengths are refused.
        let mut bad = [0u8; 16];
        bad[0] = 3;
        assert!(Huffman::new(&bad, &[1, 2, 3]).is_none());
    }

    #[test]
    fn idct_of_a_dc_block_is_flat() {
        let mut coef = [0i32; 64];
        coef[0] = 80; // +10 after the 1/8 scaling
        let mut out = [0u8; 64];
        idct_islow(&coef, &mut out, 8);
        assert!(out.iter().all(|&v| v == 138));
        coef[1] = 40;
        idct_islow(&coef, &mut out, 8);
        assert!(out[0] > out[7], "a horizontal cosine falls left to right");
    }

    #[test]
    fn rejects_without_panicking() {
        assert!(decode_jpeg(b"").is_err());
        assert!(decode_jpeg(b"\xFF\xD8\xFF\xD9").is_err());
        assert!(decode_jpeg(b"\xFF\xD8\xFF\xC2\x00\x0B\x08\x00\x10\x00\x10\x01\x01\x11\x00").unwrap_err().contains("progressive"));
        let mut junk = vec![0xFF, 0xD8];
        junk.extend((0..2000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 11) as u8));
        let _ = decode_jpeg(&junk);
    }
}
