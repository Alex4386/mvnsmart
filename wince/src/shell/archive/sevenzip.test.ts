/**
 * 7z: the fixture is created with 7z-wasm itself (it can write archives), then mounted through collectFromArchive.
 * Skipped when the library is not installed.
 */
import { describe, expect, it } from 'vitest';
import { collectFromArchive } from './index';

const lib = await import('7z-wasm').then(
  (m) => m.default,
  () => null,
);

async function make7z(files: Record<string, string>, dirs: string[], password?: string): Promise<File> {
  const sz = await lib!({ print: () => undefined, printErr: () => undefined });
  const saved = process.exitCode;
  sz.FS.mkdir('/src');
  for (const d of dirs) sz.FS.mkdir(`/src/${d}`);
  for (const [p, data] of Object.entries(files)) sz.FS.writeFile(`/src/${p}`, data);
  sz.FS.chdir('/src');
  sz.callMain(['a', '-t7z', ...(password ? [`-p${password}`, '-mhe=on'] : []), '/a.7z', ...new Set([...dirs, ...Object.keys(files)].map((p) => p.split('/')[0]))]);
  process.exitCode = saved;
  return new File([sz.FS.readFile('/a.7z') as BlobPart], 'maps.7z');
}

describe.skipIf(!lib)('7z', () => {
  it('extracts files and empty folders and strips the top folder', async () => {
    const archive = await make7z({ 'Top/a.txt': 'alpha', 'Top/sub/한글.txt': 'korean' }, ['Top', 'Top/sub', 'Top/empty']);
    const f = await collectFromArchive(archive);
    expect(f.name).toBe('Top');
    expect(f.files.map((x) => x.path).sort()).toEqual(['a.txt', 'sub/한글.txt']);
    expect(f.dirs).toEqual(['empty', 'sub']);
    expect(await f.files.find((x) => x.path === 'a.txt')!.file!.text()).toBe('alpha');
  });

  it('rejects password-protected archives', async () => {
    const archive = await make7z({ 'x.txt': 'secret' }, [], 'pw');
    await expect(collectFromArchive(archive)).rejects.toThrow(/maps\.7z: 7-Zip/);
  });
});
