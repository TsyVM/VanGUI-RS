//! zlib (RFC 1950) / DEFLATE (RFC 1951) codec used by the PNG writer and
//! reader (port of the anonymous-namespace codec in
//! `backends/software/vg_renderer_software.vg`).
//!
//! * [`compress`]: LZ77 with 32 Ki-entry hash chains (16 links deep) and the
//!   fixed Huffman code, one final block. The byte stream is identical to the
//!   C++ encoder's for the same input.
//! * [`inflate`]: stored, fixed and dynamic blocks, hardened for untrusted
//!   input: over-subscribed codes, distances before the start of the output,
//!   truncated streams and output past `limit` are all rejected.

// ---------------------------------------------------------------------------
// Checksums
// ---------------------------------------------------------------------------

const fn make_crc_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    let mut k = 0;
    while k < 256 {
        let mut c = k as u32;
        let mut j = 0;
        while j < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            j += 1;
        }
        t[k] = c;
        k += 1;
    }
    t
}

static CRC_TABLE: [u32; 256] = make_crc_table();

/// CRC-32 (IEEE, as PNG uses it), continuing from `crc` (0 to start).
pub fn crc32(data: &[u8], crc: u32) -> u32 {
    let mut c = !crc;
    for &b in data {
        c = CRC_TABLE[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    !c
}

/// Adler-32 of `data` (the zlib trailer).
pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    // 5552 bytes keep the sums below 2^32 before the modulo.
    for chunk in data.chunks(5552) {
        for &v in chunk {
            a += v as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

// ---------------------------------------------------------------------------
// Compression
// ---------------------------------------------------------------------------

struct BitWriter<'a> {
    out: &'a mut Vec<u8>,
    bits: u32,
    n: u32,
}

impl BitWriter<'_> {
    #[inline]
    fn put(&mut self, v: u32, count: u32) {
        self.bits |= v << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.bits as u8);
            self.bits >>= 8;
            self.n -= 8;
        }
    }
    #[inline]
    fn put_rev(&mut self, code: u32, count: u32) {
        let mut r = 0u32;
        for i in 0..count {
            r |= ((code >> i) & 1) << (count - 1 - i);
        }
        self.put(r, count);
    }
    fn flush(&mut self) {
        if self.n > 0 {
            self.out.push(self.bits as u8);
            self.bits = 0;
            self.n = 0;
        }
    }
}

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289,
    16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn put_literal(bw: &mut BitWriter<'_>, lit: u32) {
    if lit < 144 {
        bw.put_rev(0x30 + lit, 8);
    } else if lit < 256 {
        bw.put_rev(0x190 + lit - 144, 9);
    } else if lit < 280 {
        bw.put_rev(lit - 256, 7);
    } else {
        bw.put_rev(0xC0 + lit - 280, 8);
    }
}

fn put_match(bw: &mut BitWriter<'_>, len: u32, dist: u32) {
    let mut li = 28usize;
    while li > 0 && LEN_BASE[li] as u32 > len {
        li -= 1;
    }
    put_literal(bw, 257 + li as u32);
    if LEN_EXTRA[li] != 0 {
        bw.put(len - LEN_BASE[li] as u32, LEN_EXTRA[li] as u32);
    }
    let mut di = 29usize;
    while di > 0 && DIST_BASE[di] as u32 > dist {
        di -= 1;
    }
    bw.put_rev(di as u32, 5);
    if DIST_EXTRA[di] != 0 {
        bw.put(dist - DIST_BASE[di] as u32, DIST_EXTRA[di] as u32);
    }
}

/// Compresses `input` into a zlib stream (one fixed-Huffman block).
pub fn compress(input: &[u8]) -> Vec<u8> {
    const HASH: usize = 1 << 15;
    const WINDOW: usize = 32768;
    const CHAIN: u32 = 16;
    let mut out = Vec::with_capacity(input.len() / 4 + 64);
    out.push(0x78);
    out.push(0x01);
    {
        let mut bw = BitWriter { out: &mut out, bits: 0, n: 0 };
        bw.put(1, 1); // BFINAL
        bw.put(1, 2); // BTYPE = fixed Huffman
        let mut head = vec![-1i32; HASH];
        let mut prev = vec![-1i32; input.len()];
        let hash3 = |i: usize| -> usize {
            (((input[i] as u32) << 10) ^ ((input[i + 1] as u32) << 5) ^ input[i + 2] as u32) as usize & (HASH - 1)
        };
        let mut i = 0usize;
        while i < input.len() {
            let (mut best_len, mut best_dist) = (0u32, 0u32);
            if i + 3 <= input.len() {
                let h = hash3(i);
                let mut cand = head[h];
                let mut chain = 0;
                while cand >= 0 && chain < CHAIN {
                    let c = cand as usize;
                    if i - c > WINDOW {
                        break;
                    }
                    let max_len = core::cmp::min(258, input.len() - i);
                    let mut len = 0usize;
                    while len < max_len && input[c + len] == input[i + len] {
                        len += 1;
                    }
                    if len as u32 > best_len {
                        best_len = len as u32;
                        best_dist = (i - c) as u32;
                        if len == 258 {
                            break;
                        }
                    }
                    cand = prev[c];
                    chain += 1;
                }
                prev[i] = head[h];
                head[h] = i as i32;
            }
            if best_len >= 3 {
                put_match(&mut bw, best_len, best_dist);
                let mut k = 1usize;
                while k < best_len as usize && i + k + 3 <= input.len() {
                    let h = hash3(i + k);
                    prev[i + k] = head[h];
                    head[h] = (i + k) as i32;
                    k += 1;
                }
                i += best_len as usize;
            } else {
                put_literal(&mut bw, input[i] as u32);
                i += 1;
            }
        }
        put_literal(&mut bw, 256); // end of block
        bw.flush();
    }
    out.extend_from_slice(&adler32(input).to_be_bytes());
    out
}

