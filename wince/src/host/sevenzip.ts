/**
 * 7-Zip (the 7z-wasm package: 7zz 24.09 built with Emscripten; LGPL-2.1 with the unRAR restriction, see its
 * License.txt) driven without copying archives into its virtual file system:
 * - Input: each archive is a file node whose reads call a synchronous ByteSource (FileReaderSync over a File, or
 *   synchronous HTTP Range requests), so 7-Zip reads only what it needs: the headers to list, and the packed data of
 *   the blocks it decodes.
 * - Output: writes to files under SEVENZIP_OUT_DIR are handed to a sink as they happen and never stored, so memory
 *   stays flat whatever the extracted size.
 * Synchronous: runs in workers (the archive worker, and the emulator worker that extracts on first read).
 */
import type { SevenZipModule } from '7z-wasm';
import {
  EMSCRIPTEN_EINVAL,
  EMSCRIPTEN_EIO,
  SEEK_CUR,
  SEEK_END,
  SEVENZIP_ARCHIVE_DIR,
  SEVENZIP_ARCHIVE_MODE,
  SEVENZIP_EXIT_WARNING,
  SEVENZIP_LIST_FILE,
  SEVENZIP_OUT_DIR,
} from './constants';

/** Synchronous random access to archive bytes. `read` returns exactly `len` bytes (the caller clamps to `size`). */
export interface ByteSource {
  readonly size: number;
  read(pos: number, len: number): Uint8Array;
}

/** One item of an archive listing. */
export interface ListedEntry {
  path: string;
  isDir: boolean;
  size: number;
  /** Solid block number; -1 for items without data (directories, empty files). */
  block: number;
  /** ms since the Unix epoch (0 when unknown). */
  mtime: number;
}

/** Receives extracted data: `chunk` is only valid during the call (copy it to keep it). */
export type ExtractSink = (path: string, chunk: Uint8Array) => void;

// Emscripten FS internals used here (not in 7z-wasm's typings).
interface EmStream {
  path?: string;
  position: number;
  node: EmNode;
}
interface EmNode {
  id: number;
  mode: number;
  size: number;
  contents: Record<string, unknown>;
  node_ops: object;
  stream_ops: object;
}
interface EmFS {
  write(stream: EmStream, buffer: Int8Array | Uint8Array, offset: number, length: number, position?: number, canOwn?: boolean): number;
  createNode(parent: EmNode, name: string, mode: number, dev: number): EmNode;
  lookupPath(path: string): { node: EmNode };
  ErrnoError: new (errno: number) => Error;
  mkdir(path: string): void;
  writeFile(path: string, data: string | Uint8Array): void;
  readdir(path: string): string[];
  stat(path: string): { mode: number };
  isDir(mode: number): boolean;
  unlink(path: string): void;
  rmdir(path: string): void;
  analyzePath(path: string): { exists: boolean };
}

function isNode(): boolean {
  return typeof process !== 'undefined' && !!process.versions?.node;
}

/** One 7-Zip instance. 7zz runs to completion per call; calls must not overlap (they cannot: everything is synchronous). */
const NEVER = (): boolean => false;

export class SevenZipSession {
  /** Polled by the archive reads and output writes of an extraction. */
  private cancelled: () => boolean = NEVER;
  private readonly out: string[] = [];
  private readonly err: string[] = [];
  private sink: ExtractSink | null = null;
  private nextName = 1;

  private constructor(private readonly sz: SevenZipModule) {}

  /** Loads the 7-Zip wasm (~1.6 MB, fetched once per worker). `wasmUrl` is needed in browsers. */
  static async load(wasmUrl?: string): Promise<SevenZipSession> {
    const { default: SevenZip } = await import('7z-wasm');
    let self: SevenZipSession | null = null;
    const sz = await SevenZip({
      ...(wasmUrl ? { locateFile: () => wasmUrl } : {}),
      print: (s) => self?.out.push(s),
      printErr: (s) => self?.err.push(s),
    });
    self = new SevenZipSession(sz);
    self.install();
    return self;
  }

  private get fs(): EmFS {
    return this.sz.FS as unknown as EmFS;
  }

  private install(): void {
    const fs = this.fs;
    fs.mkdir(SEVENZIP_ARCHIVE_DIR);
    fs.mkdir(SEVENZIP_OUT_DIR);
    const write = fs.write.bind(fs);
    const prefix = `${SEVENZIP_OUT_DIR}/`;
    // Divert extracted data to the sink (the file nodes stay empty).
    fs.write = (stream, buffer, offset, length, position, canOwn) => {
      if (this.sink && stream.path?.startsWith(prefix)) {
        // An I/O error makes 7-Zip stop and exit cleanly (another exception would unwind through its wasm).
        if (this.cancelled()) throw new fs.ErrnoError(EMSCRIPTEN_EIO);
        this.sink(stream.path.slice(prefix.length), new Uint8Array(buffer.buffer, buffer.byteOffset + offset, length));
        stream.position += length;
        return length;
      }
      return write(stream, buffer, offset, length, position, canOwn);
    };
  }

