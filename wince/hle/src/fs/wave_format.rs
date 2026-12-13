//! Wave formats: WAVEFORMATEX (mmreg.h) for PCM, Microsoft ADPCM and IMA (DVI) ADPCM, RIFF WAVE files, and
//! decoding any of them to interleaved 16-bit PCM (the one format the host plays).

use super::adpcm;
use super::constants::*;

/// Bytes of WAVEFORMATEX up to and including cbSize.
pub const WAVEFORMATEX_SIZE: usize = 18;
/// Bytes of the PCMWAVEFORMAT/WAVEFORMAT part (no cbSize), the smallest valid "fmt " chunk.
const PCMWAVEFORMAT_SIZE: usize = 16;
const MAX_CHANNELS: u16 = 2;
/// Sample rates a CE audio driver plausibly accepts (the host resamples anything in between).
const MIN_RATE: u32 = 1000;
const MAX_RATE: u32 = 192_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Codec {
    Pcm8,
    Pcm16,
    Ima { samples_per_block: usize },
    Ms { samples_per_block: usize, coefs: Vec<(i32, i32)> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct WaveFormat {
    pub tag: u16,
    pub channels: u16,
    pub rate: u32,
    pub avg_bytes: u32,
    pub block_align: u16,
    pub bits: u16,
    pub codec: Codec,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

impl WaveFormat {
    /// Parses a WAVEFORMATEX / "fmt " chunk body. None = a format we cannot play.
    pub fn parse(b: &[u8]) -> Option<WaveFormat> {
        let tag = u16_at(b, 0)?;
        let channels = u16_at(b, 2)?;
        let rate = u32_at(b, 4)?;
        let avg_bytes = u32_at(b, 8)?;
        let block_align = u16_at(b, 12)?;
        let bits = u16_at(b, 14)?;
        if b.len() < PCMWAVEFORMAT_SIZE || channels == 0 || channels > MAX_CHANNELS || !(MIN_RATE..=MAX_RATE).contains(&rate) {
            return None;
        }
        let ch = channels as usize;
        let extra = || -> &[u8] {
            let cb = u16_at(b, 16).unwrap_or(0) as usize;
            b.get(WAVEFORMATEX_SIZE..(WAVEFORMATEX_SIZE + cb).min(b.len())).unwrap_or(&[])
        };
        let codec = match (tag, bits) {
            (WAVE_FORMAT_PCM, 8) if block_align as usize == ch => Codec::Pcm8,
            (WAVE_FORMAT_PCM, 16) if block_align as usize == 2 * ch => Codec::Pcm16,
            (WAVE_FORMAT_IMA_ADPCM, 4) => {
                let header = adpcm::IMA_HEADER_BYTES * ch;
                let ba = block_align as usize;
                if ba <= header || (ba - header) % (4 * ch) != 0 {
                    return None;
                }
                Codec::Ima { samples_per_block: adpcm::ima_samples_per_block(ba, ch) }
            }
            (WAVE_FORMAT_ADPCM, 4) => {
                let x = extra();
                let ba = block_align as usize;
                if ba <= adpcm::MS_HEADER_BYTES * ch {
                    return None;
                }
                let n = u16_at(x, 2).unwrap_or(0) as usize;
                let mut coefs: Vec<(i32, i32)> =
                    (0..n).map_while(|i| Some((u16_at(x, 4 + 4 * i)? as i16 as i32, u16_at(x, 6 + 4 * i)? as i16 as i32))).collect();
                if coefs.len() < n || coefs.is_empty() {
                    coefs = adpcm::MS_STANDARD_COEFS.to_vec();
                }
                Codec::Ms { samples_per_block: adpcm::ms_samples_per_block(ba, ch), coefs }
            }
            _ => return None,
        };
        Some(WaveFormat { tag, channels, rate, avg_bytes, block_align, bits, codec })
    }

    pub fn is_pcm(&self) -> bool {
        matches!(self.codec, Codec::Pcm8 | Codec::Pcm16)
    }

    /// Sample frames in `bytes` of this format (whole blocks only for ADPCM).
    pub fn frames_in(&self, bytes: usize) -> usize {
        let ba = self.block_align as usize;
        match &self.codec {
            Codec::Pcm8 | Codec::Pcm16 => bytes / ba,
            Codec::Ima { samples_per_block } | Codec::Ms { samples_per_block, .. } => bytes / ba * samples_per_block,
        }
    }

    /// Playback time of `bytes`, in ms.
    pub fn duration_ms(&self, bytes: usize) -> f64 {
        self.frames_in(bytes) as f64 * 1000.0 / self.rate as f64
    }

    /// Decodes `data` (whole blocks; a trailing partial block is dropped) to interleaved 16-bit samples.
    pub fn decode(&self, data: &[u8]) -> Vec<i16> {
        let ch = self.channels as usize;
        match &self.codec {
            Codec::Pcm8 => data.iter().map(|&b| ((b as i16) - 128) << 8).collect(),
            Codec::Pcm16 => data.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]])).collect(),
            Codec::Ima { samples_per_block } => {
                let mut out = Vec::with_capacity(self.frames_in(data.len()) * ch);
                for block in data.chunks_exact(self.block_align as usize) {
                    adpcm::decode_ima_block(block, ch, *samples_per_block, &mut out);
                }
                out
            }
            Codec::Ms { samples_per_block, coefs } => {
                let mut out = Vec::with_capacity(self.frames_in(data.len()) * ch);
                for block in data.chunks_exact(self.block_align as usize) {
                    adpcm::decode_ms_block(block, ch, *samples_per_block, coefs, &mut out);
                }
                out
            }
        }
    }
}

