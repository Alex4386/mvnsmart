/**
 * Uncompressed tar (POSIX ustar, GNU long names, pax "path"): every file is a zero-copy lazy slice of the archive.
 * Only the 512-byte headers are read.
 */
import type { MountFile } from '../../shared/protocol';
import type { CollectedFolder, ProgressFn } from '../mount';
import { assembleFolder, entryPath } from './assemble';
import {
  ARCHIVE_PROGRESS_EVERY,
  TAR_BLOCK,
  TAR_MTIME_LEN,
  TAR_MTIME_OFFSET,
  TAR_NAME_LEN,
  TAR_NAME_OFFSET,
  TAR_PREFIX_LEN,
  TAR_PREFIX_OFFSET,
  TAR_SIZE_LEN,
  TAR_SIZE_OFFSET,
  TAR_TYPE_CONTIGUOUS,
  TAR_TYPE_DIR,
  TAR_TYPE_FILE,
  TAR_TYPE_FILE_OLD,
  TAR_TYPE_GNU_LONGNAME,
  TAR_TYPE_OFFSET,
  TAR_TYPE_PAX,
  TAR_TYPE_PAX_GLOBAL,
} from './constants';
import { blobSource } from './source';

const MS_PER_S = 1000;
const OCTAL = 8;

function field(h: Uint8Array, off: number, len: number): string {
  const b = h.subarray(off, off + len);
  const nul = b.indexOf(0);
  return new TextDecoder('utf-8').decode(nul < 0 ? b : b.subarray(0, nul));
}

/** Numeric field: octal text, or GNU base-256 (high bit set) for large sizes. */
function num(h: Uint8Array, off: number, len: number): number {
  if (h[off] & 0x80) {
    let n = h[off] & 0x7f;
    for (let i = 1; i < len; i++) n = n * 256 + h[off + i];
    return n;
  }
  const t = field(h, off, len).trim();
  return t ? parseInt(t, OCTAL) : 0;
}

function paxPath(data: Uint8Array): string | null {
  const text = new TextDecoder('utf-8').decode(data);
  let p = 0;
  let path: string | null = null;
  while (p < text.length) {
    const sp = text.indexOf(' ', p);
    if (sp < 0) break;
    const len = parseInt(text.slice(p, sp), 10);
    if (!(len > 0)) break;
    const rec = text.slice(sp + 1, p + len - 1); // without the trailing '\n'
    const eq = rec.indexOf('=');
    if (eq > 0 && rec.slice(0, eq) === 'path') path = rec.slice(eq + 1);
    p += len;
  }
  return path;
}

function isZeroBlock(h: Uint8Array): boolean {
  return h.every((b) => b === 0);
}

export async function collectTar(archive: File, onProgress: ProgressFn = () => undefined): Promise<CollectedFolder> {
  const src = blobSource(archive, archive.name);
  const files: MountFile[] = [];
  const dirs: string[] = [];
  let pos = 0;
  let longName: string | null = null;
  while (pos + TAR_BLOCK <= src.size) {
    const h = await src.read(pos, pos + TAR_BLOCK);
    if (isZeroBlock(h)) break;
    const type = String.fromCharCode(h[TAR_TYPE_OFFSET]);
    const size = num(h, TAR_SIZE_OFFSET, TAR_SIZE_LEN);
    const dataStart = pos + TAR_BLOCK;
    const next = dataStart + Math.ceil(size / TAR_BLOCK) * TAR_BLOCK;
    if (dataStart + size > src.size) throw new Error(`${archive.name}: truncated tar archive`);
    if (type === TAR_TYPE_GNU_LONGNAME || type === TAR_TYPE_PAX) {
      const data = await src.read(dataStart, dataStart + size);
      longName = type === TAR_TYPE_PAX ? paxPath(data) : field(data, 0, data.length);
      pos = next;
      continue;
    }
    if (type !== TAR_TYPE_PAX_GLOBAL) {
      const prefix = field(h, TAR_PREFIX_OFFSET, TAR_PREFIX_LEN);
      const short = field(h, TAR_NAME_OFFSET, TAR_NAME_LEN);
      const name = longName ?? (prefix ? `${prefix}/${short}` : short);
      const isDir = type === TAR_TYPE_DIR || name.endsWith('/');
      const isFile = type === TAR_TYPE_FILE || type === TAR_TYPE_FILE_OLD || type === TAR_TYPE_CONTIGUOUS;
      const path = entryPath({ name, isDir });
      if (path !== null && isDir) dirs.push(path);
      else if (path !== null && isFile) {
        const lastModified = num(h, TAR_MTIME_OFFSET, TAR_MTIME_LEN) * MS_PER_S;
        files.push({ path, file: new File([archive.slice(dataStart, dataStart + size)], path.slice(path.lastIndexOf('/') + 1), { lastModified }) });
        if (files.length % ARCHIVE_PROGRESS_EVERY === 0) onProgress(files.length, path);
      }
      // Links, devices and FIFOs are skipped.
    }
    longName = null;
    pos = next;
  }
  onProgress(files.length, '');
  return assembleFolder(archive.name, files, dirs);
}
