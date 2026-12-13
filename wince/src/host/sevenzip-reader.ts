/**
 * On-demand extraction of 7z entries for the base layer (MountFile.sevenZip). Nothing is extracted at mount time; the
 * first read of a file runs 7-Zip over the archive (a local File, or a URL through synchronous HTTP Range requests).
 *
 * 7z archives are usually solid: a file can only be decoded together with every file before it in its block. So:
 * - the first read in a block extracts the requested file and the uncached files before it (decoded anyway);
 * - a later miss in the same block extracts all of the block's remaining files, so a block is decoded at most twice.
 * Extracted files are kept as Blobs (the browser may move large blobs to disk); fetched packed data of remote
 * archives is kept as Blob chunks, so the second pass over a block does not download it again.
 */
import type { SevenZipArchive, SevenZipEntry } from '../shared/protocol';
import { SEVENZIP_BLOB_PART, SEVENZIP_FETCH_CHUNK, SEVENZIP_PROGRESS_MS } from './constants';
import type { BlobReader } from './read-cache';
import { type RangeFetcher, type RemoteBlobStore, sharedRemoteBlobs, syncXhrRangeFetcher } from './remote-zip';
import { CancelledError } from '../shared/cancel';
import { type ByteSource, SevenZipSession } from './sevenzip';

export interface SevenZipReaderOptions {
  readBlob: BlobReader;
  fetchRange?: RangeFetcher;
  /** Builds a Blob from parts (tests hook it to read blobs back synchronously). */
  makeBlob?: (parts: (Uint8Array | Blob)[]) => Blob;
  /** Progress of a running extraction; null when it ends. */
  onBusy?: (text: string | null) => void;
  now?: () => number;
  /** Polled while extracting: true aborts 7-Zip (the extraction is redone on the next read). */
  cancelled?: () => boolean;
  /** Overrides how an archive's bytes are read (default: the File through readBlob, or the URL through fetchRange). */
  sourceFor?: (a: SevenZipArchive) => ByteSource;
}

interface ArchiveState {
  archive: SevenZipArchive;
  /** Path of the archive in the 7-Zip session (attached on first extraction). */
  path: string | null;
  /** Entries by block, in archive order. */
  blocks: Map<number, SevenZipEntry[]>;
  /** Blocks decoded at least once. */
  touched: Set<number>;
  /** Extracted data by entry path. */
  data: Map<string, Blob>;
}

/** Text for progress messages, e.g. "12.3 MB". */
function mb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** Remote archive bytes through Range requests, in chunks kept as Blobs (shared by every mount of the URL). */
export function remoteByteSource(
  url: string,
  size: number,
  fetchRange: RangeFetcher,
  makeBlob: (p: (Uint8Array | Blob)[]) => Blob,
  readBlob: BlobReader,
  store: RemoteBlobStore = sharedRemoteBlobs,
): ByteSource {
  const key = (i: number) => `${url}#7z${SEVENZIP_FETCH_CHUNK}:${i}`;
  const blobs = store.blobs;
  let hot: { index: number; bytes: Uint8Array } | null = null;
  const chunk = (i: number): Uint8Array => {
    if (hot?.index === i) return hot.bytes;
    const start = i * SEVENZIP_FETCH_CHUNK;
    const end = Math.min(size, start + SEVENZIP_FETCH_CHUNK);
    const kept = blobs.get(key(i));
    let bytes: Uint8Array;
    if (kept) bytes = readBlob(kept, 0, end - start);
    else {
      bytes = fetchRange(url, start, end);
      if (bytes.length < end - start) throw new Error(`Range read of ${url} at ${start}: short response (${bytes.length} of ${end - start} bytes)`);
      if (bytes.length > end - start) bytes = bytes.subarray(0, end - start);
      blobs.set(key(i), makeBlob([bytes]));
    }
    hot = { index: i, bytes };
    return bytes;
  };
  return {
    size,
    read(pos, len) {
      const out = new Uint8Array(len);
      let n = 0;
      while (n < len) {
        const i = Math.floor((pos + n) / SEVENZIP_FETCH_CHUNK);
        const c = chunk(i);
        const o = pos + n - i * SEVENZIP_FETCH_CHUNK;
        const take = Math.min(len - n, c.length - o);
        out.set(c.subarray(o, o + take), n);
        n += take;
      }
      return out;
    },
  };
}

export class SevenZipReader {
  private readonly archives = new Map<string, ArchiveState>();
  private readonly sources = new Map<string, ByteSource>();
  private readonly readBlob: BlobReader;
  private readonly fetchRange: RangeFetcher | undefined;
  private readonly makeBlob: (parts: (Uint8Array | Blob)[]) => Blob;
  private readonly onBusy: (text: string | null) => void;
  private readonly now: () => number;
  private readonly sourceFor: ((a: SevenZipArchive) => ByteSource) | undefined;
  private readonly cancelled: () => boolean;

