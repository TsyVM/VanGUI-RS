//! MPEG-1 / MPEG-2 / MPEG-2.5 audio Layer III decoder ("MP3"), written from
//! ISO/IEC 11172-3 and 13818-3. The two tables that cannot be computed, the
//! Huffman code trees and the synthesis window, are the standard's
//! (`mp3_tables.rs`); everything else is derived here. Rust addition: the
//! C++ library reads only WAV.
//!
//! What it does: frame sync past ID3v2 tags and junk, the bit reservoir,
//! MPEG-1 scalefactors (with scfsi) and MPEG-2 LSF scalefactors, Huffman
//! decoding (big values with linbits, count1 quadruples), requantization,
//! mid/side and intensity stereo (MPEG-1 and LSF rules), short / mixed block
//! reordering, alias reduction, the 36- and 12-point IMDCT with overlap,
//! frequency inversion and the 32-band polyphase synthesis.
//!
//! What it refuses: Layer I / II and free-format streams. A Xing / Info /
//! VBRI header frame is not audio and is skipped; a granule whose reservoir
//! bytes are missing plays as silence; a LAME tag's encoder delay and
//! padding are trimmed (gapless). Without one, every decoded sample is kept
//! (the synthesis delay of 529 samples included), as most decoders do.
//!
//! Verified against Windows' MP3 Decoder MFT on files made by the FhG
//! encoder Windows ships (tests/media, crates/vangui/tests/media_audio.rs):
//! MPEG-1 / 2 / 2.5, mono, stereo and joint stereo with mid/side and
//! intensity, short blocks, all within one 16-bit step of Windows' output.
//! Decodes about 90x faster than real time (44.1 kHz stereo, optimized build).

use std::sync::OnceLock;

use super::mp3_tables::{LINBITS, SYNTH_WINDOW, TREES};

const RATES: [u32; 9] = [44100, 48000, 32000, 22050, 24000, 16000, 11025, 12000, 8000];
const KBPS_V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const KBPS_V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// Scalefactor band boundaries per sample rate (RATES order): long blocks.
const SFB_LONG: [[u16; 23]; 9] = [
    [0, 4, 8, 12, 16, 20, 24, 30, 36, 44, 52, 62, 74, 90, 110, 134, 162, 196, 238, 288, 342, 418, 576],
    [0, 4, 8, 12, 16, 20, 24, 30, 36, 42, 50, 60, 72, 88, 106, 128, 156, 190, 230, 276, 330, 384, 576],
    [0, 4, 8, 12, 16, 20, 24, 30, 36, 44, 54, 66, 82, 102, 126, 156, 194, 240, 296, 364, 448, 550, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 116, 140, 168, 200, 238, 284, 336, 396, 464, 522, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 114, 136, 162, 194, 232, 278, 332, 394, 464, 540, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 116, 140, 168, 200, 238, 284, 336, 396, 464, 522, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 116, 140, 168, 200, 238, 284, 336, 396, 464, 522, 576],
    [0, 6, 12, 18, 24, 30, 36, 44, 54, 66, 80, 96, 116, 140, 168, 200, 238, 284, 336, 396, 464, 522, 576],
    [0, 12, 24, 36, 48, 60, 72, 88, 108, 132, 160, 192, 232, 280, 336, 400, 476, 566, 568, 570, 572, 574, 576],
];
/// Short blocks (per window; a band covers 3x its width in a granule).
const SFB_SHORT: [[u16; 14]; 9] = [
    [0, 4, 8, 12, 16, 22, 30, 40, 52, 66, 84, 106, 136, 192],
    [0, 4, 8, 12, 16, 22, 28, 38, 50, 64, 80, 100, 126, 192],
    [0, 4, 8, 12, 16, 22, 30, 42, 58, 78, 104, 138, 180, 192],
    [0, 4, 8, 12, 18, 24, 32, 42, 56, 74, 100, 132, 174, 192],
    [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 136, 180, 192],
    [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 134, 174, 192],
    [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 134, 174, 192],
    [0, 4, 8, 12, 18, 26, 36, 48, 62, 80, 104, 134, 174, 192],
    [0, 8, 16, 24, 36, 52, 72, 96, 124, 160, 162, 164, 166, 192],
];
const PRETAB: [u8; 22] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0];
/// MPEG-1 scalefac_compress -> (slen1, slen2).
const SLEN: [(u32, u32); 16] =
    [(0, 0), (0, 1), (0, 2), (0, 3), (3, 0), (1, 1), (1, 2), (1, 3), (2, 1), (2, 2), (2, 3), (3, 1), (3, 2), (3, 3), (4, 2), (4, 3)];
