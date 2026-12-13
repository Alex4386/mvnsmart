/**
 * Contracts between the runtime modules. Every module programs against these interfaces only, never against another
 * module's concrete classes. src/worker/runtime.ts wires the concrete implementations together.
 *
 * Owners:
 *   Machine, GuestMemory, Cpu ............ src/machine   (TS binding of the WASM core)
 *   ApiRegistry, ApiCall, Loader .......... src/kernel/loader
 *   Kernel, HandleTable, threads, memory .. src/kernel/sys
 *   Vfs, Registry, devices, audio ......... src/fs
 *   User (windows, messages) .............. src/gwes/user
 *   Gdi (DCs, drawing, surfaces) .......... src/gwes/gdi
 *   CRT, codepages ........................ src/coredll
 *   Host (talking to the main thread) ..... src/worker
 */

import type { CpuContextWords } from './cpu-context';
import type { EmulatorConfig, FromWorker, LogLevel } from '../shared/protocol';
export type { CpuContextWords };

// ───────────────────────────── Machine (src/machine) ─────────────────────────────

/** Thrown by GuestMemory when guest memory cannot be accessed even after the fault handler ran. */
export class GuestAccessViolation extends Error {
  constructor(public readonly addr: number, public readonly write: boolean) {
    super(`guest access violation ${write ? 'writing' : 'reading'} 0x${(addr >>> 0).toString(16).padStart(8, '0')}`);
  }
}

/**
 * Host-side view of guest memory. Every access goes through the page table, so it sees exactly what the guest sees.
 * Accessing a non-present page calls the fault handler (see Machine.setFaultHandler) once; if the page is still not
 * present afterwards, the access throws GuestAccessViolation. Writes set PTE_DIRTY. Unaligned accesses are allowed and
 * behave as byte-wise little-endian accesses (this is the host view, not ARM load semantics).
 */
export interface GuestMemory {
  u8(addr: number): number;
  u16(addr: number): number;
  u32(addr: number): number;
  i8(addr: number): number;
  i16(addr: number): number;
  i32(addr: number): number;
  f32(addr: number): number;
  f64(addr: number): number;
  w8(addr: number, v: number): void;
  w16(addr: number, v: number): void;
  w32(addr: number, v: number): void;
  wf32(addr: number, v: number): void;
  wf64(addr: number, v: number): void;
  /** Copies len bytes out of guest memory. */
  read(addr: number, len: number): Uint8Array;
  /** Copies data into guest memory. */
  write(addr: number, data: Uint8Array): void;
  fill(addr: number, len: number, byte: number): void;
  /** memmove semantics (overlap safe). */
  copy(dst: number, src: number, len: number): void;
  /** Reads a NUL-terminated UTF-16LE string. Stops at maxChars if given. */
  wstr(addr: number, maxChars?: number): string;
  /** Writes s as UTF-16LE. If maxChars is given, writes at most maxChars units including the NUL (truncating). Returns the units written, excluding the NUL. */
  writeWStr(addr: number, s: string, maxChars?: number): number;
  /** Reads a NUL-terminated byte string, decoded with the given codepage (default: the ANSI codepage, 949). */
  astr(addr: number, maxBytes?: number, codepage?: number): string;
  /** Encodes and writes a byte string (default codepage 949). Same truncation rules as writeWStr. Returns bytes written excluding NUL. */
  writeAStr(addr: number, s: string, maxBytes?: number, codepage?: number): number;
  /** True if every byte in [addr, addr+len) is present (and writable, if write). Does not call the fault handler. */
  isMapped(addr: number, len: number, write?: boolean): boolean;
}

export interface Cpu {
  reg(i: number): number;
  setReg(i: number, v: number): void;
  pc: number;
  sp: number;
  lr: number;
  cpsr: number;
  /** CPSR.T */
  thumb: boolean;
  /** Snapshot of r0..r15 + cpsr (17 words). */
  save(): CpuContextWords;
  restore(ctx: CpuContextWords): void;
}

