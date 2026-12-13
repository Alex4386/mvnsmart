//! Host ABI constants (ARCHITECTURE.md "WASM ABI" and include/wince.h). Keep these in sync with wince.h and the
//! worker in wince/src/host.

/// Size of the fs_stat output struct: u32 is_dir, u32 attributes, f64 size, f64 ctime, f64 mtime, f64 atime.
pub const STAT_BYTES: usize = 40;
/// font_glyph output header: width, height, left, top, advance (i32 each), followed by width*height alpha bytes.
pub const GLYPH_HEADER_BYTES: usize = 20;
/// font_metrics output: ascent, descent, internal_leading, avg_char_width, max_char_width.
pub const METRICS_WORDS: usize = 5;

/// fs_open flags.
pub const OPEN_WRITE: u32 = 1;
pub const OPEN_CREATE: u32 = 2;
pub const OPEN_TRUNCATE: u32 = 4;

/// wce_emu_step results.
pub const STEP_BUSY: i32 = 0;
pub const STEP_IDLE: i32 = 1;
pub const STEP_EXITED: i32 = 2;
/// wce_emu_step / wce_emu_list with an invalid handle or argument.
pub const RESULT_INVALID: i32 = -1;

/// wce_emu_pointer actions.
pub const POINTER_DOWN: i32 = 0;
pub const POINTER_MOVE: i32 = 1;
pub const POINTER_UP: i32 = 2;

/// audio_stop id that stops every sound.
pub const AUDIO_STOP_ALL: i32 = -1;

/// Retries of a needed-length call whose answer keeps growing.
pub const MAX_NEEDED_RETRIES: usize = 4;
/// Largest answer a needed-length call may ask for. A bigger claim is treated as a host error instead of an
/// allocation that could abort the process (registry hives, directory listings and glyphs are far smaller).
pub const MAX_NEEDED_BYTES: usize = 256 << 20;
/// First buffer size for needed-length string/JSON calls.
pub const INITIAL_LIST_CAP: usize = 4096;
pub const INITIAL_STORAGE_CAP: usize = 4096;

/// Largest single host read/write (the callbacks return the transferred count as i32).
pub const MAX_IO_CHUNK: usize = 1 << 30;

/// wce_emu_step clamps its budget to this many ms.
pub const MAX_STEP_BUDGET_MS: f64 = 10_000.0;
