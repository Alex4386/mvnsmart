/**
 * 7z: fixtures are created with 7z-wasm itself (it can write archives), then mounted through collectFromArchive, and
 * lazily mounted entries are extracted with SevenZipReader. Skipped when the library is not installed.
 */
import { describe, expect, it } from 'vitest';
import type { MountFile, SevenZipEntry } from '../../shared/protocol';
import { BaseLayer } from '../../host/base-layer';
import { SevenZipSession } from '../../host/sevenzip';
import { SevenZipReader } from '../../host/sevenzip-reader';
import { collectFromArchive } from './index';
import { read7zEntry } from './sevenzip';
import { busyText } from '../../shared/busy';

const lib = await import('7z-wasm').then(
  (m) => m.default,
  () => null,
);

async function make7z(files: Record<string, string>, dirs: string[], opts: { password?: string; switches?: string[] } = {}): Promise<File> {
  const sz = await lib!({ print: () => undefined, printErr: () => undefined });
  const saved = process.exitCode;
  sz.FS.mkdir('/src');
  for (const d of dirs) sz.FS.mkdir(`/src/${d}`);
  for (const [p, data] of Object.entries(files)) sz.FS.writeFile(`/src/${p}`, data);
  sz.FS.chdir('/src');
  const pw = opts.password ? [`-p${opts.password}`, '-mhe=on'] : [];
  sz.callMain(['a', '-t7z', ...pw, ...(opts.switches ?? []), '/a.7z', ...new Set([...dirs, ...Object.keys(files)].map((p) => p.split('/')[0]))]);
  process.exitCode = saved;
  return new File([sz.FS.readFile('/a.7z') as BlobPart], 'maps.7z');
}

/** A reader over in-memory archives whose Blobs can be read back synchronously; counts 7-Zip runs. */
async function memReader(archive: File, cancelled?: () => boolean) {
  const bytes = new Uint8Array(await archive.arrayBuffer());
  const mem = new Map<Blob, Uint8Array>();
  const session = await SevenZipSession.load();
  const runs: string[][] = [];
  const extract = session.extract.bind(session);
  session.extract = (path, names, cancelled, sink) => {
    runs.push([...names]);
    extract(path, names, cancelled, sink);
  };
  const busy: (string | null)[] = [];
  const reader = new SevenZipReader(session, {
    readBlob: (b, pos, len) => mem.get(b)!.slice(pos, pos + len),
    makeBlob: (parts) => {
      const arrays = parts.map((p) => (p instanceof Uint8Array ? p : mem.get(p)!));
      const all = new Uint8Array(arrays.reduce((n, a) => n + a.length, 0));
      arrays.reduce((o, a) => (all.set(a, o), o + a.length), 0);
      const b = new Blob([all as BlobPart]);
      mem.set(b, all);
      return b;
    },
    sourceFor: () => ({ size: bytes.length, read: (pos, len) => bytes.slice(pos, pos + len) }),
    onBusy: (p) => busy.push(p && busyText(p)),
    cancelled,
  });
  const text = (e: SevenZipEntry): string => new TextDecoder().decode(mem.get(reader.blobOf(e))!);
  return { reader, runs, busy, text, mem };
}

const entryOf = (files: MountFile[], path: string): SevenZipEntry => files.find((f) => f.path === path)!.sevenZip!;