export interface ExitInfo {
  reason: number; // EXIT_* from shared/abi.ts
  arg0: number;
  arg1: number;
}

export interface Machine {
  readonly mem: GuestMemory;
  readonly cpu: Cpu;
  /** Executes up to maxInsns instructions. Never throws for guest faults; returns them as ExitInfo. */
  run(maxInsns: number): ExitInfo;
  /** Total instructions executed. */
  readonly insnCount: number;
  /** Maps [addr, addr+size) (page-aligned) to fresh zeroed frames with PTE flags (PRESENT is added for you). Existing mappings in the range are replaced and their frames freed. */
  mapZero(addr: number, size: number, flags: number): void;
  /** Maps a single page to an existing frame (shared mapping). The frame is reference counted by Machine. */
  mapFrame(pageAddr: number, hostOffset: number, flags: number): void;
  /** Removes mappings, frees unreferenced frames, leaves PTE = markerFlags (e.g. PTE_LAZY or PTE_RESERVED, default 0). */
  unmap(addr: number, size: number, markerFlags?: number): void;
  /** Replaces the flag bits (keeps the frame) of every page in the range. */
  protect(addr: number, size: number, flags: number): void;
  pte(addr: number): number;
  setPte(addr: number, pte: number): void;
  /**
   * Like mapZero, but the frames are contiguous in host memory, so the whole range can be viewed as one Uint8Array
   * (hostView). Returns the host offset of addr. Used for DIB sections that GDI and the guest both write.
   */
  mapZeroContiguous(addr: number, size: number, flags: number): number;
  /** A view of host (WASM) memory. Invalidated when memory grows: re-fetch per use, don't keep it. */
  hostView(hostOffset: number, len: number): Uint8Array;
  /** Allocates a zeroed frame not yet mapped anywhere (refcount 0 until mapped). */
  allocFrame(): number;
  /** Direct access to a frame's bytes (valid until the next allocation: re-fetch, don't keep). */
  frameBytes(hostOffset: number): Uint8Array;
  /**
   * Called when guest code or host code touches a page whose PTE is not PRESENT.
   * Return true if the handler mapped the page (the access is retried), false to let it fail.
   */
  setFaultHandler(fn: (addr: number, write: boolean) => boolean): void;
  invalidate(addr: number, len: number): void;
}

// ───────────────────────────── HLE API dispatch (src/kernel/loader) ─────────────────────────────

/** Returned by an ApiImpl to suspend the calling thread. The trap is re-executed when the thread wakes. */
export const BLOCK: unique symbol = Symbol('BLOCK');
/** Returned by an ApiImpl that already set PC/registers itself (longjmp, ExitThread, a callback trampoline). */
export const NORETURN: unique symbol = Symbol('NORETURN');

/**
 * number      → R0 = value (u32 or i32, both fine), R1 untouched
 * {r0, r1}    → 64-bit results (doubles, __int64): R0 = low word, R1 = high word
 * undefined   → void function; R0 = 0
 */
export type ApiResult = number | { r0: number; r1: number } | undefined | typeof BLOCK | typeof NORETURN;

export interface WaitSpec {
  /** Polled by the scheduler; the thread wakes when it returns true. */
  until?: () => boolean;
  /** Wake after this many ms even if `until` is still false. Omit or Infinity for no timeout. */
  timeoutMs?: number;
}

