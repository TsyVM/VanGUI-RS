//! Font data compression (port of `src/text/vg_font_compress.vg`).
//!
//! What it does: the stb_compress format used by 1.x `binary_to_compressed_c`
//! (so existing embedded fonts load unchanged) and its base85 text form.
//!
//! What it refuses: the decoder validates every token against both the input
//! and the output size, checks the Adler-32 trailer and caps the output at
//! 64 MB, so a corrupt or hostile stream is an error, never an out-of-range
//! access. Compressor and decompressor derive from stb.h (public domain).

use super::font::FontError;

const MAX_DECOMPRESSED: u32 = 64 << 20;

fn adler32(adler: u32, buf: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut s1, mut s2) = (adler & 0xFFFF, adler >> 16);
    for block in buf.chunks(5552) {
        for &b in block {
            s1 += b as u32;
            s2 += s1;
        }
        s1 %= MOD;
        s2 %= MOD;
    }
    (s2 << 16) | s1
}

struct Compressor {
    out: Vec<u8>,
}

impl Compressor {
    fn put(&mut self, v: u32) { self.out.push((v & 0xFF) as u8); }
    fn put2(&mut self, v: u32) { self.put(v >> 8); self.put(v); }
    fn put3(&mut self, v: u32) { self.put(v >> 16); self.put(v >> 8); self.put(v); }
    fn put4(&mut self, v: u32) { self.put(v >> 24); self.put(v >> 16); self.put(v >> 8); self.put(v); }

    fn literals(&mut self, mut input: &[u8]) {
        while input.len() > 65536 {
            self.literals(&input[..65536]);
            input = &input[65536..];
        }
        let n = input.len();
        if n == 0 { return; }
        if n <= 32 { self.put((0x20 + n - 1) as u32); }
        else if n <= 2048 { self.put2((0x0800 + n - 1) as u32); }
        else { self.put3((0x070000 + n - 1) as u32); }
        self.out.extend_from_slice(input);
    }

    fn worthwhile(best: usize, dist: usize) -> bool {
        (best > 2 && dist <= 0x100) || (best > 5 && dist <= 0x4000) || (best > 7 && dist <= 0x80000)
    }

    fn compress(&mut self, input: &[u8]) {
        const WINDOW: usize = 0x40000;
        const HASH_SIZE: u32 = 32768;
        const MASK: u32 = HASH_SIZE - 1;
        let mut chash: Vec<Option<usize>> = vec![None; HASH_SIZE as usize];
        let end = input.len();
        let mut lit_start = 0usize;
        let mut q = 0usize;
        let scramble = |h: u32| (h.wrapping_add(h >> 16)) & MASK;

        while q + 12 < end {
            let mut best = 2usize;
            let mut dist = 0usize;
            let match_max = (end - q).min(65536);
            let try_at = |t: Option<usize>, check_dist: bool, best: &mut usize, dist: &mut usize| {
                let Some(t) = t else { return };
                if check_dist && *dist == q - t { return; }
                let mut m = 0usize;
                while m < match_max && input[t + m] == input[q + m] { m += 1; }
                let d = q - t;
                if m > *best && d <= WINDOW && (m > 9 || Self::worthwhile(m, d)) {
                    *best = m;
                    *dist = d;
                }
            };
            let hc2 = |h: u32, c: usize, d: usize| {
                (h << 14).wrapping_add(h >> 18).wrapping_add((input[q + c] as u32) << 7).wrapping_add(input[q + d] as u32)
            };
            let mut h = ((input[q] as u32) << 14) + ((input[q + 1] as u32) << 7) + input[q + 2] as u32;
            let h1 = scramble(h);
            try_at(chash[h1 as usize], false, &mut best, &mut dist);
            h = hc2(h, 3, 4);
            let h2 = scramble(h);
            h = hc2(h, 5, 6);
            try_at(chash[h2 as usize], true, &mut best, &mut dist);
            h = hc2(h, 7, 8);
            let h3 = scramble(h);
            h = hc2(h, 9, 10);
            try_at(chash[h3 as usize], true, &mut best, &mut dist);
            h = hc2(h, 11, 12);
            let h4 = scramble(h);
            try_at(chash[h4 as usize], true, &mut best, &mut dist);
            for hh in [h1, h2, h3, h4] { chash[hh as usize] = Some(q); }

            let emit = |this: &mut Compressor, q: &mut usize, lit_start: &mut usize, best: usize| {
                this.literals(&input[*lit_start..*q]);
                *q += best;
                *lit_start = *q;
            };
            if best < 3 {
                q += 1;
            } else if best <= 0x80 && dist <= 0x100 {
                emit(self, &mut q, &mut lit_start, best);
                self.put((0x80 + best - 1) as u32);
                self.put((dist - 1) as u32);
            } else if best > 5 && best <= 0x100 && dist <= 0x4000 {
                emit(self, &mut q, &mut lit_start, best);
                self.put2((0x4000 + dist - 1) as u32);
                self.put((best - 1) as u32);
            } else if best > 7 && best <= 0x100 && dist <= 0x80000 {
                emit(self, &mut q, &mut lit_start, best);
                self.put3((0x180000 + dist - 1) as u32);
                self.put((best - 1) as u32);
            } else if best > 8 && best <= 0x10000 && dist <= 0x80000 {
                emit(self, &mut q, &mut lit_start, best);
                self.put3((0x100000 + dist - 1) as u32);
                self.put2((best - 1) as u32);
            } else if best > 9 && dist <= 0x1000000 {
                if best > 65536 { best = 65536; }
                emit(self, &mut q, &mut lit_start, best);
                if best <= 0x100 {
                    self.put(0x06);
                    self.put3((dist - 1) as u32);
                    self.put((best - 1) as u32);
                } else {
                    self.put(0x04);
                    self.put3((dist - 1) as u32);
                    self.put2((best - 1) as u32);
                }
            } else {
                q += 1;
            }
        }
        self.literals(&input[lit_start..end]);
    }
}

