# wince: Windows CE userland emulator (Rust core + Rust HLE, browser and native)

## Goal

Run unmodified Windows CE 5.0 ARM applications in a browser tab, and natively through a C API.

The minimum target is `examples/app`, a Korean navigation app for the target device. That
device has an ARM920T (ARMv4T) CPU, a 320x240 (QVGA) screen and a GPS on a COM port.

What the target needs (`tools/classify-apis.mjs` builds `docs/api-ownership.md` from an import list of the app; both
are derived from its binaries and are git-ignored):
- Every PE image is machine type THUMB (0x1C2), and the code mixes ARM and Thumb.
- `App.exe` has no relocations and must load at 0x00010000. Every DLL is relocatable and prefers base 0x00100000.
- MFC (`mfcce400.dll`, `olece400.dll`) and `Runtime.dll` run as guest code. We implement `coredll.dll` (449
  functions), `commctrl.dll` (11) and `ws2.dll` (2).
- Plugin DLLs are loaded through `LoadLibraryW`/`GetProcAddressW` (`mModuleCreate`).
- Map data is memory-mapped (`CreateFileForMappingW`, `MapViewOfFile`) from files of up to 1.2 GB.
- GPS: the host reports a position fix per second; the HLE receiver model (`hle/src/gps`) encodes it for each
  configured serial device (`CreateFileW("COMn:")`, or any stream-driver name like `"GPD0:"`) as NMEA, SiRF binary
  or UBX, and gpsapi.dll (GPS Intermediate Driver, when `gpsApi` is set) reports it to GPSID clients.
- Text is Korean, so the ANSI codepage is 949.

## Crates and packages

```
wince/Cargo.toml        workspace
  core/   wince-core    ARMv4T interpreter + page table + frame allocator. Also its own C API (wce_core_*).
  hle/    wince-hle     Everything a CE process sees: loader, kernel, fs, registry, gwes (user + gdi), crt.
                        Talks to the outside world only through the `Platform` trait (hle/src/platform.rs).
  ffi/    wince-ffi     The embeddable emulator: C API wce_emu_* (include/wince.h) with a WcePlatform callback
                        table; on wasm32 the same functions are exports and Platform is implemented by imports.
  runner/ wince-runner  `wince-run`: a headless native runner (std::fs, fontdue, PNG frame dumps). Used to iterate on
                        the target app without a browser.
wince/src/              TypeScript (browser)
  host/   the emulator worker: loads wince_ffi.wasm, implements the "wce_host" imports, speaks shared/protocol.ts
  shell/  the main-thread UI: fake CE desktop, explorer, mounting, screen, input, logs, settings
  gps/    Geolocation / simulator -> position fixes (sent to the worker as 'gpsFix' messages)
  shared/protocol.ts   main thread <-> worker messages
```

The browser runs the emulator in a dedicated worker. Mounted folders arrive as `File` objects and are read with
`FileReaderSync`. Writes go to an OPFS overlay through `FileSystemSyncAccessHandle`. The worker implements the
`Platform` imports on top of those.

## HLE design rules (wince-hle)

- One `Emu` struct (`hle/src/emu.rs`) holds everything: `core`, `plat`, `cfg`, `api`, and one state struct per module.
- Module logic is **free functions over `&mut Emu`**. Module state structs hold data only. A module calls another
  only through the `pub fn`s declared in that module's `mod.rs`; those signatures are the contract.
- Guest memory: `crate::mem::*`. Faults on lazy pages go to `kernel::mapping::handle_fault`. Unrecoverable faults
  inside an HLE call set `kernel.pending_fault`, and the kernel crashes the process after the call.
- Handles: `kernel::handle_alloc(Box<dyn KernelObject>)`, `handle_get::<T>()`, `handle_close`. Objects from other
  modules (fs files, find handles, serial ports) implement `KernelObject`.
- APIs: `fn(&mut Emu, &mut ApiCall) -> ApiResult`, registered by each module's `register(&mut ApiTable)` under
  (lower-case dll with ".dll", export name). Imports by ordinal go through `api::ordinals`. Internal guest-callable
  procedures (built-in window classes) use pseudo-DLL names such as `"gwes.internal"` and get addresses from
  `loader::thunk_for`.