export interface ApiCall {
  readonly rt: Runtime;
  readonly dll: string;
  readonly name: string;
  /** i-th 32-bit argument word: R0..R3, then [SP + 4*(i-4)] as of the call. */
  arg(i: number): number;
  argI(i: number): number;
  /** A double occupying argument words i (low) and i+1 (high). WinCE ARM does not align doubles to even words. */
  argF64(i: number): number;
  argF32(i: number): number;
  readonly thread: ThreadInfo;
  /** 0 on the first invocation, then +1 each time the call is re-invoked after BLOCK. */
  readonly retry: number;
  /** True when this re-invocation happened because the WaitSpec timeout elapsed. */
  readonly timedOut: boolean;
  /** Suspends the thread. Return the result: `return c.block({...})`. */
  block(spec: WaitSpec): typeof BLOCK;
  /** Builds a 64-bit return value from a double. */
  f64(v: number): { r0: number; r1: number };
  f32(v: number): number;
  setLastError(code: number): void;
}

export type ApiImpl = (c: ApiCall) => ApiResult;

export interface ApiDef {
  dll: string;
  name: string;
  impl: ApiImpl;
  /** Unimplemented placeholder: logs once per name, returns `stubValue` (default 0). */
  stub?: boolean;
  stubValue?: number;
}

export interface ApiRegistry {
  /** dll is lower-case with extension, e.g. "coredll.dll". Throws if (dll, name) is already defined. */
  define(dll: string, name: string, impl: ApiImpl): void;
  /** Same, for many names that share no state. */
  defineAll(dll: string, impls: Record<string, ApiImpl>): void;
  /** Declares a stub that logs and returns a fixed value. Ignored if a real impl exists or is added later. */
  stub(dll: string, name: string, value?: number): void;
  lookup(dll: string, nameOrOrdinal: string | number): ApiDef | undefined;
  /** True for DLLs implemented in HLE (no guest image is loaded for them). */
  isHleDll(dll: string): boolean;
  ordinalToName(dll: string, ordinal: number): string | undefined;
}

// ───────────────────────────── Kernel (src/kernel) ─────────────────────────────

export interface ThreadInfo {
  readonly id: number;
  readonly handle: number;
  /** Guest address of this thread's TLS slot array (TLS_MINIMUM_AVAILABLE = 64 u32 slots). */
  readonly tlsBase: number;
  lastError: number;
  /** Free-form per-thread state that other modules may attach (e.g. gwes keeps its message queue here). */
  readonly ext: Map<string, unknown>;
}

/** Anything a HANDLE can refer to. Waitable objects implement isSignaled. */
export interface KernelObject {
  readonly kind: string;
  /** Present on waitable objects. */
  isSignaled?(thread: ThreadInfo): boolean;
  /** Called once when a wait on this object is satisfied (auto-reset events, mutex ownership, semaphore count). */
  acquire?(thread: ThreadInfo): void;
  /** Called when the last handle is closed. */
  destroy?(): void;
}

export interface HandleTable {
  /** Returns a new handle (never 0, never INVALID_HANDLE_VALUE). */
  alloc(obj: KernelObject): number;
  get<T extends KernelObject = KernelObject>(h: number, kind?: string): T | undefined;
  /** Returns false if h was not valid. */
  close(h: number): boolean;
  /** Adds a reference (DuplicateHandle / OpenEvent by name). */
  dup(h: number): number;
}

export interface ModuleInfo {
  /** HMODULE / HINSTANCE == image base. */
  readonly base: number;
  readonly size: number;
  /** Lower-case file name, e.g. "plugina.dll". */
  readonly name: string;
  /** Full CE path it was loaded from. */
  readonly path: string;
  readonly entry: number;
  readonly isExe: boolean;
  /** Raw resource directory RVA/size, for resource lookups. */
  readonly resourceRva: number;
  readonly resourceSize: number;
}

export interface ResourceRef {
  /** Guest address of the resource data. */
  addr: number;
  size: number;
}

/** Resource type/name: an integer ID (MAKEINTRESOURCE) or a string. */
export type ResId = number | string;

