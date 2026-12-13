//! `WcePlatform` (the C callback table of include/wince.h) and `CPlatform`, the `wince_hle::Platform` over it.
//! Callback signatures mirror the wasm imports of ARCHITECTURE.md: UTF-8 (ptr, len) strings, needed-length
//! buffers, the 40-byte stat struct and the glyph header. A NULL callback means "unsupported": queries then
//! report failure/absence and notifications are dropped.

use crate::codec;
use crate::constants::*;
use std::ffi::{c_char, c_void};
use wince_hle::platform::*;

pub type LogFn = unsafe extern "C" fn(*mut c_void, i32, *const c_char, usize, *const c_char, usize);
pub type ClockFn = unsafe extern "C" fn(*mut c_void) -> f64;
pub type TzFn = unsafe extern "C" fn(*mut c_void) -> i32;
pub type PathOutFn = unsafe extern "C" fn(*mut c_void, u32, *const c_char, usize, *mut u8) -> i32;
pub type PathBufFn = unsafe extern "C" fn(*mut c_void, u32, *const c_char, usize, *mut u8, usize) -> i32;
pub type OpenFn = unsafe extern "C" fn(*mut c_void, u32, *const c_char, usize, u32) -> i32;
pub type ReadFn = unsafe extern "C" fn(*mut c_void, i32, f64, *mut u8, usize) -> i32;
pub type WriteFn = unsafe extern "C" fn(*mut c_void, i32, f64, *const u8, usize) -> i32;
pub type SizeFn = unsafe extern "C" fn(*mut c_void, i32) -> f64;
pub type TruncateFn = unsafe extern "C" fn(*mut c_void, i32, f64) -> i32;
pub type FdFn = unsafe extern "C" fn(*mut c_void, i32);
pub type PathFn = unsafe extern "C" fn(*mut c_void, u32, *const c_char, usize) -> i32;
pub type RenameFn = unsafe extern "C" fn(*mut c_void, u32, *const c_char, usize, *const c_char, usize) -> i32;
pub type SetTimesFn = unsafe extern "C" fn(*mut c_void, u32, *const c_char, usize, f64, f64, f64) -> i32;
pub type StorageGetFn = unsafe extern "C" fn(*mut c_void, *const c_char, usize, *mut u8, usize) -> i32;
pub type StorageSetFn = unsafe extern "C" fn(*mut c_void, *const c_char, usize, *const u8, usize);
pub type PresentFn = unsafe extern "C" fn(*mut c_void, u32, u32, *const u8, usize, i32, i32, i32, i32);
pub type AudioPlayFn = unsafe extern "C" fn(*mut c_void, u32, *const u8, usize, i32);
pub type AudioStopFn = unsafe extern "C" fn(*mut c_void, i32);
pub type AudioVolumeFn = unsafe extern "C" fn(*mut c_void, u32);
pub type FontMetricsFn = unsafe extern "C" fn(*mut c_void, *const c_char, usize, i32, i32, i32, *mut i32);
pub type FontGlyphFn = unsafe extern "C" fn(*mut c_void, *const c_char, usize, i32, i32, i32, u32, *mut u8, usize) -> i32;
pub type EmitFn = unsafe extern "C" fn(*mut c_void, *const c_char, usize);
pub type WaveOpenFn = unsafe extern "C" fn(*mut c_void, u32, u32, u32);
pub type WaveWriteFn = unsafe extern "C" fn(*mut c_void, u32, *const u8, usize);
pub type WaveIdFn = unsafe extern "C" fn(*mut c_void, u32);

