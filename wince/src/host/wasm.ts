/** Loading wince.wasm and calling its exports (ARCHITECTURE.md "WASM ABI"). */
import { LIST_INITIAL_CAP } from './constants';
import type { GpsFix } from '../shared/protocol';
import { callNeeded, fromUtf8, utf8 } from './structs';

export interface WinceExports {
  memory: WebAssembly.Memory;
  wce_alloc(len: number): number;
  wce_free(ptr: number, len: number): void;
  wce_emu_new(cfgPtr: number, cfgLen: number): number;
  wce_emu_mount(emu: number, pathPtr: number, pathLen: number, mount: number): number;
  wce_emu_unmount(emu: number, pathPtr: number, pathLen: number): number;
  wce_emu_run(emu: number, pathPtr: number, pathLen: number, cmdPtr: number, cmdLen: number): number;
  wce_emu_step(emu: number, budgetMs: number): number;
  wce_emu_next_wake(emu: number): number;
  wce_emu_pointer(emu: number, action: number, x: number, y: number): void;
  wce_emu_key(emu: number, down: number, vk: number, ch: number): void;
  wce_emu_push_gps(emu: number, ptr: number, len: number): void;
  wce_emu_set_gps_fix(
    emu: number,
    hasFix: number,
    timeMs: number,
    lat: number,
    lon: number,
    alt: number,
    speed: number,
    heading: number,
    accuracy: number,
    satellites: number,
  ): void;
  wce_emu_list(emu: number, pathPtr: number, pathLen: number, outPtr: number, outCap: number): number;
  wce_emu_stop(emu: number): void;
  wce_emu_free(emu: number): void;
  wce_guest_read(addr: number, ptr: number, len: number): number;
  wce_guest_write(addr: number, ptr: number, len: number): number;
}

export const REQUIRED_EXPORTS: ReadonlyArray<keyof WinceExports> = [
  'memory',
  'wce_alloc',
  'wce_free',
  'wce_emu_new',
  'wce_emu_mount',
  'wce_emu_unmount',
  'wce_emu_run',
  'wce_emu_step',
  'wce_emu_next_wake',
  'wce_emu_pointer',
  'wce_emu_key',
  'wce_emu_push_gps',
  'wce_emu_set_gps_fix',
  'wce_emu_list',
  'wce_emu_stop',
  'wce_emu_free',
  'wce_guest_read',
  'wce_guest_write',
];

export const WASM_NOT_BUILT = 'wince.wasm not built: run npm run wince:wasm';

const WASM_MAGIC = [0x00, 0x61, 0x73, 0x6d];

export function isWasm(bytes: Uint8Array): boolean {
  return bytes.length >= 4 && WASM_MAGIC.every((b, i) => bytes[i] === b);
}

/** Fetches and validates the module. Throws WASM_NOT_BUILT when it is missing (a dev server answers index.html). */
export async function fetchWasm(url: string): Promise<WebAssembly.Module> {
  let res: Response;
  try {
    res = await fetch(url);
  } catch (e) {
    throw new Error(`${WASM_NOT_BUILT} (fetch failed: ${(e as Error).message ?? e})`);
  }
  if (!res.ok) throw new Error(`${WASM_NOT_BUILT} (HTTP ${res.status} for ${url})`);
  const bytes = new Uint8Array(await res.arrayBuffer());
  if (!isWasm(bytes)) throw new Error(`${WASM_NOT_BUILT} (${url} is not a WebAssembly module)`);
  return WebAssembly.compile(bytes);
}

/** Views and copies over wasm memory. Views are created per call: they are invalidated when memory grows. */
export class WasmMem {
  constructor(private readonly memory: WebAssembly.Memory) {}

  u8(): Uint8Array {
    return new Uint8Array(this.memory.buffer);
  }

  /** A copy of [ptr, ptr+len). */
  bytes(ptr: number, len: number): Uint8Array {
    return this.u8().slice(ptr >>> 0, (ptr >>> 0) + (len >>> 0));
  }

  /** A transient view of [ptr, ptr+len); do not keep it across calls into wasm. */
  view(ptr: number, len: number): Uint8Array {
    return new Uint8Array(this.memory.buffer, ptr >>> 0, len >>> 0);
  }

  str(ptr: number, len: number): string {
    return fromUtf8(this.view(ptr, len));
  }

  write(ptr: number, data: Uint8Array): void {
    this.u8().set(data, ptr >>> 0);
  }
}

