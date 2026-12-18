//! FLAC decoder (RFC 9639), written from the specification. Rust addition:
//! the C++ library reads only WAV.
//!
//! What it does: decodes a native FLAC stream (optionally behind an ID3v2
//! tag) to interleaved float samples: STREAMINFO, every subframe type
//! (CONSTANT, VERBATIM, FIXED orders 0-4, LPC orders 1-32), Rice / Rice2
//! residuals with escape partitions, wasted bits, the three stereo
//! decorrelations, 4- to 32-bit samples, header CRC-8 and frame CRC-16.
//!
//! What it refuses: anything without a valid `fLaC` marker and STREAMINFO.
//! A damaged frame (bad CRC or impossible content) becomes silence of its
//! length and decoding resynchronizes at the next frame, as players do; the
//! clip is trimmed to STREAMINFO's sample count when it gives one.
//!
//! Verified against the Microsoft FLAC Audio Encoder MFT's files
//! (tests/media, crates/vangui/tests/media_audio.rs): decoded bit for bit.

/// What STREAMINFO says.
#[derive(Clone, Copy, Debug)]
struct StreamInfo {
    sample_rate: u32,
    channels: u32,
    bits: u32,
    total_frames: u64,
}

/// MSB-first bit reader over a byte slice.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize, // in bits
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self { Bits { data, pos: 0 } }
    fn left(&self) -> usize { self.data.len() * 8 - self.pos }

    /// The next 64 bits from `pos` (zeros past the end).
    fn peek64(&self) -> u64 {
        let byte = self.pos >> 3;
        let mut buf = [0u8; 8];
        if byte < self.data.len() {
            let end = (byte + 8).min(self.data.len());
            buf[..end - byte].copy_from_slice(&self.data[byte..end]);
        }
        u64::from_be_bytes(buf) << (self.pos & 7)
    }

    /// `n` (<= 56) bits as an unsigned value.
    fn read(&mut self, n: u32) -> Option<u64> {
        if n == 0 {
            return Some(0);
        }
        if (n as usize) > self.left() {
            return None;
        }
        let v = self.peek64() >> (64 - n);
        self.pos += n as usize;
        Some(v)
    }

    /// `n` (<= 56) bits as a two's-complement value.
    fn read_signed(&mut self, n: u32) -> Option<i64> {
        if n == 0 {
            return Some(0);
        }
        let v = self.read(n)?;
        Some(((v << (64 - n)) as i64) >> (64 - n))
    }

    /// Zeros before the next 1 (the 1 is consumed).
    fn unary(&mut self) -> Option<u32> {
        let mut count = 0u32;
        loop {
            let left = self.left();
            if left == 0 {
                return None;
            }
            let valid = (64 - (self.pos & 7) as u32).min(left.min(64) as u32);
            let lz = self.peek64().leading_zeros();
            if lz < valid {
                self.pos += lz as usize + 1;
                return Some(count + lz);
            }
            count = count.checked_add(valid)?;
            self.pos += valid as usize;
            if count > 1 << 30 {
                return None;
            }
        }
    }

    fn align(&mut self) { self.pos = (self.pos + 7) & !7; }
}

const fn crc8_table() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u8;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

const fn crc16_table() -> [u16; 256] {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}

static CRC8: [u8; 256] = crc8_table();
static CRC16: [u16; 256] = crc16_table();

fn crc8(d: &[u8]) -> u8 { d.iter().fold(0u8, |c, &b| CRC8[(c ^ b) as usize]) }
fn crc16(d: &[u8]) -> u16 { d.iter().fold(0u16, |c, &b| (c << 8) ^ CRC16[((c >> 8) as u8 ^ b) as usize]) }

/// A frame header.
struct FrameHeader {
    block: usize,
    channels: usize,
    assignment: u32, // 0-7 independent, 8 left/side, 9 side/right, 10 mid/side
    bits: u32,
    len: usize, // header bytes, CRC-8 included
}

