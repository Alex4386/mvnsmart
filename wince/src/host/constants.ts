/** Constants of the emulator worker and the "wce_host" import ABI (see wince/ARCHITECTURE.md "WASM ABI"). */

/** Import module name the wasm expects. */
export const HOST_MODULE = 'wce_host';

/** fs_open flags. */
export const OPEN_WRITE = 1;
export const OPEN_CREATE = 2;
export const OPEN_TRUNCATE = 4;

/** Size of the fs_stat record: u32 is_dir, u32 attributes, f64 size, f64 ctime, f64 mtime, f64 atime. */
export const STAT_SIZE = 40;
/** font_metrics writes 5 i32: ascent, descent, internal_leading, avg_char_width, max_char_width. */
export const METRICS_SIZE = 20;
/** font_glyph header: 5 i32 (width, height, left, top, advance), then width*height alpha bytes. */
export const GLYPH_HEADER_SIZE = 20;

/** Return value of needed-length calls when the object does not exist, and of fs_open on failure. */
export const RESULT_MISSING = -1;

/** wce_emu_step results. */
export const STEP_BUSY = 0;
export const STEP_IDLE = 1;
export const STEP_EXITED = 2;
/** Time budget for one wce_emu_step call, ms. */
export const STEP_BUDGET_MS = 8;
/** Longest stretch of back-to-back steps before the worker yields to its event loop, ms. */
export const SLICE_MS = 16;

/** wce_emu_pointer actions. */
export const POINTER_DOWN = 0;
export const POINTER_MOVE = 1;
export const POINTER_UP = 2;

/** Log levels of the log import. */
export const LOG_LEVEL_NAMES = ['debug', 'info', 'warn', 'error'] as const;

/** How often the worker posts stats and syncs overlays, ms. */
export const STATS_INTERVAL_MS = 1000;
/** Logs are batched and posted at most this often, ms. */
export const LOG_FLUSH_MS = 50;
/** Log lines kept in one batch before older ones are dropped (with a note). */
export const LOG_BATCH_MAX = 2000;

/** Initial capacity for wce_emu_list output. */
export const LIST_INITIAL_CAP = 64 * 1024;
/** Calls of a needed-length export before giving up (its answer keeps growing). */
export const NEEDED_MAX_ATTEMPTS = 8;

/** Base-layer read cache: block size, and the most bytes kept (FileReaderSync costs a round trip per call). */
export const READ_CACHE_BLOCK = 64 * 1024;
export const READ_CACHE_MAX_BYTES = 32 * 1024 * 1024;
/** Reads longer than this many blocks bypass the cache (bulk reads gain nothing from it). */
export const READ_CACHE_MAX_SPAN_BLOCKS = 4;

/** Remote (HTTP Range) zip entries: block size of stored-entry reads, and the most inflated bytes kept for deflated ones. */
export const REMOTE_BLOCK = 256 * 1024;
export const REMOTE_INFLATE_CACHE_MAX_BYTES = 64 * 1024 * 1024;
/** Bytes read at a local file header to find the entry data (30-byte header + name + extra, usually small). */
export const REMOTE_LOCAL_HEADER_PROBE = 1024;
/** Zip local file header (APPNOTE 4.3.7): signature, fixed size, offsets of the name and extra field lengths. */
export const ZIP_LOCAL_SIG = 0x04034b50;
export const ZIP_LOCAL_HEADER_SIZE = 30;
export const ZIP_LOCAL_NAME_LEN_OFFSET = 26;
export const ZIP_LOCAL_EXTRA_LEN_OFFSET = 28;
export const ZIP_METHOD_STORED = 0;
export const ZIP_METHOD_DEFLATE = 8;
/** HTTP statuses of a Range response. */
export const HTTP_OK = 200;
export const HTTP_PARTIAL_CONTENT = 206;

/** OPFS layout: <root>/wince-overlays/<key>/{meta.json,data.bin}; <root>/wince-storage/<key>. */
export const OPFS_OVERLAY_DIR = 'wince-overlays';
export const OPFS_STORAGE_DIR = 'wince-storage';
export const OVERLAY_META_FILE = 'meta.json';
export const OVERLAY_DATA_FILE = 'data.bin';
/** Attempts to open a sync access handle (a previous worker may still hold the lock briefly). */
export const OPFS_LOCK_RETRIES = 5;
export const OPFS_LOCK_RETRY_MS = 200;

/** Overlay data allocation: smallest extent, and the chunk size used to copy data between extents/layers. */
export const OVERLAY_MIN_EXTENT = 4096;
export const COPY_CHUNK = 1024 * 1024;
export const OVERLAY_META_VERSION = 1;

/** Font rasterisation: measuring size, padding around glyphs, and the glyph cache cap. */
export const FONT_MEASURE_PX = 100;
export const GLYPH_PAD = 4;
export const GLYPH_CACHE_MAX = 20000;
/** FW_NORMAL from wingdi.h: weight used when the request says FW_DONTCARE (0). */
export const FW_NORMAL = 400;
export const FW_MAX = 1000;
/** Ascent/descent fractions of the em used when the browser has no fontBoundingBox metrics. */
export const FALLBACK_ASCENT_EM = 0.9;
export const FALLBACK_DESCENT_EM = 0.25;

/** Fonts with Hangul for every stack. */
export const KOREAN_FALLBACKS = ['"Malgun Gothic"', '"Apple SD Gothic Neo"', '"Noto Sans KR"'];