/** Typed calls into the exports with string marshalling. */
export class WasmApi {
  readonly mem: WasmMem;

  constructor(readonly x: WinceExports) {
    this.mem = new WasmMem(x.memory);
  }

  static check(instance: WebAssembly.Instance): WinceExports {
    const missing = REQUIRED_EXPORTS.filter((k) => !(k in instance.exports));
    if (missing.length) throw new Error(`wince.wasm is missing exports: ${missing.join(', ')} (rebuild with npm run wince:wasm)`);
    return instance.exports as unknown as WinceExports;
  }

  /** Copies bytes into a fresh wasm allocation for the duration of fn. */
  withBytes<T>(data: Uint8Array, fn: (ptr: number, len: number) => T): T {
    const len = data.length;
    const ptr = this.alloc(Math.max(1, len));
    try {
      this.mem.write(ptr, data);
      return fn(ptr, len);
    } finally {
      this.x.wce_free(ptr, Math.max(1, len));
    }
  }

  withString<T>(s: string, fn: (ptr: number, len: number) => T): T {
    return this.withBytes(utf8(s), fn);
  }

  newEmu(configJson: string): number {
    return this.withString(configJson, (p, l) => this.x.wce_emu_new(p, l)) >>> 0;
  }

  mount(emu: number, cePath: string, mount: number): number {
    return this.withString(cePath, (p, l) => this.x.wce_emu_mount(emu, p, l, mount));
  }

  unmount(emu: number, cePath: string): number {
    return this.withString(cePath, (p, l) => this.x.wce_emu_unmount(emu, p, l));
  }

  run(emu: number, exePath: string, cmdLine: string): number {
    return this.withString(exePath, (pp, pl) => this.withString(cmdLine, (cp, cl) => this.x.wce_emu_run(emu, pp, pl, cp, cl)));
  }

  pushGps(emu: number, data: Uint8Array): void {
    this.withBytes(data, (p, l) => this.x.wce_emu_push_gps(emu, p, l));
  }

  /** wce_emu_set_gps_fix: null = no fix at `timeMs`; unknown values go as NaN (satellites as -1). */
  setGpsFix(emu: number, fix: GpsFix | null, timeMs: number): void {
    const n = (v: number | null | undefined) => (v === null || v === undefined || !Number.isFinite(v) ? NaN : v);
    if (!fix) {
      this.x.wce_emu_set_gps_fix(emu, 0, timeMs, NaN, NaN, NaN, NaN, NaN, NaN, -1);
      return;
    }
    const sats = fix.satellites === undefined || !Number.isFinite(fix.satellites) ? -1 : Math.max(0, Math.floor(fix.satellites));
    this.x.wce_emu_set_gps_fix(emu, 1, fix.time, fix.lat, fix.lon, n(fix.alt), n(fix.speed), n(fix.heading), n(fix.accuracy), sats);
  }

  /** wce_emu_list → the JSON text, or null if the directory does not exist. */
  listJson(emu: number, cePath: string): string | null {
    const out = this.withString(cePath, (pp, pl) =>
      callNeeded(
        (n) => this.alloc(n),
        (p, n) => this.x.wce_free(p, n),
        (op, cap) => this.x.wce_emu_list(emu, pp, pl, op, cap),
        (p, n) => this.mem.bytes(p, n),
        LIST_INITIAL_CAP,
      ),
    );
    return out === null ? null : fromUtf8(out);
  }

  /** wce_emu_list → parsed JSON, or null if the directory does not exist. */
  list(emu: number, cePath: string): unknown {
    const json = this.listJson(emu, cePath);
    return json === null ? null : JSON.parse(json);
  }

  /** Guest memory during a host_call (null = unmapped). */
  guestRead(addr: number, len: number): Uint8Array | null {
    const n = Math.max(1, len);
    const p = this.alloc(n);
    try {
      return this.x.wce_guest_read(addr >>> 0, p, len) ? this.mem.bytes(p, len) : null;
    } finally {
      this.x.wce_free(p, n);
    }
  }

  guestWrite(addr: number, data: Uint8Array): boolean {
    return this.withBytes(data, (p, l) => this.x.wce_guest_write(addr >>> 0, p, l) !== 0);
  }

  /** wce_alloc that never hands out 0 (writing there would corrupt the module's static data). */
  private alloc(len: number): number {
    const ptr = this.x.wce_alloc(len) >>> 0;
    if (ptr === 0) throw new Error(`wce_alloc(${len}) failed: out of wasm memory`);
    return ptr;
  }
}