/// Layout must match `WcePlatform` in include/wince.h field for field.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WcePlatform {
    pub user: *mut c_void,
    pub log: Option<LogFn>,
    pub now_ms: Option<ClockFn>,
    pub wall_ms: Option<ClockFn>,
    pub tz_offset_min: Option<TzFn>,
    pub fs_stat: Option<PathOutFn>,
    pub fs_list: Option<PathBufFn>,
    pub fs_open: Option<OpenFn>,
    pub fs_read: Option<ReadFn>,
    pub fs_write: Option<WriteFn>,
    pub fs_size: Option<SizeFn>,
    pub fs_truncate: Option<TruncateFn>,
    pub fs_flush: Option<FdFn>,
    pub fs_close: Option<FdFn>,
    pub fs_mkdir: Option<PathFn>,
    pub fs_remove: Option<PathFn>,
    pub fs_rmdir: Option<PathFn>,
    pub fs_rename: Option<RenameFn>,
    pub fs_set_times: Option<SetTimesFn>,
    pub storage_get: Option<StorageGetFn>,
    pub storage_set: Option<StorageSetFn>,
    pub present: Option<PresentFn>,
    pub audio_play: Option<AudioPlayFn>,
    pub audio_stop: Option<AudioStopFn>,
    pub audio_volume: Option<AudioVolumeFn>,
    pub font_metrics: Option<FontMetricsFn>,
    pub font_glyph: Option<FontGlyphFn>,
    pub emit: Option<EmitFn>,
    // Appended after emit (older embedders that zero-initialise the struct get no streamed audio).
    pub wave_open: Option<WaveOpenFn>,
    pub wave_write: Option<WaveWriteFn>,
    pub wave_reset: Option<WaveIdFn>,
    pub wave_close: Option<WaveIdFn>,
}

/// `Platform` over a copied `WcePlatform`. The embedder guarantees `user` stays valid and that the callbacks honour
/// the buffer sizes they are given (wince.h).
pub struct CPlatform {
    t: WcePlatform,
    /// Fallback clock origin when `now_ms` is NULL.
    /// Set on first use only: `Instant::now` panics on wasm32-unknown-unknown, where `now_ms` is always provided.
    start: Option<std::time::Instant>,
}

fn s(p: &str) -> (*const c_char, usize) {
    (p.as_ptr() as *const c_char, p.len())
}

fn fd_arg(fd: u32) -> Option<i32> {
    i32::try_from(fd).ok()
}

impl CPlatform {
    pub fn new(t: WcePlatform) -> CPlatform {
        CPlatform { t, start: None }
    }
}

