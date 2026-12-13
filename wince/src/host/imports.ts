/** The "wce_host" import table (ARCHITECTURE.md "WASM ABI" imports), implemented over the worker's services. */
import { HOST_CALL_ARGS, HOST_MODULE, METRICS_SIZE, RESULT_MISSING } from './constants';
import { CancelledError } from '../shared/cancel';
import { type HostCallOutcome, hostCallCode } from './host-dlls';
import type { Display } from './display';
import type { FontRasterizer, FontRequest } from './fonts';
import type { MountRegistry } from './mounts';
import type { KeyValueStorage } from './opfs';
import { packStat, utf8, writeNeeded } from './structs';
import type { WasmMem } from './wasm';

export interface HostServices {
  registry: MountRegistry;
  storage: KeyValueStorage;
  display: Display;
  fonts: FontRasterizer;
  log(level: number, source: string, text: string): void;
  emit(json: string): void;
  audioPlay(id: number, wav: Uint8Array, loop: boolean): void;
  audioStop(id: number | null): void;
  audioVolume(value: number): void;
  /** waveOut streams: interleaved s16le PCM, played back to back. */
  waveOpen(id: number, channels: number, rate: number): void;
  waveWrite(id: number, pcm: Uint8Array): void;
  waveReset(id: number): void;
  waveClose(id: number): void;
  /** Runs a plugin host DLL export (null = not implemented). */
  hostCall(dll: string, name: string, args: Uint32Array): HostCallOutcome | null;
  /** Called when the wasm imports something not in the table. */
  unknownImport(module: string, name: string): void;
}

/** Imports whose failure value is -1 rather than 0. */
const FAIL_MINUS_ONE = new Set(['fs_list', 'fs_open', 'storage_get', 'font_glyph', 'host_call']);

