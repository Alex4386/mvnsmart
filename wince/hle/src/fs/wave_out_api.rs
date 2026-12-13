//! waveOut APIs (mmsystem.h) over the stream engine in wave_out.rs. One output device (id 0); the wave mapper
//! (WAVE_MAPPER, or WAVE_MAPPED) also takes IMA and Microsoft ADPCM, which it decodes as ACM would.

use super::constants::*;
use super::guest;
use super::wave_format::{WAVEFORMATEX_SIZE, WaveFormat};
use super::wave_out::{self, Device, Notify};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::kernel::{self, KernelObject};
use crate::mem;

const DLL: &str = "coredll.dll";
/// WAVEFORMATEX extra bytes we read (MS ADPCM carries its coefficient table there).
const MAX_FORMAT_EXTRA: u32 = 256;
/// Buffers larger than this are refused (garbage lengths).
const MAX_BUFFER_BYTES: u32 = 64 * 1024 * 1024;

/// The kernel object behind an HWAVEOUT (keeps handle values unique; the device lives in WaveOutState).
struct WaveOutObj;
impl KernelObject for WaveOutObj {
    fn kind(&self) -> &'static str {
        "waveout"
    }
}

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "waveOutOpen", wave_out_open);
    t.def(DLL, "waveOutClose", wave_out_close);
    t.def(DLL, "waveOutPrepareHeader", wave_out_prepare_header);
    t.def(DLL, "waveOutUnprepareHeader", wave_out_unprepare_header);
    t.def(DLL, "waveOutWrite", wave_out_write);
    t.def(DLL, "waveOutPause", wave_out_pause);
    t.def(DLL, "waveOutRestart", wave_out_restart);
    t.def(DLL, "waveOutReset", wave_out_reset);
    t.def(DLL, "waveOutBreakLoop", wave_out_break_loop);
    t.def(DLL, "waveOutGetPosition", wave_out_get_position);
    t.def(DLL, "waveOutGetDevCaps", wave_out_get_dev_caps);
    t.def(DLL, "waveOutGetID", wave_out_get_id);
    t.def(DLL, "waveOutGetErrorText", wave_out_get_error_text);
    t.def(DLL, "waveOutMessage", not_supported);
    t.def(DLL, "waveOutGetPitch", not_supported);
    t.def(DLL, "waveOutSetPitch", not_supported);
    t.def(DLL, "waveOutGetPlaybackRate", not_supported);
    t.def(DLL, "waveOutSetPlaybackRate", not_supported);
}

fn now(emu: &mut Emu) -> f64 {
    emu.plat.now_ms()
}

fn device_ok(emu: &Emu, h: u32) -> bool {
    emu.fs.wave_out.devices.contains_key(&h)
}

/// Reads a WAVEFORMATEX (with its extra bytes) from the guest.
fn read_format(emu: &mut Emu, p: u32) -> Option<WaveFormat> {
    let mut b = mem::read(emu, p, WAVEFORMATEX_SIZE);
    let tag = u16::from_le_bytes([b[0], b[1]]);
    // A PCM format may be given as a 16-byte PCMWAVEFORMAT, whose cbSize field is not there.
    if tag != WAVE_FORMAT_PCM {
        let cb = (u16::from_le_bytes([b[16], b[17]]) as u32).min(MAX_FORMAT_EXTRA);
        b.extend(mem::read(emu, p + WAVEFORMATEX_SIZE as u32, cb as usize));
    } else {
        b[16] = 0;
        b[17] = 0;
    }
    WaveFormat::parse(&b)
}