/// Compresses data in the stb_compress format (empty for inputs over 64 MB).
pub fn font_compress(data: &[u8]) -> Vec<u8> {
    if data.len() > MAX_DECOMPRESSED as usize { return Vec::new(); }
    let mut c = Compressor { out: Vec::with_capacity(data.len() / 2 + 64) };
    c.put(0x57);
    c.put(0xBC);
    c.put2(0);
    c.put4(0);
    c.put4(data.len() as u32);
    c.put4(0x40000);
    c.compress(data);
    c.put2(0x05FA);
    c.put4(adler32(1, data));
    c.out
}

/// Decompresses stb_compress data (validated, capped at 64 MB).
pub fn font_decompress(input: &[u8]) -> Result<Vec<u8>, FontError> {
    let n = input.len();
    let rd = |at: usize, bytes: usize| -> u32 { input[at..at + bytes].iter().fold(0u32, |v, &b| (v << 8) | b as u32) };
    if n < 16 + 6 || rd(0, 4) != 0x57BC_0000 || rd(4, 4) != 0 { return Err(FontError::InvalidData); }
    let olen = rd(8, 4) as usize;
    if olen == 0 || olen > MAX_DECOMPRESSED as usize { return Err(FontError::InvalidData); }
    let mut out: Vec<u8> = Vec::with_capacity(olen);

    fn copy_match(out: &mut Vec<u8>, olen: usize, dist: usize, len: usize) -> bool {
        if dist == 0 || dist > out.len() || out.len() + len > olen { return false; }
        let from = out.len() - dist;
        for k in 0..len {
            let b = out[from + k];
            out.push(b);
        }
        true
    }
    let lit = |out: &mut Vec<u8>, at: usize, len: usize| -> bool {
        if at + len > n || out.len() + len > olen { return false; }
        out.extend_from_slice(&input[at..at + len]);
        true
    };

    let mut i = 16usize;
    loop {
        if i >= n { return Err(FontError::InvalidData); }
        let t = input[i];
        let need = |i: usize, k: usize| i + k <= n;
        let ok;
        if t >= 0x80 {
            ok = need(i, 2) && copy_match(&mut out, olen, input[i + 1] as usize + 1, t as usize - 0x80 + 1);
            i += 2;
        } else if t >= 0x40 {
            ok = need(i, 3) && copy_match(&mut out, olen, (rd(i, 2) - 0x4000 + 1) as usize, input[i + 2] as usize + 1);
            i += 3;
        } else if t >= 0x20 {
            let len = t as usize - 0x20 + 1;
            ok = lit(&mut out, i + 1, len);
            i += 1 + len;
        } else if t >= 0x18 {
            ok = need(i, 4) && copy_match(&mut out, olen, (rd(i, 3) - 0x180000 + 1) as usize, input[i + 3] as usize + 1);
            i += 4;
        } else if t >= 0x10 {
            ok = need(i, 5) && copy_match(&mut out, olen, (rd(i, 3) - 0x100000 + 1) as usize, rd(i + 3, 2) as usize + 1);
            i += 5;
        } else if t >= 0x08 {
            if !need(i, 2) { return Err(FontError::InvalidData); }
            let len = (rd(i, 2) - 0x0800 + 1) as usize;
            ok = lit(&mut out, i + 2, len);
            i += 2 + len;
        } else if t == 0x07 {
            if !need(i, 3) { return Err(FontError::InvalidData); }
            let len = rd(i + 1, 2) as usize + 1;
            ok = lit(&mut out, i + 3, len);
            i += 3 + len;
        } else if t == 0x06 {
            ok = need(i, 5) && copy_match(&mut out, olen, rd(i + 1, 3) as usize + 1, input[i + 4] as usize + 1);
            i += 5;
        } else if t == 0x04 {
            ok = need(i, 6) && copy_match(&mut out, olen, rd(i + 1, 3) as usize + 1, rd(i + 4, 2) as usize + 1);
            i += 6;
        } else if t == 0x05 && need(i, 6) && input[i + 1] == 0xFA {
            if out.len() != olen { return Err(FontError::InvalidData); }
            if adler32(1, &out) != rd(i + 2, 4) { return Err(FontError::InvalidData); }
            return Ok(out);
        } else {
            return Err(FontError::InvalidData);
        }
        if !ok { return Err(FontError::InvalidData); }
    }
}

