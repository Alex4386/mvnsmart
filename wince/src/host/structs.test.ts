import { describe, expect, it } from 'vitest';
import { GLYPH_HEADER_SIZE, METRICS_SIZE, RESULT_MISSING, STAT_SIZE } from './constants';
import { ancestors, baseName, isUnder, normPath, parentPath, pathKey, safeName, splitPath } from './paths';
import { decodeName } from './opfs';
import { callNeeded, packGlyph, packMetrics, packStat, unpackGlyph, unpackStat, writeNeeded } from './structs';

describe('struct packing', () => {
  it('packs fs_stat as u32,u32,f64x4 little-endian (40 bytes)', () => {
    const b = packStat({ isDir: true, attributes: 0x21, size: 5_000_000_000, ctime: 1.5, mtime: 1700000000000, atime: -1 });
    expect(b.length).toBe(STAT_SIZE);
    const v = new DataView(b.buffer);
    expect(v.getUint32(0, true)).toBe(1);
    expect(v.getUint32(4, true)).toBe(0x21);
    expect(v.getFloat64(8, true)).toBe(5_000_000_000);
    expect(v.getFloat64(16, true)).toBe(1.5);
    expect(v.getFloat64(24, true)).toBe(1700000000000);
    expect(v.getFloat64(32, true)).toBe(-1);
    expect(unpackStat(b)).toEqual({ isDir: true, attributes: 0x21, size: 5_000_000_000, ctime: 1.5, mtime: 1700000000000, atime: -1 });
  });

  it('packs font metrics as 5 i32', () => {
    const b = packMetrics({ ascent: 13, descent: 3, internalLeading: 2, avgCharWidth: 7, maxCharWidth: -1 });
    expect(b.length).toBe(METRICS_SIZE);
    const v = new DataView(b.buffer);
    expect([0, 4, 8, 12, 16].map((o) => v.getInt32(o, true))).toEqual([13, 3, 2, 7, -1]);
  });

  it('packs glyphs as a 20-byte header plus alpha', () => {
    const alpha = Uint8Array.from([1, 2, 3, 4, 5, 6]);
    const b = packGlyph({ width: 3, height: 2, left: -1, top: 4, advance: 8, alpha });
    expect(b.length).toBe(GLYPH_HEADER_SIZE + 6);
    const v = new DataView(b.buffer);
    expect(v.getInt32(8, true)).toBe(-1);
    expect([...b.subarray(GLYPH_HEADER_SIZE)]).toEqual([1, 2, 3, 4, 5, 6]);
    expect(unpackGlyph(b)).toEqual({ width: 3, height: 2, left: -1, top: 4, advance: 8, alpha });
    expect(() => packGlyph({ width: 3, height: 3, left: 0, top: 0, advance: 0, alpha })).toThrow();
  });
});

describe('needed-length helpers', () => {
  it('writeNeeded copies only when the data fits and always returns the length', () => {
    const mem = new Uint8Array(16);
    expect(writeNeeded(mem, 4, 3, Uint8Array.from([9, 9, 9, 9]))).toBe(4);
    expect([...mem]).toEqual(new Array(16).fill(0));
    expect(writeNeeded(mem, 4, 4, Uint8Array.from([1, 2, 3, 4]))).toBe(4);
    expect([...mem.subarray(4, 8)]).toEqual([1, 2, 3, 4]);
    expect(writeNeeded(mem, 0, 16, null)).toBe(RESULT_MISSING);
  });

  it('callNeeded grows the buffer and frees every allocation with its size', () => {
    const allocs: Array<[number, number]> = [];
    const frees: Array<[number, number]> = [];
    let next = 100;
    const payload = Uint8Array.from({ length: 50 }, (_, i) => i);
    const out = callNeeded(
      (n) => {
        allocs.push([next, n]);
        return (next += 1000) - 1000;
      },
      (p, n) => frees.push([p, n]),
      (_p, cap) => (cap >= payload.length ? payload.length : payload.length),
      (_p, n) => payload.slice(0, n),
      8,
    );
    expect(out).toEqual(payload);
    expect(allocs.map((a) => a[1])).toEqual([8, 50]);
    expect(frees).toEqual(allocs);
  });

  it('callNeeded returns null for a missing object', () => {
    expect(callNeeded(() => 0, () => undefined, () => -1, () => new Uint8Array(), 4)).toBeNull();
  });
});

describe('paths', () => {
  it('splits and normalizes', () => {
    expect(splitPath('')).toEqual([]);
    expect(splitPath('/a//b\\c/')).toEqual(['a', 'b', 'c']);
    expect(normPath('Bin/./x/../App.exe')).toBe('Bin/App.exe');
    expect(normPath('../../a')).toBe('a');
    expect(pathKey('Data/MAP.dat')).toBe('data/map.dat');
  });

  it('parents, names and ancestors', () => {
    expect(parentPath('a/b/c')).toBe('a/b');
    expect(parentPath('a')).toBe('');
    expect(baseName('a/b/c')).toBe('c');
    expect(baseName('')).toBe('');
    expect(ancestors('a/b/c')).toEqual(['a/b', 'a']);
    expect(ancestors('a')).toEqual([]);
    expect(isUnder('a/b', 'a')).toBe(true);
    expect(isUnder('ab', 'a')).toBe(false);
    expect(isUnder('a', '')).toBe(true);
    expect(isUnder('', '')).toBe(false);
  });

  it('safeName is reversible and filesystem-safe', () => {
    for (const k of ['Some App', 'a/b', '%41', '\u0004' + '1', '한글', '', '.', '..', 'HKLM.hive']) {
      const s = safeName(k);
      expect(s).toMatch(/^[A-Za-z0-9._%-]+$/);
      expect(s === '.' || s === '..').toBe(false);
      expect(decodeName(s)).toBe(k);
    }
    expect(safeName('%41')).not.toBe(safeName('\u0004' + '1'));
  });
});