- Blocking: return `ApiResult::Block(WaitSpec { until, timeout_ms })`. The trap re-executes on wake with
  `retry > 0`, so implementations are idempotent until they commit. Guest callbacks:
  `kernel::call_guest(emu, addr, &args)` (synchronous, nests).
- Calling convention: arguments in R0–R3, then `[SP]`, `[SP+4]` and so on; the caller cleans the stack. Doubles take
  two words, low word first, with no even-register alignment. 64-bit results come back in R0:R1.
- **Generic emulator rule** (from the repo-root CLAUDE.md): no app-specific hacks. Implement real CE behaviour; the
  target app only exposes what is missing.
- Keep files under 500 lines. Named constants live in a `constants.rs` per module. Look values up in the CE SDK
  headers; never guess. CE struct layouts differ from desktop Win32 (e.g. `WIN32_FIND_DATAW` has `dwOID`).
- Tests: `cargo test -p wince-hle <module>`. Use `testing::fake_emu` (FakePlatform: in-memory mounts, records
  presents, sounds and events).

## Guest address space (one process)

| Range | Use |
|---|---|
| `0x00000000–0x0000FFFF` | unmapped (null guard) |
| `0x00010000–…` | main exe at its fixed base |
| `0x00200000–0x0FFFFFFF` | heap, VirtualAlloc, thread stacks, contiguous allocations (kernel) |
| `0x10000000–0x3FFFFFFF` | guest DLLs (loader, 64 KiB aligned, relocated) |
| `0x40000000–0xEFFFFFFF` | memory-mapped file views (kernel, lazily paged) |
| `0xF0000000–0xF00FFFFF` | HLE thunks, 4 bytes apart, pages flagged `PTE_TRAP` (loader) |
| `0xF0100000–0xF010FFFF` | kernel-internal trap addresses (callback return, thread exit) |
| `0xFFFFC000–0xFFFFCFFF` | KData page: `[0xFFFFC800]` = TLS array of the current thread, `[0xFFFFC808]` = thread id, `[0xFFFFC80C]` = process id |

## Core API (wince-core, used by wince-hle)

`wince_core::Core` is instance-based, with no global state.

- `Core::new()`
- `reg(i)`, `set_reg(i, v)`, `cpsr()`, `set_cpsr(v)`. r15 is the address of the next instruction.
- `run(max_insns) -> u32`: returns `EXIT_*`. Read the details with `exit_args() -> (u32, u32)`.
- `insn_count() -> u64`
- `pte(addr)`, `set_pte(addr, v)`
- `alloc_frame()`, `alloc_frames(n)` (contiguous), `free_frame(off)`, `frames_in_use()`, `host_slice(off, len) -> &mut [u8]`
- `invalidate(addr, len)`

Constants live in `wince_core::abi` (PTE_*, EXIT_*, FAULT_*, CPSR_*, ST_*). Native frames never move. The C API is
`wce_core_*` in `core/include/wince_core.h`.

## Emulator C API (wince-ffi, `ffi/include/wince.h`)

```c
typedef struct WceEmu WceEmu;
typedef struct WcePlatform { void *user; /* one function pointer per Platform method, see wince.h */ } WcePlatform;
WceEmu *wce_emu_new(const WcePlatform *p, const char *config_json);   /* config JSON = EmulatorConfig of protocol.ts */
void    wce_emu_free(WceEmu *);
int     wce_emu_mount(WceEmu *, const char *ce_path, uint32_t host_mount);
int     wce_emu_unmount(WceEmu *, const char *ce_path);
int     wce_emu_run(WceEmu *, const char *exe_path, const char *cmdline);   /* 1 = started */
int     wce_emu_step(WceEmu *, double budget_ms);                          /* 0 busy, 1 idle, 2 exited */
double  wce_emu_next_wake(WceEmu *);
void    wce_emu_pointer(WceEmu *, int action /*0 down 1 move 2 up*/, int x, int y);
void    wce_emu_key(WceEmu *, int down, uint32_t vk, uint32_t ch /*0 = none*/);
void    wce_emu_push_gps(WceEmu *, const uint8_t *data, size_t len);
void    wce_emu_set_gps_fix(WceEmu *, int has_fix, double time_ms, double lat, double lon, double alt,
                            double speed, double heading, double accuracy, int satellites);
int     wce_emu_list(WceEmu *, const char *ce_path, char *out_json, size_t cap); /* -1 missing, else bytes needed */
void    wce_emu_stop(WceEmu *);
```

