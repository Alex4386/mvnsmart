# wince: Windows CE userland emulator for the browser

## Goal

Run unmodified Windows CE 5.0 ARM applications in a browser tab. The minimum target is
`examples/app`, a navigation app for the target device. That device has a Samsung S3C2440A
(ARM920T, ARMv4T), a 480x272 screen and a GPS on a COM port.

What the target needs (from `docs/api-ownership.md` and `tools/app-imports.txt`):
- Every PE image is machine type THUMB (0x1C2). The code mixes ARM and Thumb, so the CPU must implement ARMv4T in both states.
- `App.exe` has no relocations and must load at 0x00010000. Every DLL is relocatable and prefers base 0x00100000.
- MFC (`mfcce400.dll`, `olece400.dll`) and `Runtime.dll` ship with the app and run as guest code. We implement only
  `coredll.dll` (449 functions), `commctrl.dll` (11) and `ws2.dll` (2) in TypeScript (HLE).
- Plugin DLLs (`PluginB`, `PluginA`, `PluginC`, `PluginD`, ...) are loaded at runtime through `LoadLibraryW` and `GetProcAddressW`
  (`mModuleCreate`).
- Map data is read through `CreateFileForMappingW`, `CreateFileMappingW` and `MapViewOfFile` on files of up to 1.2 GB.
- GPS arrives as NMEA through `CreateFileW("COMn:")`, `SetCommState` and `ReadFile` on a thread of its own.
- Text is Korean, so the ANSI codepage is 949.

## Process layout

```
main thread (src/shell, src/gps)                      worker (src/worker → everything below)
  Preact shell UI: fake CE desktop, explorer,   ←→    Runtime
  mount, screen canvas, GPS panel, logs                 machine   Rust/WASM ARMv4T core + TS binding
  Geolocation → NMEA (src/gps)                          kernel    loader, HLE dispatch, threads, memory, sync
                                                        fs        VFS, registry, COM/GPS, audio
                                                        gwes      user (windows/messages) + gdi (drawing)
                                                        coredll   CRT, codepages, float helpers
```

The emulator runs in a dedicated worker because the guest needs synchronous file reads:
- Mounted folders arrive as `File` objects and are read with `FileReaderSync`.
- Writes go to an OPFS overlay and use `FileSystemSyncAccessHandle`.

Nothing in `src/machine`, `src/kernel`, `src/fs`, `src/gwes` or `src/coredll` may touch the DOM or `window`. All of
them must also run under Node (vitest) with the Node fs backend.

## Guest address space (one process)

| Range | Use |
|---|---|
| `0x00000000–0x0000FFFF` | unmapped (null guard) |
| `0x00010000–…` | main exe at its fixed base |
| `0x00200000–0x0FFFFFFF` | heap, VirtualAlloc, thread stacks (kernel/sys allocates bottom-up) |
| `0x10000000–0x3FFFFFFF` | guest DLLs (kernel/loader allocates bottom-up, 64 KiB aligned, relocated) |
| `0x40000000–0xEFFFFFFF` | memory-mapped file views (kernel/sys, lazily paged) |
| `0xF0000000–0xF00FFFFF` | HLE thunks, 4 bytes apart (pages flagged `PTE_TRAP`), kernel/loader |
| `0xF0100000–0xF010FFFF` | kernel-internal trap addresses (callback return, thread exit), kernel/sys |
| `0xFFFFC000–0xFFFFCFFF` | KData page (see below), kernel/sys |

### KData (`PUserKData = 0xFFFFC800`)

CE headers compile some kernel calls inline as reads of the KData page, so the guest reads it directly:
- `UTlsPtr()` reads `*(u32*)0xFFFFC800`, the current thread's TLS slot array (64 u32 slots, slots 0–3 reserved).
- `GetCurrentThreadId()` reads `*(u32*)(0xFFFFC800 + 0x004 + 4*1)` = `0xFFFFC808` (`SYSHANDLE_OFFSET` = 4, `SH_CURTHREAD` = 1).
- `GetCurrentProcessId()` reads `*(u32*)0xFFFFC80C` (`SH_CURPROC` = 2).

kernel/sys maps this page read-only to the guest and rewrites it on every thread switch.

## HLE calls

1. When the loader resolves an import to an HLE DLL, it gets a thunk address from `loader.thunkFor(dll, name)`.
   Imports by ordinal go through `src/coredll/ordinals.gen.ts` first.
2. The guest branches there. The core sees `PTE_TRAP` on fetch and returns `EXIT_TRAP`.
3. kernel/sys builds an `ApiCall`, runs `loader.apiForThunk(pc).impl`, then:
   - number or object result: writes R0 (and R1), sets PC = LR & ~1 and CPSR.T = LR & 1.
   - `BLOCK`: leaves PC on the thunk and suspends the thread. On wake the trap fires again and the impl runs with
     `retry > 0`. Impls must therefore be idempotent until they commit. The usual shape: check the condition, block
     if it is unmet, act once it is met.
   - `NORETURN`: does nothing; the impl set the registers itself.
4. An unknown API is a stub. It logs once and returns 0.

Calling convention: arguments in R0–R3, then the stack at `[SP]`, `[SP+4]` and so on. The caller cleans the stack.
Doubles take two consecutive words, low word first, with no even-register alignment. 64-bit results come back in
R0:R1.

The guest calling host-implemented code back is `kernel.callGuest(addr, args)`, which nests synchronously. It sets
LR to a kernel trap address and runs the scheduler until that address is reached on the same thread.

## Coding rules

- TypeScript, strict mode, ES2022, no `any` at module boundaries. Use only the interfaces in `src/runtime/types.ts`
  across modules. Never import another module's internals.
- Each module has an `index.ts` that exports its factory and `register*Apis(rt)`.
- Handles are u32. `INVALID_HANDLE_VALUE` = 0xFFFFFFFF. Return Win32 error codes through `c.setLastError`.
- Log with `rt.log.<level>(source, text)`. Never use `console.*` in runtime code.
- Tests: vitest, files `*.test.ts` next to the code. Run them with `npx vitest run wince/src/<module>`.
- Correctness beats speed, except in `src/machine` and `core/`, where speed matters too.

## Build and test

- `npm run wince:core`: `cargo build --release --target wasm32-unknown-unknown` in `wince/core`, then copies the wasm to `wince/public/wince_core.wasm`.
- `npm run wince:dev` and `npm run wince:build`: Vite (config at `wince/vite.config.ts`, root `wince/`).
- `npx vitest run wince`: all tests.
- `npx tsc -p wince/tsconfig.json`: type check.
- `node wince/tools/peinfo.mjs <dir>`: PE header and import dump.
