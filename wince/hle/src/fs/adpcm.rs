//! ADPCM block decoders for WAV files: IMA/DVI ADPCM (WAVE_FORMAT_IMA_ADPCM) and Microsoft ADPCM
//! (WAVE_FORMAT_ADPCM), as specified in Microsoft's "Multimedia Standards Update" (1994) and mmreg.h.

/// Per-channel IMA block header: i16 first sample, u8 step index, u8 reserved.
pub const IMA_HEADER_BYTES: usize = 4;
/// Per-channel MS ADPCM block header: u8 predictor, i16 delta, i16 sample1, i16 sample2.
pub const MS_HEADER_BYTES: usize = 7;

const IMA_MAX_INDEX: i32 = 88;
const IMA_STEP: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107,
    118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963,
    1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894,
    6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];
const IMA_INDEX: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

/// The 7 predictor coefficient pairs every MS ADPCM file starts with (mmreg.h ADPCMCOEFSET), scaled by 256.
pub const MS_STANDARD_COEFS: [(i32, i32); 7] = [(256, 0), (512, -256), (0, 0), (192, 64), (240, 0), (460, -208), (392, -232)];
const MS_ADAPTATION: [i32; 16] = [230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230];
const MS_MIN_DELTA: i32 = 16;

fn clamp16(v: i32) -> i32 {
    v.clamp(i16::MIN as i32, i16::MAX as i32)
}

/// Sample frames in one IMA block: the header sample plus two per data byte and channel.
pub fn ima_samples_per_block(block_align: usize, channels: usize) -> usize {
    (block_align - IMA_HEADER_BYTES * channels) * 2 / channels + 1
}

/// Sample frames in one MS ADPCM block: the two header samples plus two per data byte and channel.
pub fn ms_samples_per_block(block_align: usize, channels: usize) -> usize {
    (block_align - MS_HEADER_BYTES * channels) * 2 / channels + 2
}

struct Ima {
    pred: i32,
    index: i32,
}

impl Ima {
    fn nibble(&mut self, n: u8) -> i16 {
        let n = n as i32;
        let step = IMA_STEP[self.index as usize];
        // (magnitude + 1/2) * step / 4, rounded down in one go. The IMA reference's shift-and-add form rounds each
        // term separately and drifts a little from what WAV encoders assumed; this matches ffmpeg's IMA WAV decoder
        // bit for bit (QuickTime IMA is the one that uses the shift-and-add form).
        let diff = ((2 * (n & 7) + 1) * step) >> 3;
        self.pred = clamp16(if n & 8 != 0 { self.pred - diff } else { self.pred + diff });
        self.index = (self.index + IMA_INDEX[n as usize]).clamp(0, IMA_MAX_INDEX);
        self.pred as i16
    }
}

/// Decodes one IMA ADPCM block, appending `samples_per_block` interleaved frames. Data after the headers comes in
/// 4-byte groups per channel in turn (8 samples each), low nibble first.
pub fn decode_ima_block(block: &[u8], ch: usize, samples_per_block: usize, out: &mut Vec<i16>) {
    let mut st: Vec<Ima> = (0..ch)
        .map(|c| {
            let h = &block[IMA_HEADER_BYTES * c..];
            Ima { pred: i16::from_le_bytes([h[0], h[1]]) as i32, index: (h[2] as i32).min(IMA_MAX_INDEX) }
        })
        .collect();
    let base = out.len();
    out.resize(base + samples_per_block * ch, 0);
    for (c, s) in st.iter().enumerate() {
        out[base + c] = s.pred as i16;
    }
    let data = &block[IMA_HEADER_BYTES * ch..];
    // Each group of 4 * ch bytes holds 8 frames.
    for (g, group) in data.chunks_exact(4 * ch).enumerate() {
        for (c, s) in st.iter_mut().enumerate() {
            for (k, &byte) in group[4 * c..4 * c + 4].iter().enumerate() {
                for (half, nib) in [byte & 0x0F, byte >> 4].into_iter().enumerate() {
                    let frame = 1 + g * 8 + k * 2 + half;
                    if frame < samples_per_block {
                        out[base + frame * ch + c] = s.nibble(nib);
                    }
                }
            }
        }
    }
}

struct Ms {
    c1: i32,
    c2: i32,
    delta: i32,
    s1: i32,
    s2: i32,
}

impl Ms {
    fn nibble(&mut self, n: u8) -> i16 {
        let signed = if n & 8 != 0 { n as i32 - 16 } else { n as i32 };
        // C division truncates toward zero, as the reference decoder does.
        let pred = (self.s1 * self.c1 + self.s2 * self.c2) / 256;
        let v = clamp16(pred + signed * self.delta);
        self.s2 = self.s1;
        self.s1 = v;
        self.delta = ((MS_ADAPTATION[n as usize] * self.delta) >> 8).max(MS_MIN_DELTA);
        v as i16
    }
}

/// Decodes one MS ADPCM block, appending `samples_per_block` interleaved frames. The header holds every channel's
/// predictor, then deltas, then sample1s, then sample2s; sample2 is output first. Then nibbles, high first,
/// alternating channels.
pub fn decode_ms_block(block: &[u8], ch: usize, samples_per_block: usize, coefs: &[(i32, i32)], out: &mut Vec<i16>) {
    let i16_at = |o: usize| i16::from_le_bytes([block[o], block[o + 1]]) as i32;
    let mut st: Vec<Ms> = (0..ch)
        .map(|c| {
            let (c1, c2) = coefs.get(block[c] as usize).copied().unwrap_or(coefs[0]);
            Ms { c1, c2, delta: i16_at(ch + 2 * c), s1: i16_at(3 * ch + 2 * c), s2: i16_at(5 * ch + 2 * c) }
        })
        .collect();
    for s in &st {
        out.push(s.s2 as i16);
    }
    for s in &st {
        out.push(s.s1 as i16);
    }
    let total = samples_per_block.saturating_sub(2) * ch;
    let mut produced = 0;
    'outer: for &byte in &block[MS_HEADER_BYTES * ch..] {
        for nib in [byte >> 4, byte & 0x0F] {
            if produced == total {
                break 'outer;
            }
            let c = produced % ch;
            out.push(st[c].nibble(nib));
            produced += 1;
        }
    }
}