## WASM ABI (wince_ffi.wasm <-> wince/src/host)

**Exports** mirror the C API. Strings and buffers are (ptr, len) in wasm memory. JS allocates them with
`wce_alloc(len) -> ptr` and releases them with `wce_free(ptr, len)`. The emulator handle is a u32.
- `wce_emu_new(cfg_ptr, cfg_len) -> emu`
- `wce_emu_mount(emu, path_ptr, path_len, mount) -> i32`
- `wce_emu_unmount(emu, path_ptr, path_len) -> i32`
- `wce_emu_run(emu, path_ptr, path_len, cmd_ptr, cmd_len) -> i32`
- `wce_emu_step(emu, budget_ms: f64) -> i32`
- `wce_emu_next_wake(emu) -> f64`
- `wce_emu_pointer(emu, action, x, y)`
- `wce_emu_key(emu, down, vk, ch)`
- `wce_emu_push_gps(emu, ptr, len)`
- `wce_emu_set_gps_fix(emu, has_fix, time_ms: f64, lat: f64, lon: f64, alt: f64, speed: f64, heading: f64, accuracy: f64, satellites)`
- `wce_emu_list(emu, path_ptr, path_len, out_ptr, out_cap) -> i32`
- `wce_emu_stop(emu)`
- `wce_emu_free(emu)`
- `wce_guest_read(addr, ptr, len) -> i32` / `wce_guest_write(addr, ptr, len) -> i32`: guest memory, valid only
  inside `host_call`. 1 = done, 0 = unmapped (or read-only).
- `memory`

**Imports**, from module `"wce_host"`. All strings are UTF-8. "Needed-length" calls return the bytes required. When
that exceeds the capacity, Rust grows its buffer and calls again.

| import | signature | notes |
|---|---|---|
| `log` | `(level i32, src_ptr, src_len, msg_ptr, msg_len)` | level 0 debug, 1 info, 2 warn, 3 error |
| `now_ms` / `wall_ms` | `() -> f64` | monotonic / epoch ms |
| `tz_offset_min` | `() -> i32` | |
| `fs_stat` | `(mount, rel_ptr, rel_len, out_ptr) -> i32` | 1 = found; writes 40 bytes at out (8-aligned): `u32 is_dir, u32 attributes, f64 size, f64 ctime, f64 mtime, f64 atime` |
| `fs_list` | `(mount, rel_ptr, rel_len, out_ptr, out_cap) -> i32` | -1 missing; else needed length of JSON `[{"name","isDir","size","attributes","ctime","mtime","atime"}]` |
| `fs_open` | `(mount, rel_ptr, rel_len, flags) -> i32` | flags: 1 write, 2 create, 4 truncate; -1 = fail, else fd |
| `fs_read` / `fs_write` | `(fd, pos f64, ptr, len) -> i32` | bytes transferred |
| `fs_size` | `(fd) -> f64` | |
| `fs_truncate` | `(fd, len f64) -> i32` | |
| `fs_flush` / `fs_close` | `(fd)` | |
| `fs_mkdir` / `fs_remove` / `fs_rmdir` | `(mount, rel_ptr, rel_len) -> i32` | 1 = ok |
| `fs_rename` | `(mount, from_ptr, from_len, to_ptr, to_len) -> i32` | |
| `fs_set_times` | `(mount, rel_ptr, rel_len, ctime f64, atime f64, mtime f64) -> i32` | NaN = unchanged |
| `storage_get` | `(key_ptr, key_len, out_ptr, out_cap) -> i32` | -1 missing, else needed length |
| `storage_set` | `(key_ptr, key_len, ptr, len)` | |
| `present` | `(w, h, rgba_ptr, rgba_len, left, top, right, bottom)` | RGBA top-down, whole frame; dirty rect given |
| `audio_play` | `(id, wav_ptr, wav_len, loop i32)` | |
| `audio_stop` | `(id i32)` | -1 = all |
| `audio_volume` | `(v u32)` | |
| `wave_open` | `(id, channels, rate)` | waveOut stream of interleaved s16le PCM |
| `wave_write` | `(id, pcm_ptr, pcm_len)` | play right after the previous data (at once after an underrun) |
| `wave_reset` / `wave_close` | `(id)` | reset drops everything queued or playing |
| `font_metrics` | `(face_ptr, face_len, height, weight, italic, out_ptr)` | writes 5 i32: ascent, descent, internal_leading, avg_char_width, max_char_width |
| `font_glyph` | `(face_ptr, face_len, height, weight, italic, ch u32, out_ptr, out_cap) -> i32` | -1 = none; else needed size `20 + w*h`: header 5 i32 (width, height, left, top, advance), then alpha bytes |
| `host_call` | `(dll_ptr, dll_len, name_ptr, name_len, args_ptr, out_ptr) -> i32` | a plugin host DLL export: args = 8 u32 (R0..R3, then stack words); -1 = not implemented; else writes `u32 ret, u32 last_error` at out, 1 = set last_error, 0 = leave it |
| `emit` | `(json_ptr, json_len)` | `{"type":"state","state":"running|exited|crashed|idle","detail"}`, `{"type":"crash","reason","pc","regs":[17],"backtrace":[..]}`, `{"type":"stats","mips","frames","apiCalls"}` |