export interface Loader {
  /** Loads exe + dependencies, runs DLL entry points, creates the main thread. Throws on failure. */
  loadProcess(exePath: string, cmdLine: string): ModuleInfo;
  loadLibrary(path: string): ModuleInfo | null;
  freeLibrary(hmod: number): boolean;
  getModule(hmod: number): ModuleInfo | undefined;
  findModuleByName(name: string): ModuleInfo | undefined;
  readonly mainModule: ModuleInfo | undefined;
  /** Returns the address to call (guest code or HLE thunk), 0 if absent. */
  getProcAddress(hmod: number, nameOrOrdinal: string | number): number;
  /** hmod 0 = main module. type/name follow FindResource (ids or strings; "#123" strings are converted to ids). */
  findResource(hmod: number, type: ResId, name: ResId): ResourceRef | null;
  /** Thunk address for an HLE export (allocating it if needed). */
  thunkFor(dll: string, name: string): number;
  /** Reverse lookup for logs and backtraces: "plugina.dll+0x1234" or "coredll.dll!CreateFileW". */
  describeAddress(addr: number): string;
  /** The HLE export a thunk address stands for (used by the kernel's trap handler). */
  apiForThunk(addr: number): ApiDef | undefined;
}

export interface Kernel {
  readonly machine: Machine;
  readonly handles: HandleTable;
  readonly currentThread: ThreadInfo;
  readonly threads: ReadonlyArray<ThreadInfo>;
  /**
   * Synchronously runs guest code at addr with up to 4 register args (more go on the stack) on the current thread
   * and returns R0. Used for WndProcs, DllMain, callbacks (qsort, EnumFontFamilies, dialog procs, timers).
   * Nested calls are allowed. Blocking inside a nested call runs other threads until this one can continue.
   */
  callGuest(addr: number, args: number[]): number;
  /**
   * Creates a guest thread that starts at addr with args in R0..R3 (a number = one arg). When the entry function
   * returns, the thread exits with R0 as its exit code. If no thread has ever run, the first created thread becomes
   * currentThread, even if suspended, so the loader can callGuest DllMain on it before resuming it.
   */
  createThread(addr: number, args: number | number[], stackSize: number, suspended: boolean): ThreadInfo;
  /** Decrements the suspend count (ResumeThread semantics). */
  resumeThread(thread: ThreadInfo): void;
  /** Process heap (LocalAlloc/malloc/new all use it). Returns 0 on failure. Memory is zeroed if zero=true. */
  heapAlloc(size: number, zero?: boolean): number;
  heapFree(ptr: number): boolean;
  heapRealloc(ptr: number, size: number): number;
  heapSize(ptr: number): number;
  /** VirtualAlloc-style allocation of whole pages anywhere in the user region. Returns 0 on failure. */
  allocPages(size: number, flags: number): number;
  freePages(addr: number): void;
  /** ms since emulator boot, as GetTickCount reports it. */
  tickCount(): number;
  /** Wakes the scheduler so threads blocked on `until` predicates are re-polled now (call after signalling). */
  notify(): void;
  /** Terminates the process: stops all threads, reports exit to the host. */
  exitProcess(code: number): void;
  /**
   * Runs guest threads for about budgetMs of wall time (the worker loop calls this repeatedly).
   * 'busy': more work is ready. 'idle': every thread is blocked; call again after input, a timer or a notify().
   * 'exited': the process has ended.
   */
  runSlice(budgetMs: number): 'busy' | 'idle' | 'exited';
  /** Earliest ms (tickCount clock) at which a blocked thread's timeout expires, or Infinity. Lets the worker sleep. */
  nextWakeTime(): number;
}

// ───────────────────────────── Files, registry, devices (src/fs) ─────────────────────────────

export interface VfsStat {
  isDir: boolean;
  size: number;
  /** FILE_ATTRIBUTE_* */
  attributes: number;
  /** ms since epoch */
  ctime: number;
  mtime: number;
  atime: number;
}