/// MPEG-2 LSF: scalefactors per slen group [table][long / short / mixed][group].
const NSFB: [[[u8; 4]; 3]; 6] = [
    [[6, 5, 5, 5], [9, 9, 9, 9], [6, 9, 9, 9]],
    [[6, 5, 7, 3], [9, 9, 12, 6], [6, 9, 12, 6]],
    [[11, 10, 0, 0], [18, 18, 0, 0], [15, 18, 0, 0]],
    [[7, 7, 7, 0], [12, 12, 12, 0], [6, 15, 12, 0]],
    [[6, 6, 6, 3], [12, 9, 9, 6], [6, 12, 9, 6]],
    [[8, 8, 5, 0], [15, 12, 9, 0], [6, 18, 9, 0]],
];
/// Alias-reduction coefficients c_i (Table B.9).
const ALIAS_C: [f64; 8] = [-0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Header {
    lsf: bool,
    rate_index: usize, // into RATES
    crc: bool,
    mode: u8, // 0 stereo, 1 joint stereo, 2 dual channel, 3 mono
    mode_ext: u8,
    frame_bytes: usize,
}

impl Header {
    fn channels(&self) -> usize { if self.mode == 3 { 1 } else { 2 } }
    fn granules(&self) -> usize { if self.lsf { 1 } else { 2 } }
    fn side_bytes(&self) -> usize {
        match (self.lsf, self.mode == 3) {
            (false, true) => 17,
            (false, false) => 32,
            (true, true) => 9,
            (true, false) => 17,
        }
    }
    fn same_stream(&self, o: &Header) -> bool { self.lsf == o.lsf && self.rate_index == o.rate_index && self.channels() == o.channels() }
}

fn parse_header(b: &[u8]) -> Option<Header> {
    if b.len() < 4 || b[0] != 0xFF || b[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (b[1] >> 3) & 3; // 0 MPEG-2.5, 1 reserved, 2 MPEG-2, 3 MPEG-1
    let layer = (b[1] >> 1) & 3; // 1 = Layer III
    let bitrate = (b[2] >> 4) as usize;
    let sr = ((b[2] >> 2) & 3) as usize;
    if version == 1 || layer != 1 || bitrate == 0 || bitrate == 15 || sr == 3 {
        return None;
    }
    let lsf = version != 3;
    let rate_index = match version {
        3 => sr,
        2 => 3 + sr,
        _ => 6 + sr,
    };
    let kbps = if lsf { KBPS_V2[bitrate] } else { KBPS_V1[bitrate] };
    let padding = (b[2] >> 1) & 1;
    let rate = RATES[rate_index];
    let frame_bytes = (if lsf { 72_000 } else { 144_000 } * kbps / rate) as usize + padding as usize;
    Some(Header { lsf, rate_index, crc: b[1] & 1 == 0, mode: b[3] >> 6, mode_ext: (b[3] >> 4) & 3, frame_bytes })
}

/// MSB-first bits over a slice.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        let byte = self.data.get(self.pos >> 3).copied().unwrap_or(0);
        let b = (byte >> (7 - (self.pos & 7))) & 1;
        self.pos += 1;
        b as u32
    }
    fn get(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit();
        }
        v
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Granule {
    part23: usize,
    big_values: usize,
    global_gain: i32,
    scalefac_compress: u32,
    block_type: u8, // 0 normal, 1 start, 2 short, 3 stop
    mixed: bool,
    table: [usize; 3],
    subblock_gain: [i32; 3],
    region0: usize,
    region1: usize,
    preflag: bool,
    scalefac_scale: bool,
    count1_b: bool,
}

#[derive(Clone, Debug, Default)]
struct SideInfo {
    main_data_begin: usize,
    scfsi: [[bool; 4]; 2],
    gr: [[Granule; 2]; 2], // [granule][channel]
}

fn read_side(h: &Header, b: &mut Bits<'_>) -> Option<SideInfo> {
    let nch = h.channels();
    let mut s = SideInfo::default();
    if h.lsf {
        s.main_data_begin = b.get(8) as usize;
        b.get(if nch == 1 { 1 } else { 2 });
    } else {
        s.main_data_begin = b.get(9) as usize;
        b.get(if nch == 1 { 5 } else { 3 });
        for ch in 0..nch {
            for band in 0..4 {
                s.scfsi[ch][band] = b.bit() == 1;
            }
        }
    }
    for gr in 0..h.granules() {
        for ch in 0..nch {
            let g = &mut s.gr[gr][ch];
            g.part23 = b.get(12) as usize;
            g.big_values = b.get(9) as usize;
            if g.big_values > 288 {
                return None;
            }
            g.global_gain = b.get(8) as i32;
            g.scalefac_compress = b.get(if h.lsf { 9 } else { 4 });
            if b.bit() == 1 {
                g.block_type = b.get(2) as u8;
                if g.block_type == 0 {
                    return None; // forbidden with window switching
                }
                g.mixed = b.bit() == 1;
                for t in 0..2 {
                    g.table[t] = b.get(5) as usize;
                }
                for w in 0..3 {
                    g.subblock_gain[w] = b.get(3) as i32;
                }
                g.region0 = if g.block_type == 2 && !g.mixed { 8 } else { 7 };
                g.region1 = 20 - g.region0;
            } else {
                for t in 0..3 {
                    g.table[t] = b.get(5) as usize;
                }
                g.region0 = b.get(4) as usize;
                g.region1 = b.get(3) as usize;
            }
            if !h.lsf {
                g.preflag = b.bit() == 1;
            }
            g.scalefac_scale = b.bit() == 1;
            g.count1_b = b.bit() == 1;
        }
    }
    Some(s)
}

/// Scalefactors of one granule / channel.
#[derive(Clone, Copy)]
struct Scalefactors {
    l: [u8; 22],
    s: [[u8; 3]; 13],
    /// LSF intensity stereo: the illegal (= "no intensity") position per band.
    is_max_l: [u8; 22],
    is_max_s: [u8; 13],
}

impl Default for Scalefactors {
    fn default() -> Self { Scalefactors { l: [0; 22], s: [[0; 3]; 13], is_max_l: [7; 22], is_max_s: [7; 13] } }
}

fn read_scalefactors_v1(b: &mut Bits<'_>, g: &Granule, scfsi: &[bool; 4], gr: usize, prev: &Scalefactors) -> Scalefactors {
    let mut sf = Scalefactors::default();
    let (slen1, slen2) = SLEN[g.scalefac_compress as usize];
    if g.block_type == 2 {
        if g.mixed {
            for sfb in 0..8 {
                sf.l[sfb] = b.get(slen1) as u8;
            }
            for sfb in 3..12 {
                for w in 0..3 {
                    sf.s[sfb][w] = b.get(if sfb < 6 { slen1 } else { slen2 }) as u8;
                }
            }
        } else {
            for sfb in 0..12 {
                for w in 0..3 {
                    sf.s[sfb][w] = b.get(if sfb < 6 { slen1 } else { slen2 }) as u8;
                }
            }
        }
        return sf;
    }
    const GROUPS: [(usize, usize); 4] = [(0, 6), (6, 11), (11, 16), (16, 21)];
    for (i, &(a, z)) in GROUPS.iter().enumerate() {
        let n = if i < 2 { slen1 } else { slen2 };
        for sfb in a..z {
            sf.l[sfb] = if gr == 1 && scfsi[i] { prev.l[sfb] } else { b.get(n) as u8 };
        }
    }
    sf
}

/// MPEG-2 LSF scalefactors (13818-3 2.4.3.2). `intensity_right`: the right
/// channel of an intensity-stereo frame. Returns them and the preflag.
fn read_scalefactors_lsf(b: &mut Bits<'_>, g: &Granule, intensity_right: bool) -> (Scalefactors, bool) {
    let mut sfc = g.scalefac_compress;
    let (slen, table, preflag) = if intensity_right {
        sfc >>= 1;
        if sfc < 180 {
            ([sfc / 36, (sfc % 36) / 6, (sfc % 36) % 6, 0], 3, false)
        } else if sfc < 244 {
            let v = sfc - 180;
            ([(v % 64) >> 4, (v % 16) >> 2, v % 4, 0], 4, false)
        } else {
            let v = sfc - 244;
            ([v / 3, v % 3, 0, 0], 5, false)
        }
    } else if sfc < 400 {
        ([(sfc >> 4) / 5, (sfc >> 4) % 5, (sfc % 16) >> 2, sfc % 4], 0, false)
    } else if sfc < 500 {
        let v = sfc - 400;
        ([(v >> 2) / 5, (v >> 2) % 5, v % 4, 0], 1, false)
    } else {
        let v = sfc - 500;
        ([v / 3, v % 3, 0, 0], 2, true)
    };
    let kind = if g.block_type == 2 { if g.mixed { 2 } else { 1 } } else { 0 };
    let counts = NSFB[table][kind];
    let mut values = [0u8; 39];
    let mut max = [0u8; 39];
    let mut k = 0;
    for (group, &n) in counts.iter().enumerate() {
        for _ in 0..n {
            if k < values.len() {
                values[k] = b.get(slen[group]) as u8;
                max[k] = ((1u32 << slen[group]) - 1) as u8;
                k += 1;
            }
        }
    }
    let mut sf = Scalefactors::default();
    let mut i = 0;
    if g.block_type == 2 {
        let first_short = if g.mixed {
            for sfb in 0..6 {
                sf.l[sfb] = values[i];
                sf.is_max_l[sfb] = max[i];
                i += 1;
            }
            3
        } else {
            0
        };
        for sfb in first_short..12 {
            for w in 0..3 {
                sf.s[sfb][w] = values[i];
                sf.is_max_s[sfb] = max[i];
                i += 1;
            }
        }
        sf.is_max_s[12] = sf.is_max_s[11];
    } else {
        for sfb in 0..21 {
            sf.l[sfb] = values[i];
            sf.is_max_l[sfb] = max[i];
            i += 1;
        }
        sf.is_max_l[21] = sf.is_max_l[20];
    }
    (sf, preflag)
}

/// One Huffman pair from tree `t` (x, y), or a count1 quadruple's packed value.
fn huffman(b: &mut Bits<'_>, tree: &[u16]) -> u32 {
    let mut p = 0usize;
    for _ in 0..32 {
        let Some(&node) = tree.get(p) else { return 0 };
        if node & 0xFF00 == 0 {
            return (node & 0xFF) as u32;
        }
        let shift = if b.bit() == 1 { 0 } else { 8 };
        while p < tree.len() && (tree[p] >> shift) & 0xFF >= 250 {
            p += ((tree[p] >> shift) & 0xFF) as usize;
        }
        if p >= tree.len() {
            return 0;
        }
        p += ((tree[p] >> shift) & 0xFF) as usize;
    }
    0
}

/// Precomputed tables.
struct Tables {
    pow43: Vec<f32>,
    cs: [f32; 8],
    ca: [f32; 8],
    imdct_long: [[f32; 18]; 36],
    imdct_short: [[f32; 6]; 12],
    win_long: [[f32; 36]; 4],
    win_short: [f32; 12],
    synth: [[f32; 32]; 64],
}

fn tables() -> &'static Tables {
    static T: OnceLock<Box<Tables>> = OnceLock::new();
    T.get_or_init(|| {
        let pi = std::f64::consts::PI;
        let pow43 = (0..8207).map(|i| (i as f64).powf(4.0 / 3.0) as f32).collect();
        let mut cs = [0f32; 8];
        let mut ca = [0f32; 8];
        for i in 0..8 {
            let c = ALIAS_C[i];
            let sq = (1.0 + c * c).sqrt();
            cs[i] = (1.0 / sq) as f32;
            ca[i] = (c / sq) as f32;
        }
        let mut imdct_long = [[0f32; 18]; 36];
        for (i, row) in imdct_long.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v = (pi / 72.0 * (2 * i + 1 + 18) as f64 * (2 * k + 1) as f64).cos() as f32;
            }
        }
        let mut imdct_short = [[0f32; 6]; 12];
        for (i, row) in imdct_short.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v = (pi / 24.0 * (2 * i + 1 + 6) as f64 * (2 * k + 1) as f64).cos() as f32;
            }
        }
        let mut win_long = [[0f32; 36]; 4];
        for i in 0..36 {
            let normal = (pi / 36.0 * (i as f64 + 0.5)).sin();
            let [w0, w1, _, w3] = &mut win_long;
            w0[i] = normal as f32;
            w1[i] = match i {
                0..=17 => (pi / 36.0 * (i as f64 + 0.5)).sin(),
                18..=23 => 1.0,
                24..=29 => (pi / 12.0 * (i as f64 - 18.0 + 0.5)).sin(),
                _ => 0.0,
            } as f32;
            w3[i] = match i {
                0..=5 => 0.0,
                6..=11 => (pi / 12.0 * (i as f64 - 6.0 + 0.5)).sin(),
                12..=17 => 1.0,
                _ => (pi / 36.0 * (i as f64 + 0.5)).sin(),
            } as f32;
        }
        let mut win_short = [0f32; 12];
        for (i, w) in win_short.iter_mut().enumerate() {
            *w = (pi / 12.0 * (i as f64 + 0.5)).sin() as f32;
        }
        let mut synth = [[0f32; 32]; 64];
        for (i, row) in synth.iter_mut().enumerate() {
            for (k, v) in row.iter_mut().enumerate() {
                *v = ((16 + i) as f64 * (2 * k + 1) as f64 * pi / 64.0).cos() as f32;
            }
        }
        Box::new(Tables { pow43, cs, ca, imdct_long, imdct_short, win_long, win_short, synth })
    })
}

