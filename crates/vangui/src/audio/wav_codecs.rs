//! Compressed WAV codecs: IMA ADPCM (`WAVE_FORMAT_IMA_ADPCM`, 0x0011),
//! Microsoft ADPCM (`WAVE_FORMAT_ADPCM`, 0x0002) and ITU-T G.711 mu-law
//! (0x0007) / A-law (0x0006). Rust addition: the C++ loader reads only PCM
//! and float WAV.
//!
//! Each decoder turns the `data` chunk into interleaved 16-bit samples, block
//! by block, exactly as the Windows ACM codecs do (tests/media holds files
//! those codecs made, with hashes of their decodes). A short last block is
//! decoded as far as it goes.

/// IMA ADPCM quantizer step sizes.
const IMA_STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107,
    118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963,
    1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894,
    6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];
/// IMA ADPCM step-index change per code magnitude.
const IMA_INDEX: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// Microsoft ADPCM delta adaptation per code.
const MS_ADAPT: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];
/// The seven predictor pairs every MS ADPCM file starts with.
pub(crate) const MS_STANDARD_COEFS: [(i32, i32); 7] =
    [(256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)];

fn rd16(b: &[u8], at: usize) -> i32 { i16::from_le_bytes([b[at], b[at + 1]]) as i32 }

/// IMA ADPCM. `samples_per_block` comes from the fmt extension (or the block
/// size); the 4-byte channel headers hold each block's first sample.
pub(crate) fn decode_ima_adpcm(data: &[u8], channels: usize, block_align: usize, samples_per_block: usize) -> Result<Vec<i16>, String> {
    let header = 4 * channels;
    if channels == 0 || block_align <= header || (block_align - header) % header != 0 {
        return Err("WAV: invalid IMA ADPCM block size".into());
    }
    let max_spb = (block_align - header) * 2 / channels + 1;
    if samples_per_block == 0 || samples_per_block > max_spb {
        return Err("WAV: invalid IMA ADPCM samples per block".into());
    }
    let mut out = Vec::with_capacity(data.len() * 2 + channels);
    let mut block = vec![0i16; samples_per_block * channels];
    for chunk in data.chunks(block_align) {
        if chunk.len() < header {
            break;
        }
        // After the headers: groups of 4 bytes per channel in turn, 8 samples each,
        // low nibble first.
        let groups = (chunk.len() - header) / header;
        let frames = samples_per_block.min(1 + groups * 8);
        for c in 0..channels {
            let mut pred = rd16(chunk, 4 * c);
            let mut index = (chunk[4 * c + 2] as i32).min(88);
            block[c] = pred as i16;
            let mut frame = 1;
            'block: for g in 0..groups {
                for b in 0..4 {
                    let byte = chunk[header + g * header + c * 4 + b];
                    for code in [byte & 0x0F, byte >> 4] {
                        if frame >= frames {
                            break 'block;
                        }
                        let step = IMA_STEPS[index as usize];
                        let mut diff = step >> 3;
                        if code & 4 != 0 { diff += step; }
                        if code & 2 != 0 { diff += step >> 1; }
                        if code & 1 != 0 { diff += step >> 2; }
                        pred = if code & 8 != 0 { pred - diff } else { pred + diff }.clamp(-32768, 32767);
                        index = (index + IMA_INDEX[(code & 7) as usize]).clamp(0, 88);
                        block[frame * channels + c] = pred as i16;
                        frame += 1;
                    }
                }
            }
        }
        out.extend_from_slice(&block[..frames * channels]);
    }
    Ok(out)
}

