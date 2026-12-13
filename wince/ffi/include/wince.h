/*
 * wince.h - C API of wince-ffi, the embeddable Windows CE 5.0 (ARM) userland emulator.
 *
 * Link against wince_ffi (static: wince_ffi.lib / libwince_ffi.a, dynamic: wince_ffi.dll / .so / .dylib).
 * On Windows a static link also needs the system libraries Rust's std uses (see
 * `cargo rustc -p wince-ffi --crate-type staticlib -- --print native-static-libs`):
 *   kernel32.lib ntdll.lib userenv.lib ws2_32.lib dbghelp.lib synchronization.lib
 *
 * Threading: an emulator is single-threaded. Call every function for one WceEmu from one thread at a time. All
 * WcePlatform callbacks run synchronously on the thread that called into the emulator.
 *
 * Re-entrancy: a callback may call wce_emu_* for a different emulator. For the emulator that is running the callback,
 * every call fails as if the handle were invalid (returns 0 / WCE_INVALID / +infinity, or does nothing), except
 * wce_emu_free, which is deferred until the running call returns. Queue input or GPS data and deliver it after the
 * call instead.
 *
 * Strings passed to wce_emu_* are NUL-terminated UTF-8. Strings passed to callbacks are UTF-8 (ptr, len) pairs that
 * are NOT NUL-terminated.
 *
 * "Needed-length" protocol: a callback that fills a caller buffer (fs_list, storage_get, font_glyph) returns the
 * number of bytes the complete answer needs, and copies it only if that fits in `cap`. When the result exceeds
 * `cap`, the emulator grows its buffer and calls again. -1 means "missing / none".
 *
 * Errors never unwind across this boundary. Invalid handles and arguments make a function fail (see each one).
 * Note: the library is built with panic=abort; an internal emulator bug aborts the process.
 */
#ifndef WINCE_H
#define WINCE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* -- Constants -------------------------------------------------------------------------------------------- */

/* WcePlatform.log levels */
#define WCE_LOG_DEBUG 0
#define WCE_LOG_INFO 1
#define WCE_LOG_WARN 2
#define WCE_LOG_ERROR 3

/* WcePlatform.fs_open flags */
#define WCE_OPEN_WRITE 1    /* open for writing too */
#define WCE_OPEN_CREATE 2   /* create if missing */
#define WCE_OPEN_TRUNCATE 4 /* truncate to 0 bytes */

/* wce_emu_step results */
#define WCE_STEP_BUSY 0   /* more work is ready: call wce_emu_step again soon */
#define WCE_STEP_IDLE 1   /* all threads blocked: call again after input/GPS data or at wce_emu_next_wake() */
#define WCE_STEP_EXITED 2 /* the process ended (or none is running) */
#define WCE_INVALID (-1)  /* bad handle or argument */

/* wce_emu_pointer actions */
#define WCE_POINTER_DOWN 0
#define WCE_POINTER_MOVE 1
#define WCE_POINTER_UP 2

/* audio_stop id meaning "every sound" */
#define WCE_AUDIO_ALL (-1)

/* Output of fs_stat: 40 bytes, 8-aligned, little-endian. Times are ms since the Unix epoch (UTC). */
typedef struct WceStat {
    uint32_t is_dir;
    uint32_t attributes; /* FILE_ATTRIBUTE_* bits the host wants to report (e.g. read-only); may be 0 */
    double size;
    double ctime;
    double mtime;
    double atime;
} WceStat;

/* Header of a font_glyph answer, followed by width*height alpha bytes (0..255 coverage, row-major). */
typedef struct WceGlyphHeader {
    int32_t width;
    int32_t height;
    int32_t left;    /* pen offset from the cell's left edge to the bitmap's left */
    int32_t top;     /* offset from the cell's top edge to the bitmap's top */
    int32_t advance; /* horizontal advance in pixels */
} WceGlyphHeader;

/* Output of font_metrics: 5 int32 values in this order. */
typedef struct WceFontMetrics {
    int32_t ascent;
    int32_t descent;
    int32_t internal_leading;
    int32_t avg_char_width;
    int32_t max_char_width;
} WceFontMetrics;

/* -- Host services ------------------------------------------------------------------------------------------
 * One function pointer per wince_hle::Platform method, mirroring the "wce_host" wasm imports of
 * ARCHITECTURE.md. Every callback gets `user` first. Any pointer may be NULL: the emulator then treats the service
 * as unavailable (queries fail, notifications are dropped; now_ms/wall_ms fall back to the system clock).
 *
 * A `mount` is the id the embedder passed to wce_emu_mount. Relative paths (`rel`) use '/' separators, no leading
 * slash; "" is the mount root. File descriptors are any non-negative int32 unique while open.
 */