fn parse_header(d: &[u8], info: &StreamInfo) -> Option<FrameHeader> {
    if d.len() < 6 || d[0] != 0xFF || d[1] & 0xFE != 0xF8 {
        return None;
    }
    let (bs_code, sr_code) = (d[2] >> 4, d[2] & 0x0F);
    let (ch_code, ss_code) = ((d[3] >> 4) as u32, (d[3] >> 1) & 7);
    if d[3] & 1 != 0 || sr_code == 15 || ch_code > 10 || ss_code == 3 || bs_code == 0 {
        return None;
    }
    // The UTF-8-like coded frame / sample number.
    let mut p = 4;
    let lead = d[p].leading_ones() as usize;
    let extra = match lead {
        0 => 0,
        2..=7 => lead - 1,
        _ => return None,
    };
    p += 1;
    for _ in 0..extra {
        if p >= d.len() || d[p] & 0xC0 != 0x80 {
            return None;
        }
        p += 1;
    }
    let mut take = |n: usize| -> Option<u32> {
        if p + n > d.len() {
            return None;
        }
        let v = d[p..p + n].iter().fold(0u32, |a, &b| a << 8 | b as u32);
        p += n;
        Some(v)
    };
    let block = match bs_code {
        1 => 192,
        2..=5 => 576 << (bs_code - 2),
        6 => take(1)? + 1,
        7 => take(2)? + 1,
        _ => 256 << (bs_code - 8),
    } as usize;
    match sr_code {
        12 => { take(1)?; }
        13 | 14 => { take(2)?; }
        _ => {}
    }
    let bits = match ss_code {
        0 => info.bits,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        _ => 32,
    };
    if p >= d.len() || crc8(&d[..p]) != d[p] {
        return None;
    }
    let channels = if ch_code < 8 { ch_code as usize + 1 } else { 2 };
    Some(FrameHeader { block, channels, assignment: ch_code, bits, len: p + 1 })
}

/// One subframe into `out` (`block` samples).
fn decode_subframe(b: &mut Bits<'_>, block: usize, bits: u32, out: &mut [i64]) -> Option<()> {
    if b.read(1)? != 0 {
        return None;
    }
    let kind = b.read(6)? as u32;
    let mut wasted = 0;
    if b.read(1)? == 1 {
        wasted = b.unary()? + 1;
    }
    if wasted >= bits {
        return None;
    }
    let bits = bits - wasted;
    match kind {
        0 => {
            let v = b.read_signed(bits)?;
            out[..block].fill(v);
        }
        1 => {
            for s in out[..block].iter_mut() {
                *s = b.read_signed(bits)?;
            }
        }
        8..=12 => {
            let order = (kind - 8) as usize;
            if order > block {
                return None;
            }
            for s in out[..order].iter_mut() {
                *s = b.read_signed(bits)?;
            }
            residual(b, block, order, out)?;
            // Wrapping: damaged residuals must not overflow-panic (valid streams never wrap).
            for i in order..block {
                let s = |k: usize| out[i - k];
                let pred = match order {
                    0 => 0,
                    1 => s(1),
                    2 => s(1).wrapping_mul(2).wrapping_sub(s(2)),
                    3 => s(1).wrapping_sub(s(2)).wrapping_mul(3).wrapping_add(s(3)),
                    _ => s(1).wrapping_add(s(3)).wrapping_mul(4).wrapping_sub(s(2).wrapping_mul(6)).wrapping_sub(s(4)),
                };
                out[i] = out[i].wrapping_add(pred);
            }
        }
        32..=63 => {
            let order = (kind - 31) as usize;
            if order > block {
                return None;
            }
            for s in out[..order].iter_mut() {
                *s = b.read_signed(bits)?;
            }
            let precision = b.read(4)? as u32 + 1;
            if precision == 16 {
                return None;
            }
            let shift = b.read_signed(5)?;
            if shift < 0 {
                return None;
            }
            let mut coefs = [0i64; 32];
            for c in coefs[..order].iter_mut() {
                *c = b.read_signed(precision)?;
            }
            residual(b, block, order, out)?;
            for i in order..block {
                let mut sum = 0i64;
                for (j, &c) in coefs[..order].iter().enumerate() {
                    sum = sum.wrapping_add(c.wrapping_mul(out[i - 1 - j]));
                }
                out[i] = out[i].wrapping_add(sum >> shift);
            }
        }
        _ => return None,
    }
    if wasted > 0 {
        for s in out[..block].iter_mut() {
            *s <<= wasted;
        }
    }
    Some(())
}

