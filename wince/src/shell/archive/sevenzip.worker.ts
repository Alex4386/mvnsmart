/**
 * 7z extraction worker. The archive is mounted with Emscripten's WORKERFS, which reads the File lazily through
 * FileReaderSync, so the archive itself is not copied into memory. Extracted files are written to the in-memory FS,
 * then turned into Files one at a time, posted to the main thread and deleted from the FS.
 */
import SevenZip from '7z-wasm';
import wasmUrl from '7z-wasm/7zz.wasm?url';
import { type SevenZipWorkerMessage, type SevenZipWorkerRequest, extractAll } from './sevenzip-run';

const IN_DIR = '/in';
const ARCHIVE_NAME = 'archive';

const post = (m: SevenZipWorkerMessage): void => (self as unknown as Worker).postMessage(m);

self.onmessage = async (ev: MessageEvent<SevenZipWorkerRequest>) => {
  const errors: string[] = [];
  try {
    const sz = await SevenZip({ locateFile: () => wasmUrl, print: () => undefined, printErr: (s) => errors.push(s) });
    sz.FS.mkdir(IN_DIR);
    sz.FS.mount(sz.WORKERFS, { blobs: [{ name: ARCHIVE_NAME, data: ev.data.archive }] }, IN_DIR);
    extractAll(sz, `${IN_DIR}/${ARCHIVE_NAME}`, errors, {
      dir: (path) => post({ type: 'dir', path }),
      file: (path, data, mtime) =>
        post({ type: 'file', path, file: new File([data as BlobPart], path.slice(path.lastIndexOf('/') + 1), { lastModified: mtime }) }),
    });
    post({ type: 'done' });
  } catch (e) {
    post({ type: 'error', message: e instanceof Error ? e.message : String(e) });
  }
};