/// Decoder state carried between frames.
struct State {
    reservoir: Vec<u8>,
    overlap: [[[f32; 18]; 32]; 2],
    v: [[f32; 1024]; 2],
    v_off: [usize; 2],
    prev_sf: [Scalefactors; 2],
}

/// Coverage counters for the tests (which paths real files exercise).
#[allow(dead_code)] // read by the tests
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Stats {
    pub granules: u32,
    pub short_blocks: u32,
    pub mixed_blocks: u32,
    pub ms_granules: u32,
    pub intensity_granules: u32,
    pub missing_reservoir: u32,
}

impl State {
    fn new() -> Box<State> {
        Box::new(State { reservoir: Vec::new(), overlap: [[[0.0; 18]; 32]; 2], v: [[0.0; 1024]; 2], v_off: [0; 2], prev_sf: Default::default() })
    }

    /// Decodes one frame's audio (main data appended to the reservoir) into `out`.
    fn frame(&mut self, h: &Header, side: &SideInfo, main: &[u8], out: &mut Vec<f32>, stats: &mut Stats) {
        let nch = h.channels();
        let start_avail = self.reservoir.len();
        self.reservoir.extend_from_slice(main);
        let have_reservoir = side.main_data_begin <= start_avail;
        let base = start_avail.saturating_sub(side.main_data_begin);
        let data = std::mem::take(&mut self.reservoir);
        let mut bits = Bits { data: &data[base..], pos: 0 };
        let mut xr = [[0f32; 576]; 2];
        let t = tables();
        for gr in 0..h.granules() {
            stats.granules += 1;
            let mut sfs = [Scalefactors::default(); 2];
            let mut preflags = [false; 2];
            let mut nonzero = [0usize; 2]; // lines up to the last non-zero
            for ch in 0..nch {
                let g = &side.gr[gr][ch];
                let part2_start = bits.pos;
                if !have_reservoir {
                    bits.pos += g.part23;
                    continue;
                }
                if h.lsf {
                    let intensity_right = ch == 1 && h.mode == 1 && h.mode_ext & 1 != 0;
                    let (sf, pf) = read_scalefactors_lsf(&mut bits, g, intensity_right);
                    sfs[ch] = sf;
                    preflags[ch] = pf;
                } else {
                    sfs[ch] = read_scalefactors_v1(&mut bits, g, &side.scfsi[ch], gr, &self.prev_sf[ch]);
                    preflags[ch] = g.preflag;
                }
                let end = part2_start + g.part23;
                let mut is = [0i32; 576];
                nonzero[ch] = huffman_lines(&mut bits, g, h.rate_index, end, &mut is);
                bits.pos = end;
                requantize(g, &sfs[ch], preflags[ch], h, &is, &mut xr[ch], t);
                if g.block_type == 2 {
                    stats.short_blocks += 1;
                    stats.mixed_blocks += g.mixed as u32;
                }
            }
            if !have_reservoir {
                stats.missing_reservoir += 1;
            }
            if nch == 2 && h.mode == 1 && have_reservoir {
                stereo(h, &side.gr[gr], &sfs[1], &mut xr, nonzero[1], stats);
            }
            for (ch, decoded) in xr.iter().enumerate().take(nch) {
                let g = &side.gr[gr][ch];
                let mut lines = *decoded;
                if g.block_type == 2 {
                    reorder(g, h.rate_index, decoded, &mut lines);
                }
                antialias(g, &mut lines, t);
                let mut sub = [[0f32; 18]; 32];
                hybrid(g, &lines, &mut self.overlap[ch], &mut sub, t);
                synthesize(&sub, &mut self.v[ch], &mut self.v_off[ch], ch, nch, out, t);
            }
            self.prev_sf = sfs;
        }
        // Keep at most the 511 bytes a main_data_begin can reach back.
        let mut data = data;
        let keep = data.len().min(511 + 4096);
        data.drain(..data.len() - keep);
        self.reservoir = data;
    }
}

