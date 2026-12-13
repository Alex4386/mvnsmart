import { describe, expect, it } from 'vitest';
import { collectFromArchive } from './index';

const enc = new TextEncoder();

function header(name: string, size: number, type: string): Uint8Array {
  const h = new Uint8Array(512);
  h.set(enc.encode(name).subarray(0, 100), 0);
  h.set(enc.encode(size.toString(8).padStart(11, '0')), 124);
  h.set(enc.encode((1600000000).toString(8).padStart(11, '0')), 136);
  h[156] = type.charCodeAt(0);
  h.set(enc.encode('ustar\x0000'), 257);
  return h;
}

function tar(entries: { name: string; data?: string; type?: string; longName?: boolean }[]): File {
  const parts: Uint8Array[] = [];
  const pad = (n: number): Uint8Array => new Uint8Array((512 - (n % 512)) % 512);
  for (const e of entries) {
    const data = enc.encode(e.data ?? '');
    if (e.longName) {
      const n = enc.encode(`${e.name}\0`);
      parts.push(header('././@LongLink', n.length, 'L'), n, pad(n.length));
    }
    parts.push(header(e.longName ? 'truncated' : e.name, data.length, e.type ?? '0'), data, pad(data.length));
  }
  parts.push(new Uint8Array(1024));
  return new File(parts as BlobPart[], 'bundle.tar');
}

describe('tar', () => {
  it('mounts files as lazy slices, strips the top folder, and reads GNU long names', async () => {
    const long = `Root/${'d'.repeat(120)}/file.txt`;
    const f = await collectFromArchive(
      tar([
        { name: 'Root/', type: '5' },
        { name: 'Root/a.txt', data: 'alpha' },
        { name: 'Root/empty/', type: '5' },
        { name: long, data: 'long', longName: true },
        { name: 'Root/link', type: '2' },
      ]),
    );
    expect(f.name).toBe('Root');
    expect(f.files.map((x) => x.path).sort()).toEqual(['a.txt', long.slice(5)]);
    expect(f.dirs).toEqual(['d'.repeat(120), 'empty']);
    expect(await f.files.find((x) => x.path === 'a.txt')!.file!.text()).toBe('alpha');
    expect(f.files[0].file!.lastModified).toBe(1600000000 * 1000);
  });
});