// ---------------------------------------------------------------------------
// Decompression
// ---------------------------------------------------------------------------

struct Reader<'a> {
    p: &'a [u8],
    pos: usize,
    acc: u32,
    n: i32,
    err: bool,
}

impl Reader<'_> {
    #[inline]
    fn bit(&mut self) -> u32 {
        if self.n == 0 {
            if self.pos >= self.p.len() {
                self.err = true;
                return 0;
            }
            self.acc = self.p[self.pos] as u32;
            self.pos += 1;
            self.n = 8;
        }
        let b = self.acc & 1;
        self.acc >>= 1;
        self.n -= 1;
        b
    }
    fn bits(&mut self, count: i32) -> u32 {
        let mut v = 0u32;
        for i in 0..count {
            v |= self.bit() << i;
        }
        v
    }
    fn align(&mut self) {
        self.acc = 0;
        self.n = 0;
    }
}

struct Huffman {
    count: [u16; 16],
    symbol: [u16; 320],
}

impl Huffman {
    const fn empty() -> Huffman { Huffman { count: [0; 16], symbol: [0; 320] } }

    /// `None` for an over-subscribed code (a hostile stream could otherwise
    /// index past `symbol`).
    fn build(lengths: &[u8]) -> Option<Huffman> {
        let mut h = Huffman::empty();
        for &l in lengths {
            if l > 15 {
                return None;
            }
            h.count[l as usize] += 1;
        }
        h.count[0] = 0;
        let mut left = 1i32;
        for len in 1..16 {
            left <<= 1;
            left -= h.count[len] as i32;
            if left < 0 {
                return None;
            }
        }
        let mut offs = [0u16; 16];
        for i in 1..15 {
            offs[i + 1] = offs[i] + h.count[i];
        }
        for (i, &l) in lengths.iter().enumerate() {
            if l != 0 {
                h.symbol[offs[l as usize] as usize] = i as u16;
                offs[l as usize] += 1;
            }
        }
        Some(h)
    }

    fn decode(&self, r: &mut Reader<'_>) -> i32 {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= r.bit() as i32;
            let count = self.count[len] as i32;
            if code - count < first {
                return self.symbol[(index + (code - first)) as usize] as i32;
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
            if r.err {
                return -1;
            }
        }
        -1
    }
}

fn block(r: &mut Reader<'_>, out: &mut Vec<u8>, limit: usize, lit: &Huffman, dist: &Huffman) -> bool {
    loop {
        let mut sym = lit.decode(r);
        if sym < 0 || r.err {
            return false;
        }
        if sym < 256 {
            if out.len() >= limit {
                return false;
            }
            out.push(sym as u8);
            continue;
        }
        if sym == 256 {
            return true;
        }
        sym -= 257;
        if sym >= 29 {
            return false;
        }
        let len = LEN_BASE[sym as usize] as usize + r.bits(LEN_EXTRA[sym as usize] as i32) as usize;
        let ds = dist.decode(r);
        if !(0..30).contains(&ds) {
            return false;
        }
        let d = DIST_BASE[ds as usize] as usize + r.bits(DIST_EXTRA[ds as usize] as i32) as usize;
        if d > out.len() || out.len() + len > limit {
            return false;
        }
        let from = out.len() - d;
        for k in 0..len {
            let byte = out[from + k];
            out.push(byte);
        }
    }
}