/// Huffman-decodes one granule / channel into `is`; returns the number of
/// lines up to the last non-zero one.
fn huffman_lines(b: &mut Bits<'_>, g: &Granule, rate_index: usize, end: usize, is: &mut [i32; 576]) -> usize {
    let long = &SFB_LONG[rate_index];
    let (r1, r2) = if g.block_type == 2 {
        (SFB_SHORT[rate_index][3] as usize * 3, 576)
    } else {
        (long[(g.region0 + 1).min(22)] as usize, long[(g.region0 + g.region1 + 2).min(22)] as usize)
    };
    let big = g.big_values * 2;
    let mut i = 0;
    while i < big {
        let table = if i < r1 { g.table[0] } else if i < r2 { g.table[1] } else { g.table[2] };
        let tree = TREES[table];
        let (mut x, mut y) = if tree.is_empty() {
            (0, 0)
        } else {
            let v = huffman(b, tree);
            ((v >> 4) as i32, (v & 15) as i32)
        };
        let lin = LINBITS[table] as u32;
        if lin > 0 && x == 15 {
            x += b.get(lin) as i32;
        }
        if x != 0 && b.bit() == 1 {
            x = -x;
        }
        if lin > 0 && y == 15 {
            y += b.get(lin) as i32;
        }
        if y != 0 && b.bit() == 1 {
            y = -y;
        }
        is[i] = x;
        is[i + 1] = y;
        i += 2;
    }
    // count1: quadruples until the part2_3 bits run out.
    let tree = TREES[if g.count1_b { 33 } else { 32 }];
    while i + 4 <= 576 && b.pos < end {
        let at = b.pos;
        let v = huffman(b, tree);
        let mut q = [((v >> 3) & 1) as i32, ((v >> 2) & 1) as i32, ((v >> 1) & 1) as i32, (v & 1) as i32];
        for x in q.iter_mut() {
            if *x != 0 && b.bit() == 1 {
                *x = -*x;
            }
        }
        if b.pos > end {
            b.pos = at; // ran past the end: the last quadruple is not part of the data
            break;
        }
        is[i..i + 4].copy_from_slice(&q);
        i += 4;
    }
    is.iter().rposition(|&v| v != 0).map_or(0, |p| p + 1)
}