  /** Makes `src` readable by 7-Zip; returns the path to pass to list/extract. */
  attach(src: ByteSource): string {
    const fs = this.fs;
    const name = `a${this.nextName++}`;
    const node = fs.createNode(fs.lookupPath(SEVENZIP_ARCHIVE_DIR).node, name, SEVENZIP_ARCHIVE_MODE, 0);
    node.size = src.size;
    const ErrnoError = fs.ErrnoError;
    node.node_ops = {
      getattr: (n: EmNode) => {
        const t = new Date(0);
        return { dev: 1, ino: n.id, mode: n.mode, nlink: 1, uid: 0, gid: 0, rdev: 0, size: n.size, atime: t, mtime: t, ctime: t, blksize: 4096, blocks: Math.ceil(n.size / 4096) };
      },
      setattr: () => undefined,
    };
    node.stream_ops = {
      read: (_s: EmStream, buffer: Int8Array, offset: number, length: number, position: number) => {
        if (this.cancelled()) throw new ErrnoError(EMSCRIPTEN_EIO);
        if (position >= src.size) return 0;
        const n = Math.min(length, src.size - position);
        buffer.set(src.read(position, n) as unknown as ArrayLike<number>, offset);
        return n;
      },
      llseek: (s: EmStream, offset: number, whence: number) => {
        const p = offset + (whence === SEEK_CUR ? s.position : whence === SEEK_END ? src.size : 0);
        if (p < 0) throw new ErrnoError(EMSCRIPTEN_EINVAL);
        return p;
      },
    };
    node.contents = {};
    return `${SEVENZIP_ARCHIVE_DIR}/${name}`;
  }

  /** Lists the archive at `path` (from attach). */
  list(path: string): ListedEntry[] {
    this.run(['l', '-slt', '-sccUTF-8', '-p-', path]);
    return parseSlt(this.out);
  }

  /**
   * Extracts `names` (paths inside the archive) from the archive at `path`, streaming their data to `sink` in archive
   * order. Solid blocks are decoded from their start, so everything before a selected file in its block is decoded too.
   */
  extract(path: string, names: readonly string[], cancelled: () => boolean, sink: ExtractSink): void {
    if (names.length === 0) return;
    this.fs.writeFile(SEVENZIP_LIST_FILE, names.join('\n'));
    this.sink = sink;
    this.cancelled = cancelled;
    try {
      this.run(['x', path, `-o${SEVENZIP_OUT_DIR}`, '-y', '-p-', '-bso0', '-bsp0', '-spd', '-sccUTF-8', '-scsUTF-8', `-i@${SEVENZIP_LIST_FILE}`]);
    } finally {
      this.sink = null;
      this.cancelled = NEVER;
      this.clearOut(SEVENZIP_OUT_DIR, false);
    }
  }

  private run(args: string[]): void {
    this.out.length = 0;
    this.err.length = 0;
    // Emscripten's exit handling sets process.exitCode in Node; keep the host process's value.
    const savedExit = isNode() ? process.exitCode : undefined;
    let code: number;
    try {
      code = this.sz.callMain(args) as unknown as number;
    } catch (e) {
      // C++ exceptions surface as numbers (seen for archives with encrypted headers).
      const detail = this.errorText() || (e instanceof Error ? e.message : `exception ${String(e)}`);
      throw new Error(`7-Zip could not read the archive (encrypted or corrupt?): ${detail}`);
    } finally {
      if (isNode()) process.exitCode = savedExit;
    }
    if (typeof code === 'number' && code > SEVENZIP_EXIT_WARNING) {
      const detail = this.errorText() || `exit code ${code}`;
      const hint = /password|encrypted/i.test(detail) ? ' (password-protected archives are not supported)' : '';
      throw new Error(`7-Zip failed${hint}: ${detail}`);
    }
  }

  private errorText(): string {
    return this.err.filter((l) => l.trim()).join(' ').trim();
  }

  /** Removes what 7-Zip left under `dir` (empty files and directories). */
  private clearOut(dir: string, removeSelf: boolean): void {
    const fs = this.fs;
    for (const name of fs.readdir(dir)) {
      if (name === '.' || name === '..') continue;
      const p = `${dir}/${name}`;
      if (fs.isDir(fs.stat(p).mode)) this.clearOut(p, true);
      else fs.unlink(p);
    }
    if (removeSelf) fs.rmdir(dir);
  }
}

/** "2024-01-02 03:04:05.1234567" (UTC in the wasm build) to ms; 0 when absent or malformed. */
function parseTime(s: string | undefined): number {
  const m = /^(\d{4})-(\d\d)-(\d\d) (\d\d):(\d\d):(\d\d)(?:\.(\d+))?$/.exec(s?.trim() ?? '');
  if (!m) return 0;
  const ms = m[7] ? Math.floor(Number(`0.${m[7]}`) * 1000) : 0;
  return Date.UTC(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6], ms);
}

/** Parses `7zz l -slt` output: the item records after the "----------" separator, one "Key = value" per line. */
export function parseSlt(lines: readonly string[]): ListedEntry[] {
  const start = lines.findIndex((l) => l.trim() === '----------');
  if (start < 0) return [];
  const out: ListedEntry[] = [];
  let rec: Record<string, string> | null = null;
  const flush = (): void => {
    if (!rec || rec.Path === undefined) return;
    const attrs = rec.Attributes ?? '';
    const isDir = rec.Folder === '+' || attrs.startsWith('D');
    const block = rec.Block !== undefined && rec.Block !== '' ? Number(rec.Block) : -1;
    out.push({ path: rec.Path, isDir, size: Number(rec.Size) || 0, block: isDir ? -1 : block, mtime: parseTime(rec.Modified) });
  };
  for (const line of lines.slice(start + 1)) {
    const eq = line.indexOf(' = ');
    if (line.startsWith('Path = ')) {
      flush();
      rec = {};
    }
    if (rec && eq > 0) rec[line.slice(0, eq)] = line.slice(eq + 3);
  }
  flush();
  return out;
}