/** An open file or device. Positions are explicit; the Win32 file pointer lives in the handle object (fs). */
export interface OpenFile {
  readonly path: string;
  readonly isDevice: boolean;
  size(): number;
  /** Reads up to buf.length bytes at pos. Returns bytes read (0 at EOF). Synchronous. */
  read(pos: number, buf: Uint8Array): number;
  write(pos: number, data: Uint8Array): number;
  truncate(len: number): void;
  flush(): void;
  close(): void;
}

export interface Vfs {
  /** CE path normalisation: "\\Storage Card\\Bin\\..\\x" → "\\Storage Card\\x". Case-insensitive lookups everywhere. */
  normalize(path: string, cwd?: string): string;
  stat(path: string): VfsStat | null;
  list(path: string): Array<{ name: string } & VfsStat> | null;
  /** Opens a regular file for the kernel's memory-mapped file implementation and other internal users. */
  openFile(path: string, write: boolean): OpenFile | null;
  /** Adds a mount (browser: files from the shell; see shared/protocol MountSpec). */
  mount(spec: import('../shared/protocol').MountSpec): void;
  /** Node/tests only: mounts a host directory read-write. Implemented in src/fs/node-backend.ts, injected by the caller. */
  mountBackend(cePath: string, backend: FsBackend): void;
  unmount(cePath: string): void;
  /** Appends NMEA bytes to the GPS serial device stream (every GPS COM port sees them). */
  pushGpsData(data: string): void;
}

/**
 * The KernelObject behind every handle that CreateFileW / CreateFileForMappingW return (kind 'file').
 * kernel/sys relies on this shape to implement file mappings over handles made by fs.
 */
export interface FileHandleObject extends KernelObject {
  readonly kind: 'file';
  readonly file: OpenFile;
  readonly path: string;
  /** Current Win32 file pointer. */
  pos: number;
  readonly access: { read: boolean; write: boolean };
}

/** A storage backend a mount point is served from. All methods are synchronous. Paths are relative, '/' separated, '' = root. */
export interface FsBackend {
  readonly writable: boolean;
  stat(rel: string): VfsStat | null;
  list(rel: string): Array<{ name: string } & VfsStat> | null;
  open(rel: string, write: boolean, create: boolean, truncate: boolean): OpenFile | null;
  mkdir(rel: string): boolean;
  remove(rel: string): boolean;
  rmdir(rel: string): boolean;
  rename(fromRel: string, toRel: string): boolean;
  setAttributes?(rel: string, attributes: number): boolean;
  setTimes?(rel: string, ctime: number | null, atime: number | null, mtime: number | null): boolean;
}

export interface Registry {
  /** Full key path with hive name, e.g. "HKEY_LOCAL_MACHINE\\SOFTWARE\\Example". */
  getValue(key: string, name: string): { type: number; data: Uint8Array } | null;
  setValue(key: string, name: string, type: number, data: Uint8Array): void;
}

// ───────────────────────────── GWES (src/gwes) ─────────────────────────────

export interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Point {
  x: number;
  y: number;
}

/** A pixel surface. The screen and every DIB section / bitmap are Surfaces. */
export interface Surface {
  readonly width: number;
  readonly height: number;
  /** 1, 4, 8, 16, 24 or 32 */
  readonly bpp: number;
  /** Bytes per row (DWORD aligned). */
  readonly stride: number;
  /** For 16bpp: the masks (default 565: 0xF800, 0x07E0, 0x001F). */
  readonly masks?: { r: number; g: number; b: number };
  /** True if rows are stored bottom-up (positive biHeight DIBs). */
  readonly bottomUp: boolean;
  /** Pixel storage. For DIB sections this aliases guest memory: (re)fetch with bytes() before each use. */
  bytes(): Uint8Array;
  /** Palette for <= 8bpp, as 0x00RRGGBB. */
  palette?: Uint32Array;
}

