/**
 * Synchronous reads of zip entries served over HTTP Range requests (MountFile.remote). The worker cannot await, so
 * ranges are fetched with synchronous XMLHttpRequest (allowed in dedicated workers).
 * - Stored entries: byte ranges of the archive, through a block cache.
 * - Deflated entries: the compressed span is fetched once and inflated (fflate); results are kept in a byte-bounded
 *   LRU keyed by url + entry offset. An entry larger than the bound is still kept while it is the most recent one.
 */
import { inflateSync } from 'fflate';
import type { RemoteZipEntry } from '../shared/protocol';
import {
  HTTP_OK,
  HTTP_PARTIAL_CONTENT,
  REMOTE_BLOCK,
  REMOTE_INFLATE_CACHE_MAX_BYTES,
  REMOTE_LOCAL_HEADER_PROBE,
  ZIP_LOCAL_EXTRA_LEN_OFFSET,
  ZIP_LOCAL_HEADER_SIZE,
  ZIP_LOCAL_NAME_LEN_OFFSET,
  ZIP_LOCAL_SIG,
  ZIP_METHOD_DEFLATE,
  ZIP_METHOD_STORED,
} from './constants';
import { BlockCache } from './read-cache';

/** Reads bytes [start, end) of the resource at `url` synchronously; may return fewer bytes at the end of the resource. */
export type RangeFetcher = (url: string, start: number, end: number) => Uint8Array;

/** Synchronous XHR with a Range header (workers only). Accepts 206, or 200 with the whole body (then slices it). */
export function syncXhrRangeFetcher(): RangeFetcher {
  return (url, start, end) => {
    const xhr = new XMLHttpRequest();
    xhr.open('GET', url, false);
    xhr.responseType = 'arraybuffer';
    xhr.setRequestHeader('Range', `bytes=${start}-${end - 1}`);
    try {
      xhr.send();
    } catch (e) {
      throw new Error(`Range read of ${url} failed (network error or CORS): ${(e as Error).message}`);
    }
    const body = new Uint8Array(xhr.response as ArrayBuffer);
    if (xhr.status === HTTP_PARTIAL_CONTENT) return body;
    if (xhr.status === HTTP_OK) {
      if (body.length >= end) return body.slice(start, end);
      throw new Error(`Range read of ${url}: the server ignored the Range header`);
    }
    throw new Error(`Range read of ${url} failed: HTTP ${xhr.status}`);
  };
}

export class RemoteZipReader {
  private readonly stored: BlockCache<RemoteZipEntry>;
  /** Inflated entries; insertion order = recency. */
  private readonly inflated = new Map<string, Uint8Array>();
  private inflatedBytes = 0;

  constructor(
    private readonly fetchRange: RangeFetcher = syncXhrRangeFetcher(),
    blockSize = REMOTE_BLOCK,
    private readonly inflateMax = REMOTE_INFLATE_CACHE_MAX_BYTES,
  ) {
    this.stored = new BlockCache<RemoteZipEntry>(
      (e, pos, len) => this.exact(e.url, this.dataOffset(e) + pos, this.dataOffset(e) + pos + len),
      blockSize,
    );
  }

  /** Reads [pos, pos+len) of the entry's uncompressed data. The caller clamps to the entry size. */
  read(e: RemoteZipEntry, pos: number, len: number): Uint8Array {
    if (len <= 0) return new Uint8Array(0);
    if (e.method === ZIP_METHOD_STORED) return this.stored.read(e, e.size, pos, len);
    if (e.method === ZIP_METHOD_DEFLATE) return this.inflate(e).slice(pos, pos + len);
    throw new Error(`Unsupported compression method ${String(e.method)} in ${e.url}`);
  }

  clear(): void {
    this.stored.clear();
    this.inflated.clear();
    this.inflatedBytes = 0;
  }

  private exact(url: string, start: number, end: number): Uint8Array {
    const got = this.fetchRange(url, start, end);
    if (got.length < end - start) throw new Error(`Range read of ${url} at ${start}: short response (${got.length} of ${end - start} bytes)`);
    return got.length === end - start ? got : got.subarray(0, end - start);
  }

  /** Resolves (and remembers on the entry) where its data starts: the local header's name/extra lengths can differ from the central directory. */
  private dataOffset(e: RemoteZipEntry): number {
    if (e.dataOffset !== undefined) return e.dataOffset;
    const h = this.fetchRange(e.url, e.headerOffset, e.headerOffset + REMOTE_LOCAL_HEADER_PROBE);
    if (h.length < ZIP_LOCAL_HEADER_SIZE) throw new Error(`Zip local header at ${e.headerOffset} of ${e.url} is truncated`);
    const v = new DataView(h.buffer, h.byteOffset, h.byteLength);
    if (v.getUint32(0, true) !== ZIP_LOCAL_SIG) throw new Error(`No zip local header at ${e.headerOffset} of ${e.url}`);
    const off = ZIP_LOCAL_HEADER_SIZE + v.getUint16(ZIP_LOCAL_NAME_LEN_OFFSET, true) + v.getUint16(ZIP_LOCAL_EXTRA_LEN_OFFSET, true);
    e.dataOffset = e.headerOffset + off;
    return e.dataOffset;
  }

  private inflate(e: RemoteZipEntry): Uint8Array {
    const key = `${e.url}#${e.headerOffset}`;
    const hit = this.inflated.get(key);
    if (hit) {
      this.inflated.delete(key);
      this.inflated.set(key, hit);
      return hit;
    }
    const start = this.dataOffset(e);
    const raw = this.exact(e.url, start, start + e.csize);
    const out = inflateSync(raw, { out: new Uint8Array(e.size) });
    if (out.length !== e.size) throw new Error(`Inflated size ${out.length} of ${e.url} entry at ${e.headerOffset} differs from ${e.size}`);
    this.inflated.set(key, out);
    this.inflatedBytes += out.length;
    for (const [k, v] of this.inflated) {
      if (this.inflatedBytes <= this.inflateMax || k === key) break;
      this.inflated.delete(k);
      this.inflatedBytes -= v.length;
    }
    return out;
  }
}
