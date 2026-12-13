/**
 * Host DLLs of the device profile (EmulatorConfig.hostDlls): DLLs a device has that are not part of CE.
 * - image: the DLL file itself (base64). Passed to the emulator, which puts it in \Windows.
 * - exports: JavaScript plugin. Each property is an export, its value the source of a function
 *   `(ctx, a0, a1, ...) => result` called with the guest's argument words.
 * - wasm: WebAssembly plugin (base64 module). Its exported functions are the DLL's exports.
 * Plugin DLLs are passed to the emulator as export-name lists; calls come back through the host_call import.
 * A profile script (EmulatorConfig.profileScript) adds entries whose exports are functions rather than source text.
 */
import type { HostDllSpec } from '../shared/protocol';
import {
  ERROR_GEN_FAILURE,
  HOST_CALL_OK,
  HOST_CALL_SET_ERROR,
  HOST_STRING_MAX,
  PLUGIN_IMPORT_MODULE,
} from './constants';
import { evaluateProfileScript } from '../shared/profile-script';
import { fromUtf8, utf8 } from './structs';

/** Guest memory while a plugin call runs. */
export interface GuestAccess {
  /** null if any byte is unmapped. */
  read(addr: number, len: number): Uint8Array | null;
  /** false if any byte is unmapped or read-only. */
  write(addr: number, data: Uint8Array): boolean;
}

export interface HostCallOutcome {
  ret: number;
  lastError?: number;
}

/** What a JS plugin function gets as its first argument. */
export interface PluginContext {
  /** The spec's `data`, private to this DLL; changes persist until the emulator is recreated. */
  data: unknown;
  dll: string;
  name: string;
  mem: GuestView;
  setLastError(code: number): void;
  log(text: string): void;
}

/** What the emulator gets for its config: images as they are, plugins as export-name lists. */
export type RustHostDll = { name: string; image: string } | { name: string; exports: string[] };

/** An export in a profile script: a function, or source text as in JSON. */
type ExportImpl = string | ((ctx: PluginContext, ...args: number[]) => unknown);
/** A host DLL entry as a profile script gives it (images may also be bytes). */
export type ScriptHostDll =
  | HostDllSpec
  | { name: string; image: Uint8Array | ArrayBuffer }
  | { name: string; data?: unknown; exports: Record<string, ExportImpl> };

type Export = (args: Uint32Array, mem: GuestAccess, setError: (code: number) => void) => unknown;

interface Plugin {
  name: string;
  exports: Map<string, Export>;
}

/** Lower-case file name with ".dll" added when there is no extension (as the emulator normalizes it). */
export function normalizeDllName(name: string): string {
  const n = name.trim().toLowerCase();
  return n.includes('.') ? n : `${n}.dll`;
}

/** Typed guest memory helpers over GuestAccess. Reads of unmapped memory throw (the call fails). */
export class GuestView {
  constructor(private readonly m: GuestAccess) {}

  read(addr: number, len: number): Uint8Array {
    const b = this.m.read(addr >>> 0, len >>> 0);
    if (!b) throw new Error(`guest read of ${len} bytes at 0x${(addr >>> 0).toString(16)} failed`);
    return b;
  }
  write(addr: number, data: Uint8Array): void {
    if (!this.m.write(addr >>> 0, data)) throw new Error(`guest write of ${data.length} bytes at 0x${(addr >>> 0).toString(16)} failed`);
  }
  readU8(addr: number): number {
    return this.read(addr, 1)[0];
  }
  readU16(addr: number): number {
    return new DataView(this.read(addr, 2).buffer).getUint16(0, true);
  }
  readU32(addr: number): number {
    return new DataView(this.read(addr, 4).buffer).getUint32(0, true);
  }
  writeU8(addr: number, v: number): void {
    this.write(addr, Uint8Array.of(v & 0xff));
  }
  writeU16(addr: number, v: number): void {
    const b = new Uint8Array(2);
    new DataView(b.buffer).setUint16(0, v, true);
    this.write(addr, b);
  }
  writeU32(addr: number, v: number): void {
    const b = new Uint8Array(4);
    new DataView(b.buffer).setUint32(0, v >>> 0, true);
    this.write(addr, b);
  }
  /** NUL-terminated UTF-16 string (at most `max` characters). */
  readWString(addr: number, max = HOST_STRING_MAX): string {
    let s = '';
    for (let i = 0; i < max; i++) {
      const c = this.readU16(addr + i * 2);
      if (c === 0) break;
      s += String.fromCharCode(c);
    }
    return s;
  }
  /** Writes `s` as UTF-16 with a NUL. */
  writeWString(addr: number, s: string): void {
    const b = new Uint8Array((s.length + 1) * 2);
    const dv = new DataView(b.buffer);
    for (let i = 0; i < s.length; i++) dv.setUint16(i * 2, s.charCodeAt(i), true);
    this.write(addr, b);
  }
  /** NUL-terminated 8-bit string (Latin-1, at most `max` bytes). */
  readCString(addr: number, max = HOST_STRING_MAX): string {
    let s = '';
    for (let i = 0; i < max; i++) {
      const c = this.readU8(addr + i);
      if (c === 0) break;
      s += String.fromCharCode(c);
    }
    return s;
  }
  writeCString(addr: number, s: string): void {
    const b = new Uint8Array(s.length + 1);
    for (let i = 0; i < s.length; i++) b[i] = s.charCodeAt(i) & 0xff;
    this.write(addr, b);
  }
}