/// The residual of a FIXED / LPC subframe into `out[order..block]`.
fn residual(b: &mut Bits<'_>, block: usize, order: usize, out: &mut [i64]) -> Option<()> {
    let method = b.read(2)?;
    if method > 1 {
        return None;
    }
    let (param_bits, escape) = if method == 0 { (4, 15) } else { (5, 31) };
    let partition_order = b.read(4)? as u32;
    let partitions = 1usize << partition_order;
    if block % partitions != 0 {
        return None;
    }
    let per = block >> partition_order;
    if per < order {
        return None;
    }
    let mut i = order;
    for p in 0..partitions {
        let n = if p == 0 { per - order } else { per };
        let param = b.read(param_bits)? as u32;
        if param == escape {
            let raw = b.read(5)? as u32;
            for s in out[i..i + n].iter_mut() {
                *s = b.read_signed(raw)?;
            }
        } else {
            for s in out[i..i + n].iter_mut() {
                let q = b.unary()? as u64;
                let v = (q << param) | b.read(param)?;
                *s = (v >> 1) as i64 ^ -((v & 1) as i64);
            }
        }
        i += n;
    }
    Some(())
}

/// Decodes one frame at the start of `d` into `out` (interleaved): the
/// bytes it used, or None when it is damaged.
fn decode_frame(d: &[u8], h: &FrameHeader, out: &mut Vec<f32>, scratch: &mut [Vec<i64>; 8]) -> Option<usize> {
    let mut b = Bits::new(d);
    b.pos = h.len * 8;
    for (c, buf) in scratch.iter_mut().enumerate().take(h.channels) {
        buf.resize(h.block, 0);
        let side = matches!((h.assignment, c), (8, 1) | (9, 0) | (10, 1));
        decode_subframe(&mut b, h.block, h.bits + side as u32, buf)?;
    }
    b.align();
    let end = b.pos / 8;
    if end + 2 > d.len() || crc16(&d[..end]) != u16::from_be_bytes([d[end], d[end + 1]]) {
        return None;
    }
    if h.channels == 2 && h.assignment >= 8 {
        let (l, r) = scratch.split_at_mut(1);
        let (a, s) = (&mut l[0], &mut r[0]);
        for i in 0..h.block {
            let (x, y) = (a[i], s[i]);
            (a[i], s[i]) = match h.assignment {
                8 => (x, x.wrapping_sub(y)),
                9 => (x.wrapping_add(y), y),
                _ => {
                    let mid = (x << 1) | (y & 1);
                    (mid.wrapping_add(y) >> 1, mid.wrapping_sub(y) >> 1)
                }
            };
        }
    }
    let scale = 1.0 / (1u64 << (h.bits - 1)) as f64;
    for i in 0..h.block {
        for buf in scratch.iter().take(h.channels) {
            out.push((buf[i] as f64 * scale).clamp(-1.0, 1.0) as f32);
        }
    }
    Some(end + 2)
}

