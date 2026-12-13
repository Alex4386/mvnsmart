/**
 * Archives at a URL, served from memory by a fake fetch (async, main thread) and a fake synchronous range fetcher
 * (what the worker does with sync XHR), down to BaseLayer reads in the emulator host.
 */
import { describe, expect, it } from 'vitest';
import { BaseLayer } from '../../host/base-layer';
import { RemoteZipReader } from '../../host/remote-zip';
import { archiveKindFromUrl, collectFromUrl } from './index';
import { buildZip, noise } from './zip-fixture';
import { busyText } from '../../shared/busy';

const URL_ZIP = 'https://cdn.example/files/pack.zip';

interface Server {
  fetch: typeof fetch;
  requests: string[];
}

/** Serves `files` (url → bytes). Range support, HEAD and failures are configurable. */
function server(files: Record<string, Uint8Array>, opts: { range?: boolean; head?: boolean; fail?: 'cors' | 404 } = {}): Server {
  const requests: string[] = [];
  const f = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const url = String(input);
    const method = init?.method ?? 'GET';
    const range = (init?.headers as Record<string, string> | undefined)?.Range;
    requests.push(`${method} ${range ?? ''}`.trim());
    if (opts.fail === 'cors') throw new TypeError('Failed to fetch');
    const body = files[url];
    if (!body || opts.fail === 404) return new Response('nope', { status: 404, statusText: 'Not Found' });
    if (method === 'HEAD') {
      return opts.head === false ? new Response(null, { status: 405 }) : new Response(null, { status: 200, headers: { 'Content-Length': String(body.length) } });
    }
    const m = range && opts.range !== false ? /^bytes=(\d+)-(\d+)$/.exec(range) : null;
    if (m) {
      const start = Number(m[1]);
      const end = Math.min(Number(m[2]) + 1, body.length);
      return new Response(body.slice(start, end) as BodyInit, {
        status: 206,
        headers: { 'Content-Range': `bytes ${start}-${end - 1}/${body.length}`, 'Content-Length': String(end - start) },
      });
    }
    return new Response(body as BodyInit, { status: 200, headers: { 'Content-Length': String(body.length) } });
  };
  return { fetch: f as typeof fetch, requests };
}

/** Synchronous ranges over the same bytes, counting calls. */
/** Blobs readable synchronously in tests, and a private store. */
function memBlobs() {
  const mem = new Map<Blob, Uint8Array>();
  return {
    store: { blobs: new Map<string, Blob>(), inflates: new Map() },
    makeBlob: (parts: (Uint8Array | Blob)[]) => {
      const bytes = (parts[0] as Uint8Array).slice();
      const b = new Blob([bytes]);
      mem.set(b, bytes);
      return b;
    },
    readBlob: (b: Blob, pos: number, len: number) => mem.get(b)!.slice(pos, pos + len),
  };
}

function syncRanges(files: Record<string, Uint8Array>): { fetcher: (url: string, s: number, e: number) => Uint8Array; calls: number[][] } {
  const calls: number[][] = [];
  return { calls, fetcher: (url, s, e) => (calls.push([s, e]), files[url].slice(s, Math.min(e, files[url].length))) };
}

const stored = noise(10_000, 3);
const deflatedText = 'remote deflate '.repeat(2000);
const archive = buildZip([
  { name: 'Pack/', method: 0 },
  { name: 'Pack/data/stored.bin', data: stored, method: 0, localExtra: new Uint8Array(12) },
  { name: 'Pack/text.txt', data: deflatedText, method: 8 },
]);

