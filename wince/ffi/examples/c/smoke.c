/* C smoke test of the wince-ffi C API against the static library: creates and frees emulators with a stub
 * platform and checks the documented error behaviour. Deeper calls (mount/run/step) need the merged HLE modules.
 * Build and run: wince\ffi\examples\c\build.bat */
#include "wince.h"

#include <math.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>

typedef struct Host {
    int logs;
    int errors;
    char last[256];
} Host;

static void h_log(void *user, int32_t level, const char *src, size_t src_len, const char *msg, size_t msg_len) {
    Host *h = (Host *)user;
    size_t n = msg_len < sizeof h->last - 1 ? msg_len : sizeof h->last - 1;
    h->logs++;
    if (level == WCE_LOG_ERROR) h->errors++;
    memcpy(h->last, msg, n);
    h->last[n] = 0;
    printf("[log %d] %.*s: %.*s\n", (int)level, (int)src_len, src, (int)msg_len, msg);
}
static double h_now(void *user) { (void)user; return 0.0; }
static int32_t h_tz(void *user) { (void)user; return 540; }
static int32_t h_stat(void *user, uint32_t mount, const char *rel, size_t rel_len, uint8_t *out) {
    (void)user; (void)mount; (void)rel; (void)rel_len; (void)out;
    return 0;
}
static int32_t h_list(void *user, uint32_t mount, const char *rel, size_t rel_len, uint8_t *out, size_t cap) {
    (void)user; (void)mount; (void)rel; (void)rel_len; (void)out; (void)cap;
    return -1;
}
static void h_emit(void *user, const char *json, size_t len) { (void)user; printf("[emit] %.*s\n", (int)len, json); }

static int failures = 0;
#define CHECK(c) do { if (!(c)) { printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #c); failures++; } } while (0)

int main(void) {
    Host host;
    WcePlatform p;
    WceEmu *emu;
    memset(&host, 0, sizeof host);
    memset(&p, 0, sizeof p); /* unset callbacks = unsupported services */
    p.user = &host;
    p.log = h_log;
    p.now_ms = h_now;
    p.wall_ms = h_now;
    p.tz_offset_min = h_tz;
    p.fs_stat = h_stat;
    p.fs_list = h_list;
    p.emit = h_emit;

    CHECK(sizeof(WceStat) == 40);
    CHECK(sizeof(WceGlyphHeader) == 20);
    CHECK(sizeof(WceFontMetrics) == 20);
    CHECK(sizeof(WcePlatform) == 32 * sizeof(void *));
    /* Field order must match wince_ffi::WcePlatform (see the Rust test platform_field_offsets). */
    CHECK(offsetof(WcePlatform, log) == 1 * sizeof(void *));
    CHECK(offsetof(WcePlatform, fs_stat) == 5 * sizeof(void *));
    CHECK(offsetof(WcePlatform, fs_set_times) == 18 * sizeof(void *));
    CHECK(offsetof(WcePlatform, storage_get) == 19 * sizeof(void *));
    CHECK(offsetof(WcePlatform, present) == 21 * sizeof(void *));
    CHECK(offsetof(WcePlatform, font_glyph) == 26 * sizeof(void *));
    CHECK(offsetof(WcePlatform, emit) == 27 * sizeof(void *));
    CHECK(offsetof(WcePlatform, wave_open) == 28 * sizeof(void *));
    CHECK(offsetof(WcePlatform, wave_close) == 31 * sizeof(void *));

    /* NULL platform and bad configs are rejected without crashing. */
    CHECK(wce_emu_new(NULL, NULL) == NULL);
    CHECK(wce_emu_new(&p, "{not json") == NULL);
    CHECK(host.errors == 1);
    CHECK(wce_emu_new(&p, "{\"screenWidth\":0}") == NULL);
    CHECK(wce_emu_new(&p, "{\"registrySeed\":[{\"key\":\"K\",\"value\":\"v\",\"type\":\"REG_DWORD\",\"data\":\"x\"}]}") == NULL);
    CHECK(host.errors == 3);

    /* Default and explicit configs. */
    emu = wce_emu_new(&p, NULL);
    CHECK(emu != NULL);
    wce_emu_free(emu);
    emu = wce_emu_new(&p,
                      "{\"screenWidth\":480,\"screenHeight\":272,\"gpsPorts\":[\"COM1:\"],\"traceApi\":false,"
                      "\"registrySeed\":[{\"key\":\"HKEY_LOCAL_MACHINE\\\\SOFTWARE\\\\X\",\"value\":\"D\","
                      "\"type\":\"REG_DWORD\",\"data\":1}]}");
    CHECK(emu != NULL);
    wce_emu_free(emu);

    /* NULL handles are tolerated. */
    wce_emu_free(NULL);
    CHECK(wce_emu_step(NULL, 16.0) == WCE_INVALID);
    CHECK(wce_emu_list(NULL, "\\", NULL, 0) == WCE_INVALID);
    CHECK(wce_emu_run(NULL, "\\x.exe", NULL) == 0);
    CHECK(wce_emu_mount(NULL, "\\Storage Card", 0) == 0);
    CHECK(isinf(wce_emu_next_wake(NULL)));
    wce_emu_pointer(NULL, WCE_POINTER_DOWN, 1, 2);
    wce_emu_key(NULL, 1, 0x41, 'a');
    wce_emu_push_gps(NULL, (const uint8_t *)"$GP", 3);
    wce_emu_stop(NULL);

    if (failures) {
        printf("smoke: %d failure(s)\n", failures);
        return 1;
    }
    printf("smoke: OK\n");
    return 0;
}
