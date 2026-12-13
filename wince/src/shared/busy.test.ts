import { describe, expect, it } from 'vitest';
import { baseName, busyPercent, busyText, formatBytes } from './busy';

describe('busy progress', () => {
  it('formats sizes, percent and the one-line text', () => {
    expect(formatBytes(512)).toBe('1 KB');
    expect(formatBytes(5 * 1024 * 1024)).toBe('5.0 MB');
    expect(formatBytes(1.5 * 1024 ** 3)).toBe('1.50 GB');
    const p = { action: 'Extracting' as const, file: 'Maps/sub/data.bin', archive: 'card.7z', done: 256 * 1024 * 1024, total: 1024 ** 3 };
    expect(busyPercent(p)).toBe(25);
    expect(busyPercent({ ...p, total: 0 })).toBe(0);
    expect(busyPercent({ ...p, done: 2 * p.total })).toBe(100);
    expect(baseName(p.file)).toBe('data.bin');
    expect(baseName('\\Storage Card\\x.exe')).toBe('x.exe');
    expect(busyText(p)).toBe('Extracting Maps/sub/data.bin from card.7z: 256.0 MB of 1.00 GB (25%)');
  });
});
