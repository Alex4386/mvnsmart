/** Test helper: builds small zip archives byte by byte (stored/deflate, ZIP64, raw name bytes, odd extras). */
import { deflateSync } from 'fflate';
import { crc32 } from './crc32';

export interface FixtureEntry {
  /** Name as a string (UTF-8 encoded) or raw bytes. */
  name: string | Uint8Array;
  data?: Uint8Array | string;
  method?: number;
  /** General purpose flags (UTF-8 bit 11 is set automatically for string names unless `flags` is given). */
  flags?: number;
  /** Extra field of the local header only (makes local and central lengths differ). */
  localExtra?: Uint8Array;
  /** Extra field of the central header only (appended after any ZIP64 field). */
  centralExtra?: Uint8Array;
  /** Override the CRC written to the headers. */
  crc?: number;
}

export interface FixtureOptions {
  /** Write every size/offset through ZIP64 fields and ZIP64 end records. */
  zip64?: boolean;
  /** Bytes before the archive (a self-extractor stub). */
  prefix?: Uint8Array;
}

const enc = new TextEncoder();
const U32_MAX = 0xffffffff;
const U16_MAX = 0xffff;

function bytes(d: Uint8Array | string | undefined): Uint8Array {
  return d === undefined ? new Uint8Array(0) : typeof d === 'string' ? enc.encode(d) : d;
}

class Out {
  parts: Uint8Array[] = [];
  length = 0;
  push(b: Uint8Array): void {
    this.parts.push(b);
    this.length += b.length;
  }
  rec(size: number, fill: (v: DataView) => void): void {
    const b = new Uint8Array(size);
    fill(new DataView(b.buffer));
    this.push(b);
  }
  join(): Uint8Array {
    const r = new Uint8Array(this.length);
    let o = 0;
    for (const p of this.parts) {
      r.set(p, o);
      o += p.length;
    }
    return r;
  }
}

export function unicodePathExtra(rawName: Uint8Array, unicode: string): Uint8Array {
  const u = enc.encode(unicode);
  const b = new Uint8Array(4 + 5 + u.length);
  const v = new DataView(b.buffer);
  v.setUint16(0, 0x7075, true);
  v.setUint16(2, 5 + u.length, true);
  v.setUint8(4, 1);
  v.setUint32(5, crc32(rawName), true);
  b.set(u, 9);
  return b;
}

export function buildZip(entries: FixtureEntry[], opts: FixtureOptions = {}): Uint8Array {
  const out = new Out();
  if (opts.prefix) out.push(opts.prefix);
  const base = out.length;
  const central: Uint8Array[] = [];
  const z64 = !!opts.zip64;
  for (const e of entries) {
    const name = typeof e.name === 'string' ? enc.encode(e.name) : e.name;
    const flags = e.flags ?? (typeof e.name === 'string' ? 0x0800 : 0);
    const data = bytes(e.data);
    const method = e.method ?? 0;
    const comp = method === 8 ? deflateSync(data) : data;
    const crc = e.crc ?? crc32(data);
    const offset = out.length - base;
    const localExtra = e.localExtra ?? new Uint8Array(0);
    out.rec(30, (v) => {
      v.setUint32(0, 0x04034b50, true);
      v.setUint16(4, 20, true);
      v.setUint16(6, flags, true);
      v.setUint16(8, method, true);
      v.setUint32(14, crc, true);
      v.setUint32(18, comp.length, true);
      v.setUint32(22, data.length, true);
      v.setUint16(26, name.length, true);
      v.setUint16(28, localExtra.length, true);
    });
    out.push(name);
    out.push(localExtra);
    out.push(comp);
    const zipExtra = new Uint8Array(z64 ? 4 + 24 : 0);
    if (z64) {
      const v = new DataView(zipExtra.buffer);
      v.setUint16(0, 1, true);
      v.setUint16(2, 24, true);
      v.setBigUint64(4, BigInt(data.length), true);
      v.setBigUint64(12, BigInt(comp.length), true);
      v.setBigUint64(20, BigInt(offset), true);
    }
    const cextra = new Uint8Array([...zipExtra, ...(e.centralExtra ?? [])]);
    const c = new Uint8Array(46 + name.length + cextra.length);
    const cv = new DataView(c.buffer);
    cv.setUint32(0, 0x02014b50, true);
    cv.setUint16(4, 45, true);
    cv.setUint16(6, z64 ? 45 : 20, true);
    cv.setUint16(8, flags, true);
    cv.setUint16(10, method, true);
    cv.setUint16(12, (12 << 11) | (34 << 5) | 28, true); // 12:34:56
    cv.setUint16(14, ((2020 - 1980) << 9) | (6 << 5) | 15, true); // 2020-06-15
    cv.setUint32(16, crc, true);
    cv.setUint32(20, z64 ? U32_MAX : comp.length, true);
    cv.setUint32(24, z64 ? U32_MAX : data.length, true);
    cv.setUint16(28, name.length, true);
    cv.setUint16(30, cextra.length, true);
    cv.setUint32(42, z64 ? U32_MAX : offset, true);
    c.set(name, 46);
    c.set(cextra, 46 + name.length);
    central.push(c);
  }
  const cdOffset = out.length - base;
  for (const c of central) out.push(c);
  const cdSize = out.length - base - cdOffset;
  if (z64) {
    const recOffset = out.length - base;
    out.rec(56, (v) => {
      v.setUint32(0, 0x06064b50, true);
      v.setBigUint64(4, 44n, true);
      v.setUint16(12, 45, true);
      v.setUint16(14, 45, true);
      v.setBigUint64(24, BigInt(entries.length), true);
      v.setBigUint64(32, BigInt(entries.length), true);
      v.setBigUint64(40, BigInt(cdSize), true);
      v.setBigUint64(48, BigInt(cdOffset), true);
    });
    out.rec(20, (v) => {
      v.setUint32(0, 0x07064b50, true);
      v.setBigUint64(8, BigInt(recOffset), true);
      v.setUint32(16, 1, true);
    });
  }
  out.rec(22, (v) => {
    v.setUint32(0, 0x06054b50, true);
    v.setUint16(8, z64 ? U16_MAX : entries.length, true);
    v.setUint16(10, z64 ? U16_MAX : entries.length, true);
    v.setUint32(12, z64 ? U32_MAX : cdSize, true);
    v.setUint32(16, z64 ? U32_MAX : cdOffset, true);
  });
  return out.join();
}

export function zipFile(entries: FixtureEntry[], name = 'test.zip', opts?: FixtureOptions): File {
  return new File([buildZip(entries, opts) as BlobPart], name);
}

/** Deterministic pseudo-random bytes (incompressible-ish). */
export function noise(n: number, seed = 1): Uint8Array {
  const b = new Uint8Array(n);
  let x = seed >>> 0 || 1;
  for (let i = 0; i < n; i++) {
    x ^= x << 13;
    x ^= x >>> 17;
    x ^= x << 5;
    b[i] = x & 0xff;
  }
  return b;
}