typedef struct WcePlatform {
    void *user;

    /* level: WCE_LOG_*; src: subsystem name ("fs", "kernel", ...). */
    void (*log)(void *user, int32_t level, const char *src, size_t src_len, const char *msg, size_t msg_len);

    double (*now_ms)(void *user);        /* monotonic ms, any origin */
    double (*wall_ms)(void *user);       /* ms since the Unix epoch, UTC */
    int32_t (*tz_offset_min)(void *user); /* local time - UTC in minutes (+540 for Korea) */

    /* 1 = found and *out (a WceStat, 40 bytes) written; 0 = missing. */
    int32_t (*fs_stat)(void *user, uint32_t mount, const char *rel, size_t rel_len, uint8_t *out);
    /* -1 = not a directory; else needed length of the UTF-8 JSON
     * [{"name":..,"isDir":..,"size":..,"attributes":..,"ctime":..,"mtime":..,"atime":..}] (only "name" is required),
     * copied to out only if it fits in cap. */
    int32_t (*fs_list)(void *user, uint32_t mount, const char *rel, size_t rel_len, uint8_t *out, size_t cap);
    /* flags: WCE_OPEN_*. Returns a descriptor >= 0, or -1. A directory must fail. */
    int32_t (*fs_open)(void *user, uint32_t mount, const char *rel, size_t rel_len, uint32_t flags);
    /* Reads/writes at absolute byte position `pos`. Returns bytes transferred (0 at end of file, <0 = error). */
    int32_t (*fs_read)(void *user, int32_t fd, double pos, uint8_t *buf, size_t len);
    int32_t (*fs_write)(void *user, int32_t fd, double pos, const uint8_t *buf, size_t len);
    double (*fs_size)(void *user, int32_t fd);
    int32_t (*fs_truncate)(void *user, int32_t fd, double len); /* 1 = ok; also extends with zeros */
    void (*fs_flush)(void *user, int32_t fd);
    void (*fs_close)(void *user, int32_t fd);
    int32_t (*fs_mkdir)(void *user, uint32_t mount, const char *rel, size_t rel_len);  /* 1 = ok */
    int32_t (*fs_remove)(void *user, uint32_t mount, const char *rel, size_t rel_len); /* file; 1 = ok */
    int32_t (*fs_rmdir)(void *user, uint32_t mount, const char *rel, size_t rel_len);  /* empty dir; 1 = ok */
    int32_t (*fs_rename)(void *user, uint32_t mount, const char *from, size_t from_len, const char *to, size_t to_len);
    /* NaN = leave unchanged. 1 = ok, 0 = failed or unsupported. */
    int32_t (*fs_set_times)(void *user, uint32_t mount, const char *rel, size_t rel_len, double ctime, double atime,
                            double mtime);

    /* Small persistent key/value store (registry hive, settings). get: -1 = missing, else needed length. */
    int32_t (*storage_get)(void *user, const char *key, size_t key_len, uint8_t *out, size_t cap);
    void (*storage_set)(void *user, const char *key, size_t key_len, const uint8_t *data, size_t len);

    /* The whole screen, RGBA top-down, width*height*4 bytes; only [left,right) x [top,bottom) changed. */
    void (*present)(void *user, uint32_t width, uint32_t height, const uint8_t *rgba, size_t rgba_len, int32_t left,
                    int32_t top, int32_t right, int32_t bottom);

    /* A complete RIFF WAVE file. */
    void (*audio_play)(void *user, uint32_t id, const uint8_t *wav, size_t wav_len, int32_t loop);
    void (*audio_stop)(void *user, int32_t id); /* WCE_AUDIO_ALL = every sound */
    void (*audio_volume)(void *user, uint32_t volume); /* CE waveOut volume: low word left, high word right */

    /* height = cell height in pixels (> 0); weight = FW_* (400 normal, 700 bold); italic 0/1. Writes 5 int32
     * (WceFontMetrics) to out. */
    void (*font_metrics)(void *user, const char *face, size_t face_len, int32_t height, int32_t weight, int32_t italic,
                         int32_t *out);
    /* ch = Unicode scalar value. -1 = cannot draw it (the emulator draws a box); else needed length
     * 20 + width*height: a WceGlyphHeader followed by the alpha bytes. */
    int32_t (*font_glyph)(void *user, const char *face, size_t face_len, int32_t height, int32_t weight,
                          int32_t italic, uint32_t ch, uint8_t *out, size_t cap);

    /* UI notifications, UTF-8 JSON:
     *   {"type":"state","state":"running|exited|crashed|idle","detail":"..."}
     *   {"type":"crash","reason":"...","pc":N,"regs":[17 numbers],"backtrace":["..."]}
     *   {"type":"stats","mips":N,"frames":N,"apiCalls":N} */
    void (*emit)(void *user, const char *json, size_t json_len);

    /* Streamed audio (waveOut). A stream plays interleaved signed 16-bit little-endian PCM, channels (1 or 2) at
     * rate Hz. The emulator keeps time itself (a buffer counts as played once its duration has passed): play what
     * arrives back to back, starting at once when the stream has run dry. NULL = no streamed audio.
     * wave_reset drops everything the stream has queued or is playing (pause, reset, break loop). */
    void (*wave_open)(void *user, uint32_t id, uint32_t channels, uint32_t rate);
    void (*wave_write)(void *user, uint32_t id, const uint8_t *pcm, size_t pcm_len);
    void (*wave_reset)(void *user, uint32_t id);
    void (*wave_close)(void *user, uint32_t id);
} WcePlatform;

