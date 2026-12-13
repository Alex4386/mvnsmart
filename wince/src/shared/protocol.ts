/**
 * Messages between the main thread (shell UI, src/shell + src/gps) and the emulator worker (src/host/worker.ts).
 * Everything here must be structured-cloneable.
 */

export interface GpsFix {
  /** ms since epoch (UTC) of the fix */
  time: number;
  lat: number;
  lon: number;
  /** metres above sea level, or null */
  alt: number | null;
  /** m/s, or null */
  speed: number | null;
  /** degrees clockwise from true north, or null */
  heading: number | null;
  /** horizontal accuracy in metres, or null */
  accuracy: number | null;
  /** satellites to report; the generator invents a plausible constellation when absent */
  satellites?: number;
}

/** One file of a mounted folder. `path` uses '/' separators and is relative to the mount root. */
export interface MountFile {
  path: string;
  file: File;
}

export interface MountSpec {
  /** CE path the folder appears at, e.g. "\\Storage Card". */
  cePath: string;
  /** Files from <input webkitdirectory> or a recursively walked FileSystemDirectoryHandle. Read-only base layer. */
  files: MountFile[];
  /** Directory paths (relative, '/' separated) that exist but may be empty. */
  dirs: string[];
  /** Writes go to an overlay persisted in OPFS under this key. Same key across sessions = same saved writes. */
  overlayKey: string;
}

export interface EmulatorConfig {
  screenWidth: number;
  screenHeight: number;
  /** Registry values to create before the program starts. Keys like "HKEY_LOCAL_MACHINE\\SOFTWARE\\X". */
  registrySeed: RegistrySeedEntry[];
  /** COM port names that deliver the NMEA stream, e.g. ["COM1:", "COM2:", ...]. Empty = every COMn:. */
  gpsPorts: string[];
  /** Log every HLE call. Very slow. */
  traceApi: boolean;
}

export interface RegistrySeedEntry {
  key: string;
  value: string;
  type: 'REG_SZ' | 'REG_DWORD' | 'REG_BINARY' | 'REG_MULTI_SZ';
  /** REG_SZ: string. REG_DWORD: number. REG_BINARY: hex string. REG_MULTI_SZ: string[]. */
  data: string | number | string[];
}

export type InputEvent =
  | { kind: 'pointer'; action: 'down' | 'move' | 'up'; x: number; y: number }
  | { kind: 'key'; action: 'down' | 'up'; vk: number; char?: string };

export type ToWorker =
  | { type: 'init'; config: EmulatorConfig; canvas?: OffscreenCanvas; wasmUrl: string }
  | { type: 'mount'; spec: MountSpec }
  | { type: 'unmount'; cePath: string }
  | { type: 'list'; reqId: number; cePath: string }
  | { type: 'run'; exePath: string; cmdLine: string }
  | { type: 'stop' }
  | { type: 'input'; event: InputEvent }
  /** Raw NMEA sentences (with "$" and "\r\n") appended to the GPS serial stream. */
  | { type: 'nmea'; data: string }
  | { type: 'setConfig'; config: Partial<EmulatorConfig> };

export interface DirEntry {
  name: string;
  isDir: boolean;
  size: number;
  /** ms since epoch */
  mtime: number;
}

export type LogLevel = 'debug' | 'info' | 'warn' | 'error';

export interface LogRecord {
  level: LogLevel;
  source: string;
  text: string;
  /** ms since epoch */
  time: number;
}

export type FromWorker =
  /** The wasm is loaded and an emulator exists (sent after every successful init). */
  | { type: 'ready' }
  /** init failed (e.g. wince.wasm missing); the message is meant for the user. */
  | { type: 'initError'; message: string }
  | { type: 'log'; level: LogLevel; source: string; text: string }
  /** Log lines batched by the worker (the emulator can log thousands of lines per second). */
  | { type: 'logs'; lines: LogRecord[] }
  /** Result of a 'mount': persistent = writes go to OPFS, otherwise to memory for this session only. */
  | { type: 'mounted'; cePath: string; ok: boolean; persistent: boolean; error?: string }
  | { type: 'listResult'; reqId: number; entries: DirEntry[] | null; error?: string }
  | { type: 'state'; state: 'idle' | 'running' | 'exited' | 'crashed'; detail?: string }
  /** Sent only when no OffscreenCanvas was given in init: a full RGBA frame. */
  | { type: 'frame'; width: number; height: number; rgba: ArrayBuffer }
  | { type: 'audio'; op: 'play'; id: number; wav: ArrayBuffer; loop: boolean }
  | { type: 'audio'; op: 'stop'; id: number | null }
  | { type: 'audio'; op: 'volume'; value: number }
  /** About once a second while running: mips and apiCalls as reported by the emulator, frames = presents in the last second. */
  | { type: 'stats'; mips: number; frames: number; apiCalls: number }
  | { type: 'crash'; reason: string; pc: number; regs: number[]; backtrace: string[] };