fn requantize(g: &Granule, sf: &Scalefactors, preflag: bool, h: &Header, is: &[i32; 576], xr: &mut [f32; 576], t: &Tables) {
    let shift = if g.scalefac_scale { 1.0 } else { 0.5 };
    let base = g.global_gain - 210;
    let value = |v: i32, factor: f32| -> f32 {
        if v == 0 {
            return 0.0;
        }
        let m = t.pow43[(v.unsigned_abs() as usize).min(8206)] * factor;
        if v < 0 { -m } else { m }
    };
    let long = &SFB_LONG[h.rate_index];
    let short = &SFB_SHORT[h.rate_index];
    let long_end = if g.block_type == 2 { if g.mixed { short[3] as usize * 3 } else { 0 } } else { 576 };
    // Long bands (all of a long granule, the low part of a mixed one).
    for sfb in 0..22 {
        let (a, z) = (long[sfb] as usize, (long[sfb + 1] as usize).min(long_end));
        if a >= z {
            break;
        }
        let pre = if preflag { PRETAB[sfb] as f64 } else { 0.0 };
        let factor = 2f64.powf(base as f64 * 0.25 - shift * (sf.l[sfb] as f64 + pre)) as f32;
        for i in a..z {
            xr[i] = value(is[i], factor);
        }
    }
    if g.block_type != 2 {
        return;
    }
    // Short bands, in decoded order: per band, window 0, 1, 2.
    let first = if g.mixed { 3 } else { 0 };
    let mut i = long_end;
    for band in first..13 {
        let width = (short[band + 1] - short[band]) as usize;
        for w in 0..3 {
            let s = if band < 12 { sf.s[band][w] as f64 } else { 0.0 };
            let factor = 2f64.powf((base - 8 * g.subblock_gain[w]) as f64 * 0.25 - shift * s) as f32;
            for _ in 0..width {
                if i < 576 {
                    xr[i] = value(is[i], factor);
                }
                i += 1;
            }
        }
    }
}

