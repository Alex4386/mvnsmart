/**
 * QR Code encoder (ISO/IEC 18004), byte mode only: enough to show a link as a QR code. Follows the structure of
 * Project Nayuki's QR Code generator (MIT). Error correction L or M; the smallest version that fits is used, and M
 * when it fits in that same version.
 */

export type QrEcl = 'L' | 'M';

/** A square of modules: `get(x, y)` is true for dark. */
export interface QrCode {
  version: number;
  ecl: QrEcl;
  size: number;
  mask: number;
  modules: boolean[][];
}

/** Error correction codewords per block, by level and version (index 0 unused). */
const ECC_PER_BLOCK: Record<QrEcl, number[]> = {
  L: [-1, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
  M: [-1, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
};

/** Error correction blocks, by level and version. */
const NUM_BLOCKS: Record<QrEcl, number[]> = {
  L: [-1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
  M: [-1, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
};

/** The 2-bit level field of the format information. */
const ECL_FORMAT_BITS: Record<QrEcl, number> = { L: 1, M: 0 };

export const QR_MIN_VERSION = 1;
export const QR_MAX_VERSION = 40;
const MODE_BYTE = 0x4;
const PAD_BYTES = [0xec, 0x11];
/** x^8 + x^4 + x^3 + x^2 + 1, the field polynomial of GF(256). */
const GF_POLY = 0x11d;
/** BCH generators and mask of the format and version information. */
const FORMAT_GEN = 0x537;
const FORMAT_MASK = 0x5412;
const VERSION_GEN = 0x1f25;

/** Modules available for data and error correction (everything but function patterns), in bits. */
export function numRawDataModules(ver: number): number {
  let r = (16 * ver + 128) * ver + 64;
  if (ver >= 2) {
    const n = Math.floor(ver / 7) + 2;
    r -= (25 * n - 10) * n - 55;
    if (ver >= 7) r -= 36;
  }
  return r;
}

export function numDataCodewords(ver: number, ecl: QrEcl): number {
  return Math.floor(numRawDataModules(ver) / 8) - ECC_PER_BLOCK[ecl][ver] * NUM_BLOCKS[ecl][ver];
}

/** Bits of the character count in byte mode. */
function countBits(ver: number): number {
  return ver <= 9 ? 8 : 16;
}

/** Bytes a version holds in byte mode. */
export function byteCapacity(ver: number, ecl: QrEcl): number {
  return Math.floor((numDataCodewords(ver, ecl) * 8 - 4 - countBits(ver)) / 8);
}

/** Centre coordinates of the alignment patterns along each axis. */
export function alignmentPositions(ver: number): number[] {
  if (ver === 1) return [];
  const n = Math.floor(ver / 7) + 2;
  const step = ver === 32 ? 26 : Math.ceil((ver * 4 + 4) / (n * 2 - 2)) * 2;
  const out = [6];
  for (let pos = ver * 4 + 17 - 7; out.length < n; pos -= step) out.splice(1, 0, pos);
  return out;
}

function gfMul(x: number, y: number): number {
  let z = 0;
  for (let i = 7; i >= 0; i--) {
    z = (z << 1) ^ ((z >>> 7) * GF_POLY);
    z ^= ((y >>> i) & 1) * x;
  }
  return z;
}

/** Reed-Solomon generator polynomial of the given degree (coefficients from the highest power, leading 1 dropped). */
export function rsDivisor(degree: number): number[] {
  const r = new Array<number>(degree).fill(0);
  r[degree - 1] = 1;
  let root = 1;
  for (let i = 0; i < degree; i++) {
    for (let j = 0; j < r.length; j++) {
      r[j] = gfMul(r[j], root);
      if (j + 1 < r.length) r[j] ^= r[j + 1];
    }
    root = gfMul(root, 0x02);
  }
  return r;
}

/** The error correction codewords of `data`. */
export function rsRemainder(data: number[], divisor: number[]): number[] {
  const r = new Array<number>(divisor.length).fill(0);
  for (const b of data) {
    const factor = b ^ (r.shift() as number);
    r.push(0);
    divisor.forEach((c, i) => (r[i] ^= gfMul(c, factor)));
  }
  return r;
}

/** The 15 format bits (level + mask, BCH-protected and masked). */
export function formatBits(ecl: QrEcl, mask: number): number {
  const data = (ECL_FORMAT_BITS[ecl] << 3) | mask;
  let rem = data;
  for (let i = 0; i < 10; i++) rem = (rem << 1) ^ ((rem >>> 9) * FORMAT_GEN);
  return ((data << 10) | rem) ^ FORMAT_MASK;
}

/** The 18 version bits (versions 7 and up). */
export function versionBits(ver: number): number {
  let rem = ver;
  for (let i = 0; i < 12; i++) rem = (rem << 1) ^ ((rem >>> 11) * VERSION_GEN);
  return (ver << 12) | rem;
}

/** Data codewords: mode, count, bytes, terminator and padding. */
function dataCodewords(bytes: Uint8Array, ver: number, ecl: QrEcl): number[] {
  const bits: number[] = [];
  const put = (v: number, n: number) => {
    for (let i = n - 1; i >= 0; i--) bits.push((v >>> i) & 1);
  };
  put(MODE_BYTE, 4);
  put(bytes.length, countBits(ver));
  for (const b of bytes) put(b, 8);
  const cap = numDataCodewords(ver, ecl) * 8;
  put(0, Math.min(4, cap - bits.length));
  put(0, (8 - (bits.length % 8)) % 8);
  const out: number[] = [];
  for (let i = 0; i < bits.length; i += 8) out.push(bits.slice(i, i + 8).reduce((a, b) => (a << 1) | b, 0));
  for (let i = 0; out.length < cap / 8; i++) out.push(PAD_BYTES[i % 2]);
  return out;
}

/** Splits into blocks, appends each block's error correction, and interleaves. */
export function addEccAndInterleave(data: number[], ver: number, ecl: QrEcl): number[] {
  const numBlocks = NUM_BLOCKS[ecl][ver];
  const eccLen = ECC_PER_BLOCK[ecl][ver];
  const raw = Math.floor(numRawDataModules(ver) / 8);
  const numShort = numBlocks - (raw % numBlocks);
  const shortLen = Math.floor(raw / numBlocks);
  const div = rsDivisor(eccLen);
  const blocks: number[][] = [];
  for (let i = 0, k = 0; i < numBlocks; i++) {
    const len = shortLen - eccLen + (i < numShort ? 0 : 1);
    const dat = data.slice(k, k + len);
    k += len;
    const ecc = rsRemainder(dat, div);
    if (i < numShort) dat.push(0);
    blocks.push(dat.concat(ecc));
  }
  const out: number[] = [];
  for (let i = 0; i < blocks[0].length; i++) {
    blocks.forEach((b, j) => {
      if (i !== shortLen - eccLen || j >= numShort) out.push(b[i]);
    });
  }
  return out;
}

function maskBit(mask: number, x: number, y: number): boolean {
  switch (mask) {
    case 0: return (x + y) % 2 === 0;
    case 1: return y % 2 === 0;
    case 2: return x % 3 === 0;
    case 3: return (x + y) % 3 === 0;
    case 4: return (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0;
    case 5: return ((x * y) % 2) + ((x * y) % 3) === 0;
    case 6: return (((x * y) % 2) + ((x * y) % 3)) % 2 === 0;
    default: return (((x + y) % 2) + ((x * y) % 3)) % 2 === 0;
  }
}

class Matrix {
  readonly size: number;
  readonly dark: boolean[][];
  readonly fn: boolean[][];
  constructor(readonly ver: number) {
    this.size = ver * 4 + 17;
    this.dark = Array.from({ length: this.size }, () => new Array<boolean>(this.size).fill(false));
    this.fn = Array.from({ length: this.size }, () => new Array<boolean>(this.size).fill(false));
  }
  set(x: number, y: number, dark: boolean): void {
    this.dark[y][x] = dark;
    this.fn[y][x] = true;
  }
  drawFunctionPatterns(): void {
    const s = this.size;
    for (let i = 0; i < s; i++) {
      this.set(6, i, i % 2 === 0);
      this.set(i, 6, i % 2 === 0);
    }
    for (const [cx, cy] of [[3, 3], [s - 4, 3], [3, s - 4]]) {
      for (let dy = -4; dy <= 4; dy++) {
        for (let dx = -4; dx <= 4; dx++) {
          const x = cx + dx;
          const y = cy + dy;
          const d = Math.max(Math.abs(dx), Math.abs(dy));
          if (x >= 0 && x < s && y >= 0 && y < s) this.set(x, y, d !== 2 && d !== 4);
        }
      }
    }
    const pos = alignmentPositions(this.ver);
    const last = pos.length - 1;
    pos.forEach((cx, i) =>
      pos.forEach((cy, j) => {
        if ((i === 0 && j === 0) || (i === 0 && j === last) || (i === last && j === 0)) return;
        for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) this.set(cx + dx, cy + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
      }),
    );
    this.drawFormat('L', 0); // reserves the area; drawn for real after masking
    if (this.ver >= 7) {
      const bits = versionBits(this.ver);
      for (let i = 0; i < 18; i++) {
        const bit = ((bits >>> i) & 1) === 1;
        const a = s - 11 + (i % 3);
        const b = Math.floor(i / 3);
        this.set(a, b, bit);
        this.set(b, a, bit);
      }
    }
  }
  drawFormat(ecl: QrEcl, mask: number): void {
    const bits = formatBits(ecl, mask);
    const bit = (i: number) => ((bits >>> i) & 1) === 1;
    const s = this.size;
    for (let i = 0; i <= 5; i++) this.set(8, i, bit(i));
    this.set(8, 7, bit(6));
    this.set(8, 8, bit(7));
    this.set(7, 8, bit(8));
    for (let i = 9; i < 15; i++) this.set(14 - i, 8, bit(i));
    for (let i = 0; i < 8; i++) this.set(s - 1 - i, 8, bit(i));
    for (let i = 8; i < 15; i++) this.set(8, s - 15 + i, bit(i));
    this.set(8, s - 8, true);
  }
  /** Non-function modules in placement order (two-column zigzag from the bottom right). */
  *dataPositions(): Generator<[number, number]> {
    const s = this.size;
    for (let right = s - 1; right >= 1; right -= 2) {
      if (right === 6) right = 5;
      for (let vert = 0; vert < s; vert++) {
        for (let j = 0; j < 2; j++) {
          const x = right - j;
          const up = ((right + 1) & 2) === 0;
          const y = up ? s - 1 - vert : vert;
          if (!this.fn[y][x]) yield [x, y];
        }
      }
    }
  }
  applyMask(mask: number): void {
    for (let y = 0; y < this.size; y++) for (let x = 0; x < this.size; x++) if (!this.fn[y][x] && maskBit(mask, x, y)) this.dark[y][x] = !this.dark[y][x];
  }
  /** Penalty rules 1, 2 and 4 of the standard (rule 3 only steers mask choice; any mask decodes). */
  penalty(): number {
    const s = this.size;
    let p = 0;
    for (let a = 0; a < s; a++) {
      for (const horiz of [true, false]) {
        let run = 1;
        for (let b = 1; b <= s; b++) {
          const same = b < s && (horiz ? this.dark[a][b] === this.dark[a][b - 1] : this.dark[b][a] === this.dark[b - 1][a]);
          if (same) run++;
          else {
            if (run >= 5) p += run - 2;
            run = 1;
          }
        }
      }
    }
    for (let y = 0; y + 1 < s; y++) {
      for (let x = 0; x + 1 < s; x++) {
        const c = this.dark[y][x];
        if (c === this.dark[y][x + 1] && c === this.dark[y + 1][x] && c === this.dark[y + 1][x + 1]) p += 3;
      }
    }
    const darkCount = this.dark.reduce((n, row) => n + row.filter(Boolean).length, 0);
    const total = s * s;
    p += (Math.ceil(Math.abs(darkCount * 20 - total * 10) / total) - 1) * 10;
    return p;
  }
}

/** Encodes text (UTF-8) as a QR code; throws when it does not fit in version 40-L. */
export function encodeQr(text: string): QrCode {
  const bytes = new TextEncoder().encode(text);
  let ver = QR_MIN_VERSION;
  while (ver <= QR_MAX_VERSION && byteCapacity(ver, 'L') < bytes.length) ver++;
  if (ver > QR_MAX_VERSION) throw new Error('Text too long for a QR code');
  const ecl: QrEcl = byteCapacity(ver, 'M') >= bytes.length ? 'M' : 'L';
  const codewords = addEccAndInterleave(dataCodewords(bytes, ver, ecl), ver, ecl);

  const m = new Matrix(ver);
  m.drawFunctionPatterns();
  let i = 0;
  for (const [x, y] of m.dataPositions()) {
    // Remainder bits past the last codeword stay light.
    m.dark[y][x] = i < codewords.length * 8 && ((codewords[i >>> 3] >>> (7 - (i & 7))) & 1) === 1;
    i++;
  }
  let best = 0;
  let bestPenalty = Infinity;
  for (let mask = 0; mask < 8; mask++) {
    m.applyMask(mask);
    m.drawFormat(ecl, mask);
    const p = m.penalty();
    if (p < bestPenalty) {
      best = mask;
      bestPenalty = p;
    }
    m.applyMask(mask); // XOR again undoes it
  }
  m.applyMask(best);
  m.drawFormat(ecl, best);
  return { version: ver, ecl, size: m.size, mask: best, modules: m.dark };
}

/** For tests: the codewords read back from a code (unmasked, in placement order). */
export function readCodewords(qr: QrCode): number[] {
  const m = new Matrix(qr.version);
  m.drawFunctionPatterns();
  const out: number[] = [];
  let cur = 0;
  let n = 0;
  for (const [x, y] of m.dataPositions()) {
    cur = (cur << 1) | (qr.modules[y][x] !== maskBit(qr.mask, x, y) ? 1 : 0);
    if (++n % 8 === 0) {
      out.push(cur);
      cur = 0;
    }
  }
  return out;
}
