/**
 * 7z archives via 7z-wasm (7-Zip 24.09 compiled with Emscripten; LGPL-2.1 with the unRAR restriction, see the package's
 * License.txt). The library (~1.6 MB wasm) is loaded lazily, only when a 7z archive is mounted.
 *
 * Only the headers are read when mounting (a local File, or a URL through HTTP Range requests); every file becomes a
 * MountFile.sevenZip that the emulator worker extracts on first read (host/sevenzip-reader.ts).
 *
 * In browsers 7-Zip runs in a worker that reads the archive synchronously without copying it. Without Worker support
 * (Node, tests) it runs in this thread over an in-memory copy.
 */
import type { MountFile, SevenZipArchive, SevenZipEntry } from '../../shared/protocol';
import type { ByteSource } from '../../host/sevenzip';
import type { CollectedFolder, ProgressFn } from '../mount';
import { assembleFolder, entryPath } from './assemble';
import type { SevenZipMessage, SevenZipRequest } from './sevenzip-run';

function isNode(): boolean {
  return typeof process !== 'undefined' && !!process.versions?.node;
}

let nextId = 1;
function archiveId(): string {
  return `7z-${Date.now().toString(36)}-${(nextId++).toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

/** Runs a request in a worker (browsers) or in this thread over an in-memory copy (Node); `onMessage` sees every reply. */
async function request(req: SevenZipRequest, label: string, onMessage: (m: SevenZipMessage) => boolean | void): Promise<void> {
  if (typeof Worker !== 'undefined' && !isNode()) {
    const worker = new Worker(new URL('./sevenzip.worker.ts', import.meta.url), { type: 'module', name: 'archive-7z' });
    return new Promise<void>((resolve, reject) => {
      worker.onmessage = (ev: MessageEvent<SevenZipMessage>) => {
        const m = ev.data;
        if (m.type === 'error') {
          worker.terminate();
          reject(new Error(`${label}: ${m.message}`));
        } else if (onMessage(m) === true) {
          worker.terminate();
          resolve();
        }
      };
      worker.onerror = (ev) => {
        worker.terminate();
        reject(new Error(`${label}: the 7z worker failed${ev.message ? `: ${ev.message}` : ''}`));
      };
      worker.postMessage(req);
    });
  }
  const [{ SevenZipSession }, { run7z }] = await Promise.all([import('../../host/sevenzip'), import('./sevenzip-run')]);
  const archive = req.op === 'read' ? req.entry.archive : req.archive;
  const bytes = await archiveBytes(archive);
  const source = (): ByteSource => ({ size: bytes.length, read: (pos, len) => bytes.slice(pos, pos + len) });
  const session = await SevenZipSession.load();
  // Blobs cannot be read synchronously here: remember the bytes of every Blob made.
  const mem = new Map<Blob, Uint8Array>();
  const readBlob = (b: Blob, pos: number, len: number): Uint8Array => mem.get(b)!.slice(pos, pos + len);
  const makeBlob = (parts: (Uint8Array | Blob)[]): Blob => {
    const arrays = parts.map((p) => (p instanceof Uint8Array ? p : mem.get(p)!));
    const all = new Uint8Array(arrays.reduce((n, a) => n + a.length, 0));
    let o = 0;
    for (const a of arrays) {
      all.set(a, o);
      o += a.length;
    }
    const b = new Blob([all as BlobPart]);
    mem.set(b, all);
    return b;
  };
  try {
    run7z(req, { session, source, readBlob, makeBlob, post: (m) => void onMessage(m) });
  } catch (e) {
    throw new Error(`${label}: ${(e as Error).message}`);
  }
}

async function archiveBytes(a: SevenZipArchive): Promise<Uint8Array> {
  if (a.file) return new Uint8Array(await a.file.arrayBuffer());
  if (a.url) return new Uint8Array(await (await fetch(a.url)).arrayBuffer());
  throw new Error('the archive has neither a file nor a URL');
}

/** Lists the archive and makes every file an on-demand MountFile.sevenZip. */
async function collectListed(archive: SevenZipArchive, onProgress: ProgressFn): Promise<CollectedFolder> {
  let listed: Extract<SevenZipMessage, { type: 'listed' }>['entries'] = [];
  await request({ op: 'list', archive }, archive.name, (m) => {
    if (m.type !== 'listed') return false;
    listed = m.entries;
    return true;
  });
  const files: MountFile[] = [];
  const dirs: string[] = [];
  listed.forEach((item, index) => {
    const path = entryPath({ name: item.path, isDir: item.isDir });
    if (path === null) return;
    if (item.isDir) {
      dirs.push(path);
      return;
    }
    if (item.size === 0 || item.block < 0) {
      files.push({ path, file: new File([], path.slice(path.lastIndexOf('/') + 1), { lastModified: item.mtime }) });
      return;
    }
    const sevenZip: SevenZipEntry = { archive, path: item.path, index, block: item.block, size: item.size, mtime: item.mtime };
    files.push({ path, sevenZip });
  });
  onProgress(files.length, '');
  return assembleFolder(archive.name, files, dirs);
}

/** Mounts a local 7z archive (a picked File, or one downloaded into a Blob); files are extracted on demand. */
export function collect7z(file: File, onProgress: ProgressFn = () => undefined): Promise<CollectedFolder> {
  return collectListed({ id: archiveId(), name: file.name, size: file.size, file }, onProgress);
}

/** Mounts a 7z archive at a URL that honours Range requests; files are extracted on demand. */
export function collectRemote7z(url: string, size: number, name: string, onProgress: ProgressFn = () => undefined): Promise<CollectedFolder> {
  return collectListed({ id: archiveId(), name, size, url }, onProgress);
}

/** One entry's data (e.g. a profile file), extracted now. */
export async function read7zEntry(entry: SevenZipEntry): Promise<Uint8Array> {
  let file: File | null = null;
  await request({ op: 'read', entry }, entry.archive.name, (m) => {
    if (m.type !== 'data') return false;
    file = m.file;
    return true;
  });
  return new Uint8Array(await (file as unknown as File).arrayBuffer());
}
