/**
 * Synchronous reads of zip entries served over HTTP Range requests (MountFile.remote). The worker cannot await, so
 * ranges are fetched with synchronous XMLHttpRequest (allowed in dedicated workers).
 * Nothing is fetched or decompressed twice in a worker: results are kept as Blobs (the browser may page large Blobs
 * out to disk), shared by every mount of the same URL.
 * - Stored entries: the archive is fetched in REMOTE_CHUNK pieces, each kept as a Blob.
 * - Deflated entries: deflate has no random access, so an entry is inflated as a stream, only as far as reads need:
 *   compressed data is fetched in REMOTE_INFLATE_FEED pieces and pushed through a streaming inflater, whose output is
 *   kept as REMOTE_INFLATE_PART Blobs. A later read past the inflated end continues from the saved inflater.
 * Small reads go through a block cache of hot blocks over both.
 */
import { Inflate } from 'fflate';
import type { RemoteZipEntry } from '../shared/protocol';
import {
  HTTP_OK,
  HTTP_PARTIAL_CONTENT,
  REMOTE_BUSY_MIN_BYTES,
  REMOTE_CHUNK,
  REMOTE_INFLATE_FEED,
  REMOTE_INFLATE_PART,
  REMOTE_LOCAL_HEADER_PROBE,
  REMOTE_PROGRESS_MS,
  ZIP_LOCAL_EXTRA_LEN_OFFSET,
  ZIP_LOCAL_HEADER_SIZE,
  ZIP_LOCAL_NAME_LEN_OFFSET,
  ZIP_LOCAL_SIG,
  ZIP_METHOD_DEFLATE,
  ZIP_METHOD_STORED,
} from './constants';
import { CancelledError } from '../shared/cancel';
import type { BusyProgress } from '../shared/busy';
import { BlockCache, type BlobReader } from './read-cache';

/** Reads bytes [start, end) of the resource at `url` synchronously; may return fewer bytes at the end of the resource. */
export type RangeFetcher = (url: string, start: number, end: number) => Uint8Array;
export type BlobMaker = (parts: (Uint8Array | Blob)[]) => Blob;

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

/** Partly inflated deflated entry: its output so far as Blob parts, and the inflater to continue from. */
export interface InflateState {
  /** Output Blobs and where each starts in the entry. */
  parts: { start: number; blob: Blob }[];
  /** Output bytes in `parts`. */
  produced: number;
  /** Compressed bytes pushed so far. */
  consumed: number;
  inflater: Inflate;
  /** Output of the last push not yet turned into a part. */
  pending: Uint8Array[];
  pendingBytes: number;
  done: boolean;
}

/** Downloaded data kept as Blobs by key (URL + part), and inflate progress by entry. */
export interface RemoteBlobStore {
  blobs: Map<string, Blob>;
  inflates: Map<string, InflateState>;
}

export function newRemoteBlobStore(): RemoteBlobStore {
  return { blobs: new Map(), inflates: new Map() };
}

/** The worker's store: survives remounts and emulator restarts, so nothing is downloaded twice. */
export const sharedRemoteBlobs: RemoteBlobStore = newRemoteBlobStore();

/** Fetches `n` bytes at `start`, failing on a short response. */
export function fetchExact(fetchRange: RangeFetcher, url: string, start: number, n: number): Uint8Array {
  const got = fetchRange(url, start, start + n);
  if (got.length < n) throw new Error(`Range read of ${url} at ${start}: short response (${got.length} of ${n} bytes)`);
  return got.length === n ? got : got.subarray(0, n);
}

export interface RemoteZipOptions {
  readBlob: BlobReader;
  makeBlob?: BlobMaker;
  store?: RemoteBlobStore;
  /** Fetch unit for stored data. */
  chunk?: number;
  /** Compressed bytes per fetch, and output bytes per Blob part, of deflated entries. */
  inflateFeed?: number;
  inflatePart?: number;
  /** Progress of a long inflate (text), null when it ends. */
  onBusy?: (progress: BusyProgress | null) => void;
  /** Polled while inflating: true aborts with CancelledError (progress so far is kept). */
  cancelled?: () => boolean;
  /** Name of an entry for progress messages. */
  nameOf?: (e: RemoteZipEntry) => string;
  now?: () => number;
}

export class RemoteZipReader {
  /** Hot blocks of every entry. */
  private readonly hot: BlockCache<RemoteZipEntry>;
  private readonly readBlob: BlobReader;
  private readonly makeBlob: BlobMaker;
  private readonly store: RemoteBlobStore;
  private readonly chunk: number;
  private readonly feed: number;
  private readonly part: number;
  private readonly onBusy: (progress: BusyProgress | null) => void;
  private readonly nameOf: (e: RemoteZipEntry) => string;
  private readonly now: () => number;
  private readonly cancelled: () => boolean;

  constructor(
    private readonly fetchRange: RangeFetcher,
    opts: RemoteZipOptions,
  ) {
    this.readBlob = opts.readBlob;
    this.makeBlob = opts.makeBlob ?? ((parts) => new Blob(parts as BlobPart[]));
    this.store = opts.store ?? sharedRemoteBlobs;
    this.chunk = opts.chunk ?? REMOTE_CHUNK;
    this.feed = opts.inflateFeed ?? REMOTE_INFLATE_FEED;
    this.part = opts.inflatePart ?? REMOTE_INFLATE_PART;
    this.onBusy = opts.onBusy ?? (() => undefined);
    this.nameOf = opts.nameOf ?? ((e) => `entry at ${e.headerOffset}`);
    this.now = opts.now ?? (() => Date.now());
    this.cancelled = opts.cancelled ?? (() => false);
    this.hot = new BlockCache<RemoteZipEntry>((e, pos, len) =>
      e.method === ZIP_METHOD_STORED ? this.archive(e.url, this.dataOffset(e) + pos, len) : this.inflatedRange(e, pos, len),
    );
  }