/// Inflates a zlib stream into `out` (appending), producing at most `limit`
/// bytes in total. False on any malformed, truncated or oversized input.
pub fn inflate_into(data: &[u8], limit: usize, out: &mut Vec<u8>) -> bool {
    if data.len() < 2
        || (data[0] & 0x0F) != 8
        || (((data[0] as u32) << 8) | data[1] as u32) % 31 != 0
        || (data[1] & 0x20) != 0
    {
        return false;
    }
    let mut r = Reader { p: &data[2..], pos: 0, acc: 0, n: 0, err: false };
    loop {
        let final_block = r.bit();
        let btype = r.bits(2);
        match btype {
            0 => {
                r.align();
                if r.pos + 4 > r.p.len() {
                    return false;
                }
                let len = r.p[r.pos] as usize | ((r.p[r.pos + 1] as usize) << 8);
                let nlen = r.p[r.pos + 2] as usize | ((r.p[r.pos + 3] as usize) << 8);
                if (len ^ 0xFFFF) != nlen {
                    return false;
                }
                r.pos += 4;
                if r.pos + len > r.p.len() || out.len() + len > limit {
                    return false;
                }
                out.extend_from_slice(&r.p[r.pos..r.pos + len]);
                r.pos += len;
            }
            1 => {
                let mut l = [0u8; 288];
                l[..144].fill(8);
                l[144..256].fill(9);
                l[256..280].fill(7);
                l[280..].fill(8);
                let d = [5u8; 30];
                let (Some(fl), Some(fd)) = (Huffman::build(&l), Huffman::build(&d)) else { return false };
                if !block(&mut r, out, limit, &fl, &fd) {
                    return false;
                }
            }
            2 => {
                let hlit = r.bits(5) as usize + 257;
                let hdist = r.bits(5) as usize + 1;
                let hclen = r.bits(4) as usize + 4;
                if hlit > 286 || hdist > 30 {
                    return false;
                }
                const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                let mut cl = [0u8; 19];
                for &o in ORDER.iter().take(hclen) {
                    cl[o] = r.bits(3) as u8;
                }
                let Some(ch) = Huffman::build(&cl) else { return false };
                let mut lens = [0u8; 320];
                let mut idx = 0usize;
                while idx < hlit + hdist {
                    let sym = ch.decode(&mut r);
                    if sym < 0 || r.err {
                        return false;
                    }
                    if sym < 16 {
                        lens[idx] = sym as u8;
                        idx += 1;
                        continue;
                    }
                    let (val, rep) = match sym {
                        16 => {
                            if idx == 0 {
                                return false;
                            }
                            (lens[idx - 1], 3 + r.bits(2) as usize)
                        }
                        17 => (0, 3 + r.bits(3) as usize),
                        _ => (0, 11 + r.bits(7) as usize),
                    };
                    if idx + rep > hlit + hdist {
                        return false;
                    }
                    lens[idx..idx + rep].fill(val);
                    idx += rep;
                }
                let (Some(lh), Some(dh)) = (Huffman::build(&lens[..hlit]), Huffman::build(&lens[hlit..hlit + hdist])) else {
                    return false;
                };
                if !block(&mut r, out, limit, &lh, &dh) {
                    return false;
                }
            }
            _ => return false,
        }
        if r.err {
            return false;
        }
        if final_block != 0 {
            return true;
        }
    }
}