describe('collectFromUrl', () => {
  it('reads only the directory of a zip over Range requests and returns remote entries', async () => {
    const s = server({ [URL_ZIP]: archive });
    const f = await collectFromUrl(URL_ZIP, undefined, { fetch: s.fetch });
    expect(f.name).toBe('Pack');
    expect(f.files.map((x) => x.path).sort()).toEqual(['data/stored.bin', 'text.txt']);
    expect(f.dirs).toEqual(['data']);
    for (const m of f.files) {
      expect(m.file).toBeUndefined();
      expect(m.remote!.url).toBe(URL_ZIP);
    }
    // HEAD, sniff, tail (EOCD), central directory: no data was downloaded.
    expect(s.requests[0]).toBe('HEAD');
    expect(s.requests.every((r) => r === 'HEAD' || r.startsWith('GET bytes='))).toBe(true);
    expect(s.requests.length).toBeLessThanOrEqual(4);
  });

  it('serves stored and deflated remote entries through BaseLayer, across cache blocks', async () => {
    const f = await collectFromUrl(URL_ZIP, undefined, { fetch: server({ [URL_ZIP]: archive }).fetch });
    const sync = syncRanges({ [URL_ZIP]: archive });
    const BLOCK = 1024;
    const base = new BaseLayer({ files: f.files, dirs: f.dirs }, () => new Uint8Array(0), 1, new RemoteZipReader(sync.fetcher, { ...memBlobs(), chunk: BLOCK }));
    const bin = base.get('data/stored.bin')!;
    expect(bin.size).toBe(stored.length);
    expect(bin.mtime).toBe(new Date(2020, 5, 15, 12, 34, 56).getTime());
    // Crosses the 1024 and 2048 block boundaries.
    expect(base.read(bin, 1000, 1100)).toEqual(stored.slice(1000, 2100));
    expect(base.read(bin, stored.length - 5, 100)).toEqual(stored.slice(-5));
    expect(base.read(bin, 0, stored.length)).toEqual(stored);
    const calls = sync.calls.length;
    expect(base.read(bin, 1500, 10)).toEqual(stored.slice(1500, 1510)); // cached block
    expect(sync.calls.length).toBe(calls);

    const txt = base.get('text.txt')!;
    expect(txt.size).toBe(deflatedText.length);
    const dec = new TextDecoder();
    expect(dec.decode(base.read(txt, 1020, 40))).toBe(deflatedText.slice(1020, 1060));
    const before = sync.calls.length;
    expect(dec.decode(base.read(txt, 0, deflatedText.length))).toBe(deflatedText);
    expect(sync.calls.length).toBe(before); // inflated once, then from the LRU
  });

  it('keeps everything fetched as Blobs, shared by readers of the same store', async () => {
    const two = buildZip([
      { name: 'a.txt', data: 'a'.repeat(100), method: 8 },
      { name: 'b.txt', data: 'b'.repeat(100), method: 8 },
    ]);
    const f = await collectFromUrl(URL_ZIP, undefined, { fetch: server({ [URL_ZIP]: two }).fetch });
    const sync = syncRanges({ [URL_ZIP]: two });
    const blobs = memBlobs();
    const reader = new RemoteZipReader(sync.fetcher, { ...blobs, chunk: 1024 });
    const [a, b] = ['a.txt', 'b.txt'].map((p) => f.files.find((m) => m.path === p)!.remote!);
    expect(reader.read(a, 0, 3)).toEqual(new TextEncoder().encode('aaa'));
    expect(reader.read(b, 99, 5)).toEqual(new TextEncoder().encode('b'));
    const fetched = sync.calls.length;
    for (let i = 0; i < 5; i++) {
      reader.read(a, i, 3);
      reader.read(b, i, 3);
    }
    // A new reader (a remount, a new emulator) over the same store downloads nothing either.
    reader.clear();
    const again = new RemoteZipReader(sync.fetcher, { ...blobs, chunk: 1024 });
    expect(again.read(a, 10, 2)).toEqual(new TextEncoder().encode('aa'));
    expect(sync.calls.length).toBe(fetched);
    expect(blobs.store.inflates.size).toBe(2);
  });

  it('inflates a deflated entry only as far as reads go, then continues', async () => {
    const big = noise(400_000, 7);
    const text = Array.from(big, (b) => String.fromCharCode(97 + (b % 4))).join('');
    const zip = buildZip([{ name: 'big.txt', data: text, method: 8 }]);
    const f = await collectFromUrl(URL_ZIP, undefined, { fetch: server({ [URL_ZIP]: zip }).fetch });
    const sync = syncRanges({ [URL_ZIP]: zip });
    const busy: (string | null)[] = [];
    const reader = new RemoteZipReader(sync.fetcher, { ...memBlobs(), chunk: 1024, inflateFeed: 512, inflatePart: 4096, onBusy: (p) => busy.push(p && busyText(p)) });
    const e = f.files[0].remote!;
    const dec = new TextDecoder();
    expect(dec.decode(reader.read(e, 0, 10))).toBe(text.slice(0, 10));
    const early = sync.calls.length;
    expect(dec.decode(reader.read(e, 399_990, 10))).toBe(text.slice(399_990));
    const all = sync.calls.length;
    // The first read inflated one 64 KiB cache block's worth, not the whole entry.
    expect(early).toBeLessThan(all / 3);
    expect(dec.decode(reader.read(e, 200_000, 5000))).toBe(text.slice(200_000, 205_000));
    expect(sync.calls.length).toBe(all); // already inflated
    expect(busy).toEqual([]); // small: no progress overlay
  });

  it('stops inflating when cancelled and resumes where it stopped', async () => {
    const big = noise(400_000, 9);
    const text = Array.from(big, (b) => String.fromCharCode(97 + (b % 4))).join('');
    const zip = buildZip([{ name: 'big.txt', data: text, method: 8 }]);
    const f = await collectFromUrl(URL_ZIP, undefined, { fetch: server({ [URL_ZIP]: zip }).fetch });
    const sync = syncRanges({ [URL_ZIP]: zip });
    const blobs = memBlobs();
    let stop = false;
    const opts = { ...blobs, chunk: 1024, inflateFeed: 512, inflatePart: 4096 };
    const reader = new RemoteZipReader(sync.fetcher, { ...opts, cancelled: () => stop });
    const e = f.files[0].remote!;
    const dec = new TextDecoder();
    expect(dec.decode(reader.read(e, 0, 10))).toBe(text.slice(0, 10)); // some inflated
    stop = true;
    expect(() => reader.read(e, 399_000, 10)).toThrow(/cancelled/);
    const consumedEnd = sync.calls[sync.calls.length - 1][1];
    const before = sync.calls.length;
    // A new reader on the same store (the worker's store) resumes: nothing before the consumed point is fetched again.
    const again = new RemoteZipReader(sync.fetcher, opts);
    expect(dec.decode(again.read(e, 399_000, 10))).toBe(text.slice(399_000, 399_010));
    expect(sync.calls.slice(before).every(([s]) => s >= consumedEnd)).toBe(true);
  });

  it('downloads the whole archive when the server ignores Range', async () => {
    const s = server({ [URL_ZIP]: archive }, { range: false });
    const progress: string[] = [];
    const f = await collectFromUrl(URL_ZIP, (_n, cur) => progress.push(cur), { fetch: s.fetch });
    expect(f.files.every((m) => m.file instanceof File)).toBe(true);
    expect(await f.files.find((m) => m.path === 'text.txt')!.file!.text()).toBe(deflatedText);
    expect(progress.some((p) => p.startsWith('Downloading pack.zip'))).toBe(true);
  });

  it('downloads the whole archive into a Blob when streaming is off', async () => {
    const s = server({ [URL_ZIP]: archive });
    const f = await collectFromUrl(URL_ZIP, undefined, { fetch: s.fetch, stream: false });
    expect(f.files.every((m) => m.file instanceof File && !m.remote)).toBe(true);
    expect(await f.files.find((m) => m.path === 'text.txt')!.file!.text()).toBe(deflatedText);
    expect(s.requests).toEqual(['GET']);
  });

  it('uses Content-Range for the size when HEAD is refused', async () => {
    const f = await collectFromUrl(URL_ZIP, undefined, { fetch: server({ [URL_ZIP]: archive }, { head: false }).fetch });
    expect(f.files.every((m) => m.remote)).toBe(true);
  });

  it('reports HTTP and CORS errors clearly', async () => {
    await expect(collectFromUrl(URL_ZIP, undefined, { fetch: server({ [URL_ZIP]: archive }, { fail: 404 }).fetch })).rejects.toThrow(/HTTP 404/);
    await expect(collectFromUrl(URL_ZIP, undefined, { fetch: server({}, { fail: 'cors' }).fetch })).rejects.toThrow(/CORS/);
  });

  it('rejects encrypted remote entries before reading any data', async () => {
    const enc = buildZip([{ name: 'secret.bin', data: 'x', flags: 0x0801 }]);
    await expect(collectFromUrl(URL_ZIP, undefined, { fetch: server({ [URL_ZIP]: enc }).fetch })).rejects.toThrow(/"secret\.bin" is encrypted/);
  });

  it('tells archive kinds from the extension or from magic bytes', async () => {
    const s = server({ 'https://x.example/download?id=1': archive });
    expect(await archiveKindFromUrl('https://x.example/a.7z', { fetch: s.fetch })).toBe('7z');
    expect(await archiveKindFromUrl('https://x.example/download?id=1', { fetch: s.fetch })).toBe('zip');
    expect(await archiveKindFromUrl('https://x.example/missing', { fetch: s.fetch })).toBe(null);
  });
});
