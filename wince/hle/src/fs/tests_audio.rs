//! Audio tests: ADPCM decoding against ffmpeg's decoder (testdata/*.wav were encoded by ffmpeg from a synthetic
//! signal, *.pcm are ffmpeg's s16le decodes of them), WAV conversion, and waveOut streams end to end.

use super::constants::*;
use super::wave_format::{Codec, WaveFormat, parse_wav, pcm16_wav, playable_wav};
use super::wave_out;
use super::wave_out_api::{caps_bytes, error_text};
use crate::emu::Emu;
use crate::kernel::tests::util::{Asm, api, host_thread, map, ret, setup};
use crate::mem;
use crate::testing::WaveCall;

fn samples(pcm: &[u8]) -> Vec<i16> {
    pcm.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]])).collect()
}

fn same_as_ffmpeg(wav: &[u8], pcm: &[u8]) {
    let f = parse_wav(wav).expect("a WAV we understand");
    let ours = f.format.decode(f.data);
    let theirs = samples(pcm);
    assert_eq!(ours.len(), theirs.len(), "sample count");
    if let Some(i) = ours.iter().zip(&theirs).position(|(a, b)| a != b) {
        panic!("sample {i} differs: ours {} ffmpeg {}", ours[i], theirs[i]);
    }
}

#[test]
fn ima_adpcm_matches_ffmpeg() {
    same_as_ffmpeg(include_bytes!("testdata/ima1.wav"), include_bytes!("testdata/ima1.pcm"));
    same_as_ffmpeg(include_bytes!("testdata/ima2.wav"), include_bytes!("testdata/ima2.pcm"));
}

#[test]
fn ms_adpcm_matches_ffmpeg() {
    same_as_ffmpeg(include_bytes!("testdata/ms1.wav"), include_bytes!("testdata/ms1.pcm"));
    same_as_ffmpeg(include_bytes!("testdata/ms2.wav"), include_bytes!("testdata/ms2.pcm"));
}

#[test]
fn formats() {
    let f = parse_wav(include_bytes!("testdata/ima2.wav")).unwrap().format;
    assert_eq!((f.tag, f.channels, f.rate, f.bits), (WAVE_FORMAT_IMA_ADPCM, 2, 11025, 4));
    let Codec::Ima { samples_per_block } = f.codec else { panic!("{:?}", f.codec) };
    assert_eq!(samples_per_block, (f.block_align as usize - 8) + 1);
    let ms = parse_wav(include_bytes!("testdata/ms1.wav")).unwrap().format;
    assert!(matches!(ms.codec, Codec::Ms { ref coefs, .. } if coefs.len() == 7 && coefs[1] == (512, -256)));
    // 8-bit PCM is unsigned around 128.
    let pcm8 = WaveFormat { tag: 1, channels: 1, rate: 8000, avg_bytes: 8000, block_align: 1, bits: 8, codec: Codec::Pcm8 };
    assert_eq!(pcm8.decode(&[0, 128, 255]), vec![-32768, 0, 32512]);
    // Unsupported: 3 channels, 12-bit PCM, unknown tags.
    let mut b = pcm16_wav(1, 8000, &[0; 4]);
    assert!(parse_wav(&b).is_some());
    b[22] = 3;
    assert!(parse_wav(&b).is_none());
}

#[test]
fn adpcm_files_become_pcm_for_the_host() {
    let wav = include_bytes!("testdata/ms1.wav");
    let fact = parse_wav(wav).unwrap().fact_frames.unwrap() as usize;
    let out = playable_wav(wav).unwrap();
    let f = parse_wav(&out).unwrap();
    assert_eq!((f.format.tag, f.format.bits, f.format.channels), (WAVE_FORMAT_PCM, 16, 1));
    // Trimmed to the fact chunk's length (the last block is padding).
    assert_eq!(f.data.len(), fact * 2);
    assert!(playable_wav(&pcm16_wav(1, 8000, &[1, 2])).is_none(), "PCM goes to the host unchanged");
}

#[test]
fn caps_and_error_texts() {
    let b = caps_bytes();
    assert_eq!(b.len(), 84);
    assert_eq!(u32::from_le_bytes(b[72..76].try_into().unwrap()), WAVE_FORMATS_ALL_STANDARD);
    assert_eq!(u16::from_le_bytes([b[76], b[77]]), 2);
    assert_eq!(u16::from_le_bytes([b[8], b[9]]), 'A' as u16);
    assert!(error_text(WAVERR_STILLPLAYING).is_some());
    assert!(error_text(12345).is_none());
}

// ── waveOut end to end ──

