import { describe, expect, it } from 'vitest';
import {
  alignmentPositions,
  byteCapacity,
  encodeQr,
  formatBits,
  numRawDataModules,
  readCodewords,
  rsDivisor,
  rsRemainder,
  versionBits,
  type QrCode,
} from './qr';

/** Splits read-back codewords into blocks (inverse of the interleaving) and returns the data bytes, checking each block's ECC. */
function decodeData(qr: QrCode, blocks: number, eccLen: number): number[] {
  const raw = readCodewords(qr).slice(0, Math.floor(numRawDataModules(qr.version) / 8));
  const numShort = blocks - (raw.length % blocks);
  const shortLen = Math.floor(raw.length / blocks);
  const bs: number[][] = Array.from({ length: blocks }, () => []);
  let k = 0;
  for (let i = 0; i < shortLen + 1; i++) {
    for (let j = 0; j < blocks; j++) {
      if (i === shortLen - eccLen && j < numShort) continue;
      bs[j].push(raw[k++]);
    }
  }
  const data: number[] = [];
  const div = rsDivisor(eccLen);
  for (const b of bs) {
    const dat = b.slice(0, b.length - eccLen);
    expect(rsRemainder(dat, div)).toEqual(b.slice(b.length - eccLen));
    data.push(...dat);
  }
  return data;
}

function bitsOf(bytes: number[]): number[] {
  return bytes.flatMap((b) => Array.from({ length: 8 }, (_, i) => (b >>> (7 - i)) & 1));
}

describe('QR encoder', () => {
  it('matches the standard tables', () => {
    expect(numRawDataModules(1)).toBe(208);
    expect(numRawDataModules(40)).toBe(29648);
    // Byte-mode capacities from the standard's capacity table.
    expect([byteCapacity(1, 'L'), byteCapacity(1, 'M')]).toEqual([17, 14]);
    expect([byteCapacity(10, 'L'), byteCapacity(10, 'M')]).toEqual([271, 213]);
    expect([byteCapacity(20, 'L'), byteCapacity(20, 'M')]).toEqual([858, 666]);
    expect([byteCapacity(40, 'L'), byteCapacity(40, 'M')]).toEqual([2953, 2331]);
    expect(alignmentPositions(1)).toEqual([]);
    expect(alignmentPositions(2)).toEqual([6, 18]);
    expect(alignmentPositions(7)).toEqual([6, 22, 38]);
    expect(alignmentPositions(32)).toEqual([6, 34, 60, 86, 112, 138]);
    expect(alignmentPositions(40)).toEqual([6, 30, 58, 86, 114, 142, 170]);
    expect(formatBits('L', 0)).toBe(0b111011111000100);
    expect(formatBits('M', 0)).toBe(0b101010000010010);
    expect(formatBits('L', 7)).toBe(0b110100101110110);
    expect(versionBits(7)).toBe(0x07c94);
    expect(versionBits(40)).toBe(0x28c69);
  });

  it('computes Reed-Solomon codewords (the "HELLO WORLD" 1-Q example)', () => {
    const data = [32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236];
    expect(rsRemainder(data, rsDivisor(13))).toEqual([168, 72, 22, 82, 217, 54, 156, 0, 46, 15, 180, 122, 16]);
  });

  it('places finder patterns and the dark module', () => {
    const qr = encodeQr('hi');
    expect(qr.version).toBe(1);
    expect(qr.size).toBe(21);
    const row0 = qr.modules[0].slice(0, 8).map(Number);
    expect(row0).toEqual([1, 1, 1, 1, 1, 1, 1, 0]);
    expect(qr.modules[2].slice(0, 7).map(Number)).toEqual([1, 0, 1, 1, 1, 0, 1]);
    expect(qr.modules[qr.size - 8][8]).toBe(true);
    // Format bits around the top-left finder decode to the level and mask used.
    let f = 0;
    for (let i = 14; i >= 9; i--) f = (f << 1) | Number(qr.modules[8][14 - i]);
    f = (f << 1) | Number(qr.modules[8][7]);
    f = (f << 1) | Number(qr.modules[8][8]);
    f = (f << 1) | Number(qr.modules[7][8]);
    for (let i = 5; i >= 0; i--) f = (f << 1) | Number(qr.modules[i][8]);
    expect(f).toBe(formatBits(qr.ecl, qr.mask));
  });

  it.each([
    ['https://example.test/#gps-send=O' + 'x'.repeat(10), 1, 2],
    ['https://example.test/app/#gps-send=O' + 'AbC-_9'.repeat(105), 4, 2],
  ])('reads back what it wrote (%#)', (text) => {
    const qr = encodeQr(text);
    const blocks = { L: [0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12], M: [0, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21] }[qr.ecl][qr.version];
    const ecc = { L: [0, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26], M: [0, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28] }[qr.ecl][qr.version];
    const bits = bitsOf(decodeData(qr, blocks, ecc));
    const num = (from: number, n: number) => bits.slice(from, from + n).reduce((a, b) => (a << 1) | b, 0);
    expect(num(0, 4)).toBe(0b0100);
    const cb = qr.version <= 9 ? 8 : 16;
    const len = num(4, cb);
    const bytes = Array.from({ length: len }, (_, i) => num(4 + cb + i * 8, 8));
    expect(new TextDecoder().decode(new Uint8Array(bytes))).toBe(text);
  });

  it('rejects text over the largest version', () => {
    expect(() => encodeQr('x'.repeat(3000))).toThrow(/too long/);
  });
});