/// Mid/side and intensity stereo (joint-stereo frames), on decoded-order lines.
fn stereo(h: &Header, g: &[Granule; 2], sf_right: &Scalefactors, xr: &mut [[f32; 576]; 2], right_nonzero: usize, stats: &mut Stats) {
    let ms = h.mode_ext & 2 != 0;
    let intensity = h.mode_ext & 1 != 0;
    stats.ms_granules += ms as u32;
    stats.intensity_granules += intensity as u32;
    let inv_sqrt2 = std::f32::consts::FRAC_1_SQRT_2;
    let mut is_line = [false; 576]; // lines handled by intensity stereo
    if intensity {
        let gr = &g[1];
        let long = &SFB_LONG[h.rate_index];
        let short = &SFB_SHORT[h.rate_index];
        // The top band (21 long, 12 short) has no scalefactor of its own. MPEG-1
        // takes the band below's position, "not intensity" included (as the ISO
        // reference decoder); LSF uses position 0, ratio 1 : 1 (as Windows'
        // decoder does on the FhG encoder's MPEG-2.5 files, and libmad).
        let top = |below_pos: u8, below_max: u8, below_is_intensity: bool| -> (u8, u8) {
            if h.lsf {
                (0, u8::MAX)
            } else if below_is_intensity {
                (below_pos, below_max)
            } else {
                (7, 7)
            }
        };
        // The intensity ratio of position `pos` (None: not an intensity band).
        let ratio = |pos: u8, max: u8| -> Option<(f32, f32)> {
            if h.lsf {
                if pos == max {
                    return None;
                }
                // intensity_scale: the right channel's scalefac_compress parity.
                let io = if gr.scalefac_compress & 1 != 0 { std::f64::consts::FRAC_1_SQRT_2 } else { 2f64.powf(-0.25) };
                Some(if pos == 0 {
                    (1.0, 1.0)
                } else if pos & 1 == 1 {
                    (io.powf(pos.div_ceil(2) as f64) as f32, 1.0)
                } else {
                    (1.0, io.powf((pos / 2) as f64) as f32)
                })
            } else {
                if pos >= 7 {
                    return None;
                }
                let r = (pos as f64 * std::f64::consts::PI / 12.0).tan();
                Some(((r / (1.0 + r)) as f32, (1.0 / (1.0 + r)) as f32))
            }
        };
        let mut apply = |lines: std::ops::Range<usize>, kl: f32, kr: f32, xr: &mut [[f32; 576]; 2]| {
            for i in lines {
                let v = xr[0][i];
                xr[0][i] = v * kl;
                xr[1][i] = v * kr;
                is_line[i] = true;
            }
        };
        if gr.block_type == 2 {
            // Per window: bands above the right channel's last non-zero band of that window.
            let first = if gr.mixed { 3 } else { 0 };
            let base = if gr.mixed { short[3] as usize * 3 } else { 0 };
            for w in 0..3 {
                let start_of = |band: usize| base + (short[band] as usize - short[first] as usize) * 3 + w * (short[band + 1] - short[band]) as usize;
                let mut last_nonzero_band: Option<usize> = None;
                for band in first..13 {
                    let s = start_of(band);
                    let width = (short[band + 1] - short[band]) as usize;
                    if xr[1][s..(s + width).min(576)].iter().any(|&v| v != 0.0) {
                        last_nonzero_band = Some(band);
                    }
                }
                let from = last_nonzero_band.map_or(first, |b| b + 1);
                for band in from..13 {
                    let (pos, max) = if band < 12 {
                        (sf_right.s[band][w], sf_right.is_max_s[band])
                    } else {
                        top(sf_right.s[11][w], sf_right.is_max_s[11], from <= 11)
                    };
                    if let Some((kl, kr)) = ratio(pos, max) {
                        let s = start_of(band);
                        let width = (short[band + 1] - short[band]) as usize;
                        apply(s..(s + width).min(576), kl, kr, xr);
                    }
                }
            }
        } else {
            // From the first band starting at or after the right channel's last non-zero line.
            let mut from = 0;
            while from < 22 && (long[from] as usize) < right_nonzero {
                from += 1;
            }
            for band in from..22 {
                let (pos, max) = if band < 21 {
                    (sf_right.l[band], sf_right.is_max_l[band])
                } else {
                    top(sf_right.l[20], sf_right.is_max_l[20], from <= 20)
                };
                if let Some((kl, kr)) = ratio(pos, max) {
                    apply(long[band] as usize..long[band + 1] as usize, kl, kr, xr);
                }
            }
        }
    }
    if ms {
        for i in 0..576 {
            if !is_line[i] {
                let (m, s) = (xr[0][i], xr[1][i]);
                xr[0][i] = (m + s) * inv_sqrt2;
                xr[1][i] = (m - s) * inv_sqrt2;
            }
        }
    }
}

/// Short blocks: decoded order (band, window, line) -> per subband, window, line
/// (`lines[sb * 18 + w * 6 + k]`), for the 12-point IMDCT.
fn reorder(g: &Granule, rate_index: usize, xr: &[f32; 576], lines: &mut [f32; 576]) {
    let short = &SFB_SHORT[rate_index];
    let first = if g.mixed { 3 } else { 0 };
    let base = if g.mixed { short[3] as usize * 3 } else { 0 };
    let mut src = base;
    for band in first..13 {
        let (a, width) = (short[band] as usize, (short[band + 1] - short[band]) as usize);
        for w in 0..3 {
            for f in a..a + width {
                // window line f: subband f / 6, position f % 6
                let dst = (f / 6) * 18 + w * 6 + f % 6;
                if src < 576 && dst < 576 {
                    lines[dst] = xr[src];
                }
                src += 1;
            }
        }
    }
}

fn antialias(g: &Granule, x: &mut [f32; 576], t: &Tables) {
    let bounds = if g.block_type == 2 { if g.mixed { 1 } else { 0 } } else { 31 };
    for sb in 1..=bounds {
        for i in 0..8 {
            let (a, b) = (18 * sb - 1 - i, 18 * sb + i);
            let (lo, hi) = (x[a], x[b]);
            x[a] = lo * t.cs[i] - hi * t.ca[i];
            x[b] = hi * t.cs[i] + lo * t.ca[i];
        }
    }
}

