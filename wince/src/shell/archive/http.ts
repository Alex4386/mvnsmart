/** HTTP access to archives: Range reads as a RangeSource, and full streamed downloads with progress. */
import type { ProgressFn } from '../mount';
import { formatSize } from '../mount-paths';
import { BLOB_PART_BYTES, HTTP_OK, HTTP_PARTIAL_CONTENT } from './constants';
import type { RangeSource } from './source';

export type FetchFn = typeof fetch;

export interface UrlOptions {
  /** fetch implementation (tests inject a fake). */
  fetch?: FetchFn;
  /** Read zip/7z archives on demand with Range requests (default true); false downloads the whole archive first. */
  stream?: boolean;
}

export function fetchOf(opts?: UrlOptions): FetchFn {
  const f = opts?.fetch ?? globalThis.fetch;
  if (!f) throw new Error('fetch is not available');
  return f;
}

/** fetch with clear errors for network/CORS failures and HTTP error statuses (Range-ignoring 200s are the caller's business). */
export async function httpGet(f: FetchFn, url: string, headers?: Record<string, string>, method = 'GET'): Promise<Response> {
  let r: Response;
  try {
    r = await f(url, { method, headers });
  } catch (e) {
    const range = headers?.Range ? ' and the Range request header' : '';
    throw new Error(`Could not fetch ${url}: network error or blocked by CORS (the server must allow this origin${range}). ${(e as Error).message}`);
  }
  if (r.status !== HTTP_OK && r.status !== HTTP_PARTIAL_CONTENT) throw new Error(`Could not fetch ${url}: HTTP ${r.status} ${r.statusText}`.trim());
  return r;
}

/** Total size from "Content-Range: bytes a-b/total" (only readable cross-origin when the server exposes it). */
export function totalFromContentRange(r: Response): number | null {
  const m = /\/(\d+)\s*$/.exec(r.headers.get('Content-Range') ?? '');
  return m ? Number(m[1]) : null;
}

export function contentLength(r: Response): number | null {
  const v = r.headers.get('Content-Length');
  return v !== null && /^\d+$/.test(v.trim()) ? Number(v) : null;
}

/** Size from a HEAD request, or null when HEAD is refused or carries no Content-Length. */
export async function headSize(f: FetchFn, url: string): Promise<number | null> {
  try {
    const r = await f(url, { method: 'HEAD' });
    return r.ok ? contentLength(r) : null;
  } catch {
    return null; // the GET that follows reports network/CORS errors
  }
}

/** Random access over Range requests; every response must be 206 with exactly the requested bytes. */
export function httpSource(f: FetchFn, url: string, size: number, label: string): RangeSource {
  return {
    size,
    label,
    async read(start, end) {
      if (end <= start) return new Uint8Array(0);
      const r = await httpGet(f, url, { Range: `bytes=${start}-${end - 1}` });
      if (r.status !== HTTP_PARTIAL_CONTENT) {
        await r.body?.cancel().catch(() => undefined);
        throw new Error(`${url}: the server ignored the Range header (HTTP ${r.status}); random access is not possible`);
      }
      const buf = new Uint8Array(await r.arrayBuffer());
      if (buf.length !== end - start) throw new Error(`${url}: Range ${start}-${end - 1} returned ${buf.length} bytes`);
      return buf;
    },
  };
}

/** Reads a whole response body into a File, reporting progress through `onProgress(0, "Downloading …")`. */
export async function downloadToFile(r: Response, name: string, onProgress: ProgressFn): Promise<File> {
  const total = contentLength(r);
  const parts: Blob[] = [];
  let pending: Uint8Array[] = [];
  let pendingBytes = 0;
  let got = 0;
  const report = (): void => onProgress(0, `Downloading ${name}: ${formatSize(got)}${total ? ` of ${formatSize(total)}` : ''}`);
  if (!r.body) return new File([await r.blob()], name);
  const reader = r.body.getReader();
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    pending.push(value);
    pendingBytes += value.length;
    got += value.length;
    if (pendingBytes >= BLOB_PART_BYTES) {
      parts.push(new Blob(pending as BlobPart[]));
      pending = [];
      pendingBytes = 0;
      report();
    }
  }
  if (pending.length) parts.push(new Blob(pending as BlobPart[]));
  report();
  return new File(parts, name);
}

/** The last path segment of a URL, decoded ("" when none). */
export function urlFileName(url: string): string {
  try {
    const seg = new URL(url).pathname.split('/').pop() ?? '';
    return decodeURIComponent(seg);
  } catch {
    return '';
  }
}
