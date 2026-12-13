/** Profile files: finding wince-profile.json at the root of a mount, reading it, and saving a profile as a download. */
import { inflateSync } from 'fflate';
import { type MountFile, type RemoteZipEntry, mountFileInfo } from '../shared/protocol';
import {
  HTTP_OK,
  HTTP_PARTIAL_CONTENT,
  ZIP_LOCAL_EXTRA_LEN_OFFSET,
  ZIP_LOCAL_HEADER_SIZE,
  ZIP_LOCAL_NAME_LEN_OFFSET,
  ZIP_LOCAL_SIG,
  ZIP_METHOD_DEFLATE,
  ZIP_METHOD_STORED,
} from '../host/constants';
import { MAX_PROFILE_BYTES, PROFILE_FILE_NAME, PROFILE_SCRIPT_NAME } from './constants';
import type { CollectedFolder } from './mount';

/** The profile file at the root of a collected folder, if any (the script one first). */
export function findProfileFile(folder: CollectedFolder): MountFile | null {
  const at = (n: string) => folder.files.find((f) => f.path.toLowerCase() === n);
  return at(PROFILE_SCRIPT_NAME) ?? at(PROFILE_FILE_NAME) ?? null;
}

async function fetchRange(url: string, start: number, end: number): Promise<Uint8Array> {
  const r = await fetch(url, { headers: { Range: `bytes=${start}-${end - 1}` } });
  const body = new Uint8Array(await r.arrayBuffer());
  if (r.status === HTTP_PARTIAL_CONTENT) return body;
  if (r.status === HTTP_OK && body.length >= end) return body.slice(start, end);
  throw new Error(`Range read of ${url} failed: HTTP ${r.status}`);
}

async function readRemote(e: RemoteZipEntry): Promise<Uint8Array> {
  let data = e.dataOffset;
  if (data === undefined) {
    const h = await fetchRange(e.url, e.headerOffset, e.headerOffset + ZIP_LOCAL_HEADER_SIZE);
    const v = new DataView(h.buffer, h.byteOffset, h.byteLength);
    if (h.length < ZIP_LOCAL_HEADER_SIZE || v.getUint32(0, true) !== ZIP_LOCAL_SIG) throw new Error('Bad zip local header');
    data = e.headerOffset + ZIP_LOCAL_HEADER_SIZE + v.getUint16(ZIP_LOCAL_NAME_LEN_OFFSET, true) + v.getUint16(ZIP_LOCAL_EXTRA_LEN_OFFSET, true);
  }
  const raw = e.csize ? await fetchRange(e.url, data, data + e.csize) : new Uint8Array(0);
  if (e.method === ZIP_METHOD_STORED) return raw;
  if (e.method === ZIP_METHOD_DEFLATE) return inflateSync(raw, { out: new Uint8Array(e.size) });
  throw new Error(`Unsupported compression method ${String(e.method)}`);
}

async function readBytes(f: MountFile): Promise<Uint8Array> {
  if (f.file) return new Uint8Array(await f.file.arrayBuffer());
  if (f.remote) return readRemote(f.remote);
  const { read7zEntry } = await import('./archive/sevenzip');
  return read7zEntry(f.sevenZip);
}

/** The text of a mount file (a picked File, a remote zip entry or a 7z entry). */
export async function readMountText(f: MountFile): Promise<string> {
  if (mountFileInfo(f).size > MAX_PROFILE_BYTES) throw new Error(`${f.path} is too large for a profile`);
  const bytes = await readBytes(f);
  return new TextDecoder().decode(bytes);
}

/** Saves text as a file through a temporary download link. */
export function downloadText(fileName: string, text: string): void {
  const url = URL.createObjectURL(new Blob([text], { type: 'application/json' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = fileName;
  a.rel = 'noopener';
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 0);
}