/// Inflates a zlib stream, producing at most `limit` bytes.
pub fn inflate(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    inflate_into(data, limit, &mut out).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg_bytes(n: usize, seed: u32, alphabet: u32) -> Vec<u8> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((s >> 16) % alphabet) as u8
            })
            .collect()
    }

    #[test]
    fn checksums_match_reference_values() {
        assert_eq!(crc32(b"123456789", 0), 0xCBF4_3926);
        assert_eq!(crc32(b"", 0), 0);
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        assert_eq!(adler32(b""), 1);
        // Continuing a CRC equals hashing the concatenation.
        assert_eq!(crc32(b"6789", crc32(b"12345", 0)), 0xCBF4_3926);
    }

    #[test]
    fn round_trips() {
        let cases: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"a".to_vec(),
            b"abcabcabcabcabcabcabcabc".to_vec(),
            vec![0u8; 100_000],
            lcg_bytes(70_000, 7, 256),
            lcg_bytes(70_000, 9, 4),
            (0..=255u8).cycle().take(40_000).collect(),
        ];
        for c in &cases {
            let z = compress(c);
            assert_eq!(inflate(&z, c.len()).as_deref(), Some(c.as_slice()), "len {}", c.len());
        }
        // Highly repetitive data compresses well.
        assert!(compress(&vec![0u8; 100_000]).len() < 1000);
    }

    #[test]
    fn inflate_reads_stored_and_dynamic_blocks() {
        // Stored block "hello" (zlib header 78 01, BFINAL=1 BTYPE=00).
        let mut z = vec![0x78, 0x01, 0x01, 0x05, 0x00, 0xFA, 0xFF];
        z.extend_from_slice(b"hello");
        z.extend_from_slice(&adler32(b"hello").to_be_bytes());
        assert_eq!(inflate(&z, 64).as_deref(), Some(&b"hello"[..]));
        // Python `zlib.compress(data, 9)`: one dynamic-Huffman block.
        let mut data = b"The quick brown fox jumps over the lazy dog. ".repeat(6);
        data.extend(32u8..127);
        data.extend_from_slice(b"VanGUI 2.0 dynamic huffman block test vector.");
        const DYNAMIC: [u8; 194] = [
            0x78, 0xDA, 0xDD, 0xCE, 0xD9, 0x62, 0xC1, 0x40, 0x18, 0x40, 0xE1, 0x57, 0xF9, 0x69, 0x4B, 0x37, 0x11, 0x14, 0xD5, 0xDA,
            0x97, 0xAA, 0x7D, 0x0B, 0xAD, 0xDD, 0x24, 0x99, 0x48, 0x48, 0x66, 0x48, 0x26, 0x21, 0xB6, 0x67, 0xE7, 0x39, 0x5C, 0x9F,
            0xEF, 0xE2, 0x08, 0x2A, 0x86, 0xAD, 0xAD, 0x49, 0x6B, 0x10, 0x4D, 0xBA, 0x23, 0xA0, 0xD0, 0x3D, 0xAC, 0x6C, 0x63, 0x63,
            0x01, 0x75, 0xB0, 0x09, 0xEC, 0x96, 0x75, 0x74, 0x70, 0x41, 0xA6, 0x4B, 0x0E, 0x84, 0x7B, 0xC7, 0xE0, 0xF1, 0x3E, 0x3C,
            0x3E, 0xF9, 0xFC, 0xCF, 0x2F, 0xAF, 0x6F, 0xEF, 0x01, 0x2E, 0xC8, 0x87, 0xC2, 0x91, 0x8F, 0x68, 0x2C, 0xFE, 0x99, 0xF8,
            0xFA, 0x4E, 0xA6, 0xD2, 0x99, 0x6C, 0x2E, 0x5F, 0x28, 0x96, 0x7E, 0xCA, 0xBF, 0x95, 0x6A, 0xAD, 0xDE, 0x68, 0xB6, 0xDA,
            0x9D, 0x6E, 0x4F, 0xE8, 0x0F, 0xFE, 0xFE, 0x87, 0xA3, 0xF1, 0x64, 0x3A, 0x9B, 0x2F, 0x90, 0x28, 0xC9, 0x58, 0x59, 0xAA,
            0xDA, 0x6A, 0xAD, 0x1B, 0x84, 0x6E, 0xB6, 0xA6, 0xC5, 0x6C, 0x67, 0xB7, 0x77, 0x0F, 0xC7, 0xD3, 0xF9, 0x32, 0x40, 0xA4,
            0xDC, 0xAF, 0x40, 0x98, 0xE3, 0x41, 0x76, 0x09, 0x32, 0x34, 0x09, 0x54, 0x5B, 0x51, 0x0C, 0x44, 0x40, 0xD4, 0xE9, 0x6D,
            0x91, 0x61, 0x8B, 0x81, 0x83, 0x25, 0x46, 0x4D, 0xEE, 0x0A, 0x6D, 0xF9, 0x8D, 0xEC,
        ];
        assert_eq!((DYNAMIC[2] >> 1) & 3, 2, "the vector must use a dynamic block");
        let out = inflate(&DYNAMIC, 4096).expect("dynamic block decodes");
        assert_eq!(out, data);
        assert_eq!(u32::from_be_bytes(DYNAMIC[190..194].try_into().unwrap()), adler32(&data));
    }

    #[test]
    fn inflate_rejects_hostile_input() {
        let good = compress(b"some data some data some data");
        // Output limit.
        assert!(inflate(&good, 5).is_none());
        // Truncation at every length.
        for n in 0..good.len() - 4 {
            assert!(inflate(&good[..n], 1 << 20).is_none(), "truncated at {n}");
        }
        // Bad header / preset dictionary / bad block type.
        assert!(inflate(&[0x79, 0x01, 0x03, 0x00], 64).is_none());
        assert!(inflate(&[0x78, 0x20, 0x03, 0x00], 64).is_none());
        assert!(inflate(&[0x78, 0x01, 0x07, 0x00], 64).is_none());
        // Stored block whose NLEN does not complement LEN.
        assert!(inflate(&[0x78, 0x01, 0x01, 0x05, 0x00, 0x00, 0x00, b'h'], 64).is_none());
        // Random garbage never panics.
        for seed in 0..200 {
            let mut g = lcg_bytes(64, seed, 256);
            g[0] = 0x78;
            g[1] = 0x01;
            let _ = inflate(&g, 4096);
        }
    }
}