const FMT: u32 = 0x0003_0000;
const PHWO: u32 = 0x0003_0100;
const HDR: u32 = 0x0003_0200;
const HDR2: u32 = 0x0003_0240;
const MMT: u32 = 0x0003_0300;
const SEEN: u32 = 0x0003_0400;
const DATA: u32 = 0x0003_1000;
const PROC: u32 = 0x0004_0000;
/// 100 ms of 16-bit mono at 8 kHz.
const FRAMES: u32 = 800;
const RATE: u32 = 8000;

/// waveOutProc that counts calls and records (uMsg, dwInstance, dwParam1).
fn install_proc(emu: &mut Emu) -> u32 {
    let mut a = Asm::new(PROC);
    a.li(12, SEEN).ldr(0, 12, 0).add_imm(0, 0, 1).str(0, 12, 0).str(1, 12, 4).str(2, 12, 8).str(3, 12, 12).bx_lr();
    a.install(emu)
}

fn seen(emu: &mut Emu) -> (u32, u32, u32, u32) {
    (mem::r32(emu, SEEN), mem::r32(emu, SEEN + 4), mem::r32(emu, SEEN + 8), mem::r32(emu, SEEN + 12))
}

fn write_format(emu: &mut Emu, tag: u16, channels: u16, block_align: u16, bits: u16, extra: &[u8]) {
    let mut b = Vec::new();
    b.extend(tag.to_le_bytes());
    b.extend(channels.to_le_bytes());
    b.extend(RATE.to_le_bytes());
    b.extend((RATE * block_align as u32).to_le_bytes());
    b.extend(block_align.to_le_bytes());
    b.extend(bits.to_le_bytes());
    b.extend((extra.len() as u16).to_le_bytes());
    b.extend(extra);
    mem::write(emu, FMT, &b);
}

fn write_header(emu: &mut Emu, hdr: u32, data: u32, len: u32, flags: u32, loops: u32) {
    mem::write(emu, hdr, &[0; 32]);
    mem::w32(emu, hdr + WAVEHDR_DATA, data);
    mem::w32(emu, hdr + WAVEHDR_LENGTH, len);
    mem::w32(emu, hdr + WAVEHDR_FLAGS, flags);
    mem::w32(emu, hdr + WAVEHDR_LOOPS, loops);
}

fn world() -> (crate::kernel::tests::util::T, u32) {
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    map(&mut t.emu, FMT, 0x2000);
    let p = install_proc(&mut t.emu);
    let ramp: Vec<u8> = (0..FRAMES as i16).flat_map(|s| (s * 8).to_le_bytes()).collect();
    mem::write(&mut t.emu, DATA, &ramp);
    write_format(&mut t.emu, WAVE_FORMAT_PCM, 1, 2, 16, &[]);
    (t, p)
}

fn open(emu: &mut Emu, dev: u32, cb: u32, flags: u32) -> u32 {
    ret(api(emu, "waveOutOpen", &[PHWO, dev, FMT, cb, 0x1234, flags]))
}

fn writes(log: &std::rc::Rc<std::cell::RefCell<crate::testing::FakeLog>>) -> Vec<usize> {
    log.borrow().wave.iter().filter_map(|w| if let WaveCall::Write { samples, .. } = w { Some(samples.len()) } else { None }).collect()
}

fn flags(emu: &mut Emu, hdr: u32) -> u32 {
    mem::r32(emu, hdr + WAVEHDR_FLAGS)
}