/// The parts of a RIFF WAVE file we play.
pub struct WavFile<'a> {
    pub format: WaveFormat,
    pub data: &'a [u8],
    /// Sample frames from the "fact" chunk (compressed formats), if any.
    pub fact_frames: Option<u32>,
}

/// Splits a RIFF WAVE image into its format and data. None if it is not one or the format is unsupported.
pub fn parse_wav(wav: &[u8]) -> Option<WavFile<'_>> {
    if wav.len() < 12 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let (mut format, mut data, mut fact_frames) = (None, None, None);
    let mut off = 12usize;
    while off + 8 <= wav.len() {
        let id = &wav[off..off + 4];
        let len = u32_at(wav, off + 4)? as usize;
        let body = off + 8;
        let end = body.saturating_add(len).min(wav.len());
        match id {
            b"fmt " => format = WaveFormat::parse(&wav[body..end]),
            b"data" => data = Some(&wav[body..end]),
            b"fact" => fact_frames = u32_at(wav, body),
            _ => {}
        }
        off = body.checked_add(len)?.checked_add(len & 1)?;
    }
    Some(WavFile { format: format?, data: data?, fact_frames })
}

/// A RIFF WAVE image of 16-bit PCM.
pub fn pcm16_wav(channels: u16, rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let block = channels * 2;
    let mut w = Vec::with_capacity(44 + data_len as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&(PCMWAVEFORMAT_SIZE as u32).to_le_bytes());
    w.extend_from_slice(&WAVE_FORMAT_PCM.to_le_bytes());
    w.extend_from_slice(&channels.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * block as u32).to_le_bytes());
    w.extend_from_slice(&block.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&s.to_le_bytes());
    }
    w
}

/// A WAV image hosts can play: compressed (ADPCM) files are decoded to 16-bit PCM, PCM is passed through.
/// None if the file is not a WAV we understand (it is then handed to the host unchanged).
pub fn playable_wav(wav: &[u8]) -> Option<Vec<u8>> {
    let f = parse_wav(wav)?;
    if f.format.is_pcm() {
        return None;
    }
    let mut pcm = f.format.decode(f.data);
    if let Some(n) = f.fact_frames {
        pcm.truncate(n as usize * f.format.channels as usize);
    }
    Some(pcm16_wav(f.format.channels, f.format.rate, &pcm))
}