  constructor(
    private readonly session: SevenZipSession,
    opts: SevenZipReaderOptions,
  ) {
    this.readBlob = opts.readBlob;
    this.fetchRange = opts.fetchRange;
    this.makeBlob = opts.makeBlob ?? ((parts) => new Blob(parts as BlobPart[]));
    this.onBusy = opts.onBusy ?? (() => undefined);
    this.now = opts.now ?? (() => Date.now());
    this.sourceFor = opts.sourceFor;
    this.cancelled = opts.cancelled ?? (() => false);
  }

  /** Makes an entry known (its block's file list drives what is extracted together). */
  register(e: SevenZipEntry): void {
    let st = this.archives.get(e.archive.id);
    if (!st) {
      st = { archive: e.archive, path: null, blocks: new Map(), touched: new Set(), data: new Map() };
      this.archives.set(e.archive.id, st);
    }
    const list = st.blocks.get(e.block) ?? [];
    if (!list.some((x) => x.path === e.path)) {
      list.push(e);
      list.sort((a, b) => a.index - b.index);
    }
    st.blocks.set(e.block, list);
  }

  /** The entry's data as a Blob, extracting it (and its block neighbours, see above) on first use. */
  blobOf(e: SevenZipEntry): Blob {
    this.register(e);
    const st = this.archives.get(e.archive.id)!;
    const hit = st.data.get(e.path);
    if (hit) return hit;
    const list = st.blocks.get(e.block)!;
    const want = st.touched.has(e.block) ? list.filter((x) => !st.data.has(x.path)) : list.filter((x) => x.index <= e.index && !st.data.has(x.path));
    st.touched.add(e.block);
    this.extract(st, want, e);
    const got = st.data.get(e.path);
    if (!got) throw new Error(`${e.archive.name}: 7-Zip did not extract ${e.path}`);
    return got;
  }

  /** Drops extracted data and fetched chunks. */
  clear(): void {
    this.archives.clear();
    this.sources.clear();
  }

  private source(a: SevenZipArchive): ByteSource {
    let src = this.sources.get(a.id);
    if (src) return src;
    if (this.sourceFor) src = this.sourceFor(a);
    else if (a.file) {
      const file = a.file;
      src = { size: file.size, read: (pos, len) => this.readBlob(file, pos, len) };
    } else if (a.url) {
      src = remoteByteSource(a.url, a.size, this.fetchRange ?? syncXhrRangeFetcher(), this.makeBlob, this.readBlob);
    } else throw new Error(`${a.name}: the archive has neither a file nor a URL`);
    this.sources.set(a.id, src);
    return src;
  }

  private extract(st: ArchiveState, want: SevenZipEntry[], target: SevenZipEntry): void {
    st.path ??= this.session.attach(this.source(st.archive));
    const byPath = new Map(want.map((x) => [x.path, x]));
    const parts = new Map<string, { done: Blob[]; pending: Uint8Array[]; pendingBytes: number; total: number }>();
    const total = want.reduce((n, x) => n + x.size, 0);
    let got = 0;
    let lastReport = 0;
    const report = (force: boolean): void => {
      const t = this.now();
      if (!force && t - lastReport < SEVENZIP_PROGRESS_MS) return;
      lastReport = t;
      this.onBusy(`Extracting ${target.path} from ${st.archive.name}: ${mb(got)} of ${mb(total)}`);
    };
    report(true);
    try {
      this.session.extract(st.path, [...byPath.keys()], this.cancelled, (path, chunk) => {
        if (!byPath.has(path)) return;
        let p = parts.get(path);
        if (!p) {
          p = { done: [], pending: [], pendingBytes: 0, total: 0 };
          parts.set(path, p);
        }
        p.pending.push(chunk.slice());
        p.pendingBytes += chunk.length;
        p.total += chunk.length;
        if (p.pendingBytes >= SEVENZIP_BLOB_PART) {
          p.done.push(this.makeBlob(p.pending));
          p.pending = [];
          p.pendingBytes = 0;
        }
        got += chunk.length;
        report(false);
      });
    } catch (e) {
      if (this.cancelled()) throw new CancelledError(`Extracting ${target.path} from ${st.archive.name} was cancelled`);
      throw e;
    } finally {
      this.onBusy(null);
    }
    for (const [path, e] of byPath) {
      const p = parts.get(path);
      const size = p?.total ?? 0;
      if (size !== e.size) throw new Error(`${st.archive.name}: ${path} extracted to ${size} bytes instead of ${e.size}`);
      if (!p) {
        st.data.set(path, this.makeBlob([]));
        continue;
      }
      const blobs = p.pending.length ? [...p.done, this.makeBlob(p.pending)] : p.done;
      st.data.set(path, blobs.length === 1 ? blobs[0] : this.makeBlob(blobs));
    }
  }
}
