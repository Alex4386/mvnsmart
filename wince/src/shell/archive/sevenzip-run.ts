/**
 * Runs 7-Zip (the 7z-wasm package, an Emscripten build of the 7zz CLI) over an archive in its virtual file system and
 * hands out the extracted files one by one, deleting each from the in-memory FS as soon as it is handed out.
 * Shared by the extraction worker and the in-thread fallback.
 */
import type { SevenZipModule } from '7z-wasm';

export const SEVENZIP_OUT_DIR = '/out';
/** 7zz exit codes: 0 = OK, 1 = warning. */
const EXIT_WARNING = 1;

/** Messages of the extraction worker (sevenzip.worker.ts). Files are posted as File objects (no copy). */
export type SevenZipWorkerRequest = { archive: File };
export type SevenZipWorkerMessage =
  | { type: 'dir'; path: string }
  | { type: 'file'; path: string; file: File }
  | { type: 'done' }
  | { type: 'error'; message: string };

export interface ExtractSink {
  dir(path: string): void;
  file(path: string, data: Uint8Array, mtime: number): void;
}

/**
 * Extracts everything from `archivePath`. `errors` collects the CLI's stderr lines for the error message.
 * A dummy password is passed so that encrypted archives fail instead of prompting on stdin.
 */
export function extractAll(sz: SevenZipModule, archivePath: string, errors: string[], sink: ExtractSink): void {
  sz.FS.mkdir(SEVENZIP_OUT_DIR);
  let code: number;
  try {
    code = sz.callMain(['x', archivePath, `-o${SEVENZIP_OUT_DIR}`, '-y', '-p-', '-bso0', '-bsp0']) as unknown as number;
  } catch (e) {
    // C++ exceptions surface as numbers (seen for archives with encrypted headers).
    const detail = errors.filter((l) => l.trim()).join(' ').trim() || (e instanceof Error ? e.message : `exception ${String(e)}`);
    throw new Error(`7-Zip could not read the archive (encrypted or corrupt?): ${detail}`);
  }
  if (typeof code === 'number' && code > EXIT_WARNING) {
    const detail = errors.filter((l) => l.trim()).join(' ').trim() || `exit code ${code}`;
    const hint = /password/i.test(detail) ? ' (password-protected archives are not supported)' : '';
    throw new Error(`7-Zip failed${hint}: ${detail}`);
  }
  const walk = (abs: string, rel: string): void => {
    for (const name of sz.FS.readdir(abs)) {
      if (name === '.' || name === '..') continue;
      const childAbs = `${abs}/${name}`;
      const childRel = rel ? `${rel}/${name}` : name;
      const st = sz.FS.stat(childAbs);
      if (sz.FS.isDir(st.mode)) {
        sink.dir(childRel);
        walk(childAbs, childRel);
      } else if (sz.FS.isFile(st.mode)) {
        const data = sz.FS.readFile(childAbs);
        sz.FS.unlink(childAbs);
        sink.file(childRel, data, st.mtime.getTime());
      }
    }
  };
  walk(SEVENZIP_OUT_DIR, '');
}
