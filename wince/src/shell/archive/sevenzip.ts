/**
 * 7z archives via 7z-wasm (7-Zip 24.09 compiled with Emscripten; LGPL-2.1 with the unRAR restriction, see the package's
 * License.txt). The library (~1.6 MB wasm) is loaded lazily, only when a 7z archive is mounted.
 *
 * Memory: in browsers extraction runs in a worker that mounts the archive with WORKERFS (read lazily, not copied), but
 * 7-Zip writes every extracted file into the worker's in-memory FS before we can hand it out, so peak memory is about
 * the total uncompressed size; each file becomes a Blob and is deleted from the FS right after. The Blobs stay in
 * memory (or the browser's blob store) for the life of the mount. Without Worker support (Node, tests) the whole
 * archive is also copied into memory.
 */
import type { MountFile } from '../../shared/protocol';
import type { CollectedFolder, ProgressFn } from '../mount';
import { assembleFolder, entryPath } from './assemble';
import { ARCHIVE_PROGRESS_EVERY } from './constants';
import { type SevenZipWorkerMessage, extractAll } from './sevenzip-run';

interface Collected {
  files: MountFile[];
  dirs: string[];
}

function adder(onProgress: ProgressFn): { out: Collected; dir(p: string): void; file(p: string, f: File): void } {
  const out: Collected = { files: [], dirs: [] };
  return {
    out,
    dir(p) {
      const path = entryPath({ name: p, isDir: true });
      if (path !== null) out.dirs.push(path);
    },
    file(p, file) {
      const path = entryPath({ name: p, isDir: false });
      if (path === null) return;
      out.files.push({ path, file });
      if (out.files.length % ARCHIVE_PROGRESS_EVERY === 0) onProgress(out.files.length, path);
    },
  };
}

function isNode(): boolean {
  return typeof process !== 'undefined' && !!process.versions?.node;
}

function viaWorker(archive: File, onProgress: ProgressFn): Promise<Collected> {
  const add = adder(onProgress);
  const worker = new Worker(new URL('./sevenzip.worker.ts', import.meta.url), { type: 'module', name: 'archive-7z' });
  return new Promise<Collected>((resolve, reject) => {
    worker.onmessage = (ev: MessageEvent<SevenZipWorkerMessage>) => {
      const m = ev.data;
      if (m.type === 'dir') add.dir(m.path);
      else if (m.type === 'file') add.file(m.path, m.file);
      else {
        worker.terminate();
        if (m.type === 'done') resolve(add.out);
        else reject(new Error(`${archive.name}: ${m.message}`));
      }
    };
    worker.onerror = (ev) => {
      worker.terminate();
      reject(new Error(`${archive.name}: the 7z worker failed${ev.message ? `: ${ev.message}` : ''}`));
    };
    worker.postMessage({ archive });
  });
}

async function inThread(archive: File, onProgress: ProgressFn): Promise<Collected> {
  const { default: SevenZip } = await import('7z-wasm');
  const locate = isNode() ? undefined : (await import('7z-wasm/7zz.wasm?url')).default;
  const errors: string[] = [];
  const sz = await SevenZip({
    ...(locate ? { locateFile: () => locate } : {}),
    print: () => undefined,
    printErr: (s) => errors.push(s),
  });
  const path = '/archive';
  sz.FS.writeFile(path, new Uint8Array(await archive.arrayBuffer()));
  const add = adder(onProgress);
  // Emscripten's exit handling sets process.exitCode in Node; keep the host process's value.
  const savedExit = isNode() ? process.exitCode : undefined;
  try {
    extractAll(sz, path, errors, {
      dir: (p) => add.dir(p),
      file: (p, data, mtime) => add.file(p, new File([data as BlobPart], p.slice(p.lastIndexOf('/') + 1), { lastModified: mtime })),
    });
  } catch (e) {
    throw new Error(`${archive.name}: ${(e as Error).message}`);
  } finally {
    if (isNode()) process.exitCode = savedExit;
  }
  return add.out;
}

/** Mounts a 7z archive (every file is extracted into memory). */
export async function collect7z(archive: File, onProgress: ProgressFn = () => undefined): Promise<CollectedFolder> {
  const useWorker = typeof Worker !== 'undefined' && !isNode();
  const { files, dirs } = useWorker ? await viaWorker(archive, onProgress) : await inThread(archive, onProgress);
  onProgress(files.length, '');
  return assembleFolder(archive.name, files, dirs);
}
