/**
 * Persistent storage of a copy-on-write overlay in two pre-opened synchronous handles:
 * - meta: JSON of every overlay entry (files, directories, whiteouts),
 * - data: file contents as extents (offset + capacity) of one big file.
 *
 * OPFS can only create files asynchronously, but the HLE's file calls are synchronous. So the handles are opened once
 * at mount time (FileSystemSyncAccessHandle) and every overlay file lives inside them. Without OPFS the same code runs
 * over in-memory handles.
 */
import { COPY_CHUNK, OVERLAY_META_VERSION, OVERLAY_MIN_EXTENT } from './constants';
import { fromUtf8, utf8 } from './structs';

/** The subset of FileSystemSyncAccessHandle the overlay uses. */
export interface SyncHandle {
  read(buf: Uint8Array, opts: { at: number }): number;
  write(buf: Uint8Array, opts: { at: number }): number;
  getSize(): number;
  truncate(size: number): void;
  flush(): void;
  close(): void;
}

/** A growable in-memory SyncHandle: the fallback when OPFS is unavailable, and the test fake. */
export class MemSyncHandle implements SyncHandle {
  private buf = new Uint8Array(0);
  private len = 0;
  closed = false;
  flushes = 0;

  read(dst: Uint8Array, { at }: { at: number }): number {
    if (at >= this.len) return 0;
    const n = Math.min(dst.length, this.len - at);
    dst.set(this.buf.subarray(at, at + n));
    return n;
  }

  write(src: Uint8Array, { at }: { at: number }): number {
    this.ensure(at + src.length);
    this.buf.set(src, at);
    this.len = Math.max(this.len, at + src.length);
    return src.length;
  }

  getSize(): number {
    return this.len;
  }

  truncate(size: number): void {
    this.ensure(size);
    if (size < this.len) this.buf.fill(0, size, this.len);
    this.len = size;
  }

  flush(): void {
    this.flushes++;
  }

  close(): void {
    this.closed = true;
  }

  private ensure(n: number): void {
    if (n <= this.buf.length) return;
    const next = new Uint8Array(Math.max(n, this.buf.length * 2, 1024));
    next.set(this.buf.subarray(0, this.len));
    this.buf = next;
  }
}

export type EntryKind = 'file' | 'dir' | 'whiteout';

export interface OverlayEntry {
  /** Normalized path with the original case. */
  path: string;
  kind: EntryKind;
  /** Directories: hides every base child (the directory was deleted and created again). */
  opaque?: boolean;
  /** Files not copied up yet: the base path whose data they still show (set by rename/set_times of base files). */
  src?: string;
  /** Files with own data: the extent in the data file. */
  off?: number;
  cap?: number;
  size?: number;
  ctime: number;
  mtime: number;
  atime: number;
}

interface MetaFile {
  version: number;
  entries: OverlayEntry[];
}

interface Extent {
  off: number;
  cap: number;
}

export class OverlayStore {
  readonly entries = new Map<string, OverlayEntry>();
  /** Free extents, sorted by offset, coalesced. */
  private free: Extent[] = [];
  /** End of the used part of the data file. */
  private end = 0;
  private dirty = false;

  constructor(
    private readonly meta: SyncHandle,
    private readonly data: SyncHandle,
  ) {
    this.load();
  }

  private load(): void {
    const size = this.meta.getSize();
    if (size === 0) return;
    const bytes = new Uint8Array(size);
    this.meta.read(bytes, { at: 0 });
    let parsed: MetaFile;
    try {
      parsed = JSON.parse(fromUtf8(bytes)) as MetaFile;
    } catch {
      throw new Error('overlay metadata is corrupt');
    }
    if (parsed.version !== OVERLAY_META_VERSION || !Array.isArray(parsed.entries)) {
      throw new Error(`unsupported overlay metadata version ${parsed.version}`);
    }
    const used: Extent[] = [];
    for (const e of parsed.entries) {
      this.entries.set(e.path.toLowerCase(), e);
      if (e.kind === 'file' && e.off !== undefined && e.cap !== undefined && e.cap > 0) used.push({ off: e.off, cap: e.cap });
    }
    // Free space = the gaps between used extents.
    used.sort((a, b) => a.off - b.off);
    let pos = 0;
    for (const u of used) {
      if (u.off > pos) this.free.push({ off: pos, cap: u.off - pos });
      pos = Math.max(pos, u.off + u.cap);
    }
    this.end = pos;
  }

  /** Writes the metadata if it changed, then flushes both handles. */
  sync(): void {
    // Data first: metadata must never point at extents whose contents are not on disk yet.
    this.data.flush();
    if (this.dirty) {
      const bytes = utf8(JSON.stringify({ version: OVERLAY_META_VERSION, entries: [...this.entries.values()] } satisfies MetaFile));
      this.meta.truncate(0);
      this.meta.write(bytes, { at: 0 });
      this.dirty = false;
    }
    this.meta.flush();
  }

  /** Marks the metadata changed. `now` = structural change, written immediately. */
  touch(now = false): void {
    this.dirty = true;
    if (now) this.sync();
  }

  close(): void {
    this.sync();
    this.meta.close();
    this.data.close();
  }

  get(key: string): OverlayEntry | undefined {
    return this.entries.get(key);
  }

