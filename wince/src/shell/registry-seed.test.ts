import { describe, expect, it } from 'vitest';
import { emptyRow, entriesToText, parseDword, rowsFromText, rowToEntry, splitKey } from './registry-seed';

describe('registry seed rows', () => {
  it('splits full and short hive names', () => {
    expect(splitKey('HKEY_LOCAL_MACHINE\\SOFTWARE\\A')).toEqual({ hive: 'HKEY_LOCAL_MACHINE', path: 'SOFTWARE\\A' });
    expect(splitKey('hkcu\\Control Panel\\')).toEqual({ hive: 'HKEY_CURRENT_USER', path: 'Control Panel' });
  });

  it('parses DWORDs in decimal and hex', () => {
    expect(parseDword('4800')).toBe(4800);
    expect(parseDword('0x12C0')).toBe(4800);
    expect(parseDword('-1')).toBe(-1);
    expect(parseDword('4294967296')).toBeNull();
    expect(parseDword('12a')).toBeNull();
  });

  it('converts each type and round-trips through the stored text', () => {
    const base = { ...emptyRow(), path: 'SOFTWARE\\Example' };
    const rows = [
      { ...base, value: 'Port', type: 'REG_SZ' as const, data: 'COM2:' },
      { ...base, value: 'Baud', type: 'REG_DWORD' as const, data: '0x12C0' },
      { ...base, value: 'Blob', type: 'REG_BINARY' as const, data: '0a 1b FF' },
      { ...base, value: 'List', type: 'REG_MULTI_SZ' as const, data: 'a\nb' },
    ];
    const entries = rows.map((r) => {
      const out = rowToEntry(r);
      if (!('entry' in out)) throw new Error(out.error);
      return out.entry;
    });
    expect(entries.map((e) => e.data)).toEqual(['COM2:', 4800, '0a1bFF', ['a', 'b']]);
    const back = rowsFromText(entriesToText(entries))!;
    expect(back.map((r) => [r.hive, r.path, r.value, r.type, r.data])).toEqual([
      ['HKEY_LOCAL_MACHINE', 'SOFTWARE\\Example', 'Port', 'REG_SZ', 'COM2:'],
      ['HKEY_LOCAL_MACHINE', 'SOFTWARE\\Example', 'Baud', 'REG_DWORD', '4800'],
      ['HKEY_LOCAL_MACHINE', 'SOFTWARE\\Example', 'Blob', 'REG_BINARY', '0A 1B FF'],
      ['HKEY_LOCAL_MACHINE', 'SOFTWARE\\Example', 'List', 'REG_MULTI_SZ', 'a\nb'],
    ]);
  });

  it('reports invalid rows', () => {
    expect(rowToEntry(emptyRow())).toEqual({ error: 'Enter a key path' });
    expect('error' in rowToEntry({ ...emptyRow(), path: 'X', type: 'REG_BINARY', data: 'ABC' })).toBe(true);
    expect('error' in rowToEntry({ ...emptyRow(), path: 'X', type: 'REG_DWORD', data: 'x' })).toBe(true);
  });

  it('rejects invalid stored text', () => {
    expect(rowsFromText('not json')).toBeNull();
    expect(rowsFromText('[]')).toEqual([]);
  });
});