/// Base85 (4 little-endian bytes → 5 chars, '#'..'v' skipping '\\'), as 1.x.
pub fn base85_encode(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len().div_ceil(4) * 5);
    for chunk in data.chunks(4) {
        let mut d = 0u32;
        for (k, &b) in chunk.iter().enumerate() { d |= (b as u32) << (8 * k); }
        for _ in 0..5 {
            let mut c = d % 85 + 35;
            if c >= b'\\' as u32 { c += 1; }
            s.push(c as u8 as char);
            d /= 85;
        }
    }
    s
}

/// Inverse of [`base85_encode`]; rejects bad characters, lengths and values.
pub fn base85_decode(text: &str) -> Result<Vec<u8>, FontError> {
    let t = text.as_bytes();
    if t.len() % 5 != 0 || t.len() > (MAX_DECOMPRESSED as usize / 4) * 5 { return Err(FontError::InvalidData); }
    let mut out = Vec::with_capacity(t.len() / 5 * 4);
    for group in t.chunks(5) {
        let (mut v, mut mul) = (0u64, 1u64);
        for &c in group {
            if !(35..=120).contains(&c) || c == b'\\' { return Err(FontError::InvalidData); }
            let digit = if c > b'\\' { c as u64 - 36 } else { c as u64 - 35 };
            v += digit * mul;
            mul *= 85;
        }
        if v > 0xFFFF_FFFF { return Err(FontError::InvalidData); }
        for k in 0..4 { out.push(((v >> (8 * k)) & 0xFF) as u8); }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(n: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(n);
        let mut x = 7u32;
        for i in 0..n {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            // Repetitive but not trivial: exercises literals and every match size.
            v.push(if i % 97 < 60 { (i % 13) as u8 } else { (x >> 16) as u8 });
        }
        v
    }

    #[test]
    fn round_trip() {
        for n in [1usize, 13, 100, 5000, 70_000, 300_000] {
            let data = sample(n);
            let packed = font_compress(&data);
            assert_eq!(font_decompress(&packed).unwrap(), data, "n = {n}");
            // base85 pads to a multiple of 4 bytes; the decoder stops at the trailer.
            let b85 = base85_encode(&packed);
            let unpacked = base85_decode(&b85).unwrap();
            assert_eq!(&unpacked[..packed.len()], &packed[..]);
            assert!(unpacked[packed.len()..].iter().all(|&b| b == 0));
            assert_eq!(font_decompress(&unpacked).unwrap(), data);
        }
    }

    #[test]
    fn rejects_corruption() {
        let packed = font_compress(&sample(4000));
        assert!(font_decompress(&packed[..packed.len() - 1]).is_err());
        let mut bad = packed.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1; // adler
        assert!(font_decompress(&bad).is_err());
        assert!(base85_decode("abcd").is_err());
        assert!(base85_decode("\\\\\\\\\\").is_err());
        let mut seed = 99u32;
        for _ in 0..3000 {
            let mut m = packed.clone();
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = (seed as usize >> 4) % m.len();
                m[i] = (seed >> 24) as u8;
            }
            let _ = font_decompress(&m);
        }
    }
}
