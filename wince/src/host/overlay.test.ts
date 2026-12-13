import { describe, expect, it } from 'vitest';
import { BaseLayer, type BlobReader } from './base-layer';
import { OPEN_CREATE, OPEN_TRUNCATE, OPEN_WRITE, OVERLAY_MIN_EXTENT } from './constants';
import { MountRegistry } from './mounts';
import { MountFs } from './overlay-fs';
import { MemSyncHandle, OverlayStore, type OverlayEntry } from './overlay-store';

const enc = new TextEncoder();
const dec = new TextDecoder();
const T0 = 1_600_000_000_000;

/** Blobs with their bytes known synchronously (FileReaderSync does not exist in Node). */
function fakeFiles(files: Record<string, string | Uint8Array>) {
  const bytes = new Map<Blob, Uint8Array>();
  let reads = 0;
  const list = Object.entries(files).map(([path, content]) => {
    const data = typeof content === 'string' ? enc.encode(content) : content;
    const file = new File([data as Uint8Array<ArrayBuffer>], path.split('/').pop()!, { lastModified: T0 });
    bytes.set(file, data);
    return { path, file };
  });
  const reader: BlobReader = (blob, pos, len) => {
    reads++;
    return bytes.get(blob)!.slice(pos, pos + len);
  };
  return { list, reader, reads: () => reads };
}

function setup(files: Record<string, string | Uint8Array>, dirs: string[] = [], handles = { meta: new MemSyncHandle(), data: new MemSyncHandle() }) {
  const f = fakeFiles(files);
  let t = T0 + 1000;
  const base = new BaseLayer({ files: f.list, dirs }, f.reader, T0);
  const fs = new MountFs(base, new OverlayStore(handles.meta, handles.data), () => t++);
  return { fs, handles, files: f, base };
}

const names = (fs: MountFs, dir: string) => fs.list(dir)?.map((e) => e.name + (e.isDir ? '/' : ''));
const text = (fs: MountFs, key: string) => dec.decode(fs.read(key, 0, 1 << 20));

describe('base layer', () => {
  it('builds a case-insensitive tree with explicit empty dirs', () => {
    const { fs } = setup({ 'Bin/App.exe': 'MZ', 'Data/Map/a.dat': 'xyz' }, ['Empty', 'Data/Map']);
    expect(names(fs, '')).toEqual(['Bin/', 'Data/', 'Empty/']);
    expect(names(fs, 'DATA/map')).toEqual(['a.dat']);
    expect(fs.stat('bin/app.EXE')).toMatchObject({ isDir: false, size: 2, mtime: T0 });
    expect(fs.stat('Empty')).toMatchObject({ isDir: true });
    expect(fs.stat('nope')).toBeNull();
    expect(fs.list('Bin/App.exe')).toBeNull();
  });

  it('reads slices without copy-up', () => {
    const { fs, handles } = setup({ 'a.txt': 'hello world' });
    const key = fs.open('A.TXT', 0)!;
    expect(dec.decode(fs.read(key, 6, 100))).toBe('world');
    expect(fs.read(key, 50, 10).length).toBe(0);
    expect(handles.data.getSize()).toBe(0);
  });
});

