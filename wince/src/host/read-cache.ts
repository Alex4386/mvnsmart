/**
 * An LRU cache of fixed-size blocks over synchronous blob reads. Every FileReaderSync call is a round trip to the
 * browser's blob store, and the guest reads files in small pieces (ReadFile of a few hundred bytes, 4 KiB pages of a
 * memory-mapped map file), so small reads go through whole cached blocks. Large reads bypass the cache.
 */
import { READ_CACHE_BLOCK, READ_CACHE_MAX_BYTES, READ_CACHE_MAX_SPAN_BLOCKS } from './constants';

export type BlobReader = (blob: Blob, pos: number, len: number) => Uint8Array;

/** Caches blocks of any source object (a Blob, or a remote zip entry); `reader` reads [pos, pos+len) of it. */
export class BlockCache<S extends object = Blob> {
  /** Insertion order = recency (a hit is moved to the end). */
  private readonly blocks = new Map<string, Uint8Array>();
  private readonly ids = new WeakMap<S, number>();
  private nextId = 1;
  private bytes = 0;

  constructor(
    private readonly reader: (src: S, pos: number, len: number) => Uint8Array,
    private readonly blockSize = READ_CACHE_BLOCK,
    private readonly maxBytes = READ_CACHE_MAX_BYTES,
    private readonly maxSpan = READ_CACHE_MAX_SPAN_BLOCKS,
  ) {}

  /** Reads [pos, pos+len) of a blob of `size` bytes. The caller guarantees 0 <= pos < size and pos+len <= size. */
  read(blob: S, size: number, pos: number, len: number): Uint8Array {
    const bs = this.blockSize;
    const first = Math.floor(pos / bs);
    const last = Math.floor((pos + len - 1) / bs);
    if (last - first + 1 > this.maxSpan) return this.reader(blob, pos, len);
    const id = this.idOf(blob);
    if (first === last) {
      const b = this.block(id, blob, size, first);
      const o = pos - first * bs;
      return b.slice(o, o + len);
    }
    const out = new Uint8Array(len);
    let n = 0;
    for (let i = first; i <= last; i++) {
      const b = this.block(id, blob, size, i);
      const from = i === first ? pos - first * bs : 0;
      const part = b.subarray(from, Math.min(b.length, from + (len - n)));
      out.set(part, n);
      n += part.length;
      if (b.length < bs) break; // short block: end of the data
    }
    return n === len ? out : out.slice(0, n);
  }

  /** Cached bytes (for tests). */
  get cachedBytes(): number {
    return this.bytes;
  }

  clear(): void {
    this.blocks.clear();
    this.bytes = 0;
  }

  private idOf(blob: S): number {
    let id = this.ids.get(blob);
    if (id === undefined) {
      id = this.nextId++;
      this.ids.set(blob, id);
    }
    return id;
  }

  private block(id: number, blob: S, size: number, index: number): Uint8Array {
    const key = `${id}:${index}`;
    const hit = this.blocks.get(key);
    if (hit) {
      this.blocks.delete(key);
      this.blocks.set(key, hit);
      return hit;
    }
    const start = index * this.blockSize;
    const data = this.reader(blob, start, Math.max(0, Math.min(this.blockSize, size - start)));
    this.blocks.set(key, data);
    this.bytes += data.length;
    for (const [k, v] of this.blocks) {
      if (this.bytes <= this.maxBytes || k === key) break;
      this.blocks.delete(k);
      this.bytes -= v.length;
    }
    return data;
  }
}