#[test]
fn stream_plays_buffers_and_calls_back_on_the_driver_thread() {
    let (mut t, p) = world();
    let e = &mut t.emu;
    assert_eq!(open(e, WAVE_MAPPER, p, CALLBACK_FUNCTION), MMSYSERR_NOERROR);
    let h = mem::r32(e, PHWO);
    assert_eq!(seen(e), (1, MM_WOM_OPEN, 0x1234, 0));
    assert_eq!(t.log.borrow().wave[0], WaveCall::Open { id: 1, channels: 1, rate: RATE });

    write_header(e, HDR, DATA, FRAMES * 2, 0, 0);
    assert_eq!(ret(api(e, "waveOutWrite", &[h, HDR, 32])), WAVERR_UNPREPARED);
    assert_eq!(ret(api(e, "waveOutPrepareHeader", &[h, HDR, 32])), MMSYSERR_NOERROR);
    assert_eq!(ret(api(e, "waveOutWrite", &[h, HDR, 32])), MMSYSERR_NOERROR);
    assert_eq!(ret(api(e, "waveOutWrite", &[h, HDR, 32])), WAVERR_STILLPLAYING);
    assert_eq!(ret(api(e, "waveOutUnprepareHeader", &[h, HDR, 32])), WAVERR_STILLPLAYING);
    assert_eq!(writes(&t.log), vec![FRAMES as usize]);
    assert_eq!(flags(e, HDR) & (WHDR_INQUEUE | WHDR_DONE), WHDR_INQUEUE);
    assert_eq!(e.next_wake_ms(), 100.0);

    super::audio_tick(e, 99.0);
    assert_eq!(seen(e).0, 1, "not done before its time");
    super::audio_tick(e, 100.0);
    assert_eq!(flags(e, HDR) & (WHDR_INQUEUE | WHDR_DONE), WHDR_DONE);
    assert_eq!(seen(e), (2, MM_WOM_DONE, 0x1234, HDR));

    mem::w32(e, MMT, TIME_SAMPLES);
    assert_eq!(ret(api(e, "waveOutGetPosition", &[h, MMT, MMTIME_SIZE])), MMSYSERR_NOERROR);
    assert_eq!(mem::r32(e, MMT + 4), FRAMES);
    mem::w32(e, MMT, 0x10); // TIME_MIDI: not supported, answered in bytes
    ret(api(e, "waveOutGetPosition", &[h, MMT, MMTIME_SIZE]));
    assert_eq!((mem::r32(e, MMT), mem::r32(e, MMT + 4)), (TIME_BYTES, FRAMES * 2));

    let driver = e.fs.wave_out.devices[&h].driver.unwrap();
    assert_eq!(ret(api(e, "waveOutClose", &[h])), MMSYSERR_NOERROR);
    assert_eq!(seen(e).1, MM_WOM_CLOSE);
    assert_eq!(crate::kernel::thread_handle(e, driver), 0, "driver thread ends with the device");
    assert_eq!(t.log.borrow().wave.last(), Some(&WaveCall::Close(1)));
    assert_eq!(ret(api(e, "waveOutClose", &[h])), MMSYSERR_INVALHANDLE);
}

#[test]
fn pause_restart_reset_and_loops() {
    let (mut t, _) = world();
    let e = &mut t.emu;
    assert_eq!(open(e, 0, 0, CALLBACK_NULL), MMSYSERR_NOERROR);
    let h = mem::r32(e, PHWO);
    for hdr in [HDR, HDR2] {
        write_header(e, hdr, DATA, FRAMES * 2, 0, 0);
        ret(api(e, "waveOutPrepareHeader", &[h, hdr, 32]));
        ret(api(e, "waveOutWrite", &[h, hdr, 32]));
    }
    assert_eq!(ret(api(e, "waveOutClose", &[h])), WAVERR_STILLPLAYING);
    // Paused at 150 ms: the first buffer is over, the second half played.
    wave_out::pause(e, h, 150.0);
    assert_eq!(wave_out::position_frames(e, h, 900.0), Some((FRAMES + FRAMES / 2) as u64));
    assert_eq!(e.next_wake_ms(), f64::INFINITY, "nothing completes while paused");
    wave_out::restart(e, h, 1000.0);
    assert_eq!(writes(&t.log), vec![FRAMES as usize, FRAMES as usize, FRAMES as usize / 2], "only the rest is sent again");
    assert_eq!(t.log.borrow().wave.iter().filter(|w| matches!(w, WaveCall::Reset(_))).count(), 1);
    super::audio_tick(e, 1000.0);
    assert_eq!(flags(e, HDR) & WHDR_DONE, WHDR_DONE);
    assert_eq!(flags(e, HDR2) & WHDR_DONE, 0);
    super::audio_tick(e, 1050.0);
    assert_eq!(flags(e, HDR2) & WHDR_DONE, WHDR_DONE);

    // A looping buffer plays dwLoops times; waveOutReset returns it at once and zeroes the position.
    write_header(e, HDR, DATA, FRAMES * 2, WHDR_BEGINLOOP | WHDR_ENDLOOP, 3);
    ret(api(e, "waveOutPrepareHeader", &[h, HDR, 32]));
    ret(api(e, "waveOutWrite", &[h, HDR, 32]));
    assert_eq!(writes(&t.log).last(), Some(&(3 * FRAMES as usize)));
    ret(api(e, "waveOutReset", &[h]));
    assert_eq!(flags(e, HDR) & (WHDR_DONE | WHDR_INQUEUE), WHDR_DONE);
    assert_eq!(wave_out::position_frames(e, h, 2000.0), Some(0));
    assert_eq!(ret(api(e, "waveOutClose", &[h])), MMSYSERR_NOERROR);
}