/// IMDCT, windowing, overlap-add and frequency inversion: subband samples [sb][time].
fn hybrid(g: &Granule, x: &[f32; 576], overlap: &mut [[f32; 18]; 32], out: &mut [[f32; 18]; 32], t: &Tables) {
    for sb in 0..32 {
        let input = &x[sb * 18..sb * 18 + 18];
        let mut z = [0f32; 36];
        let short = g.block_type == 2 && !(g.mixed && sb < 2);
        if short {
            for w in 0..3 {
                for i in 0..12 {
                    let mut s = 0f32;
                    for k in 0..6 {
                        s += input[w * 6 + k] * t.imdct_short[i][k];
                    }
                    z[6 + 6 * w + i] += s * t.win_short[i];
                }
            }
        } else {
            let bt = if g.block_type == 2 { 0 } else { g.block_type as usize };
            for (i, zi) in z.iter_mut().enumerate() {
                let s = input.iter().zip(&t.imdct_long[i]).fold(0f32, |s, (x, c)| s + x * c);
                *zi = s * t.win_long[bt][i];
            }
        }
        for i in 0..18 {
            out[sb][i] = z[i] + overlap[sb][i];
            overlap[sb][i] = z[18 + i];
        }
        if sb & 1 == 1 {
            for i in (1..18).step_by(2) {
                out[sb][i] = -out[sb][i];
            }
        }
    }
}

/// The polyphase synthesis filterbank (11172-3 Figure A.2): 18 x 32 samples
/// into the interleaved output.
fn synthesize(sub: &[[f32; 18]; 32], v: &mut [f32; 1024], off: &mut usize, ch: usize, nch: usize, out: &mut Vec<f32>, t: &Tables) {
    let start = out.len() - if ch == 0 { 0 } else { 576 * nch };
    if ch == 0 {
        out.resize(out.len() + 576 * nch, 0.0);
    }
    for slot in 0..18 {
        *off = (*off + 1024 - 64) & 1023;
        for i in 0..64 {
            let s = t.synth[i].iter().zip(sub).fold(0f32, |s, (n, band)| s + n * band[slot]);
            v[(*off + i) & 1023] = s;
        }
        for j in 0..32 {
            let mut sum = 0f32;
            for i in 0..8 {
                sum += v[(*off + i * 128 + j) & 1023] * SYNTH_WINDOW[i * 64 + j];
                sum += v[(*off + i * 128 + 96 + j) & 1023] * SYNTH_WINDOW[i * 64 + 32 + j];
            }
            out[start + (slot * 32 + j) * nch + ch] = sum;
        }
    }
}

/// Offset of the first frame header at or after `p` that is followed by a
/// second valid header of the same stream (or the end of the data).
fn sync(b: &[u8], mut p: usize) -> Option<(usize, Header)> {
    while p + 4 <= b.len() {
        if let Some(h) = parse_header(&b[p..]) {
            let next = p + h.frame_bytes;
            let confirmed = next + 4 > b.len() || parse_header(&b[next..]).is_some_and(|n| n.same_stream(&h));
            if h.frame_bytes > 4 && confirmed {
                return Some((p, h));
            }
        }
        p += 1;
    }
    None
}

/// Decodes an MP3 stream: (interleaved samples, sample rate, channels).
pub(crate) fn decode(bytes: &[u8], max_samples: u64) -> Result<(Vec<f32>, u32, u32), String> {
    decode_with_stats(bytes, max_samples).map(|(pcm, rate, ch, _)| (pcm, rate, ch))
}

