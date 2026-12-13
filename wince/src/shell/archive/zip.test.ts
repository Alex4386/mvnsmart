import { describe, expect, it } from 'vitest';
import type { CollectedFolder } from '../mount';
import { collectFromArchive, isArchiveFile } from './index';
import { decodeCp437 } from './names';
import { noise, unicodePathExtra, zipFile } from './zip-fixture';

const text = async (f: CollectedFolder, path: string): Promise<string> => {
  const m = f.files.find((x) => x.path === path);
  if (!m?.file) throw new Error(`missing ${path}: ${f.files.map((x) => x.path).join(', ')}`);
  return m.file.text();
};
const paths = (f: CollectedFolder): string[] => f.files.map((x) => x.path).sort();

describe('isArchiveFile', () => {
  it('accepts zip, 7z and tar by extension or MIME type', () => {
    expect(isArchiveFile(new File([], 'a.ZIP'))).toBe(true);
    expect(isArchiveFile(new File([], 'a.7z'))).toBe(true);
    expect(isArchiveFile(new File([], 'a.tar'))).toBe(true);
    expect(isArchiveFile(new File([], 'blob', { type: 'application/zip' }))).toBe(true);
    expect(isArchiveFile(new File([], 'a.txt'))).toBe(false);
  });
});

describe('zip', () => {
  it('mounts stored and deflated entries, strips the single top folder, keeps empty dirs, ignores macOS metadata', async () => {
    const big = 'line of text\n'.repeat(5000);
    const file = zipFile(
      [
        { name: 'Top/', method: 0 },
        { name: 'Top/readme.txt', data: 'stored text', method: 0, localExtra: new Uint8Array([0x55, 0x54, 4, 0, 1, 2, 3, 4]) },
        { name: 'Top/sub/big.txt', data: big, method: 8 },
        { name: 'Top/empty/', method: 0 },
        { name: 'Top/sub/.DS_Store', data: 'x' },
        { name: '__MACOSX/Top/._readme.txt', data: 'x' },
      ],
      'pack.zip',
    );
    const progress: number[] = [];
    const f = await collectFromArchive(file, (n) => progress.push(n));
    expect(f.name).toBe('Top');
    expect(paths(f)).toEqual(['readme.txt', 'sub/big.txt']);
    expect(f.dirs).toEqual(['empty', 'sub']);
    expect(await text(f, 'readme.txt')).toBe('stored text');
    expect(await text(f, 'sub/big.txt')).toBe(big);
    expect(progress.at(-1)).toBe(2);
    const stored = f.files.find((x) => x.path === 'readme.txt')!.file!;
    expect(stored.size).toBe(11);
    expect(stored.name).toBe('readme.txt');
    expect(new Date(stored.lastModified).getFullYear()).toBe(2020);
    // Byte ranges of a lazy slice.
    expect(await stored.slice(7, 11).text()).toBe('text');
  });

  it('uses the archive name when entries are not under one folder', async () => {
    const f = await collectFromArchive(zipFile([{ name: 'a.txt', data: 'A' }, { name: 'dir/b.txt', data: 'B', method: 8 }], 'My Maps.zip'));
    expect(f.name).toBe('My Maps');
    expect(paths(f)).toEqual(['a.txt', 'dir/b.txt']);
    expect(f.dirs).toEqual(['dir']);
  });

  it('does not strip when the only entry is a top-level file', async () => {
    const f = await collectFromArchive(zipFile([{ name: 'only.bin', data: noise(100) }], 'one.zip'));
    expect(f.name).toBe('one');
    expect(paths(f)).toEqual(['only.bin']);
  });

  it('decodes UTF-8, EUC-KR (CP949) and CP437 names, and the Info-ZIP Unicode Path field', async () => {
    const eucKr = new Uint8Array([0xc7, 0xd1, 0xb1, 0xdb, 0x2e, 0x74, 0x78, 0x74]); // "한글.txt"
    const cp437 = new Uint8Array([0x80, 0x2e, 0x74, 0x78, 0x74]); // "Ç.txt"
    const legacy = new TextEncoder().encode('legacy.txt');
    const f = await collectFromArchive(
      zipFile([
        { name: '지도/utf8.txt', data: '1' },
        { name: eucKr, data: '2', flags: 0 },
        { name: cp437, data: '3', flags: 0 },
        { name: legacy, data: '4', flags: 0, centralExtra: unicodePathExtra(legacy, 'ユニコード.txt') },
      ]),
    );
    expect(paths(f)).toEqual(['Ç.txt', 'ユニコード.txt', '지도/utf8.txt', '한글.txt'].sort());
    expect(await text(f, '한글.txt')).toBe('2');
  });

  it('decodes the whole CP437 upper half', () => {
    expect(decodeCp437(new Uint8Array([0x80, 0xb0, 0xe1, 0xff]))).toBe('Ç░ß ');
  });

  it('reads ZIP64 archives (sizes, offsets and counts in ZIP64 records)', async () => {
    const data = noise(70000, 7);
    const entries = [
      { name: 'Z/a.bin', data, method: 0 },
      { name: 'Z/b.txt', data: 'zip64 deflated '.repeat(100), method: 8 },
      { name: 'Z/c/', method: 0 },
    ];
    for (const prefix of [undefined, new TextEncoder().encode('MZ-stub-'.repeat(10))]) {
      const f = await collectFromArchive(zipFile(entries, 'z.zip', { zip64: true, prefix }));
      expect(f.name).toBe('Z');
      expect(paths(f)).toEqual(['a.bin', 'b.txt']);
      expect(f.dirs).toEqual(['c']);
      const a = f.files.find((x) => x.path === 'a.bin')!.file!;
      expect(new Uint8Array(await a.arrayBuffer())).toEqual(data);
      expect(await text(f, 'b.txt')).toBe('zip64 deflated '.repeat(100));
    }
  });

  it('handles data prepended to a plain zip', async () => {
    const f = await collectFromArchive(zipFile([{ name: 'x.txt', data: 'after stub', method: 8 }], 'sfx.zip', { prefix: new Uint8Array(333) }));
    expect(await text(f, 'x.txt')).toBe('after stub');
  });

  it('rejects encrypted entries and unsupported methods, naming the entry', async () => {
    await expect(collectFromArchive(zipFile([{ name: 'secret.txt', data: 'x', flags: 0x0801 }]))).rejects.toThrow(/"secret\.txt" is encrypted/);
    await expect(collectFromArchive(zipFile([{ name: 'bz.txt', data: 'x', method: 12 }]))).rejects.toThrow(/"bz\.txt" uses compression method 12/);
  });

  it('detects corrupt deflate data by CRC', async () => {
    await expect(collectFromArchive(zipFile([{ name: 'bad.txt', data: 'hello hello', method: 8, crc: 1234 }]))).rejects.toThrow(/CRC-32 mismatch/);
  });

  it('rejects files that are not zips', async () => {
    await expect(collectFromArchive(new File(['PK-not really'], 'x.zip'))).rejects.toThrow(/not a zip archive/);
  });
});
