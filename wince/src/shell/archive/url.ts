/**
 * Mounting an archive from a URL.
 * Streaming (opts.stream, the default), when the server honours Range requests and the size is known:
 * - zip: only the end of central directory and the central directory are fetched now; every entry is a remote file the
 *   emulator worker reads on demand (stored: byte ranges; deflated: fetched and inflated on first read).
 * - 7z: only the headers are fetched now; files are extracted in the emulator worker on first read, downloading just
 *   the solid block they live in.
 * Otherwise (stream off, tar, Range ignored, size unknown): the whole archive is downloaded into a Blob (streamed, with
 * progress) and mounted like a local file.
 */
import type { CollectedFolder, ProgressFn } from '../mount';
import { type ArchiveKind, archiveKindFromBytes, archiveKindFromName } from './detect';
import { HTTP_PARTIAL_CONTENT, SNIFF_BYTES } from './constants';
import { type UrlOptions, downloadToFile, fetchOf, headSize, httpGet, httpSource, totalFromContentRange, urlFileName } from './http';
import { collectFromArchive } from './collect';
import { collectRemoteZip } from './zip';
import { collectRemote7z } from './sevenzip';

function absoluteUrl(url: string): string {
  const base = (globalThis as { location?: { href: string } }).location?.href;
  try {
    return new URL(url, base).href;
  } catch {
    throw new Error(`Not a valid URL: ${url}`);
  }
}

/**
 * Tells whether a URL looks like a zip, 7z or tar archive: by extension, else by the magic bytes of a small Range read.
 * Returns null when it is neither (or cannot be read).
 */
export async function archiveKindFromUrl(url: string, opts?: UrlOptions): Promise<ArchiveKind | null> {
  const abs = absoluteUrl(url);
  const byName = archiveKindFromName(urlFileName(abs));
  if (byName) return byName;
  try {
    const r = await httpGet(fetchOf(opts), abs, { Range: `bytes=0-${SNIFF_BYTES - 1}` });
    const reader = r.body?.getReader();
    if (!reader) return archiveKindFromBytes(new Uint8Array(await r.arrayBuffer()).subarray(0, SNIFF_BYTES));
    // Read only the first bytes even when the server ignores Range and sends everything.
    const chunks: Uint8Array[] = [];
    let n = 0;
    while (n < SNIFF_BYTES) {
      const { done, value } = await reader.read();
      if (done) break;
      chunks.push(value);
      n += value.length;
    }
    await reader.cancel().catch(() => undefined);
    const head = new Uint8Array(n);
    let o = 0;
    for (const c of chunks) {
      head.set(c, o);
      o += c.length;
    }
    return archiveKindFromBytes(head.subarray(0, SNIFF_BYTES));
  } catch {
    return null;
  }
}

/** Mounts the archive at `url`. Zip entries may come back remote-backed (MountFile.remote). */
export async function collectFromUrl(url: string, onProgress: ProgressFn = () => undefined, opts?: UrlOptions): Promise<CollectedFolder> {
  const f = fetchOf(opts);
  const abs = absoluteUrl(url);
  const fileName = urlFileName(abs) || 'archive';
  onProgress(0, `Connecting to ${abs}`);
  if (opts?.stream === false) {
    return collectFromArchive(await downloadToFile(await httpGet(f, abs), fileName, onProgress), onProgress);
  }
  const sizeFromHead = await headSize(f, abs);
  const r = await httpGet(f, abs, { Range: `bytes=0-${SNIFF_BYTES - 1}` });

  if (r.status !== HTTP_PARTIAL_CONTENT) {
    // Range ignored: this response is the whole archive.
    return collectFromArchive(await downloadToFile(r, fileName, onProgress), onProgress);
  }
  const head = new Uint8Array(await r.arrayBuffer());
  const size = sizeFromHead ?? totalFromContentRange(r);
  const kind = archiveKindFromBytes(head) ?? archiveKindFromName(fileName);
  if (kind === 'zip' && size !== null) {
    return collectRemoteZip(httpSource(f, abs, size, fileName), abs, fileName, onProgress);
  }
  if (kind === '7z' && size !== null) {
    return collectRemote7z(abs, size, fileName, onProgress);
  }
  if (kind === null) throw new Error(`${abs} is not a zip, 7z or tar archive`);
  // No random access for tar, or the size is unknown: download everything.
  const full = await httpGet(f, abs);
  return collectFromArchive(await downloadToFile(full, fileName, onProgress), onProgress);
}
