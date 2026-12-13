/**
 * Mounting zip archives.
 * - Local File: stored entries are zero-copy lazy slices of the archive; deflated entries are inflated into Blobs at
 *   mount time (bounded concurrency).
 * - URL: every entry stays remote (MountFile.remote); the worker reads it on demand with HTTP Range requests.
 */
import type { MountFile, RemoteZipEntry } from '../../shared/protocol';
import type { CollectedFolder, ProgressFn } from '../mount';
import { assembleFolder, entryPath } from './assemble';
import { ARCHIVE_PROGRESS_EVERY, HEADER_READ_CONCURRENCY, INFLATE_CONCURRENCY, ZIP_METHOD_DEFLATE, ZIP_METHOD_STORED } from './constants';
import { inflateToBlob } from './inflate';
import { type RangeSource, blobSource, mapLimit } from './source';
import { type ZipEntry, checkSupported, dataOffsetOf, readZipDirectory } from './zip-format';

const noProgress: ProgressFn = () => undefined;

interface Sorted {
  files: { path: string; entry: ZipEntry }[];
  dirs: string[];
}

/** Normalises names, drops ignored entries, and rejects unsupported ones (before any data is read). */
function sortEntries(entries: ZipEntry[]): Sorted {
  const files: Sorted['files'] = [];
  const dirs: string[] = [];
  for (const entry of entries) {
    const path = entryPath(entry);
    if (path === null) continue;
    if (entry.isDir) {
      dirs.push(path);
      continue;
    }
    checkSupported(entry);
    files.push({ path, entry });
  }
  return { files, dirs };
}

function baseName(path: string): string {
  return path.slice(path.lastIndexOf('/') + 1);
}

/** Mounts a local zip File. */
export async function collectZip(archive: File, onProgress: ProgressFn = noProgress): Promise<CollectedFolder> {
  const src = blobSource(archive, archive.name);
  const { files, dirs } = sortEntries(await readZipDirectory(src));
  onProgress(0, '');
  let resolved = 0;
  const offsets = await mapLimit(files, HEADER_READ_CONCURRENCY, async ({ path, entry }) => {
    const off = await dataOffsetOf(src, entry);
    if (++resolved % ARCHIVE_PROGRESS_EVERY === 0) onProgress(resolved, path);
    return off;
  });
  // Stored entries first (free), then the deflated ones, which cost real work.
  const out = new Array<MountFile>(files.length);
  const deflated: number[] = [];
  files.forEach(({ path, entry }, i) => {
    const start = offsets[i];
    if (entry.method === ZIP_METHOD_STORED) {
      out[i] = { path, file: new File([archive.slice(start, start + entry.size)], baseName(path), { lastModified: entry.mtime }) };
    } else deflated.push(i);
  });
  let done = files.length - deflated.length;
  await mapLimit(deflated, INFLATE_CONCURRENCY, async (i) => {
    const { path, entry } = files[i];
    const start = offsets[i];
    const blob = await inflateToBlob(archive.slice(start, start + entry.csize), entry.size, entry.crc, entry.name);
    out[i] = { path, file: new File([blob], baseName(path), { lastModified: entry.mtime }) };
    onProgress(++done, path);
  });
  onProgress(files.length, '');
  return assembleFolder(archive.name, out, dirs);
}

/** Mounts a zip read through `src` (HTTP Range requests on `url`): entries stay remote; nothing but the directory is read now. */
export async function collectRemoteZip(src: RangeSource, url: string, archiveName: string, onProgress: ProgressFn = noProgress): Promise<CollectedFolder> {
  const { files, dirs } = sortEntries(await readZipDirectory(src));
  const out: MountFile[] = files.map(({ path, entry }) => {
    const remote: RemoteZipEntry = {
      url,
      headerOffset: entry.headerOffset,
      method: entry.method === ZIP_METHOD_DEFLATE ? ZIP_METHOD_DEFLATE : ZIP_METHOD_STORED,
      csize: entry.csize,
      size: entry.size,
      mtime: entry.mtime,
    };
    return { path, remote };
  });
  onProgress(out.length, '');
  return assembleFolder(archiveName, out, dirs);
}
