//! Host services the emulator needs. Everything is synchronous.
//!
//! Implementations:
//! - `wince-ffi` (C callbacks, `WcePlatform`), for native embedders.
//! - `wince-ffi` on wasm32 (wasm imports from module "wce_host"), implemented by the browser worker in `wince/src/host`.
//! - `wince-runner` (std::fs, fontdue, PNG dumps), for headless runs and tests.
//! - `crate::testing::FakePlatform` (in-memory), for unit tests.

/// Severity of a log line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Debug = 0,
    Info = 1,
    Warn = 2,
    Error = 3,
}

/// Metadata of a host file or directory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostStat {
    pub is_dir: bool,
    pub size: u64,
    /// FILE_ATTRIBUTE_* bits the host wants to report (e.g. read-only). The VFS adds directory/archive bits itself.
    pub attributes: u32,
    /// ms since the Unix epoch.
    pub ctime_ms: f64,
    pub mtime_ms: f64,
    pub atime_ms: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostDirEntry {
    pub name: String,
    pub stat: HostStat,
}

/// How to open a host file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenMode {
    pub write: bool,
    /// Create the file if it does not exist.
    pub create: bool,
    /// Truncate to zero length on open.
    pub truncate: bool,
}

/// An alpha-only glyph bitmap from the host font rasteriser.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Glyph {
    pub width: u32,
    pub height: u32,
    /// Coverage 0..=255, row-major, `width * height` bytes.
    pub alpha: Vec<u8>,
    /// Pen offset from the origin (left of the cell, top of the cell) to the bitmap's top-left.
    pub left: i32,
    pub top: i32,
    /// Horizontal advance in pixels.
    pub advance: i32,
}

/// The font a glyph is requested for. `height` is the cell height in pixels (positive).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontSpec {
    pub face: String,
    pub height: i32,
    pub weight: i32,
    pub italic: bool,
}

/// Font-wide metrics in pixels for a FontSpec.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FontMetrics {
    pub ascent: i32,
    pub descent: i32,
    pub internal_leading: i32,
    pub avg_char_width: i32,
    pub max_char_width: i32,
}

/// Notifications for the host UI.
#[derive(Clone, Debug, PartialEq)]
pub enum HostEvent {
    /// The process started, exited or crashed. `detail` is human-readable.
    State { state: ProcessState, detail: String },
    /// A crash report.
    Crash { reason: String, pc: u32, regs: [u32; 17], backtrace: Vec<String> },
    /// Periodic statistics.
    Stats { mips: f64, frames: u32, api_calls: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessState {
    Idle,
    Running,
    Exited,
    Crashed,
}

/// Host services. A `mount` is an opaque id the embedder chose when it called `Emu::mount`.
/// Relative paths use '/' separators and no leading slash; "" is the mount root.
pub trait Platform {
    fn log(&mut self, level: LogLevel, source: &str, msg: &str);

    /// Monotonic milliseconds (any origin).
    fn now_ms(&mut self) -> f64;
    /// Wall clock, ms since the Unix epoch (UTC).
    fn wall_ms(&mut self) -> f64;
    /// Local time offset from UTC in minutes (e.g. +540 for Korea).
    fn tz_offset_min(&mut self) -> i32;

    // ── Files on host mounts ──
    fn fs_stat(&mut self, mount: u32, rel: &str) -> Option<HostStat>;
    fn fs_list(&mut self, mount: u32, rel: &str) -> Option<Vec<HostDirEntry>>;
    /// Returns a host file descriptor, unique while open.
    fn fs_open(&mut self, mount: u32, rel: &str, mode: OpenMode) -> Option<u32>;
    /// Reads at an absolute position. Returns bytes read; 0 at end of file.
    fn fs_read(&mut self, fd: u32, pos: u64, buf: &mut [u8]) -> usize;
    fn fs_write(&mut self, fd: u32, pos: u64, data: &[u8]) -> usize;
    fn fs_size(&mut self, fd: u32) -> u64;
    fn fs_truncate(&mut self, fd: u32, len: u64) -> bool;
    fn fs_flush(&mut self, fd: u32);
    fn fs_close(&mut self, fd: u32);
    fn fs_mkdir(&mut self, mount: u32, rel: &str) -> bool;
    fn fs_remove(&mut self, mount: u32, rel: &str) -> bool;
    fn fs_rmdir(&mut self, mount: u32, rel: &str) -> bool;
    fn fs_rename(&mut self, mount: u32, from: &str, to: &str) -> bool;
    /// Optional: may return false if unsupported.
    fn fs_set_times(&mut self, mount: u32, rel: &str, ctime_ms: Option<f64>, atime_ms: Option<f64>, mtime_ms: Option<f64>) -> bool;

    // ── Small persistent key/value store (registry hive, settings). ──
    fn storage_get(&mut self, key: &str) -> Option<Vec<u8>>;
    fn storage_set(&mut self, key: &str, value: &[u8]);

    // ── Display ──
    /// Shows the screen. `rgba` is width*height*4 bytes, top-down. `dirty` is (left, top, right, bottom); pixels
    /// outside it are unchanged since the last call.
    fn present(&mut self, width: u32, height: u32, rgba: &[u8], dirty: (i32, i32, i32, i32));

    // ── Audio ──
    fn audio_play(&mut self, id: u32, wav: &[u8], looping: bool);
    /// None stops every sound.
    fn audio_stop(&mut self, id: Option<u32>);
    /// CE waveOut volume: low word left, high word right, 0..=0xFFFF each.
    fn audio_volume(&mut self, volume: u32);

    // ── Streamed audio (waveOut) ──
    // A stream plays interleaved signed 16-bit little-endian PCM, `channels` (1 or 2) at `rate` Hz. The emulator keeps
    // time itself (a buffer counts as played once its duration has passed), so the host only has to play what it is
    // given back to back. The defaults play nothing.
    /// Opens stream `id`.
    fn wave_open(&mut self, _id: u32, _channels: u32, _rate: u32) {}
    /// Appends samples, to start right after what the stream was given before (or at once, if it ran dry).
    fn wave_write(&mut self, _id: u32, _pcm: &[u8]) {}
    /// Drops everything the stream has queued or is playing (pause, reset, break loop).
    fn wave_reset(&mut self, _id: u32) {}
    fn wave_close(&mut self, _id: u32) {}

    // ── Text ──
    fn font_metrics(&mut self, font: &FontSpec) -> FontMetrics;
    /// Rasterises one character. None if the host cannot draw it (the caller draws a box).
    fn font_glyph(&mut self, font: &FontSpec, ch: char) -> Option<Glyph>;

    // ── UI notifications ──
    fn emit(&mut self, event: HostEvent);
}