  set(e: OverlayEntry): void {
    this.entries.set(e.path.toLowerCase(), e);
    this.touch(true);
  }

  delete(key: string): void {
    const e = this.entries.get(key);
    if (!e) return;
    this.release(e);
    this.entries.delete(key);
    this.touch(true);
  }

  /** Frees the data extent of an entry. */
  release(e: OverlayEntry): void {
    if (e.off !== undefined && e.cap !== undefined && e.cap > 0) this.freeExtent({ off: e.off, cap: e.cap });
    delete e.off;
    delete e.cap;
  }

  // ── Extent allocation ──

  private alloc(need: number): Extent {
    const cap = Math.max(OVERLAY_MIN_EXTENT, need);
    for (let i = 0; i < this.free.length; i++) {
      const f = this.free[i];
      if (f.cap >= cap) {
        const ext = { off: f.off, cap };
        if (f.cap === cap) this.free.splice(i, 1);
        else this.free[i] = { off: f.off + cap, cap: f.cap - cap };
        return ext;
      }
    }
    const ext = { off: this.end, cap };
    this.end += cap;
    if (this.data.getSize() < this.end) this.data.truncate(this.end);
    return ext;
  }

  private freeExtent(x: Extent): void {
    let i = 0;
    while (i < this.free.length && this.free[i].off < x.off) i++;
    this.free.splice(i, 0, { ...x });
    // Coalesce with neighbours.
    if (i + 1 < this.free.length && this.free[i].off + this.free[i].cap === this.free[i + 1].off) {
      this.free[i].cap += this.free[i + 1].cap;
      this.free.splice(i + 1, 1);
    }
    if (i > 0 && this.free[i - 1].off + this.free[i - 1].cap === this.free[i].off) {
      this.free[i - 1].cap += this.free[i].cap;
      this.free.splice(i, 1);
      i--;
    }
    // Give back a free tail.
    const last = this.free[this.free.length - 1];
    if (last && last.off + last.cap === this.end) {
      this.end = last.off;
      this.free.pop();
      this.data.truncate(this.end);
    }
  }

  /** Free extents (for tests). */
  freeList(): ReadonlyArray<Readonly<Extent>> {
    return this.free;
  }

  dataEnd(): number {
    return this.end;
  }

  // ── File data ──

  /** Gives a file entry its own extent of at least `size` bytes, filled by `fill(pos, len)` chunks. */
  materialize(e: OverlayEntry, size: number, fill: (pos: number, len: number) => Uint8Array): void {
    const ext = size > 0 ? this.alloc(size) : { off: 0, cap: 0 };
    for (let pos = 0; pos < size; pos += COPY_CHUNK) {
      const chunk = fill(pos, Math.min(COPY_CHUNK, size - pos));
      this.data.write(chunk, { at: ext.off + pos });
      if (chunk.length < Math.min(COPY_CHUNK, size - pos)) {
        // Source shorter than expected: zero the rest of this chunk.
        this.data.write(new Uint8Array(Math.min(COPY_CHUNK, size - pos) - chunk.length), { at: ext.off + pos + chunk.length });
      }
    }
    e.off = ext.off;
    e.cap = ext.cap;
    e.size = size;
    delete e.src;
    this.touch(true);
  }

  read(e: OverlayEntry, pos: number, len: number): Uint8Array {
    const size = e.size ?? 0;
    if (pos >= size || len <= 0 || e.off === undefined) return new Uint8Array(0);
    const out = new Uint8Array(Math.min(len, size - pos));
    const n = this.data.read(out, { at: e.off + pos });
    return n === out.length ? out : out.subarray(0, n);
  }

  /** Ensures the entry's extent holds `need` bytes, moving the data to a larger extent if necessary. */
  private reserve(e: OverlayEntry, need: number): void {
    const cap = e.cap ?? 0;
    if (need <= cap && e.off !== undefined) return;
    const size = e.size ?? 0;
    const ext = this.alloc(Math.max(need, cap * 2));
    for (let pos = 0; pos < size; pos += COPY_CHUNK) {
      const chunk = new Uint8Array(Math.min(COPY_CHUNK, size - pos));
      this.data.read(chunk, { at: (e.off ?? 0) + pos });
      this.data.write(chunk, { at: ext.off + pos });
    }
    this.release(e);
    e.off = ext.off;
    e.cap = ext.cap;
  }

  write(e: OverlayEntry, pos: number, bytes: Uint8Array): number {
    const size = e.size ?? 0;
    const endPos = pos + bytes.length;
    this.reserve(e, Math.max(endPos, size));
    if (pos > size) this.zero(e.off! + size, pos - size); // the gap reads as zeros
    this.data.write(bytes, { at: e.off! + pos });
    if (endPos > size) e.size = endPos;
    this.touch();
    return bytes.length;
  }

  truncate(e: OverlayEntry, len: number): void {
    const size = e.size ?? 0;
    if (len > size) {
      this.reserve(e, len);
      this.zero(e.off! + size, len - size);
    }
    e.size = len;
    this.touch();
  }

  private zero(at: number, len: number): void {
    for (let p = 0; p < len; p += COPY_CHUNK) this.data.write(new Uint8Array(Math.min(COPY_CHUNK, len - p)), { at: at + p });
  }
}