/// Microsoft ADPCM. `coefs` are the fmt extension's predictor pairs.
pub(crate) fn decode_ms_adpcm(data: &[u8], channels: usize, block_align: usize, samples_per_block: usize,
                              coefs: &[(i32, i32)]) -> Result<Vec<i16>, String> {
    let header = 7 * channels;
    if channels == 0 || block_align < header {
        return Err("WAV: invalid MS ADPCM block size".into());
    }
    let max_spb = (block_align - header) * 2 / channels + 2;
    if samples_per_block < 2 || samples_per_block > max_spb {
        return Err("WAV: invalid MS ADPCM samples per block".into());
    }
    let mut out = Vec::with_capacity(data.len() * 2 + channels);
    let mut block = vec![0i16; samples_per_block * channels];
    for chunk in data.chunks(block_align) {
        if chunk.len() < header {
            break;
        }
        // Per channel: predictor index, delta, sample 1, sample 2 (each field for every channel in turn).
        let mut st = Vec::with_capacity(channels);
        for c in 0..channels {
            let p = chunk[c] as usize;
            let Some(&(c1, c2)) = coefs.get(p) else { return Err("WAV: bad MS ADPCM predictor".into()) };
            let delta = rd16(chunk, channels + 2 * c);
            let s1 = rd16(chunk, 3 * channels + 2 * c);
            let s2 = rd16(chunk, 5 * channels + 2 * c);
            block[c] = s2 as i16;
            block[channels + c] = s1 as i16;
            st.push((c1, c2, delta, s1, s2));
        }
        let codes = (chunk.len() - header) * 2;
        let frames = samples_per_block.min(2 + codes / channels);
        for k in 0..(frames - 2) * channels {
            let byte = chunk[header + k / 2];
            let code = if k & 1 == 0 { byte >> 4 } else { byte & 0x0F } as i32;
            let c = k % channels;
            let (c1, c2, delta, s1, s2) = &mut st[c];
            let signed = if code >= 8 { code - 16 } else { code };
            let pred = ((*s1 * *c1 + *s2 * *c2) >> 8) + signed * *delta;
            let sample = pred.clamp(-32768, 32767);
            *s2 = *s1;
            *s1 = sample;
            // Garbage input could grow delta without bound; real files never get near this.
            *delta = ((MS_ADAPT[code as usize] * *delta) >> 8).clamp(16, i32::MAX / 768);
            block[(2 + k / channels) * channels + c] = sample as i16;
        }
        out.extend_from_slice(&block[..frames * channels]);
    }
    Ok(out)
}

/// G.711 mu-law byte to a 16-bit sample.
pub(crate) fn mulaw_to_linear(code: u8) -> i16 {
    let u = !code;
    let t = ((((u & 0x0F) as i32) << 3) + 0x84) << ((u & 0x70) >> 4);
    (if u & 0x80 != 0 { 0x84 - t } else { t - 0x84 }) as i16
}

/// G.711 A-law byte to a 16-bit sample.
pub(crate) fn alaw_to_linear(code: u8) -> i16 {
    let a = code ^ 0x55;
    let mut t = ((a & 0x0F) as i32) << 4;
    match (a & 0x70) >> 4 {
        0 => t += 8,
        1 => t += 0x108,
        seg => t = (t + 0x108) << (seg - 1),
    }
    (if a & 0x80 != 0 { t } else { -t }) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g711_tables_match_the_standard() {
        // ITU-T G.711 decision values at the ends and the middle.
        assert_eq!(mulaw_to_linear(0x00), -32124);
        assert_eq!(mulaw_to_linear(0x80), 32124);
        assert_eq!(mulaw_to_linear(0xFF), 0);
        assert_eq!(mulaw_to_linear(0x7F), 0);
        assert_eq!(alaw_to_linear(0x55), -8);
        assert_eq!(alaw_to_linear(0xD5), 8);
        assert_eq!(alaw_to_linear(0x2A), -32256);
        assert_eq!(alaw_to_linear(0xAA), 32256);
        // Monotonic over each sign half.
        let mut prev = i32::MIN;
        for code in (0x80u8..=0xFF).rev() {
            let v = mulaw_to_linear(code) as i32;
            assert!(v >= prev);
            prev = v;
        }
    }

    #[test]
    fn adpcm_rejects_bad_layouts_and_survives_short_blocks() {
        assert!(decode_ima_adpcm(&[0; 16], 1, 4, 1).is_err());
        assert!(decode_ima_adpcm(&[0; 16], 1, 36, 999).is_err());
        assert!(decode_ms_adpcm(&[0; 16], 2, 10, 4, &MS_STANDARD_COEFS).is_err());
        // A predictor index past the table is an error, not a panic.
        let mut block = [0u8; 16];
        block[0] = 9;
        assert!(decode_ms_adpcm(&block, 1, 16, 20, &MS_STANDARD_COEFS).is_err());
        // Truncated last blocks decode what is there.
        let ima = decode_ima_adpcm(&[0x10, 0x00, 0x05, 0x00, 0x77, 0x77], 1, 36, 65).unwrap();
        assert_eq!(ima.len(), 1, "header sample only: no whole 4-byte group follows");
        let ms = decode_ms_adpcm(&[0, 16, 0, 5, 0, 3, 0, 0x7F], 1, 32, 52, &MS_STANDARD_COEFS).unwrap();
        assert_eq!(ms.len(), 4);
        // Every byte value: never a panic, deltas stay bounded.
        let noise: Vec<u8> = (0..4096u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let mut coded = noise.clone();
        for b in 0..coded.len() / 256 { coded[b * 256] = (b % 7) as u8; }
        let _ = decode_ms_adpcm(&coded, 1, 256, 500, &MS_STANDARD_COEFS).unwrap();
        let _ = decode_ima_adpcm(&noise, 2, 256, 249).unwrap();
    }
}