function base64Of(bytes: Uint8Array): string {
  let s = '';
  const CHUNK = 0x8000;
  for (let i = 0; i < bytes.length; i += CHUNK) s += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  return btoa(s);
}

function base64Bytes(s: string): Uint8Array {
  const bin = atob(s.replace(/\s+/g, ''));
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** Plain or { ret, lastError } results; booleans are 1/0, anything else 0. */
function toOutcome(r: unknown, lastError: number | undefined): HostCallOutcome {
  let ret = 0;
  if (typeof r === 'number') ret = r >>> 0;
  else if (typeof r === 'bigint') ret = Number(BigInt.asUintN(32, r));
  else if (typeof r === 'boolean') ret = r ? 1 : 0;
  else if (r && typeof r === 'object') {
    const o = r as { ret?: unknown; lastError?: unknown };
    if (typeof o.ret === 'number') ret = o.ret >>> 0;
    if (typeof o.lastError === 'number') lastError = o.lastError >>> 0;
  }
  return lastError === undefined ? { ret } : { ret, lastError };
}

function jsPlugin(name: string, spec: { data?: unknown; exports: Record<string, ExportImpl> }, log: (t: string) => void): Plugin {
  const data = spec.data === undefined ? {} : structuredClone(spec.data);
  const exports = new Map<string, Export>();
  for (const [exp, src] of Object.entries(spec.exports)) {
    if (typeof src === 'string' && src.trim() === '') continue;
    const fn = typeof src === 'function' ? src : typeof src === 'string' ? (new Function(`"use strict"; return (${src});`)() as unknown) : null;
    if (typeof fn !== 'function') throw new Error(`${exp} is not a function`);
    exports.set(exp, (args, mem, setError) => {
      const ctx: PluginContext = { data, dll: name, name: exp, mem: new GuestView(mem), setLastError: setError, log: (t) => log(`${name}!${exp}: ${t}`) };
      return (fn as (...a: unknown[]) => unknown)(ctx, ...args);
    });
  }
  return { name, exports };
}

function wasmPlugin(name: string, spec: { data?: unknown; wasm: string }, log: (t: string) => void): Plugin {
  const data = utf8(spec.data === undefined ? '' : typeof spec.data === 'string' ? spec.data : JSON.stringify(spec.data));
  // The call in progress (plugin calls are never nested).
  let cur: { mem: GuestAccess; setError: (code: number) => void } | null = null;
  let memory: WebAssembly.Memory | null = null;
  const own = () => {
    if (!memory) throw new Error('the plugin exports no memory');
    return new Uint8Array(memory.buffer);
  };
  const env: Record<string, (...a: number[]) => number | void> = {
    /** Guest -> plugin memory. 1 = done. */
    mem_read: (addr, ptr, len) => {
      const b = cur?.mem.read(addr >>> 0, len >>> 0);
      if (!b) return 0;
      own().set(b, ptr >>> 0);
      return 1;
    },
    /** Plugin -> guest memory. 1 = done. */
    mem_write: (addr, ptr, len) => (cur?.mem.write(addr >>> 0, own().slice(ptr >>> 0, (ptr >>> 0) + (len >>> 0))) ? 1 : 0),
    set_last_error: (code) => cur?.setError(code >>> 0),
    /** The spec's data (a string, or JSON) as UTF-8. */
    data_size: () => data.length,
    data_read: (off, ptr, len) => {
      const part = data.subarray(off >>> 0, (off >>> 0) + (len >>> 0));
      own().set(part, ptr >>> 0);
      return part.length;
    },
    log: (ptr, len) => log(`${name}: ${fromUtf8(own().slice(ptr >>> 0, (ptr >>> 0) + (len >>> 0)))}`),
  };
  const module = new WebAssembly.Module(base64Bytes(spec.wasm) as BufferSource);
  const imports: WebAssembly.Imports = { [PLUGIN_IMPORT_MODULE]: env };
  for (const imp of WebAssembly.Module.imports(module)) {
    if (imp.kind !== 'function') continue;
    const ns = (imports[imp.module] ??= {}) as Record<string, unknown>;
    if (!ns[imp.name]) {
      log(`${name}: import ${imp.module}.${imp.name} is not provided (returns 0)`);
      ns[imp.name] = () => 0;
    }
  }
  const instance = new WebAssembly.Instance(module, imports);
  if (instance.exports.memory instanceof WebAssembly.Memory) memory = instance.exports.memory;
  const exports = new Map<string, Export>();
  for (const [exp, v] of Object.entries(instance.exports)) {
    if (typeof v !== 'function') continue;
    exports.set(exp, (args, mem, setError) => {
      cur = { mem, setError };
      try {
        return (v as (...a: number[]) => unknown)(...Array.from(args, (a) => a | 0));
      } finally {
        cur = null;
      }
    });
  }
  return { name, exports };
}

/** The compiled host DLLs of one emulator. */
export class HostDllSet {
  private readonly plugins = new Map<string, Plugin>();
  readonly config: RustHostDll[] = [];

  /**
   * The config's entries plus the profile script's (a script entry replaces a config entry of the same name). A
   * script that fails is logged and contributes nothing.
   */
  static async create(cfg: { hostDlls?: HostDllSpec[]; profileScript?: string }, log: (level: number, text: string) => void): Promise<HostDllSet> {
    let specs: ScriptHostDll[] = [...(cfg.hostDlls ?? [])];
    if (cfg.profileScript) {
      try {
        const p = await evaluateProfileScript(cfg.profileScript);
        const extra = p.hostDlls ?? [];
        if (!Array.isArray(extra)) throw new Error('"hostDlls" must be an array');
        const names = new Set(extra.map((d: { name?: unknown }) => normalizeDllName(String(d?.name ?? ''))));
        specs = [...specs.filter((d) => !names.has(normalizeDllName(d.name))), ...(extra as ScriptHostDll[])];
      } catch (e) {
        log(3, `profile script: ${(e as Error).message ?? e}`);
      }
    }
    return new HostDllSet(specs, log);
  }

  /** Compiles every spec. A spec that fails is logged and left out. */
  constructor(specs: readonly ScriptHostDll[], private readonly log: (level: number, text: string) => void) {
    for (const spec of specs) {
      const name = normalizeDllName(spec.name ?? '');
      try {
        if (this.config.some((d) => d.name === name)) throw new Error('listed twice');
        if ('image' in spec && spec.image !== undefined) {
          const img = spec.image;
          this.config.push({ name, image: typeof img === 'string' ? img : base64Of(img instanceof ArrayBuffer ? new Uint8Array(img) : img) });
          continue;
        }
        const plog = (t: string) => log(1, t);
        const p = 'wasm' in spec && spec.wasm !== undefined ? wasmPlugin(name, spec, plog) : 'exports' in spec ? jsPlugin(name, spec, plog) : null;
        if (!p) throw new Error('needs "image", "exports" or "wasm"');
        this.plugins.set(name, p);
        // Declared exports without code are still exported (they report "not implemented" when called).
        const names = new Set([...p.exports.keys(), ...('exports' in spec && spec.exports ? Object.keys(spec.exports) : [])]);
        this.config.push({ name, exports: [...names] });
      } catch (e) {
        log(3, `host DLL ${name}: ${(e as Error).message ?? e}`);
      }
    }
  }

  /** Runs a plugin export; null if it is not implemented. A throwing export fails with ERROR_GEN_FAILURE. */
  call(dll: string, name: string, args: Uint32Array, mem: GuestAccess): HostCallOutcome | null {
    const fn = this.plugins.get(dll)?.exports.get(name);
    if (!fn) return null;
    let lastError: number | undefined;
    try {
      return toOutcome(fn(args, mem, (code) => (lastError = code >>> 0)), lastError);
    } catch (e) {
      this.log(3, `${dll}!${name} threw: ${(e as Error).message ?? e}`);
      return { ret: 0, lastError: ERROR_GEN_FAILURE };
    }
  }
}

/** host_call's return value for an outcome. */
export function hostCallCode(o: HostCallOutcome): number {
  return o.lastError === undefined ? HOST_CALL_OK : HOST_CALL_SET_ERROR;
}