impl Platform for CPlatform {
    fn log(&mut self, level: LogLevel, source: &str, msg: &str) {
        if let Some(f) = self.t.log {
            let ((sp, sl), (mp, ml)) = (s(source), s(msg));
            unsafe { f(self.t.user, level as i32, sp, sl, mp, ml) }
        }
    }
    fn now_ms(&mut self) -> f64 {
        match self.t.now_ms {
            Some(f) => unsafe { f(self.t.user) },
            None => self.start.get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0,
        }
    }
    fn wall_ms(&mut self) -> f64 {
        match self.t.wall_ms {
            Some(f) => unsafe { f(self.t.user) },
            None => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |d| d.as_secs_f64() * 1000.0),
        }
    }
    fn tz_offset_min(&mut self) -> i32 {
        self.t.tz_offset_min.map_or(0, |f| unsafe { f(self.t.user) })
    }
    fn fs_stat(&mut self, mount: u32, rel: &str) -> Option<HostStat> {
        let f = self.t.fs_stat?;
        // u64 storage keeps the struct 8-aligned.
        let mut buf = [0u64; STAT_BYTES / 8];
        let (p, l) = s(rel);
        let r = unsafe { f(self.t.user, mount, p, l, buf.as_mut_ptr() as *mut u8) };
        if r != 1 {
            return None;
        }
        let mut b = [0u8; STAT_BYTES];
        for (i, w) in buf.iter().enumerate() {
            b[i * 8..i * 8 + 8].copy_from_slice(&w.to_ne_bytes());
        }
        Some(codec::unpack_stat(&b))
    }
    fn fs_list(&mut self, mount: u32, rel: &str) -> Option<Vec<HostDirEntry>> {
        let f = self.t.fs_list?;
        let (p, l) = s(rel);
        let user = self.t.user;
        let json = codec::call_needed(INITIAL_LIST_CAP, |buf| unsafe { f(user, mount, p, l, buf.as_mut_ptr(), buf.len()) as i64 })?;
        codec::parse_host_list(&json)
    }
    fn fs_open(&mut self, mount: u32, rel: &str, mode: OpenMode) -> Option<u32> {
        let f = self.t.fs_open?;
        let flags = (mode.write as u32 * OPEN_WRITE) | (mode.create as u32 * OPEN_CREATE) | (mode.truncate as u32 * OPEN_TRUNCATE);
        let (p, l) = s(rel);
        let fd = unsafe { f(self.t.user, mount, p, l, flags) };
        u32::try_from(fd).ok()
    }
    fn fs_read(&mut self, fd: u32, pos: u64, buf: &mut [u8]) -> usize {
        let (Some(f), Some(fd)) = (self.t.fs_read, fd_arg(fd)) else { return 0 };
        let mut done = 0usize;
        while done < buf.len() {
            let chunk = (buf.len() - done).min(MAX_IO_CHUNK);
            let at = pos.saturating_add(done as u64) as f64;
            let r = unsafe { f(self.t.user, fd, at, buf[done..].as_mut_ptr(), chunk) };
            let n = usize::try_from(r).unwrap_or(0).min(chunk);
            done += n;
            if n < chunk {
                break;
            }
        }
        done
    }
    fn fs_write(&mut self, fd: u32, pos: u64, data: &[u8]) -> usize {
        let (Some(f), Some(fd)) = (self.t.fs_write, fd_arg(fd)) else { return 0 };
        let mut done = 0usize;
        while done < data.len() {
            let chunk = (data.len() - done).min(MAX_IO_CHUNK);
            let at = pos.saturating_add(done as u64) as f64;
            let r = unsafe { f(self.t.user, fd, at, data[done..].as_ptr(), chunk) };
            let n = usize::try_from(r).unwrap_or(0).min(chunk);
            done += n;
            if n < chunk {
                break;
            }
        }
        done
    }
    fn fs_size(&mut self, fd: u32) -> u64 {
        match (self.t.fs_size, fd_arg(fd)) {
            (Some(f), Some(fd)) => codec::f64_to_u64(unsafe { f(self.t.user, fd) }),
            _ => 0,
        }
    }
    fn fs_truncate(&mut self, fd: u32, len: u64) -> bool {
        match (self.t.fs_truncate, fd_arg(fd)) {
            (Some(f), Some(fd)) => unsafe { f(self.t.user, fd, len as f64) == 1 },
            _ => false,
        }
    }
    fn fs_flush(&mut self, fd: u32) {
        if let (Some(f), Some(fd)) = (self.t.fs_flush, fd_arg(fd)) {
            unsafe { f(self.t.user, fd) }
        }
    }
    fn fs_close(&mut self, fd: u32) {
        if let (Some(f), Some(fd)) = (self.t.fs_close, fd_arg(fd)) {
            unsafe { f(self.t.user, fd) }
        }
    }
    fn fs_mkdir(&mut self, mount: u32, rel: &str) -> bool {
        self.path_op(self.t.fs_mkdir, mount, rel)
    }
    fn fs_remove(&mut self, mount: u32, rel: &str) -> bool {
        self.path_op(self.t.fs_remove, mount, rel)
    }
    fn fs_rmdir(&mut self, mount: u32, rel: &str) -> bool {
        self.path_op(self.t.fs_rmdir, mount, rel)
    }
    fn fs_rename(&mut self, mount: u32, from: &str, to: &str) -> bool {
        let Some(f) = self.t.fs_rename else { return false };
        let ((fp, fl), (tp, tl)) = (s(from), s(to));
        unsafe { f(self.t.user, mount, fp, fl, tp, tl) == 1 }
    }
    fn fs_set_times(&mut self, mount: u32, rel: &str, c: Option<f64>, a: Option<f64>, m: Option<f64>) -> bool {
        let Some(f) = self.t.fs_set_times else { return false };
        let (p, l) = s(rel);
        unsafe { f(self.t.user, mount, p, l, c.unwrap_or(f64::NAN), a.unwrap_or(f64::NAN), m.unwrap_or(f64::NAN)) == 1 }
    }
    fn storage_get(&mut self, key: &str) -> Option<Vec<u8>> {
        let f = self.t.storage_get?;
        let (p, l) = s(key);
        let user = self.t.user;
        codec::call_needed(INITIAL_STORAGE_CAP, |buf| unsafe { f(user, p, l, buf.as_mut_ptr(), buf.len()) as i64 })
    }
    fn storage_set(&mut self, key: &str, value: &[u8]) {
        if let Some(f) = self.t.storage_set {
            let (p, l) = s(key);
            unsafe { f(self.t.user, p, l, value.as_ptr(), value.len()) }
        }
    }
    fn present(&mut self, width: u32, height: u32, rgba: &[u8], d: (i32, i32, i32, i32)) {
        if let Some(f) = self.t.present {
            unsafe { f(self.t.user, width, height, rgba.as_ptr(), rgba.len(), d.0, d.1, d.2, d.3) }
        }
    }
    fn audio_play(&mut self, id: u32, wav: &[u8], looping: bool) {
        if let Some(f) = self.t.audio_play {
            unsafe { f(self.t.user, id, wav.as_ptr(), wav.len(), looping as i32) }
        }
    }
    fn audio_stop(&mut self, id: Option<u32>) {
        if let Some(f) = self.t.audio_stop {
            // Ids beyond i32::MAX cannot be expressed; they never come from the HLE in practice.
            let id = id.map_or(AUDIO_STOP_ALL, |v| i32::try_from(v).unwrap_or(AUDIO_STOP_ALL));
            unsafe { f(self.t.user, id) }
        }
    }
    fn audio_volume(&mut self, volume: u32) {
        if let Some(f) = self.t.audio_volume {
            unsafe { f(self.t.user, volume) }
        }
    }
    fn font_metrics(&mut self, font: &FontSpec) -> FontMetrics {
        let Some(f) = self.t.font_metrics else { return fallback_metrics(font) };
        let mut out = [0i32; METRICS_WORDS];
        let (p, l) = s(&font.face);
        unsafe { f(self.t.user, p, l, font.height, font.weight, font.italic as i32, out.as_mut_ptr()) };
        codec::decode_metrics(&out)
    }
    fn font_glyph(&mut self, font: &FontSpec, ch: char) -> Option<Glyph> {
        let f = self.t.font_glyph?;
        let (p, l) = s(&font.face);
        let user = self.t.user;
        let h = font.height.clamp(1, 256) as u32;
        let cap = codec::glyph_needed(h * 2, h * 2).unwrap_or(GLYPH_HEADER_BYTES);
        let (height, weight, italic) = (font.height, font.weight, font.italic as i32);
        let buf = codec::call_needed(cap, |buf| unsafe {
            f(user, p, l, height, weight, italic, ch as u32, buf.as_mut_ptr(), buf.len()) as i64
        })?;
        codec::decode_glyph(&buf)
    }
    fn emit(&mut self, event: HostEvent) {
        if let Some(f) = self.t.emit {
            let j = codec::event_json(&event);
            let (p, l) = s(&j);
            unsafe { f(self.t.user, p, l) }
        }
    }
    fn wave_open(&mut self, id: u32, channels: u32, rate: u32) {
        if let Some(f) = self.t.wave_open {
            unsafe { f(self.t.user, id, channels, rate) }
        }
    }
    fn wave_write(&mut self, id: u32, pcm: &[u8]) {
        if let Some(f) = self.t.wave_write {
            unsafe { f(self.t.user, id, pcm.as_ptr(), pcm.len()) }
        }
    }
    fn wave_reset(&mut self, id: u32) {
        if let Some(f) = self.t.wave_reset {
            unsafe { f(self.t.user, id) }
        }
    }
    fn wave_close(&mut self, id: u32) {
        if let Some(f) = self.t.wave_close {
            unsafe { f(self.t.user, id) }
        }
    }
}

impl CPlatform {
    fn path_op(&mut self, f: Option<PathFn>, mount: u32, rel: &str) -> bool {
        let Some(f) = f else { return false };
        let (p, l) = s(rel);
        unsafe { f(self.t.user, mount, p, l) == 1 }
    }
}

/// Metrics used when the host has no font_metrics callback: a plausible cell split (4/5 ascent).
pub fn fallback_metrics(font: &FontSpec) -> FontMetrics {
    let h = font.height.max(1);
    FontMetrics { ascent: h * 4 / 5, descent: h - h * 4 / 5, internal_leading: 0, avg_char_width: (h / 2).max(1), max_char_width: h }
}