describe('copy-on-write overlay', () => {
  it('copies up on the first write only, leaving the base untouched', () => {
    const { fs, handles, base } = setup({ 'cfg.ini': 'abcdef' });
    const key = fs.open('cfg.ini', OPEN_WRITE)!;
    expect(handles.data.getSize()).toBe(0); // opening for write is not a write
    expect(fs.write(key, 2, enc.encode('XY'))).toBe(2);
    expect(text(fs, key)).toBe('abXYef');
    expect(fs.write(key, 8, enc.encode('!'))).toBe(1);
    expect([...fs.read(key, 0, 9)]).toEqual([...enc.encode('abXYef'), 0, 0, ...enc.encode('!')]);
    expect(fs.stat('cfg.ini')!.size).toBe(9);
    // The base File is unchanged.
    expect(base.read(base.get('cfg.ini')!, 0, 10)).toEqual(enc.encode('abcdef'));
  });

  it('truncate on open does not copy the old data', () => {
    const { fs, files } = setup({ 'big.bin': new Uint8Array(100_000) });
    const before = files.reads();
    const key = fs.open('big.bin', OPEN_WRITE | OPEN_TRUNCATE)!;
    expect(files.reads()).toBe(before);
    expect(fs.size(key)).toBe(0);
    fs.write(key, 0, enc.encode('new'));
    expect(text(fs, key)).toBe('new');
  });

  it('creates files only in existing directories', () => {
    const { fs } = setup({}, ['UserData']);
    expect(fs.open('UserData/new.txt', OPEN_WRITE)).toBeNull();
    expect(fs.open('Missing/new.txt', OPEN_WRITE | OPEN_CREATE)).toBeNull();
    const key = fs.open('UserData/New.txt', OPEN_WRITE | OPEN_CREATE)!;
    fs.write(key, 0, enc.encode('hi'));
    expect(names(fs, 'UserData')).toEqual(['New.txt']);
    expect(fs.open('UserData', OPEN_WRITE)).toBeNull();
  });

  it('whiteouts hide deleted base files and their re-creation starts empty', () => {
    const { fs } = setup({ 'd/a.txt': 'base-a', 'd/b.txt': 'base-b' });
    expect(fs.remove('d/A.TXT')).toBe(true);
    expect(fs.stat('d/a.txt')).toBeNull();
    expect(names(fs, 'd')).toEqual(['b.txt']);
    expect(fs.remove('d/a.txt')).toBe(false);
    expect(fs.remove('d')).toBe(false); // directories need rmdir
    const key = fs.open('d/a.txt', OPEN_WRITE | OPEN_CREATE)!;
    expect(fs.size(key)).toBe(0);
    fs.write(key, 0, enc.encode('new-a'));
    expect(text(fs, key)).toBe('new-a');
  });

  it('rmdir needs an empty directory; a re-created directory is opaque', () => {
    const { fs } = setup({ 'd/a.txt': '1', 'd/sub/b.txt': '2' });
    expect(fs.rmdir('d')).toBe(false);
    expect(fs.rmdir('')).toBe(false);
    fs.remove('d/a.txt');
    fs.remove('d/sub/b.txt');
    expect(fs.rmdir('d/sub')).toBe(true);
    expect(fs.rmdir('d')).toBe(true);
    expect(names(fs, '')).toEqual([]);
    expect(fs.mkdir('d')).toBe(true);
    expect(fs.mkdir('D')).toBe(false);
    expect(names(fs, 'd')).toEqual([]);
    expect(fs.mkdir('d/sub')).toBe(true);
    expect(names(fs, 'd/sub')).toEqual([]); // base d/sub/b.txt stays hidden
    expect(fs.mkdir('x/y')).toBe(false);
  });

  it('renames base files without copying their data', () => {
    const { fs, handles } = setup({ 'a.txt': 'data' }, ['dir']);
    expect(fs.rename('a.txt', 'dir/b.txt')).toBe(true);
    expect(handles.data.getSize()).toBe(0);
    expect(fs.stat('a.txt')).toBeNull();
    expect(text(fs, 'dir/b.txt')).toBe('data');
    // Writing copies up from the original base file.
    fs.write('dir/b.txt', 4, enc.encode('!'));
    expect(text(fs, 'dir/b.txt')).toBe('data!');
    expect(names(fs, '')).toEqual(['dir/']);
  });

  it('rename refuses existing targets, missing parents and moving into itself; case-only renames work', () => {
    const { fs } = setup({ 'a.txt': '1', 'b.txt': '2', 'd/x': '3' });
    expect(fs.rename('a.txt', 'b.txt')).toBe(false);
    expect(fs.rename('a.txt', 'nodir/a.txt')).toBe(false);
    expect(fs.rename('d', 'd/inner')).toBe(false);
    expect(fs.rename('missing', 'z')).toBe(false);
    expect(fs.rename('a.txt', 'A.TXT')).toBe(true);
    expect(names(fs, '')).toEqual(['A.TXT', 'b.txt', 'd/']);
    expect(text(fs, 'a.txt')).toBe('1');
  });

  it('renames directories with their contents', () => {
    const { fs } = setup({ 'd/a.txt': 'A', 'd/s/b.txt': 'B' });
    const k = fs.open('d/new.txt', OPEN_WRITE | OPEN_CREATE)!;
    fs.write(k, 0, enc.encode('N'));
    expect(fs.rename('d', 'e')).toBe(true);
    expect(names(fs, '')).toEqual(['e/']);
    expect(names(fs, 'e')).toEqual(['a.txt', 'new.txt', 's/']);
    expect(text(fs, 'e/s/b.txt')).toBe('B');
    expect(text(fs, 'e/new.txt')).toBe('N');
    expect(fs.stat('d')).toBeNull();
  });

  it('set_times overrides base times without copying data; NaN keeps a value', () => {
    const { fs, handles } = setup({ 'a.txt': 'x' });
    expect(fs.setTimes('a.txt', NaN, 5, 7)).toBe(true);
    expect(fs.stat('a.txt')).toMatchObject({ ctime: T0, atime: 5, mtime: 7, size: 1 });
    expect(handles.data.getSize()).toBe(0);
    expect(fs.setTimes('nope', 1, 1, 1)).toBe(false);
  });

  it('truncate extends with zeros and shrinks', () => {
    const { fs } = setup({ 'a.bin': 'abcdef' });
    expect(fs.truncate('a.bin', 3)).toBe(true);
    expect(text(fs, 'a.bin')).toBe('abc');
    expect(fs.truncate('a.bin', 5)).toBe(true);
    expect([...fs.read('a.bin', 0, 10)]).toEqual([97, 98, 99, 0, 0]);
  });

  it('persists across reopening the same handles', () => {
    const handles = { meta: new MemSyncHandle(), data: new MemSyncHandle() };
    const a = setup({ 'keep.txt': 'base', 'gone.txt': 'g' }, ['dir'], handles);
    a.fs.write(a.fs.open('keep.txt', OPEN_WRITE)!, 0, enc.encode('BASE+'));
    a.fs.remove('gone.txt');
    a.fs.write(a.fs.open('dir/n.txt', OPEN_WRITE | OPEN_CREATE)!, 0, enc.encode('n'));
    a.fs.close();
    expect(handles.meta.closed).toBe(true);
    const b = setup({ 'keep.txt': 'base', 'gone.txt': 'g' }, ['dir'], handles);
    expect(text(b.fs, 'keep.txt')).toBe('BASE+');
    expect(b.fs.stat('gone.txt')).toBeNull();
    expect(text(b.fs, 'dir/n.txt')).toBe('n');
  });
});

