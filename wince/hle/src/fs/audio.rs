//! Audio APIs: PlaySoundW/sndPlaySoundW (files, memory images and WAVE resources; ADPCM files are decoded to PCM
//! for the host), waveOut volume, MessageBeep. Streaming waveOut is in wave_out_api.rs.

use super::constants::*;
use super::guest;
use super::wave_format;
use crate::api::{ApiCall, ApiResult, ApiTable, WaitSpec};
use crate::emu::Emu;
use crate::loader::{self, ResId};
use crate::mem;

const DLL: &str = "coredll.dll";
/// Bytes of a RIFF header: "RIFF", u32 size.
const RIFF_HEADER: usize = 8;

pub struct AudioState {
    next_id: u32,
    /// The sound PlaySound last started and when it ends (Platform::now_ms; infinite when looping).
    current: Option<(u32, f64)>,
    volume: u32,
}

impl Default for AudioState {
    fn default() -> Self {
        AudioState { next_id: 0, current: None, volume: WAVE_VOLUME_MAX }
    }
}

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "PlaySoundW", play_sound_w);
    t.def(DLL, "sndPlaySoundW", snd_play_sound_w);
    t.def(DLL, "waveOutGetVolume", wave_out_get_volume);
    t.def(DLL, "waveOutSetVolume", wave_out_set_volume);
    t.def(DLL, "waveOutGetNumDevs", wave_out_get_num_devs);
    t.def(DLL, "MessageBeep", message_beep);
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Total size of a RIFF image from its header ("RIFF" + size + payload).
pub fn riff_len(header: &[u8]) -> Option<usize> {
    if header.len() < RIFF_HEADER || &header[..4] != b"RIFF" {
        return None;
    }
    (u32_at(header, 4)? as usize).checked_add(RIFF_HEADER)
}

/// Playback length of a PCM/ADPCM WAV image: data chunk size / nAvgBytesPerSec.
pub fn wav_duration_ms(wav: &[u8]) -> Option<f64> {
    if wav.len() < 12 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return None;
    }
    let mut off = 12;
    let (mut byte_rate, mut data_len) = (None, None);
    while off + 8 <= wav.len() {
        let id = &wav[off..off + 4];
        let len = u32_at(wav, off + 4)? as usize;
        let body = off + 8;
        if id == b"fmt " {
            byte_rate = u32_at(wav, body + 8);
        } else if id == b"data" {
            data_len = Some(len.min(wav.len().saturating_sub(body)));
        }
        off = body.checked_add(len)?.checked_add(len & 1)?;
    }
    let rate = byte_rate.filter(|&r| r > 0)?;
    Some(data_len? as f64 * 1000.0 / rate as f64)
}

fn stop_current(emu: &mut Emu) {
    if let Some((id, _)) = emu.fs.audio.current.take() {
        emu.plat.audio_stop(Some(id));
    }
}

/// Loads the WAV image PlaySoundW refers to.
fn load_sound(emu: &mut Emu, psz: u32, hmod: u32, flags: u32) -> Option<Vec<u8>> {
    if flags & SND_RESOURCE_BIT != 0 {
        let name = loader::read_res_id(emu, psz);
        let (addr, size) = loader::find_resource(emu, hmod, &ResId::Name("WAVE".to_string()), &name)?;
        return Some(mem::read(emu, addr, size as usize));
    }
    if flags & SND_MEMORY != 0 {
        let header = mem::read(emu, psz, RIFF_HEADER);
        let len = riff_len(&header).filter(|&l| l <= MAX_SOUND_BYTES)?;
        return Some(mem::read(emu, psz, len));
    }
    let name = mem::wstr(emu, psz, None);
    if name.is_empty() {
        return None;
    }
    let mut candidates = vec![name.clone()];
    if flags & SND_FILENAME == 0 {
        // A sound alias/name: CE looks for the file under \Windows as well, with or without the extension.
        candidates.push(format!("{name}.wav"));
        candidates.push(format!("\\Windows\\{name}"));
        candidates.push(format!("\\Windows\\{name}.wav"));
    }
    candidates.into_iter().find_map(|p| super::read_all(emu, &p))
}

/// PlaySoundW(pszSound, hmod, fdwSound)
fn play_sound_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (psz, hmod, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    play(emu, c, psz, hmod, flags)
}

/// sndPlaySoundW(lpszSound, fuSound): PlaySoundW without a module (its SND_* flags are a subset).
fn snd_play_sound_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (psz, flags) = (c.arg(emu, 0), c.arg(emu, 1));
    play(emu, c, psz, 0, flags & !SND_RESOURCE_BIT)
}

fn play(emu: &mut Emu, c: &mut ApiCall, psz: u32, hmod: u32, flags: u32) -> ApiResult {
    if c.retry > 0 {
        // Woken after a synchronous sound finished.
        return ApiResult::Ret(1);
    }
    if psz == 0 || flags & SND_PURGE != 0 {
        stop_current(emu);
        return ApiResult::Ret(1);
    }
    let now = emu.plat.now_ms();
    if flags & SND_NOSTOP != 0 && emu.fs.audio.current.is_some_and(|(_, end)| now < end) {
        return ApiResult::Ret(0);
    }
    let Some(wav) = load_sound(emu, psz, hmod, flags) else {
        // No default sound exists to fall back on.
        return ApiResult::Ret(0);
    };
    // Hosts play PCM WAVs; compressed ones are decoded here.
    let wav = wave_format::playable_wav(&wav).unwrap_or(wav);
    let duration = wav_duration_ms(&wav).unwrap_or(0.0);
    let looping = flags & SND_LOOP != 0 && flags & SND_ASYNC != 0;
    stop_current(emu);
    emu.fs.audio.next_id = emu.fs.audio.next_id.wrapping_add(1).max(1);
    let id = emu.fs.audio.next_id;
    emu.plat.audio_play(id, &wav, looping);
    emu.fs.audio.current = Some((id, if looping { f64::INFINITY } else { now + duration }));
    if flags & SND_ASYNC != 0 || duration <= 0.0 {
        return ApiResult::Ret(1);
    }
    ApiResult::Block(WaitSpec { until: None, timeout_ms: Some(duration.ceil() as u32) })
}

/// waveOutGetVolume(hwo, pdwVolume)
fn wave_out_get_volume(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let ptr = c.arg(emu, 1);
    if ptr == 0 {
        return ApiResult::Ret(MMSYSERR_INVALPARAM);
    }
    let v = emu.fs.audio.volume;
    guest::write_opt32(emu, ptr, v);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

/// waveOutSetVolume(hwo, dwVolume): low word left, high word right.
fn wave_out_set_volume(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let v = c.arg(emu, 1);
    emu.fs.audio.volume = v;
    emu.plat.audio_volume(v);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

/// waveOutGetNumDevs(): one output device.
fn wave_out_get_num_devs(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(1)
}

/// MessageBeep(uType): there is no system sound scheme to play; succeeds silently.
fn message_beep(_emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(1)
}
