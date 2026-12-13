/**
 * Origin Private File System access for the worker: overlay handles opened at mount time, and the key/value storage
 * (one file per key, loaded into memory at init and written behind). Everything degrades to memory without OPFS.
 */
import {
  OPFS_LOCK_RETRIES,
  OPFS_LOCK_RETRY_MS,
  OPFS_OVERLAY_DIR,
  OPFS_STORAGE_DIR,
  OVERLAY_DATA_FILE,
  OVERLAY_META_FILE,
} from './constants';
import type { SyncHandle } from './overlay-store';
import { safeName } from './paths';

type DirHandle = FileSystemDirectoryHandle & { values(): AsyncIterable<FileSystemHandle> };
type FileHandleWithSync = FileSystemFileHandle & { createSyncAccessHandle(): Promise<SyncHandle> };

export async function opfsRoot(): Promise<DirHandle | null> {
  try {
    const storage = (globalThis.navigator as Navigator | undefined)?.storage;
    if (!storage?.getDirectory) return null;
    return (await storage.getDirectory()) as DirHandle;
  } catch {
    return null;
  }
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** Opens a sync access handle, retrying while another (terminating) worker still holds the lock. */
async function openSync(dir: FileSystemDirectoryHandle, name: string): Promise<SyncHandle> {
  const fh = (await dir.getFileHandle(name, { create: true })) as FileHandleWithSync;
  if (typeof fh.createSyncAccessHandle !== 'function') throw new Error('FileSystemSyncAccessHandle is not supported');
  let lastErr: unknown;
  for (let i = 0; i < OPFS_LOCK_RETRIES; i++) {
    try {
      return await fh.createSyncAccessHandle();
    } catch (e) {
      lastErr = e;
      if ((e as DOMException).name !== 'NoModificationAllowedError') break;
      await sleep(OPFS_LOCK_RETRY_MS);
    }
  }
  throw lastErr;
}

/** Opens <root>/wince-overlays/<overlayKey>/{meta.json,data.bin}. */
export async function openOverlayHandles(root: FileSystemDirectoryHandle, overlayKey: string): Promise<{ meta: SyncHandle; data: SyncHandle }> {
  const top = await root.getDirectoryHandle(OPFS_OVERLAY_DIR, { create: true });
  const dir = await top.getDirectoryHandle(safeName(overlayKey), { create: true });
  const meta = await openSync(dir, OVERLAY_META_FILE);
  try {
    return { meta, data: await openSync(dir, OVERLAY_DATA_FILE) };
  } catch (e) {
    meta.close();
    throw e;
  }
}

/** Key/value storage for storage_get/storage_set. */
export class KeyValueStorage {
  private readonly values = new Map<string, Uint8Array>();
  private chain: Promise<void> = Promise.resolve();

  private constructor(
    private readonly dir: FileSystemDirectoryHandle | null,
    private readonly onError: (msg: string) => void,
  ) {}

  /** Loads every stored key. Without OPFS the storage lives in memory for this session. */
  static async open(root: FileSystemDirectoryHandle | null, onError: (msg: string) => void): Promise<KeyValueStorage> {
    if (!root) return new KeyValueStorage(null, onError);
    try {
      const dir = (await root.getDirectoryHandle(OPFS_STORAGE_DIR, { create: true })) as DirHandle;
      const kv = new KeyValueStorage(dir, onError);
      for await (const h of dir.values()) {
        if (h.kind !== 'file') continue;
        const file = await (h as FileSystemFileHandle).getFile();
        kv.values.set(decodeName(h.name), new Uint8Array(await file.arrayBuffer()));
      }
      return kv;
    } catch (e) {
      onError(`OPFS storage unavailable, using memory: ${(e as Error).message ?? e}`);
      return new KeyValueStorage(null, onError);
    }
  }

  get persistent(): boolean {
    return this.dir !== null;
  }

  get(key: string): Uint8Array | null {
    return this.values.get(key) ?? null;
  }

  set(key: string, value: Uint8Array): void {
    const copy = value.slice();
    this.values.set(key, copy);
    const dir = this.dir;
    if (!dir) return;
    // Written behind, in order, so a later set always wins.
    this.chain = this.chain
      .then(async () => {
        if (this.values.get(key) !== copy) return; // superseded before it was written
        const h = await openSync(dir, safeName(key));
        try {
          h.truncate(0);
          h.write(copy, { at: 0 });
          h.flush();
        } finally {
          h.close();
        }
      })
      .catch((e) => this.onError(`Cannot persist storage key "${key}": ${(e as Error).message ?? e}`));
  }

  /** Resolves when every pending write has finished. */
  settle(): Promise<void> {
    return this.chain;
  }
}

/** Inverse of safeName. */
export function decodeName(name: string): string {
  if (name === '%') return '';
  return name.replace(/%([0-9a-f]{4})/g, (_, h: string) => String.fromCharCode(parseInt(h, 16)));
}