  /** Reads [pos, pos+len) of the entry's uncompressed data. The caller clamps to the entry size. */
  read(e: RemoteZipEntry, pos: number, len: number): Uint8Array {
    if (len <= 0) return new Uint8Array(0);
    if (e.method !== ZIP_METHOD_STORED && e.method !== ZIP_METHOD_DEFLATE) {
      throw new Error(`Unsupported compression method ${String(e.method)} in ${e.url}`);
    }
    return this.hot.read(e, e.size, pos, len);
  }

  /** Drops the hot blocks; downloaded and inflated data stays in the store. */
  clear(): void {
    this.hot.clear();
  }

  /** [start, start+len) of the archive at `url`, from its chunk Blobs (each fetched on first use). */
  private archive(url: string, start: number, len: number): Uint8Array {
    const out = new Uint8Array(len);
    let n = 0;
    while (n < len) {
      const i = Math.floor((start + n) / this.chunk);
      const key = `${url}#chunk${this.chunk}:${i}`;
      let blob = this.store.blobs.get(key);
      if (!blob) {
        // The last chunk may be short: take what the server has.
        const got = this.fetchRange(url, i * this.chunk, (i + 1) * this.chunk);
        blob = this.makeBlob([got.length > this.chunk ? got.subarray(0, this.chunk) : got]);
        this.store.blobs.set(key, blob);
      }
      const o = start + n - i * this.chunk;
      const take = Math.min(len - n, blob.size - o);
      if (take <= 0) throw new Error(`Range read of ${url} at ${start + n}: beyond the end of the archive`);
      out.set(this.readBlob(blob, o, take), n);
      n += take;
    }
    return out;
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

  private inflateState(e: RemoteZipEntry): InflateState {
    const key = `${e.url}#inflate:${e.headerOffset}`;
    let st = this.store.inflates.get(key);
    if (!st) {
      const s: InflateState = { parts: [], produced: 0, consumed: 0, inflater: new Inflate(), pending: [], pendingBytes: 0, done: false };
      s.inflater.ondata = (data, final) => {
        if (data.length) {
          // Copy: the inflater may reuse its buffer.
          s.pending.push(data.slice());
          s.pendingBytes += data.length;
        }
        if (final) s.done = true;
      };
      this.store.inflates.set(key, s);
      st = s;
    }
    return st;
  }

  /** Turns pending output into parts: whole REMOTE_INFLATE_PART pieces, or everything when `all`. */
  private flush(st: InflateState, all: boolean): void {
    while (st.pendingBytes >= this.part || (all && st.pendingBytes > 0)) {
      const n = Math.min(this.part, st.pendingBytes);
      const buf = new Uint8Array(n);
      let k = 0;
      while (k < n) {
        const head = st.pending[0];
        const take = Math.min(n - k, head.length);
        buf.set(head.subarray(0, take), k);
        k += take;
        if (take === head.length) st.pending.shift();
        else st.pending[0] = head.subarray(take);
      }
      st.pendingBytes -= n;
      st.parts.push({ start: st.produced, blob: this.makeBlob([buf]) });
      st.produced += n;
    }
  }

  /** Inflates until the output covers `end` (or the entry ends). */
  private inflateTo(e: RemoteZipEntry, st: InflateState, end: number): void {
    if (st.produced >= end || st.done) return;
    const base = this.dataOffset(e);
    const from = st.produced;
    const busy = end - from >= REMOTE_BUSY_MIN_BYTES;
    let last = 0;
    try {
      while (st.produced + st.pendingBytes < end && !st.done) {
        // Checked between feeds, so the inflater stays consistent and a later read resumes here.
        if (this.cancelled()) throw new CancelledError(`Decompressing ${this.nameOf(e)} was cancelled`);
        if (st.consumed >= e.csize) throw new Error(`${this.nameOf(e)}: deflate data ended before ${e.size} bytes`);
        const n = Math.min(this.feed, e.csize - st.consumed);
        const raw = fetchExact(this.fetchRange, e.url, base + st.consumed, n);
        st.consumed += n;
        st.inflater.push(raw, st.consumed >= e.csize);
        this.flush(st, false);
        const t = this.now();
        if (busy && t - last >= REMOTE_PROGRESS_MS) {
          last = t;
          this.onBusy({ action: 'Decompressing', file: this.nameOf(e), done: st.produced + st.pendingBytes, total: e.size });
        }
      }
      this.flush(st, true);
      if (st.done && st.produced !== e.size) throw new Error(`Inflated size ${st.produced} of ${this.nameOf(e)} differs from ${e.size}`);
    } finally {
      if (busy) this.onBusy(null);
    }
  }

  /** [pos, pos+len) of a deflated entry's output. */
  private inflatedRange(e: RemoteZipEntry, pos: number, len: number): Uint8Array {
    const st = this.inflateState(e);
    this.inflateTo(e, st, pos + len);
    const out = new Uint8Array(len);
    let n = 0;
    // Binary search for the part holding pos.
    let lo = 0;
    let hi = st.parts.length - 1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (st.parts[mid].start <= pos) lo = mid;
      else hi = mid - 1;
    }
    for (let i = lo; i < st.parts.length && n < len; i++) {
      const p = st.parts[i];
      const o = pos + n - p.start;
      const take = Math.min(len - n, p.blob.size - o);
      if (take <= 0) continue;
      out.set(this.readBlob(p.blob, o, take), n);
      n += take;
    }
    return n === len ? out : out.slice(0, n);
  }
}
