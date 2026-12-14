/**
 * Messages between the main thread (shell UI, src/shell + src/gps) and the emulator worker (src/host/worker.ts).
 * Everything here must be structured-cloneable.
 */
import type { BusyProgress } from './busy';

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

/**
 * A zip entry read on demand over HTTP Range requests (the worker uses synchronous XHR).
 * Offsets are absolute in the archive at `url`.
 */
export interface RemoteZipEntry {
  /** Absolute URL of the archive. */
  url: string;
  /** Offset of the entry's local file header. */
  headerOffset: number;
  /** Offset of the entry data, when already known; otherwise read from the local header on first access. */
  dataOffset?: number;
  /** 0 = stored, 8 = deflate. */
  method: 0 | 8;
  /** Compressed and uncompressed sizes. */
  csize: number;
  size: number;
  /** ms since the Unix epoch */
  mtime: number;
}

/**
 * A 7z archive whose files are extracted on demand (host/sevenzip-reader.ts): a local File, or a URL read with HTTP
 * Range requests. 7z archives are usually solid, so a file is decoded together with the files before it in its block.
 */
export interface SevenZipArchive {
  /** Identifies the archive across its entries (they are cloned separately). */
  id: string;
  name: string;
  size: number;
  url?: string;
  file?: File;
}

/** A file inside a SevenZipArchive. */
export interface SevenZipEntry {
  archive: SevenZipArchive;
  /** Path inside the archive, as 7-Zip lists it ('/' separators). */
  path: string;
  /** Position in the archive's listing; files of a solid block are decoded in this order. */
  index: number;
  /** Solid block (folder) number. */
  block: number;
  size: number;
  /** ms since the Unix epoch */
  mtime: number;
}

/** One file of a mounted folder. `path` uses '/' separators and is relative to the mount root. */
export type MountFile =
  | { path: string; file: File; remote?: undefined; sevenZip?: undefined }
  | { path: string; file?: undefined; remote: RemoteZipEntry; sevenZip?: undefined }
  | { path: string; file?: undefined; remote?: undefined; sevenZip: SevenZipEntry };

/** Size and mtime of a mount file, whatever backs it. */
export function mountFileInfo(f: MountFile): { size: number; mtime: number } {
  if (f.file) return { size: f.file.size, mtime: f.file.lastModified };
  if (f.remote) return { size: f.remote.size, mtime: f.remote.mtime };
  return { size: f.sevenZip.size, mtime: f.sevenZip.mtime };
}

export interface MountSpec {
  /** CE path the folder appears at, e.g. "\\Storage Card". */
  cePath: string;
  /** Files from <input webkitdirectory>, a walked FileSystemDirectoryHandle, or an archive. Read-only base layer. */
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
  /** Serial devices that carry GPS data, each in its protocol. Empty = every COMn: port carries NMEA. */
  gpsOutputs: GpsOutput[];
  /** Provide gpsapi.dll (GPS Intermediate Driver), for programs that read GPS through GPSID. */
  gpsApi: boolean;
  /** Log every HLE call. Very slow. */
  traceApi: boolean;
  /** DLLs the device has that are not part of CE (OEM drivers, ...). */
  hostDlls?: HostDllSpec[];
  /** Source of the profile script (shared/profile-script.ts) whose `hostDlls` are added to these. */
  profileScript?: string;
  /** Bytes written into module images as they load (hle/src/patch.rs). */
  patches?: BinaryPatch[];
  /** SystemParametersInfo(SPI_GETOEMINFO): the device's model string, which some programs check. Missing = default. */
  oemInfo?: string;
}

/**
 * A binary patch of a module image, applied after relocations and before its code runs. The place is an RVA or an
 * address at the module's preferred image base (as a disassembler shows it). With `expect`, the patch applies only
 * where those bytes are (so it skips other builds of the file). Bytes are hex, in memory order.
 */
export interface BinaryPatch {
  /** File name, e.g. "app.exe" or "engine.dll". */
  module: string;
  rva?: number;
  addr?: number;
  bytes: string;
  expect?: string;
  name?: string;
}

/**
 * A host DLL. name: its file name ("oem.dll"). One of:
 * - image: the DLL file, base64. Placed in \Windows.
 * - exports: JavaScript plugin; export name -> source of `(ctx, a0, a1, ...) => number | { ret, lastError }`
 *   (ctx: data, mem, setLastError, log; see host/host-dlls.ts). An empty source declares the export only.
 * - wasm: WebAssembly plugin, base64; its exported functions are the exports (imports: host/host-dlls.ts).
 * data: plugin data (ctx.data for JS; data_size/data_read for wasm, as JSON unless it is a string).
 */
export type HostDllSpec =
  | { name: string; image: string }
  | { name: string; data?: unknown; exports: Record<string, string> }
  | { name: string; data?: unknown; wasm: string };

export type GpsProtocol = 'nmea' | 'sirf' | 'ubx';
export type NmeaSentence = 'RMC' | 'GGA' | 'GSA' | 'GSV' | 'VTG' | 'ZDA';

/** One serial device that carries GPS data. */
export interface GpsOutput {
  /** Stream-driver name: "COM2:", "GPD0:", ... */
  device: string;
  protocol: GpsProtocol;
  /** NMEA only: the sentences to send; missing or empty = all. */
  sentences?: NmeaSentence[];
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
  /** cancel: shared memory of a CancelFlag (shared/cancel.ts) the shell sets on stop. */
  | { type: 'init'; config: EmulatorConfig; canvas?: OffscreenCanvas; wasmUrl: string; cancel?: SharedArrayBuffer }
  | { type: 'mount'; spec: MountSpec }
  | { type: 'unmount'; cePath: string }
  | { type: 'list'; reqId: number; cePath: string }
  | { type: 'run'; exePath: string; cmdLine: string }
  | { type: 'stop' }
  | { type: 'input'; event: InputEvent }
  /** This second's position (null = no fix at `time`): every GPS output encodes it in its protocol. */
  | { type: 'gpsFix'; fix: GpsFix | null; time: number }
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
  /** waveOut streams: 'data' is interleaved s16le PCM to play right after the stream's previous data. */
  | { type: 'wave'; op: 'open'; id: number; channels: number; rate: number }
  | { type: 'wave'; op: 'data'; id: number; pcm: ArrayBuffer }
  | { type: 'wave'; op: 'reset' | 'close'; id: number }
  /** A long blocking operation (extracting from a 7z archive) is in progress; null when it ends. */
  | { type: 'busy'; progress: BusyProgress | null }
  /** About once a second while running: mips and apiCalls as reported by the emulator, frames = presents in the last second. */
  | { type: 'stats'; mips: number; frames: number; apiCalls: number }
  | { type: 'crash'; reason: string; pc: number; regs: number[]; backtrace: string[] };