/* -- Emulator ------------------------------------------------------------------------------------------------ */

typedef struct WceEmu WceEmu;

/* Creates an emulator. *platform is copied (its `user` must outlive the emulator). config_json is the
 * EmulatorConfig of protocol.ts, every field optional, NULL = defaults:
 *   {"screenWidth":480,"screenHeight":272,
 *    "registrySeed":[{"key":"HKEY_LOCAL_MACHINE\\SOFTWARE\\X","value":"Name","type":"REG_SZ|REG_DWORD|REG_BINARY|
 *                     REG_MULTI_SZ","data": string | number | "hex bytes" | [strings]}],
 *    "gpsOutputs":[{"device":"COM2:","protocol":"nmea|sirf|ubx","sentences":["RMC","GGA","GSA","GSV","VTG"]}],
 *    "gpsApi":false, "traceApi":false}
 * gpsOutputs: serial devices ("COMn:" or any stream-driver name such as "GPD0:") that carry GPS data, each in its
 * protocol; missing = every COMn: carries NMEA ("gpsPorts":["COM1:"] is the older form). gpsApi: provide
 * gpsapi.dll (GPS Intermediate Driver).
 * Returns NULL if platform is NULL or the config is invalid (the reason goes to platform->log). */
WceEmu *wce_emu_new(const WcePlatform *platform, const char *config_json);

/* Destroys the emulator. NULL is ignored. */
void wce_emu_free(WceEmu *emu);

/* Makes host mount `host_mount` visible at the CE path `ce_path` (e.g. "\\Storage Card"). 1 = ok, 0 = failed. */
int wce_emu_mount(WceEmu *emu, const char *ce_path, uint32_t host_mount);
int wce_emu_unmount(WceEmu *emu, const char *ce_path);

/* Loads the exe (CE path) and its DLLs and starts the main thread. cmdline may be NULL. 1 = started, 0 = failed
 * (the reason is logged). */
int wce_emu_run(WceEmu *emu, const char *exe_path, const char *cmdline);

/* Runs guest code for about budget_ms (clamped to 0..10000), fires timers and presents the screen.
 * Returns WCE_STEP_BUSY, WCE_STEP_IDLE, WCE_STEP_EXITED or WCE_INVALID. */
int wce_emu_step(WceEmu *emu, double budget_ms);

/* now_ms() time at which a blocked thread or timer next needs service; +infinity if none. */
double wce_emu_next_wake(WceEmu *emu);

/* Input in screen pixels. action: WCE_POINTER_*. */
void wce_emu_pointer(WceEmu *emu, int action, int x, int y);
/* down: 1 key down, 0 key up; vk: CE virtual-key code (1..255); ch: Unicode character it produces, 0 = none. */
void wce_emu_key(WceEmu *emu, int down, uint32_t vk, uint32_t ch);

/* Appends raw receiver bytes (e.g. recorded "$GPRMC,...\r\n") to every NMEA GPS output as is. */
void wce_emu_push_gps(WceEmu *emu, const uint8_t *data, size_t len);

/* Reports this second's position (call about once per second). Every GPS output encodes it in its protocol and
 * GPSID reports it. has_fix 0 = no fix (outputs still send time). time_ms: UTC ms since 1970 (NaN = now). Unknown
 * values: NaN for alt (m above MSL; NaN = 2D fix), speed (m/s), heading (degrees true), accuracy (m), and
 * satellites < 0. */
void wce_emu_set_gps_fix(WceEmu *emu, int has_fix, double time_ms, double lat, double lon, double alt, double speed,
                         double heading, double accuracy, int satellites);

/* Lists a guest directory as UTF-8 JSON [{"name":..,"isDir":..,"size":..,"mtime":..}].
 * Returns -1 if it does not exist, else the JSON length in bytes (excluding the NUL). The JSON is copied only when
 * it fits in cap, followed by a NUL when cap > length. Call with (NULL, 0) to query the size. */
int wce_emu_list(WceEmu *emu, const char *ce_path, char *out_json, size_t cap);

/* Terminates the running process. */
void wce_emu_stop(WceEmu *emu);

#ifdef __cplusplus
}
#endif

#endif /* WINCE_H */
