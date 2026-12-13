//! `NativePlatform`: wince_hle::Platform over std::fs, std clocks, a JSON key/value file, fontdue and PNG frame
//! dumps. What the main loop needs for its summary is recorded in `Shared`.

use crate::fonts::Fonts;
use crate::frames::write_png;
use crate::hostfs::HostFs;
use crate::storage::Storage;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use wince_hle::platform::*;

/// Recorded by the platform, read by the main loop.
#[derive(Default)]
pub struct Shared {
    pub presents: u32,
    /// Latest frame: (width, height, RGBA).
    pub frame: Option<(u32, u32, Vec<u8>)>,
    pub frames_written: u32,
    pub last_state: Option<(ProcessState, String)>,
    pub crashes: Vec<HostEvent>,
    /// (mips, frames, api_calls) of the last Stats event.
    pub last_stats: Option<(f64, u32, u32)>,
    pub log_counts: [u32; 4],
    pub sounds: u32,
}

pub struct NativePlatform {
    pub shared: Rc<RefCell<Shared>>,
    pub fs: HostFs,
    start: Instant,
    tz_min: i32,
    storage: Storage,
    fonts: Fonts,
    frames_dir: Option<PathBuf>,
    frame_every: u32,
    min_log_level: u8,
}

impl NativePlatform {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        start: Instant,
        tz_min: i32,
        storage: Storage,
        fonts: Fonts,
        frames_dir: Option<PathBuf>,
        frame_every: u32,
        min_log_level: u8,
    ) -> NativePlatform {
        NativePlatform {
            shared: Rc::default(),
            fs: HostFs::default(),
            start,
            tz_min,
            storage,
            fonts,
            frames_dir,
            frame_every,
            min_log_level,
        }
    }
}

fn level_name(l: LogLevel) -> &'static str {
    match l {
        LogLevel::Debug => "debug",
        LogLevel::Info => "info",
        LogLevel::Warn => "warn",
        LogLevel::Error => "error",
    }
}

pub fn state_name(s: ProcessState) -> &'static str {
    match s {
        ProcessState::Idle => "idle",
        ProcessState::Running => "running",
        ProcessState::Exited => "exited",
        ProcessState::Crashed => "crashed",
    }
}

impl Platform for NativePlatform {
    fn log(&mut self, level: LogLevel, source: &str, msg: &str) {
        self.shared.borrow_mut().log_counts[level as usize] += 1;
        if level as u8 >= self.min_log_level {
            eprintln!("[{}] {source}: {msg}", level_name(level));
        }
    }
    fn now_ms(&mut self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }
    fn wall_ms(&mut self) -> f64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
    }
    fn tz_offset_min(&mut self) -> i32 {
        self.tz_min
    }
    fn fs_stat(&mut self, mount: u32, rel: &str) -> Option<HostStat> {
        self.fs.stat(mount, rel)
    }
    fn fs_list(&mut self, mount: u32, rel: &str) -> Option<Vec<HostDirEntry>> {
        self.fs.list(mount, rel)
    }
    fn fs_open(&mut self, mount: u32, rel: &str, mode: OpenMode) -> Option<u32> {
        self.fs.open(mount, rel, mode)
    }
    fn fs_read(&mut self, fd: u32, pos: u64, buf: &mut [u8]) -> usize {
        self.fs.read(fd, pos, buf)
    }
    fn fs_write(&mut self, fd: u32, pos: u64, data: &[u8]) -> usize {
        self.fs.write(fd, pos, data)
    }
    fn fs_size(&mut self, fd: u32) -> u64 {
        self.fs.size(fd)
    }
    fn fs_truncate(&mut self, fd: u32, len: u64) -> bool {
        self.fs.truncate(fd, len)
    }
    fn fs_flush(&mut self, fd: u32) {
        self.fs.flush(fd)
    }
    fn fs_close(&mut self, fd: u32) {
        self.fs.close(fd)
    }
    fn fs_mkdir(&mut self, mount: u32, rel: &str) -> bool {
        self.fs.mkdir(mount, rel)
    }
    fn fs_remove(&mut self, mount: u32, rel: &str) -> bool {
        self.fs.remove(mount, rel)
    }
    fn fs_rmdir(&mut self, mount: u32, rel: &str) -> bool {
        self.fs.rmdir(mount, rel)
    }
    fn fs_rename(&mut self, mount: u32, from: &str, to: &str) -> bool {
        self.fs.rename(mount, from, to)
    }
    fn fs_set_times(&mut self, mount: u32, rel: &str, c: Option<f64>, a: Option<f64>, m: Option<f64>) -> bool {
        self.fs.set_times(mount, rel, c, a, m)
    }
    fn storage_get(&mut self, key: &str) -> Option<Vec<u8>> {
        self.storage.get(key)
    }
    fn storage_set(&mut self, key: &str, value: &[u8]) {
        self.storage.set(key, value)
    }
    fn present(&mut self, width: u32, height: u32, rgba: &[u8], _dirty: (i32, i32, i32, i32)) {
        let mut s = self.shared.borrow_mut();
        s.presents += 1;
        let n = s.presents;
        match &mut s.frame {
            Some((w, h, buf)) if *w == width && *h == height && buf.len() == rgba.len() => buf.copy_from_slice(rgba),
            slot => *slot = Some((width, height, rgba.to_vec())),
        }
        if let Some(dir) = &self.frames_dir
            && self.frame_every > 0 && n.is_multiple_of(self.frame_every) {
                let path = dir.join(format!("frame_{n:06}.png"));
                match write_png(&path, width, height, rgba) {
                    Ok(()) => s.frames_written += 1,
                    Err(e) => eprintln!("[warn] frames: {}: {e}", path.display()),
                }
            }
    }
    fn audio_play(&mut self, id: u32, wav: &[u8], looping: bool) {
        self.shared.borrow_mut().sounds += 1;
        eprintln!("[info] audio: play id={id} bytes={} loop={looping} (not played)", wav.len());
    }
    fn audio_stop(&mut self, id: Option<u32>) {
        match id {
            Some(id) => eprintln!("[info] audio: stop id={id}"),
            None => eprintln!("[info] audio: stop all"),
        }
    }
    fn audio_volume(&mut self, volume: u32) {
        eprintln!("[info] audio: volume L={:#06x} R={:#06x}", volume & 0xFFFF, volume >> 16);
    }
    fn wave_open(&mut self, id: u32, channels: u32, rate: u32) {
        eprintln!("[info] audio: waveOut stream {id} opened ({channels} ch, {rate} Hz; not played)");
    }
    fn wave_close(&mut self, id: u32) {
        eprintln!("[info] audio: waveOut stream {id} closed");
    }
    fn font_metrics(&mut self, font: &FontSpec) -> FontMetrics {
        self.fonts.metrics(font)
    }
    fn font_glyph(&mut self, font: &FontSpec, ch: char) -> Option<Glyph> {
        self.fonts.glyph(font, ch)
    }
    fn emit(&mut self, event: HostEvent) {
        let mut s = self.shared.borrow_mut();
        match &event {
            HostEvent::State { state, detail } => {
                eprintln!("[event] state {} {detail}", state_name(*state));
                s.last_state = Some((*state, detail.clone()));
            }
            HostEvent::Crash { reason, pc, .. } => {
                eprintln!("[event] crash at {pc:#010x}: {reason}");
                s.crashes.push(event.clone());
            }
            HostEvent::Stats { mips, frames, api_calls } => {
                s.last_stats = Some((*mips, *frames, *api_calls));
            }
        }
    }
}