describe.skipIf(!lib)('7z', () => {
  it('lists files and empty folders without extracting, and strips the top folder', async () => {
    const archive = await make7z({ 'Top/a.txt': 'alpha', 'Top/sub/한글.txt': 'korean', 'Top/zero.bin': '' }, ['Top', 'Top/sub', 'Top/empty']);
    const f = await collectFromArchive(archive);
    expect(f.name).toBe('Top');
    expect(f.files.map((x) => x.path).sort()).toEqual(['a.txt', 'sub/한글.txt', 'zero.bin']);
    expect(f.dirs).toEqual(['empty', 'sub']);
    const a = entryOf(f.files, 'a.txt');
    expect(a).toMatchObject({ path: 'Top/a.txt', size: 5 });
    expect(a.archive.file).toBe(archive);
    expect(entryOf(f.files, 'sub/한글.txt').path).toBe('Top/sub/한글.txt');
    // Empty files need no extraction.
    expect(f.files.find((x) => x.path === 'zero.bin')!.file!.size).toBe(0);
  });

  it('stops an extraction when cancelled, and extracts again later', async () => {
    const big = 'x'.repeat(200_000);
    const archive = await make7z({ 'Top/a.bin': big, 'Top/b.txt': 'bee' }, ['Top']);
    const f = await collectFromArchive(archive);
    let cancel = true;
    const { reader, text, busy } = await memReader(archive, () => cancel);
    const a = entryOf(f.files, 'a.bin');
    for (const x of f.files) if (x.sevenZip) reader.register(x.sevenZip);
    expect(() => reader.blobOf(a)).toThrow(/cancelled/);
    expect(busy[busy.length - 1]).toBeNull();
    cancel = false;
    expect(text(a)).toBe(big);
    expect(text(entryOf(f.files, 'b.txt'))).toBe('bee');
  });

  it('extracts on first read through the base layer', async () => {
    const archive = await make7z({ 'Top/a.txt': 'alpha', 'Top/sub/한글.txt': 'korean' }, ['Top', 'Top/sub']);
    const f = await collectFromArchive(archive);
    const { reader, busy, mem } = await memReader(archive);
    const base = new BaseLayer({ files: f.files, dirs: f.dirs }, (b, p, l) => mem.get(b)!.slice(p, p + l), 1, undefined, reader);
    const node = base.get('sub/한글.txt')!;
    expect(new TextDecoder().decode(base.read(node, 0, 100))).toBe('korean');
    expect(busy.at(-1)).toBeNull();
    expect(busy[0]).toMatch(/^Extracting Top\/sub\/한글\.txt from maps\.7z/);
  });

  it('decodes a solid block at most twice: the prefix up to the file, then the rest', async () => {
    const files: Record<string, string> = {};
    for (let i = 0; i < 6; i++) files[`d/f${i}.txt`] = `file ${i} `.repeat(50);
    // Two solid blocks of three files each.
    const archive = await make7z(files, ['d'], { switches: ['-ms=3f'] });
    const f = await collectFromArchive(archive);
    const e = (i: number) => entryOf(f.files, `f${i}.txt`);
    expect([0, 1, 2, 3, 4, 5].map((i) => e(i).block)).toEqual([0, 0, 0, 1, 1, 1]);
    const { reader, runs, text } = await memReader(archive);
    for (const x of f.files) if (x.sevenZip) reader.register(x.sevenZip);
    expect(text(e(1))).toBe(files['d/f1.txt']);
    expect(runs).toEqual([['d/f0.txt', 'd/f1.txt']]);
    expect(text(e(0))).toBe(files['d/f0.txt']); // decoded along the way
    expect(runs.length).toBe(1);
    expect(text(e(2))).toBe(files['d/f2.txt']); // second pass: the rest of the block
    expect(runs.at(-1)).toEqual(['d/f2.txt']);
    expect(text(e(4))).toBe(files['d/f4.txt']); // other block
    expect(runs.at(-1)).toEqual(['d/f3.txt', 'd/f4.txt']);
    expect(text(e(5))).toBe(files['d/f5.txt']);
    expect(runs.length).toBe(4);
  });

  it('reads one entry for the shell (profile files)', async () => {
    const archive = await make7z({ 'p/wince-profile.json': '{"name":"x"}', 'p/b.txt': 'b' }, ['p']);
    const f = await collectFromArchive(archive);
    expect(new TextDecoder().decode(await read7zEntry(entryOf(f.files, 'wince-profile.json')))).toBe('{"name":"x"}');
  });

  it('rejects password-protected archives', async () => {
    const archive = await make7z({ 'x.txt': 'secret' }, [], { password: 'pw' });
    await expect(collectFromArchive(archive)).rejects.toThrow(/maps\.7z: 7-Zip/);
  });
});

describe('remoteByteSource', () => {
  it('fetches each chunk once and serves later reads from the kept chunks', async () => {
    const { remoteByteSource } = await import('../../host/sevenzip-reader');
    const { SEVENZIP_FETCH_CHUNK } = await import('../../host/constants');
    const size = SEVENZIP_FETCH_CHUNK * 2 + 10;
    const data = Uint8Array.from({ length: size }, (_, i) => i % 251);
    const fetched: [number, number][] = [];
    const mem = new Map<Blob, Uint8Array>();
    const src = remoteByteSource(
      'https://x/a.7z',
      size,
      (_url, start, end) => (fetched.push([start, end]), data.slice(start, end)),
      (parts) => {
        const b = new Blob();
        mem.set(b, parts[0] as Uint8Array);
        return b;
      },
      (b, pos, len) => mem.get(b)!.slice(pos, pos + len),
      { blobs: new Map(), inflates: new Map() },
    );
    const across = SEVENZIP_FETCH_CHUNK - 3;
    expect(src.read(across, 8)).toEqual(data.slice(across, across + 8));
    expect(src.read(size - 5, 5)).toEqual(data.slice(size - 5));
    expect(src.read(0, 4)).toEqual(data.slice(0, 4));
    expect(fetched).toEqual([
      [0, SEVENZIP_FETCH_CHUNK],
      [SEVENZIP_FETCH_CHUNK, SEVENZIP_FETCH_CHUNK * 2],
      [SEVENZIP_FETCH_CHUNK * 2, size],
    ]);
  });
});