pub(crate) fn decode_with_stats(bytes: &[u8], max_samples: u64) -> Result<(Vec<f32>, u32, u32, Stats), String> {
    let mut p = 0usize;
    // ID3v2 tags (possibly several).
    while bytes.len() >= p + 10 && &bytes[p..p + 3] == b"ID3" {
        let size = bytes[p + 6..p + 10].iter().fold(0usize, |a, &b| a << 7 | (b & 0x7F) as usize);
        p += 10 + size + if bytes[p + 5] & 0x10 != 0 { 10 } else { 0 };
    }
    let Some((first, h0)) = sync(bytes, p) else { return Err("MP3: no MPEG audio Layer III frames".into()) };
    let mut state = State::new();
    let mut stats = Stats::default();
    let mut out: Vec<f32> = Vec::new();
    let nch = h0.channels();
    let mut pos = first;
    let mut trim: Option<(usize, usize)> = None; // (start, end) samples per channel from a LAME tag
    let mut frames = 0usize;
    while pos + 4 <= bytes.len() {
        let Some(h) = parse_header(&bytes[pos..]).filter(|h| h.same_stream(&h0)) else {
            match sync(bytes, pos + 1) {
                Some((q, h)) if h.same_stream(&h0) => {
                    pos = q;
                    continue;
                }
                _ => break,
            }
        };
        if pos + h.frame_bytes > bytes.len() {
            break; // a cut last frame
        }
        let frame = &bytes[pos..pos + h.frame_bytes];
        let side_at = 4 + if h.crc { 2 } else { 0 };
        let main_at = side_at + h.side_bytes();
        if main_at > frame.len() {
            pos += h.frame_bytes;
            continue;
        }
        // A Xing / Info / VBRI header frame carries no audio.
        if frames == 0 {
            let tag = &frame[main_at.min(frame.len())..];
            let vbri = frame.len() >= 36 + 4 && &frame[36..40] == b"VBRI";
            if tag.starts_with(b"Xing") || tag.starts_with(b"Info") || vbri {
                if let Some(at) = frame.windows(4).position(|w| w == b"LAME") {
                    if at + 0x18 <= frame.len() {
                        let d = &frame[at + 0x15..at + 0x18];
                        let delay = ((d[0] as usize) << 4) | (d[1] as usize >> 4);
                        let padding = ((d[1] as usize & 15) << 8) | d[2] as usize;
                        trim = Some((delay + 529, padding.saturating_sub(529)));
                    }
                }
                pos += h.frame_bytes;
                frames += 1;
                continue;
            }
        }
        frames += 1;
        let mut b = Bits { data: &frame[side_at..main_at], pos: 0 };
        let Some(side) = read_side(&h, &mut b) else {
            pos += h.frame_bytes;
            continue;
        };
        if (out.len() + 1152 * nch) as u64 > max_samples {
            return Err("MP3: clip too long".into());
        }
        state.frame(&h, &side, &frame[main_at..], &mut out, &mut stats);
        pos += h.frame_bytes;
    }
    if out.is_empty() {
        return Err("MP3: no audio frames".into());
    }
    if let Some((start, end)) = trim {
        let total = out.len() / nch;
        if start + end < total {
            out.truncate((total - end) * nch);
            out.drain(..start * nch);
        }
    }
    for v in out.iter_mut() {
        *v = if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
    }
    Ok((out, RATES[h0.rate_index], nch as u32, stats))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_parse_and_refuse() {
        // MPEG-1 Layer III, 128 kbps, 44.1 kHz, no padding, joint stereo: 417 bytes.
        let h = parse_header(&[0xFF, 0xFB, 0x90, 0x40]).unwrap();
        assert_eq!((h.lsf, RATES[h.rate_index], h.frame_bytes, h.channels()), (false, 44100, 417, 2));
        // MPEG-2 LSF 22.05 kHz 32 kbps mono, padded.
        let h = parse_header(&[0xFF, 0xF3, 0x42, 0xC0]).unwrap();
        assert_eq!((h.lsf, RATES[h.rate_index], h.frame_bytes, h.channels()), (true, 22050, 105, 1));
        // MPEG-2.5 8 kHz.
        assert_eq!(RATES[parse_header(&[0xFF, 0xE3, 0x18, 0xC0]).unwrap().rate_index], 8000);
        assert!(parse_header(&[0xFF, 0xFD, 0x90, 0x40]).is_none(), "Layer II");
        assert!(parse_header(&[0xFF, 0xFB, 0x00, 0x40]).is_none(), "free format");
        assert!(parse_header(&[0xFF, 0xFB, 0xF0, 0x40]).is_none(), "bad bitrate");
        assert!(parse_header(&[0xFF, 0xFB, 0x9C, 0x40]).is_none(), "reserved rate");
    }

    #[test]
    fn imdct_and_synthesis_tables_are_sane() {
        let t = tables();
        assert_eq!(t.pow43[8], 16.0);
        // Alias butterflies are rotations.
        for i in 0..8 {
            assert!((t.cs[i] * t.cs[i] + t.ca[i] * t.ca[i] - 1.0).abs() < 1e-6);
        }
        // The long window's two halves are power-complementary (Princen-Bradley).
        for i in 0..18 {
            let (a, b) = (t.win_long[0][i], t.win_long[0][i + 18]);
            assert!((a * a + b * b - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(decode(b"", 1 << 20).is_err());
        assert!(decode(b"ID3\x04\x00\x00\x00\x00\x00\x10", 1 << 20).is_err());
        let noise: Vec<u8> = (0..20_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 9) as u8).collect();
        let _ = decode(&noise, 1 << 22);
        // Valid-looking headers over noise.
        let mut fake = Vec::new();
        for f in 0..30 {
            fake.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x40]);
            fake.extend(noise[f * 413..f * 413 + 413].iter());
        }
        let _ = decode(&fake, 1 << 22);
    }
}

#[cfg(test)]
mod coverage {
    /// The Windows-made files in tests/media (compared with Windows' decoder
    /// in tests/media_audio.rs) must keep exercising every stereo mode and
    /// short blocks, in MPEG-1, MPEG-2 LSF and MPEG-2.5.
    #[test]
    fn media_files_exercise_the_decoder() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/media");
        for (name, joint) in [("mp3_stereo_128k.mp3", false), ("mp3_mono_lsf_32k.mp3", false), ("mp3_stereo_48k_160k.mp3", false),
                              ("mp3_mono_32k_48k.mp3", false), ("mp3_mono_8k.mp3", false), ("mp3_joint_44k_96k.mp3", true),
                              ("mp3_joint_lsf_32k.mp3", true), ("mp3_joint_8k_24k.mp3", true)] {
            let bytes = std::fs::read(dir.join(name)).unwrap();
            let (_, _, _, s) = super::decode_with_stats(&bytes, 1 << 24).unwrap();
            assert!(s.short_blocks > 0 && s.missing_reservoir == 0, "{name}: {s:?}");
            if joint {
                assert!(s.ms_granules > 0 && s.intensity_granules > 0, "{name}: {s:?}");
            }
        }
    }
}
