/**
 * The read-only base layer of a mount: the files of a MountSpec arranged as a case-insensitive tree.
 * File data is read synchronously in slices (FileReaderSync over File.slice in the worker, or HTTP Range requests for
 * remote zip entries); whole files are never loaded (except remote deflated entries, inflated on first read, and 7z
 * entries, extracted on first read by a SevenZipReader).
 */
import { type MountSpec, type RemoteZipEntry, type SevenZipEntry, mountFileInfo } from '../shared/protocol';
import { baseName, normPath, parentPath } from './paths';
import { BlockCache, type BlobReader } from './read-cache';
import { RemoteZipReader, syncXhrRangeFetcher } from './remote-zip';
import type { BusyProgress } from '../shared/busy';
import type { SevenZipReader } from './sevenzip-reader';

/** Reads `len` bytes at `pos` of a blob synchronously. */
export type { BlobReader };

export interface BaseNode {
  /** Normalized path with the original case. */
  path: string;
  name: string;
  isDir: boolean;
  file: Blob | null;
  /** Set for files served over HTTP Range requests (then `file` is null). */
  remote?: RemoteZipEntry;
  /** Set for files inside a 7z archive, extracted on first read (then `file` is null). */
  sevenZip?: SevenZipEntry;
  size: number;
  /** ms since the Unix epoch */
  mtime: number;
  /** Children by case-folded name (directories only). */
  children: Map<string, BaseNode> | null;
}

/** FileReaderSync-based reader; only available in workers. */
export function fileReaderSyncReader(): BlobReader {
  const reader = new FileReaderSync();
  return (blob, pos, len) => new Uint8Array(reader.readAsArrayBuffer(blob.slice(pos, pos + len)));
}

export class BaseLayer {
  private readonly nodes = new Map<string, BaseNode>();
  private readonly cache: BlockCache;
  private remoteReader: RemoteZipReader | null;
  private readonly readBlob: BlobReader;
  /** Paths of remote entries, for progress messages. */
  private readonly remoteNames = new WeakMap<object, string>();
  readonly root: BaseNode;

  /**
   * @param dirTime mtime reported for directories (the spec has no directory times).
   * @param remote reader for remote zip entries; a synchronous-XHR reader is created on first use when omitted.
   * @param sevenZip extractor for 7z entries (required when the spec has any).
   */
  constructor(
    spec: Pick<MountSpec, 'files' | 'dirs'>,
    readBlob: BlobReader,
    dirTime: number = Date.now(),
    remote?: RemoteZipReader,
    private readonly sevenZip: SevenZipReader | null = null,
    private readonly onBusy?: (progress: BusyProgress | null) => void,
    private readonly cancelled?: () => boolean,
  ) {
    this.readBlob = readBlob;
    this.cache = new BlockCache(readBlob);
    this.remoteReader = remote ?? null;
    this.root = { path: '', name: '', isDir: true, file: null, size: 0, mtime: dirTime, children: new Map() };
    this.nodes.set('', this.root);
    for (const d of spec.dirs) this.ensureDir(normPath(d), dirTime);
    for (const f of spec.files) {
      const p = normPath(f.path);
      if (p === '') continue;
      const parent = this.ensureDir(parentPath(p), dirTime);
      if (!parent) continue;
      const key = p.toLowerCase();
      const existing = this.nodes.get(key);
      if (existing?.isDir) continue; // a file cannot shadow a directory
      const info = mountFileInfo(f);
      const node: BaseNode = {
        path: p,
        name: baseName(p),
        isDir: false,
        file: f.file ?? null,
        size: info.size,
        mtime: Number.isFinite(info.mtime) ? info.mtime : dirTime,
        children: null,
      };
      if (f.remote) {
        node.remote = f.remote;
        this.remoteNames.set(f.remote, p);
      }
      if (f.sevenZip) {
        node.sevenZip = f.sevenZip;
        sevenZip?.register(f.sevenZip);
      }
      this.nodes.set(key, node);
      parent.children!.set(node.name.toLowerCase(), node);
    }
  }

  private ensureDir(p: string, time: number): BaseNode | null {
    const key = p.toLowerCase();
    const found = this.nodes.get(key);
    if (found) return found.isDir ? found : null;
    const parent = this.ensureDir(parentPath(p), time);
    if (!parent) return null;
    const node: BaseNode = { path: p, name: baseName(p), isDir: true, file: null, size: 0, mtime: time, children: new Map() };
    this.nodes.set(key, node);
    parent.children!.set(node.name.toLowerCase(), node);
    return node;
  }

  /** Looks up a case-folded normalized key. */
  get(key: string): BaseNode | null {
    return this.nodes.get(key) ?? null;
  }

  /** Reads up to `len` bytes of a base file at `pos` into a new array (short at end of file). */
  read(node: BaseNode, pos: number, len: number): Uint8Array {
    if ((!node.file && !node.remote && !node.sevenZip) || pos >= node.size || len <= 0) return new Uint8Array(0);
    if (pos < 0) return new Uint8Array(0);
    const n = Math.min(len, node.size - pos);
    if (node.remote) {
      this.remoteReader ??= new RemoteZipReader(syncXhrRangeFetcher(), { readBlob: this.readBlob, onBusy: this.onBusy, cancelled: this.cancelled, nameOf: (e) => this.remoteNames.get(e) ?? 'a file' });
      return this.remoteReader.read(node.remote, pos, n);
    }
    if (node.sevenZip) {
      if (!this.sevenZip) throw new Error(`${node.path}: no 7z extractor`);
      return this.cache.read(this.sevenZip.blobOf(node.sevenZip), node.size, pos, n);
    }
    return this.cache.read(node.file!, node.size, pos, n);
  }

  /** Drops cached file data (when the mount goes away). Downloaded remote data stays (sharedRemoteBlobs). */
  dropCache(): void {
    this.cache.clear();
    this.remoteReader?.clear();
    this.sevenZip?.clear();
  }
}
