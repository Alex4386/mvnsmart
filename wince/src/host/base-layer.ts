/**
 * The read-only base layer of a mount: the files of a MountSpec arranged as a case-insensitive tree.
 * File data is read synchronously in slices (FileReaderSync over File.slice in the worker, or HTTP Range requests for
 * remote zip entries); whole files are never loaded (except remote deflated entries, inflated on first read).
 */
import type { MountSpec, RemoteZipEntry } from '../shared/protocol';
import { baseName, normPath, parentPath } from './paths';
import { BlockCache, type BlobReader } from './read-cache';
import { RemoteZipReader } from './remote-zip';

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
  readonly root: BaseNode;

  /**
   * @param dirTime mtime reported for directories (the spec has no directory times).
   * @param remote reader for remote zip entries; a synchronous-XHR reader is created on first use when omitted.
   */
  constructor(
    spec: Pick<MountSpec, 'files' | 'dirs'>,
    readBlob: BlobReader,
    dirTime: number = Date.now(),
    remote?: RemoteZipReader,
  ) {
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
      const lastModified = f.remote ? f.remote.mtime : (f.file as File).lastModified;
      const node: BaseNode = {
        path: p,
        name: baseName(p),
        isDir: false,
        file: f.file ?? null,
        size: f.remote ? f.remote.size : f.file.size,
        mtime: Number.isFinite(lastModified) ? lastModified : dirTime,
        children: null,
      };
      if (f.remote) node.remote = f.remote;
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
    if ((!node.file && !node.remote) || pos >= node.size || len <= 0) return new Uint8Array(0);
    if (pos < 0) return new Uint8Array(0);
    const n = Math.min(len, node.size - pos);
    if (node.remote) {
      this.remoteReader ??= new RemoteZipReader();
      return this.remoteReader.read(node.remote, pos, n);
    }
    return this.cache.read(node.file!, node.size, pos, n);
  }

  /** Drops cached file data (when the mount goes away). */
  dropCache(): void {
    this.cache.clear();
    this.remoteReader?.clear();
  }
}