/** What USER needs from GDI. */
export interface Gdi {
  readonly screen: Surface;
  /**
   * Creates a DC that draws on the screen. origin = window/client origin in screen coordinates; clip = visible area in
   * screen coordinates (already intersected with ancestors and excluding nothing else). Returns an HDC.
   */
  createScreenDC(owner: { hwnd: number; origin: Point; clip: Rect }): number;
  /** Updates origin/clip of a DC made by createScreenDC (window moved). */
  updateScreenDC(hdc: number, owner: { hwnd: number; origin: Point; clip: Rect }): void;
  deleteDC(hdc: number): void;
  /** Helpers for USER-drawn controls and non-client areas. Coordinates are DC (logical) coordinates. */
  fillRect(hdc: number, r: Rect, colorRef: number): void;
  drawText(hdc: number, text: string, r: Rect, format: number): number;
  drawEdge(hdc: number, r: Rect, edge: number, flags: number): void;
  sysColor(index: number): number;
  /** Replaces the contents of a GDI region handle (GetUpdateRgn). Returns false if hrgn is not a region. */
  setRegionRects(hrgn: number, rects: Rect[]): boolean;
  /** Marks a screen area as changed (USER calls it after moving or hiding windows). */
  invalidateScreen(r: Rect): void;
  /** Pushes dirty screen areas to the host display. Called by the worker loop after each time slice. */
  present(): void;
}

/** What GDI and the host need from USER. */
export interface User {
  /** Input from the host, in screen pixels. */
  injectInput(ev: import('../shared/protocol').InputEvent): void;
  /** True if the thread has messages (used by MsgWaitForMultipleObjectsEx). */
  hasMessages(thread: ThreadInfo, wakeMask: number): boolean;
  postMessage(hwnd: number, msg: number, wParam: number, lParam: number): boolean;
  sendMessage(hwnd: number, msg: number, wParam: number, lParam: number): number;
  /** Fires due WM_TIMERs etc; called by the worker loop each slice. */
  tick(nowMs: number): void;
}

// ───────────────────────────── Host & runtime (src/worker) ─────────────────────────────

export interface Logger {
  log(level: LogLevel, source: string, text: string): void;
  debug(source: string, text: string): void;
  info(source: string, text: string): void;
  warn(source: string, text: string): void;
  error(source: string, text: string): void;
}

export interface Host {
  post(msg: FromWorker, transfer?: Transferable[]): void;
  /** The canvas the screen is presented on (worker), or null when frames are posted instead. */
  readonly canvas: OffscreenCanvas | null;
}

/**
 * The runtime object. src/worker/runtime.ts creates it empty and fills one field per factory, in this order:
 * log, host, config, codepage, machine, api, vfs, registry, kernel, loader, gdi, user. Then every register*Apis(rt).
 * A factory must not call into other services while constructing; only store `rt` and use it later.
 */
/**
 * The runtime object. src/worker/runtime.ts creates it empty and fills one field per factory, in this order:
 * log, host, config, codepage, machine, api, vfs, registry, kernel, loader, gdi, user. Then every register*Apis(rt).
 * A factory must not call into other services while constructing; only store `rt` and use it later.
 */
export interface Runtime {
  readonly config: EmulatorConfig;
  readonly machine: Machine;
  readonly api: ApiRegistry;
  readonly loader: Loader;
  readonly kernel: Kernel;
  readonly vfs: Vfs;
  readonly registry: Registry;
  readonly user: User;
  readonly gdi: Gdi;
  readonly host: Host;
  readonly log: Logger;
  /** Shared string codecs (owned by src/coredll/codepage.ts). */
  readonly codepage: Codepage;
}

export interface Codepage {
  /** 949 (Korean, the default ANSI/OEM codepage), 1252, 65001, 0 (=CP_ACP → 949), 1 (=CP_OEMCP → 949). */
  decode(bytes: Uint8Array, codepage?: number): string;
  encode(s: string, codepage?: number): Uint8Array;
  isLeadByte(b: number, codepage?: number): boolean;
}