describe('overlay store extents', () => {
  it('grows files by relocating, reuses and coalesces freed space', () => {
    const store = new OverlayStore(new MemSyncHandle(), new MemSyncHandle());
    const mk = (path: string) => {
      const e: OverlayEntry = { path, kind: 'file', size: 0, ctime: 0, mtime: 0, atime: 0 };
      store.set(e);
      return e;
    };
    const a = mk('a');
    const b = mk('b');
    store.write(a, 0, new Uint8Array(10).fill(1));
    store.write(b, 0, new Uint8Array(10).fill(2));
    expect(a.off).toBe(0);
    expect(b.off).toBe(OVERLAY_MIN_EXTENT);
    // a outgrows its extent: moves to the end, data intact.
    store.write(a, OVERLAY_MIN_EXTENT, Uint8Array.of(9));
    expect(a.off).toBe(2 * OVERLAY_MIN_EXTENT);
    expect([...store.read(a, 0, 11)]).toEqual([...new Array(10).fill(1), 0]);
    expect(store.read(a, OVERLAY_MIN_EXTENT, 1)[0]).toBe(9);
    expect(store.freeList()).toEqual([{ off: 0, cap: OVERLAY_MIN_EXTENT }]);
    // Freeing b coalesces with the hole before it.
    store.delete('b');
    expect(store.freeList()).toEqual([{ off: 0, cap: 2 * OVERLAY_MIN_EXTENT }]);
    const c = mk('c');
    store.write(c, 0, Uint8Array.of(7));
    expect(c.off).toBe(0);
    // Freeing the last extent shrinks the data file.
    const end = store.dataEnd();
    store.delete('a');
    expect(store.dataEnd()).toBeLessThan(end);
  });
});

describe('mount registry', () => {
  it('maps descriptors, enforces write access and follows renames', () => {
    const reg = new MountRegistry();
    const { fs } = setup({ 'a.txt': 'abc' }, ['dir']);
    const m = reg.add('\\Storage Card', fs, false);
    expect(reg.byPath('\\storage card')).toBe(m);
    const ro = reg.open(m.id, 'a.txt', 0);
    const rw = reg.open(m.id, 'a.txt', OPEN_WRITE);
    expect(reg.open(m.id, 'missing', 0)).toBe(-1);
    expect(reg.open(999, 'a.txt', 0)).toBe(-1);
    expect(reg.write(ro, 0, enc.encode('X'))).toBe(0);
    expect(reg.write(rw, 0, enc.encode('X'))).toBe(1);
    expect(dec.decode(reg.read(ro, 0, 10))).toBe('Xbc');
    expect(reg.rename(m.id, 'a.txt', 'dir/b.txt')).toBe(true);
    expect(dec.decode(reg.read(ro, 0, 10))).toBe('Xbc');
    expect(reg.size(rw)).toBe(3);
    reg.close(ro);
    expect(reg.read(ro, 0, 10).length).toBe(0);
    reg.unmount(m.id);
    expect(reg.openCount()).toBe(0);
    expect(reg.stat(m.id, '')).toBeNull();
  });
});