/** Builds the import object. `mem` returns the memory wrapper once the instance exists. */
export function buildImports(s: HostServices, mem: () => WasmMem, module?: WebAssembly.Module): WebAssembly.Imports {
  const str = (p: number, l: number) => mem().str(p, l);
  const font = (fp: number, fl: number, height: number, weight: number, italic: number): FontRequest => ({
    face: str(fp, fl),
    height,
    weight,
    italic: italic !== 0,
  });

  const host: Record<string, (...args: number[]) => number | void> = {
    log: (level, sp, sl, mp, ml) => s.log(level, str(sp, sl), str(mp, ml)),
    now_ms: () => performance.now(),
    wall_ms: () => Date.now(),
    // getTimezoneOffset is UTC - local; the import wants local - UTC (+540 for Korea).
    tz_offset_min: () => -new Date().getTimezoneOffset() | 0,

    fs_stat: (mount, rp, rl, out) => {
      const st = s.registry.stat(mount >>> 0, str(rp, rl));
      if (!st) return 0;
      mem().write(out, packStat(st));
      return 1;
    },
    fs_list: (mount, rp, rl, out, cap) => {
      const entries = s.registry.list(mount >>> 0, str(rp, rl));
      const json = entries
        ? utf8(
            JSON.stringify(
              entries.map((e) => ({ name: e.name, isDir: e.isDir, size: e.size, attributes: e.attributes, ctime: e.ctime, mtime: e.mtime, atime: e.atime })),
            ),
          )
        : null;
      return writeNeeded(mem().u8(), out >>> 0, cap >>> 0, json);
    },
    fs_open: (mount, rp, rl, flags) => s.registry.open(mount >>> 0, str(rp, rl), flags),
    fs_read: (fd, pos, ptr, len) => {
      const data = s.registry.read(fd >>> 0, pos, len >>> 0);
      mem().write(ptr, data);
      return data.length;
    },
    fs_write: (fd, pos, ptr, len) => s.registry.write(fd >>> 0, pos, mem().bytes(ptr, len)),
    fs_size: (fd) => s.registry.size(fd >>> 0),
    fs_truncate: (fd, len) => (s.registry.truncate(fd >>> 0, len) ? 1 : 0),
    fs_flush: (fd) => s.registry.flush(fd >>> 0),
    fs_close: (fd) => s.registry.close(fd >>> 0),
    fs_mkdir: (mount, rp, rl) => (s.registry.mkdir(mount >>> 0, str(rp, rl)) ? 1 : 0),
    fs_remove: (mount, rp, rl) => (s.registry.removeFile(mount >>> 0, str(rp, rl)) ? 1 : 0),
    fs_rmdir: (mount, rp, rl) => (s.registry.rmdir(mount >>> 0, str(rp, rl)) ? 1 : 0),
    fs_rename: (mount, fp, fl, tp, tl) => (s.registry.rename(mount >>> 0, str(fp, fl), str(tp, tl)) ? 1 : 0),
    fs_set_times: (mount, rp, rl, c, a, m) =>
      s.registry.setTimes(mount >>> 0, str(rp, rl), c, a, m) ? 1 : 0,

    storage_get: (kp, kl, out, cap) => writeNeeded(mem().u8(), out >>> 0, cap >>> 0, s.storage.get(str(kp, kl))),
    storage_set: (kp, kl, p, l) => s.storage.set(str(kp, kl), mem().bytes(p, l)),

    present: (w, h, p, l, left, top, right, bottom) =>
      s.display.present(mem().u8(), w >>> 0, h >>> 0, p >>> 0, l >>> 0, left, top, right, bottom),

    audio_play: (id, p, l, loop) => s.audioPlay(id >>> 0, mem().bytes(p, l), loop !== 0),
    audio_stop: (id) => s.audioStop(id === -1 ? null : id >>> 0),
    audio_volume: (v) => s.audioVolume(v >>> 0),
    wave_open: (id, ch, rate) => s.waveOpen(id >>> 0, ch >>> 0, rate >>> 0),
    wave_write: (id, p, l) => s.waveWrite(id >>> 0, mem().bytes(p, l)),
    wave_reset: (id) => s.waveReset(id >>> 0),
    wave_close: (id) => s.waveClose(id >>> 0),

    font_metrics: (fp, fl, h, w, it, out) => {
      const m = s.fonts.metrics(font(fp, fl, h, w, it));
      mem().write(out, m.subarray(0, METRICS_SIZE));
    },
    font_glyph: (fp, fl, h, w, it, ch, out, cap) => {
      const g = s.fonts.glyph(font(fp, fl, h, w, it), ch >>> 0);
      return g ? writeNeeded(mem().u8(), out >>> 0, cap >>> 0, g) : RESULT_MISSING;
    },

    emit: (p, l) => s.emit(str(p, l)),

    host_call: (dp, dl, np, nl, ap, out) => {
      const args = new Uint32Array(mem().bytes(ap, HOST_CALL_ARGS * 4).buffer);
      const r = s.hostCall(str(dp, dl), str(np, nl), args);
      if (!r) return RESULT_MISSING;
      // Memory may have grown during the call: write through a fresh view.
      const rec = new Uint32Array([r.ret >>> 0, (r.lastError ?? 0) >>> 0]);
      mem().write(out, new Uint8Array(rec.buffer));
      return hostCallCode(r);
    },
  };

  // A JS exception must never unwind through wasm (it would abort the emulator): report it and return a failure.
  const guarded: Record<string, (...args: number[]) => number | void> = {};
  for (const [name, fn] of Object.entries(host)) {
    const fail = FAIL_MINUS_ONE.has(name) ? RESULT_MISSING : 0;
    guarded[name] = (...args: number[]) => {
      try {
        return fn(...args);
      } catch (e) {
        // A cancelled decompression (the user stopped the program) is not an error.
        if (e instanceof CancelledError) s.log(1, 'host', (e as Error).message);
        else if (name !== 'log') s.log(3, 'host', `${name} failed: ${(e as Error).message ?? e}`);
        return fail;
      }
    };
  }

  const imports: WebAssembly.Imports = { [HOST_MODULE]: guarded };
  // Anything else the module imports gets a logging stub, so an ABI mismatch is reported instead of failing to link.
  if (module) {
    for (const imp of WebAssembly.Module.imports(module)) {
      if (imp.kind !== 'function') continue;
      const ns = (imports[imp.module] ??= {}) as Record<string, unknown>;
      if (ns[imp.name]) continue;
      let warned = false;
      ns[imp.name] = () => {
        if (!warned) s.unknownImport(imp.module, imp.name);
        warned = true;
        return 0;
      };
    }
  }
  return imports;
}