The config JSON is `EmulatorConfig` from `src/shared/protocol.ts`:
`{screenWidth, screenHeight, registrySeed: [{key, value, type, data}], gpsOutputs: [{device, protocol, sentences?}], gpsApi, traceApi, hostDlls?, profileScript?, patches?, oemInfo?}` (`gpsPorts: ["COM1:"]` is still read as
NMEA outputs; `oemInfo` is the model string SystemParametersInfo(SPI_GETOEMINFO) returns).

**Host DLLs** (`hostDlls`): DLLs a device has that are not part of CE (OEM drivers and libraries), as
`{name, image}` (the DLL file, base64; placed in `\Windows` and loaded like any DLL) or a plugin, `{name, data?, exports}`
(JavaScript: export name -> function source, called as `(ctx, a0, a1, ...)`) or `{name, data?, wasm}` (a WebAssembly
module whose function exports are the DLL's exports; imports `env.mem_read/mem_write/set_last_error/data_size/data_read/log`).
The worker (`src/host/host-dlls.ts`) compiles plugins and passes them to Rust as `{name, exports: [names]}`: the loader
falls back to such a DLL when the name is not on disk, and each export is a thunk that calls `host_call` synchronously.
The native runner also takes `{name, path}` (a file relative to the profile). Stream drivers in any host DLL work through
the device manager: `RegisterDevice` loads the DLL and calls `XXX_Init`; `CreateFile("XXXn:")` -> `XXX_Open`;
`ReadFile`/`WriteFile`/`DeviceIoControl` -> `XXX_Read`/`XXX_Write`/`XXX_IOControl`; `CloseHandle` -> `XXX_Close`;
`DeregisterDevice` -> `XXX_Deinit`.

**Binary patches** (`patches`, `hle/src/patch.rs`): `{module, rva | addr, bytes, expect?, name?}`, like thpatch's
binhacks. When a module of that file name loads, the loader writes `bytes` (hex or a byte array) into its image after the
relocations and before any of its code runs; `rva` is the offset crash reports show (`app.dll+0x1A2B0`), `addr` an
address at the image's preferred base. With `expect` the patch applies only where those bytes are, so a patch for one
build skips another (logged). The files on disk are never changed. A profile script can compute patches (Uint8Array
bytes become hex).

**Profile scripts** (`profileScript`, `src/shared/profile-script.ts`): a profile may be an ES module (`wince-profile.js`)
whose default export is the profile object (or a function returning it). Its `hostDlls` exports are real functions
`(ctx, a0, a1, ...)` with module scope. The shell reads the plain fields from it; the worker imports the source again
(per emulator, so plugin state starts fresh with each process) for the functions. Saved/exported, it is JSON with the
source in `"script"`. The native runner takes JSON profiles only.

## Build and test

- `npm run wince:wasm`: builds `wince-ffi` for wasm32-unknown-unknown and copies it to `wince/public/wince.wasm`.
- `npm run wince:dev` and `npm run wince:build`: the browser shell.
- `cargo test --workspace` (run in `wince/`).
- `cargo run -p wince-runner --release -- --mount "\\Storage Card=<dir>" --run "\\Storage Card\\Bin\\App.exe" --frames out/`:
  headless runs.
- `npx vitest run --config wince/vitest.config.ts`: TS tests (gps, host).