#[test]
fn break_loop_finishes_the_current_pass() {
    let (mut t, _) = world();
    let e = &mut t.emu;
    open(e, 0, 0, CALLBACK_NULL);
    let h = mem::r32(e, PHWO);
    write_header(e, HDR, DATA, FRAMES * 2, WHDR_BEGINLOOP | WHDR_ENDLOOP, 10);
    ret(api(e, "waveOutPrepareHeader", &[h, HDR, 32]));
    ret(api(e, "waveOutWrite", &[h, HDR, 32]));
    // 250 ms in = halfway through pass 3 of 10: it ends after pass 3, at 300 ms.
    wave_out::break_loop(e, h, 250.0);
    assert_eq!(writes(&t.log).last(), Some(&(FRAMES as usize / 2)));
    super::audio_tick(e, 299.0);
    assert_eq!(flags(e, HDR) & WHDR_DONE, 0);
    super::audio_tick(e, 300.0);
    assert_eq!(flags(e, HDR) & WHDR_DONE, WHDR_DONE);
}

#[test]
fn endless_loop_is_fed_a_little_at_a_time() {
    let (mut t, _) = world();
    let e = &mut t.emu;
    open(e, 0, 0, CALLBACK_NULL);
    let h = mem::r32(e, PHWO);
    // dwLoops = 0xFFFFFFFF: loops until waveOutBreakLoop/Reset; only FEED_AHEAD_MS of it goes to the host.
    write_header(e, HDR, DATA, FRAMES * 2, WHDR_BEGINLOOP | WHDR_ENDLOOP, u32::MAX);
    ret(api(e, "waveOutPrepareHeader", &[h, HDR, 32]));
    assert_eq!(ret(api(e, "waveOutWrite", &[h, HDR, 32])), MMSYSERR_NOERROR);
    let ahead = (FEED_AHEAD_MS as u32 * RATE / 1000) as usize;
    assert_eq!(writes(&t.log), vec![ahead]);
    assert_eq!(e.next_wake_ms(), FEED_AHEAD_MS / 2.0, "woken to top up before the host runs dry");
    super::audio_tick(e, 1000.0);
    assert_eq!(writes(&t.log), vec![ahead, ahead / 2], "topped up to 1 s + FEED_AHEAD_MS");
    assert_eq!(flags(e, HDR) & WHDR_DONE, 0);
    // The top-up continues the loop where the last write stopped (frame 24000 = pass 30, frame 0: the ramp's start).
    let last = match t.log.borrow().wave.iter().rev().find_map(|w| if let WaveCall::Write { samples, .. } = w { Some(samples.clone()) } else { None }) {
        Some(s) => s,
        None => panic!("no write"),
    };
    assert_eq!(&last[..2], &[0, 8]);
    wave_out::break_loop(e, h, 1050.0);
    super::audio_tick(e, 1100.0);
    assert_eq!(flags(e, HDR) & WHDR_DONE, WHDR_DONE, "the pass playing at 1050 ms ends at 1100 ms");
}

#[test]
fn compressed_formats_need_the_mapper_and_events_are_set() {
    let (mut t, _) = world();
    let e = &mut t.emu;
    // IMA ADPCM mono, 256-byte blocks (505 frames each).
    write_format(e, WAVE_FORMAT_IMA_ADPCM, 1, 256, 4, &505u16.to_le_bytes());
    assert_eq!(open(e, 0, 0, CALLBACK_NULL), WAVERR_BADFORMAT, "the device itself plays PCM only");
    assert_eq!(open(e, 0, 0, CALLBACK_NULL | WAVE_FORMAT_QUERY | WAVE_MAPPED), MMSYSERR_NOERROR);
    let ev = ret(api(e, "CreateEventW", &[0, 0, 0, 0]));
    assert_eq!(open(e, WAVE_MAPPER, ev, CALLBACK_EVENT), MMSYSERR_NOERROR);
    let h = mem::r32(e, PHWO);
    assert_eq!(ret(api(e, "WaitForSingleObject", &[ev, 0])), 0, "WOM_OPEN sets the event");
    // One block and a partial one: only whole blocks play.
    write_header(e, HDR, DATA, 256 + 100, 0, 0);
    ret(api(e, "waveOutPrepareHeader", &[h, HDR, 32]));
    ret(api(e, "waveOutWrite", &[h, HDR, 32]));
    assert_eq!(writes(&t.log), vec![505]);
    super::audio_tick(e, 505.0 * 1000.0 / RATE as f64);
    assert_eq!(ret(api(e, "WaitForSingleObject", &[ev, 0])), 0, "WOM_DONE sets the event");
    assert_eq!(open(e, 7, 0, CALLBACK_NULL), MMSYSERR_BADDEVICEID);
    write_format(e, 0x55, 1, 1, 8, &[]);
    assert_eq!(open(e, WAVE_MAPPER, 0, CALLBACK_NULL), WAVERR_BADFORMAT);
}