/// Decodes a FLAC stream: (interleaved samples, sample rate, channels).
pub(crate) fn decode(bytes: &[u8], max_samples: u64) -> Result<(Vec<f32>, u32, u32), String> {
    let mut p = 0usize;
    if bytes.len() >= 10 && &bytes[..3] == b"ID3" {
        let size = bytes[6..10].iter().fold(0usize, |a, &b| a << 7 | (b & 0x7F) as usize);
        p = 10 + size + if bytes[5] & 0x10 != 0 { 10 } else { 0 };
    }
    if bytes.len() < p + 8 || &bytes[p..p + 4] != b"fLaC" {
        return Err("FLAC: not a FLAC stream".into());
    }
    p += 4;
    let mut info: Option<StreamInfo> = None;
    loop {
        if p + 4 > bytes.len() {
            return Err("FLAC: truncated metadata".into());
        }
        let (kind, last) = (bytes[p] & 0x7F, bytes[p] & 0x80 != 0);
        let len = bytes[p + 1..p + 4].iter().fold(0usize, |a, &b| a << 8 | b as usize);
        if p + 4 + len > bytes.len() {
            return Err("FLAC: truncated metadata".into());
        }
        if kind == 0 && len >= 34 {
            let mut b = Bits::new(&bytes[p + 4..p + 4 + len]);
            b.pos += 16 + 16 + 24 + 24; // block and frame size bounds
            let sample_rate = b.read(20).unwrap_or(0) as u32;
            let channels = b.read(3).unwrap_or(0) as u32 + 1;
            let bits = b.read(5).unwrap_or(0) as u32 + 1;
            let total_frames = b.read(36).unwrap_or(0);
            info = Some(StreamInfo { sample_rate, channels, bits, total_frames });
        }
        p += 4 + len;
        if last {
            break;
        }
    }
    let info = info.ok_or("FLAC: no STREAMINFO")?;
    if info.sample_rate == 0 || info.bits < 4 {
        return Err("FLAC: invalid STREAMINFO".into());
    }
    let ch = info.channels as usize;
    let wanted = if info.total_frames > 0 { info.total_frames.saturating_mul(ch as u64) } else { u64::MAX };
    if wanted != u64::MAX && wanted > max_samples {
        return Err("FLAC: clip too long".into());
    }
    let mut out: Vec<f32> = Vec::with_capacity(if wanted != u64::MAX { wanted as usize } else { bytes.len() });
    let mut scratch: [Vec<i64>; 8] = Default::default();
    while p + 2 <= bytes.len() && (out.len() as u64) < wanted {
        if bytes[p] != 0xFF || bytes[p + 1] & 0xFE != 0xF8 {
            p += 1;
            continue;
        }
        let Some(h) = parse_header(&bytes[p..], &info).filter(|h| h.channels == ch && h.bits >= 4) else {
            p += 1; // not a frame after all
            continue;
        };
        if (out.len() + h.block * ch) as u64 > max_samples {
            return Err("FLAC: clip too long".into());
        }
        let at = out.len();
        match decode_frame(&bytes[p..], &h, &mut out, &mut scratch) {
            Some(used) => p += used,
            None => {
                out.truncate(at);
                out.resize(at + h.block * ch, 0.0); // damaged: its length in silence
                p += h.len;
            }
        }
    }
    if out.is_empty() {
        return Err("FLAC: no audio frames".into());
    }
    if wanted != u64::MAX && (out.len() as u64) > wanted {
        out.truncate(wanted as usize);
    }
    Ok((out, info.sample_rate, info.channels))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MSB-first bit writer for building test streams.
    #[derive(Default)]
    struct W {
        bytes: Vec<u8>,
        acc: u64,
        n: u32,
    }
    impl W {
        fn put(&mut self, v: u64, bits: u32) {
            for i in (0..bits).rev() {
                self.acc = self.acc << 1 | (v >> i) & 1;
                self.n += 1;
                if self.n == 8 {
                    self.bytes.push(self.acc as u8);
                    self.acc = 0;
                    self.n = 0;
                }
            }
        }
        fn put_signed(&mut self, v: i64, bits: u32) { self.put(v as u64 & ((1u64 << bits) - 1), bits); }
        fn rice(&mut self, v: i64, k: u32) {
            let u = ((v << 1) ^ (v >> 63)) as u64;
            for _ in 0..(u >> k) { self.put(0, 1); }
            self.put(1, 1);
            self.put(u & ((1 << k) - 1), k);
        }
        fn align(&mut self) { while self.n != 0 { self.put(0, 1); } }
    }

    /// A stream with one 16-bit stereo frame (left/side) of `block` samples
    /// whose subframes are given by `sub`.
    fn stream(block: usize, sub: impl Fn(&mut W, usize)) -> Vec<u8> {
        let mut w = W::default();
        w.bytes.extend_from_slice(b"fLaC");
        w.put(0x80, 8); // last block, STREAMINFO
        w.put(34, 24);
        w.put(block as u64, 16);
        w.put(block as u64, 16);
        w.put(0, 48);
        w.put(44100, 20);
        w.put(1, 3); // 2 channels
        w.put(15, 5); // 16 bits
        w.put(block as u64, 36);
        w.put(0, 64); // MD5
        w.put(0, 64);
        let start = w.bytes.len();
        w.put(0xFFF8, 16);
        w.put(7, 4); // 16-bit block size after the header
        w.put(9, 4); // 44.1 kHz
        w.put(8, 4); // left/side
        w.put(4, 3); // 16 bits
        w.put(0, 1);
        w.put(0, 8); // frame 0
        w.put(block as u64 - 1, 16);
        let crc = crc8(&w.bytes[start..]);
        w.put(crc as u64, 8);
        sub(&mut w, 0);
        sub(&mut w, 1);
        w.align();
        let crc = crc16(&w.bytes[start..]);
        w.put(crc as u64, 16);
        w.bytes
    }

    #[test]
    fn crc_tables_match_known_values() {
        assert_eq!(crc8(b"123456789"), 0xF4);
        assert_eq!(crc16(b"123456789"), 0xFEE8);
    }

    #[test]
    fn every_subframe_kind_decodes() {
        // left: VERBATIM with 2 wasted bits; side: FIXED order 2 with one escaped and one Rice partition.
        let left: Vec<i64> = (0..16).map(|i| ((i * 37 % 23) - 11) * 4).collect();
        let side: Vec<i64> = (0..16).map(|i| i * i - 30).collect();
        let s = stream(16, |w, c| {
            w.put(0, 1);
            if c == 0 {
                w.put(1, 6); // VERBATIM
                w.put(1, 1);
                w.put(0b01, 2); // wasted: unary 1 -> 2 bits
                for &v in &left { w.put_signed(v >> 2, 14); }
            } else {
                w.put(8 + 2, 6); // FIXED order 2
                w.put(0, 1);
                w.put_signed(side[0], 17);
                w.put_signed(side[1], 17);
                w.put(0, 2); // Rice
                w.put(1, 4); // 2 partitions of 8
                let res: Vec<i64> = (2..16).map(|i| side[i] - (2 * side[i - 1] - side[i - 2])).collect();
                w.put(15, 4); // escape
                w.put(6, 5);
                for &r in &res[..6] { w.put_signed(r, 6); }
                w.put(3, 4);
                for &r in &res[6..] { w.rice(r, 3); }
            }
        });
        let (pcm, rate, ch) = decode(&s, 1 << 20).unwrap();
        assert_eq!((rate, ch, pcm.len()), (44100, 2, 32));
        for i in 0..16 {
            let (l, r) = ((pcm[2 * i] * 32768.0) as i64, (pcm[2 * i + 1] * 32768.0) as i64);
            assert_eq!((l, r), (left[i], left[i] - side[i]), "sample {i}");
        }
        // CONSTANT + LPC order 1 (coefficient 1, shift 0: a running sum).
        let s = stream(8, |w, c| {
            w.put(0, 1);
            if c == 0 {
                w.put(0, 6);
                w.put(0, 1);
                w.put_signed(-1234, 16);
            } else {
                w.put(32, 6); // LPC order 1
                w.put(0, 1);
                w.put_signed(5, 17);
                w.put(1, 4); // precision 2
                w.put_signed(0, 5);
                w.put_signed(1, 2);
                w.put(1, 2); // Rice2
                w.put(0, 4);
                w.put(2, 5);
                for _ in 1..8 { w.rice(3, 2); }
            }
        });
        let (pcm, _, _) = decode(&s, 1 << 20).unwrap();
        for i in 0..8 {
            let side = 5 + 3 * i as i64;
            assert_eq!((pcm[2 * i] * 32768.0) as i64, -1234);
            assert_eq!((pcm[2 * i + 1] * 32768.0) as i64, -1234 - side);
        }
    }

    #[test]
    fn damage_is_silence_or_an_error_never_a_panic() {
        let s = stream(16, |w, c| {
            w.put(0, 1);
            w.put(1, 6);
            w.put(0, 1);
            for i in 0..16 { w.put_signed(i * 100, 16 + c as u32); }
        });
        let (good, _, _) = decode(&s, 1 << 20).unwrap();
        assert!(good.len() == 32 && good.iter().any(|&v| v != 0.0));
        let mut bad = s.clone();
        let n = bad.len();
        bad[n - 5] ^= 0x10; // frame CRC fails: silence
        let (pcm, _, _) = decode(&bad, 1 << 20).unwrap();
        assert!(pcm.len() == 32 && pcm.iter().all(|&v| v == 0.0));
        for cut in 0..s.len() {
            let _ = decode(&s[..cut], 1 << 20);
        }
        for i in 0..s.len() {
            for bit in [1u8, 0x80] {
                let mut f = s.clone();
                f[i] ^= bit;
                let _ = decode(&f, 1 << 20);
            }
        }
        assert!(decode(&s, 8).is_err(), "over the sample cap");
    }
}