/// waveOutOpen(phwo, uDeviceID, pwfx, dwCallback, dwInstance, fdwOpen)
fn wave_out_open(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (phwo, dev, pwfx, cb) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let (instance, flags) = (c.arg(emu, 4), c.arg(emu, 5));
    if dev != 0 && dev != WAVE_MAPPER {
        return ApiResult::Ret(MMSYSERR_BADDEVICEID);
    }
    if pwfx == 0 {
        return ApiResult::Ret(MMSYSERR_INVALPARAM);
    }
    let Some(fmt) = read_format(emu, pwfx) else { return ApiResult::Ret(WAVERR_BADFORMAT) };
    // The device itself plays PCM; compressed formats need the mapper.
    if !fmt.is_pcm() && dev != WAVE_MAPPER && flags & WAVE_MAPPED == 0 {
        return ApiResult::Ret(WAVERR_BADFORMAT);
    }
    if flags & WAVE_FORMAT_QUERY != 0 {
        return ApiResult::Ret(MMSYSERR_NOERROR);
    }
    let notify = match flags & CALLBACK_TYPEMASK {
        CALLBACK_NULL => Notify::None,
        CALLBACK_WINDOW => Notify::Window(cb),
        CALLBACK_THREAD => Notify::Thread(cb),
        CALLBACK_FUNCTION if cb != 0 => Notify::Function(cb),
        CALLBACK_EVENT => Notify::Event(cb),
        _ => return ApiResult::Ret(MMSYSERR_INVALFLAG),
    };
    if phwo == 0 {
        return ApiResult::Ret(MMSYSERR_INVALPARAM);
    }
    // waveOutProc runs on the driver's own thread, which never runs anything else.
    let driver = match notify {
        Notify::Function(proc_) => match kernel::create_thread(emu, proc_, &[], 0, true) {
            0 => return ApiResult::Ret(MMSYSERR_NOMEM),
            tid => Some(tid),
        },
        _ => None,
    };
    let h = kernel::handle_alloc(emu, Box::new(WaveOutObj));
    let stream = wave_out::alloc_stream(emu);
    emu.plat.wave_open(stream, fmt.channels as u32, fmt.rate);
    emu.fs.wave_out.devices.insert(h, Device::new(fmt, notify, instance, driver, stream));
    mem::w32(emu, phwo, h);
    wave_out::notify(emu, h, MM_WOM_OPEN, 0);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

/// waveOutClose(hwo): fails while buffers are queued.
fn wave_out_close(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    match emu.fs.wave_out.devices.get(&h) {
        None => return ApiResult::Ret(MMSYSERR_INVALHANDLE),
        Some(d) if d.busy() => return ApiResult::Ret(WAVERR_STILLPLAYING),
        Some(_) => {}
    }
    wave_out::notify(emu, h, MM_WOM_CLOSE, 0);
    if let Some(d) = emu.fs.wave_out.devices.remove(&h) {
        emu.plat.wave_close(d.stream);
        if let Some(tid) = d.driver {
            kernel::end_thread(emu, tid);
        }
    }
    kernel::handle_close(emu, h);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

/// Validates (hwo, pwh, cbwh) and returns the header's flags.
fn header(emu: &mut Emu, c: &ApiCall) -> Result<(u32, u32, u32), u32> {
    let (h, pwh, cb) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    if !device_ok(emu, h) {
        return Err(MMSYSERR_INVALHANDLE);
    }
    if pwh == 0 || cb < WAVEHDR_SIZE || !mem::is_mapped(emu, pwh, WAVEHDR_SIZE as usize, true) {
        return Err(MMSYSERR_INVALPARAM);
    }
    Ok((h, pwh, mem::r32(emu, pwh + WAVEHDR_FLAGS)))
}

fn wave_out_prepare_header(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (_, pwh, flags) = match header(emu, c) {
        Ok(v) => v,
        Err(e) => return ApiResult::Ret(e),
    };
    if flags & WHDR_INQUEUE != 0 {
        return ApiResult::Ret(WAVERR_STILLPLAYING);
    }
    mem::w32(emu, pwh + WAVEHDR_FLAGS, (flags | WHDR_PREPARED) & !WHDR_DONE);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

fn wave_out_unprepare_header(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (_, pwh, flags) = match header(emu, c) {
        Ok(v) => v,
        Err(e) => return ApiResult::Ret(e),
    };
    if flags & WHDR_INQUEUE != 0 {
        return ApiResult::Ret(WAVERR_STILLPLAYING);
    }
    mem::w32(emu, pwh + WAVEHDR_FLAGS, (flags & !WHDR_PREPARED) | WHDR_DONE);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

/// waveOutWrite(hwo, pwh, cbwh)
fn wave_out_write(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, pwh, flags) = match header(emu, c) {
        Ok(v) => v,
        Err(e) => return ApiResult::Ret(e),
    };
    if flags & WHDR_PREPARED == 0 {
        return ApiResult::Ret(WAVERR_UNPREPARED);
    }
    if flags & WHDR_INQUEUE != 0 || emu.fs.wave_out.devices[&h].queued(pwh) {
        return ApiResult::Ret(WAVERR_STILLPLAYING);
    }
    let data = mem::r32(emu, pwh + WAVEHDR_DATA);
    let len = mem::r32(emu, pwh + WAVEHDR_LENGTH);
    if len > MAX_BUFFER_BYTES || (len > 0 && !mem::is_mapped(emu, data, len as usize, false)) {
        return ApiResult::Ret(MMSYSERR_INVALPARAM);
    }
    // A loop is honoured when one buffer both begins and ends it (the common case); longer loops play once.
    let loops = if flags & (WHDR_BEGINLOOP | WHDR_ENDLOOP) == WHDR_BEGINLOOP | WHDR_ENDLOOP {
        mem::r32(emu, pwh + WAVEHDR_LOOPS).max(1)
    } else {
        1
    };
    mem::w32(emu, pwh + WAVEHDR_FLAGS, (flags | WHDR_INQUEUE) & !WHDR_DONE);
    let t = now(emu);
    wave_out::enqueue(emu, h, pwh, data, len, loops, t);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

fn with_device(emu: &mut Emu, c: &ApiCall, f: fn(&mut Emu, u32, f64)) -> ApiResult {
    let h = c.arg(emu, 0);
    if !device_ok(emu, h) {
        return ApiResult::Ret(MMSYSERR_INVALHANDLE);
    }
    let t = now(emu);
    f(emu, h, t);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

fn wave_out_pause(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_device(emu, c, wave_out::pause)
}
fn wave_out_restart(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_device(emu, c, wave_out::restart)
}
fn wave_out_reset(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_device(emu, c, wave_out::reset)
}
fn wave_out_break_loop(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_device(emu, c, wave_out::break_loop)
}

/// waveOutGetPosition(hwo, pmmt, cbmmt): TIME_MS, TIME_SAMPLES or TIME_BYTES; other types get TIME_BYTES.
fn wave_out_get_position(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, p, cb) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let t = now(emu);
    let Some(frames) = wave_out::position_frames(emu, h, t) else { return ApiResult::Ret(MMSYSERR_INVALHANDLE) };
    if p == 0 || cb < MMTIME_SIZE {
        return ApiResult::Ret(MMSYSERR_INVALPARAM);
    }
    let requested = mem::r32(emu, p);
    let fmt = &emu.fs.wave_out.devices[&h].fmt;
    let (ty, v) = match requested {
        TIME_MS => (TIME_MS, frames * 1000 / fmt.rate as u64),
        TIME_SAMPLES => (TIME_SAMPLES, frames),
        _ if fmt.is_pcm() => (TIME_BYTES, frames * fmt.block_align as u64),
        _ => (TIME_BYTES, frames * fmt.avg_bytes as u64 / fmt.rate as u64),
    };
    mem::w32(emu, p, ty);
    mem::w32(emu, p + 4, v as u32);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

/// WAVEOUTCAPSW of the one device (the mapper reports the same).
pub fn caps_bytes() -> Vec<u8> {
    let mut b = vec![0u8; WAVEOUTCAPS_SIZE];
    b[0..2].copy_from_slice(&MM_MICROSOFT.to_le_bytes());
    b[4..8].copy_from_slice(&WAVE_OUT_DRIVER_VERSION.to_le_bytes());
    for (i, u) in WAVE_OUT_DEVICE_NAME.encode_utf16().take(MAXPNAMELEN - 1).enumerate() {
        b[8 + 2 * i..10 + 2 * i].copy_from_slice(&u.to_le_bytes());
    }
    let tail = 8 + 2 * MAXPNAMELEN;
    b[tail..tail + 4].copy_from_slice(&WAVE_FORMATS_ALL_STANDARD.to_le_bytes());
    b[tail + 4..tail + 6].copy_from_slice(&2u16.to_le_bytes());
    b[tail + 8..tail + 12].copy_from_slice(&WAVECAPS_VOLUME.to_le_bytes());
    b
}

/// waveOutGetDevCaps(uDeviceID, pwoc, cbwoc). uDeviceID may also be an open HWAVEOUT.
fn wave_out_get_dev_caps(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (dev, p, cb) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    if dev != 0 && dev != WAVE_MAPPER && !device_ok(emu, dev) {
        return ApiResult::Ret(MMSYSERR_BADDEVICEID);
    }
    if p == 0 {
        return ApiResult::Ret(MMSYSERR_INVALPARAM);
    }
    let b = caps_bytes();
    let n = (cb as usize).min(b.len());
    mem::write(emu, p, &b[..n]);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

/// waveOutGetID(hwo, puDeviceID)
fn wave_out_get_id(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, p) = (c.arg(emu, 0), c.arg(emu, 1));
    if !device_ok(emu, h) {
        return ApiResult::Ret(MMSYSERR_INVALHANDLE);
    }
    if p == 0 {
        return ApiResult::Ret(MMSYSERR_INVALPARAM);
    }
    guest::write_opt32(emu, p, 0);
    ApiResult::Ret(MMSYSERR_NOERROR)
}

pub fn error_text(err: u32) -> Option<&'static str> {
    Some(match err {
        MMSYSERR_NOERROR => "The specified command was carried out.",
        MMSYSERR_ERROR => "Undefined external error.",
        MMSYSERR_BADDEVICEID => "A device ID has been used that is out of range for your system.",
        MMSYSERR_INVALHANDLE => "The specified device handle is invalid.",
        MMSYSERR_NOMEM => "The system was unable to allocate or lock memory.",
        MMSYSERR_NOTSUPPORTED => "The function requested is not supported.",
        MMSYSERR_BADERRNUM => "An error number was specified that is not defined in the system.",
        MMSYSERR_INVALFLAG => "An invalid flag was passed to a system function.",
        MMSYSERR_INVALPARAM => "An invalid parameter was passed to a system function.",
        WAVERR_BADFORMAT => "The specified format is not supported or cannot be translated.",
        WAVERR_STILLPLAYING => "Cannot perform this operation while media data is still playing.",
        WAVERR_UNPREPARED => "The wave header was not prepared.",
        _ => return None,
    })
}

/// waveOutGetErrorText(mmrError, pszText, cchText)
fn wave_out_get_error_text(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (err, p, cch) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2) as usize);
    if p == 0 || cch == 0 {
        return ApiResult::Ret(MMSYSERR_INVALPARAM);
    }
    let Some(text) = error_text(err) else {
        mem::write_wstr(emu, p, "", Some(cch.min(MAXERRORLENGTH)));
        return ApiResult::Ret(MMSYSERR_BADERRNUM);
    };
    mem::write_wstr(emu, p, text, Some(cch.min(MAXERRORLENGTH)));
    ApiResult::Ret(MMSYSERR_NOERROR)
}

/// Pitch, playback rate and driver messages: the device does not support them (its caps say so).
fn not_supported(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    if !device_ok(emu, h) {
        return ApiResult::Ret(MMSYSERR_INVALHANDLE);
    }
    ApiResult::Ret(MMSYSERR_NOTSUPPORTED)
}
