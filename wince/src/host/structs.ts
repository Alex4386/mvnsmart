/** Binary records exchanged with the wasm through linear memory (little-endian), and needed-length buffer helpers. */
import { GLYPH_HEADER_SIZE, METRICS_SIZE, NEEDED_MAX_ATTEMPTS, RESULT_MISSING, STAT_SIZE } from './constants';

export interface StatRecord {
  isDir: boolean;
  attributes: number;
  size: number;
  /** ms since the Unix epoch */
  ctime: number;
  mtime: number;
  atime: number;
}

export interface FontMetricsRecord {
  ascent: number;
  descent: number;
  internalLeading: number;
  avgCharWidth: number;
  maxCharWidth: number;
}

export interface GlyphRecord {
  width: number;
  height: number;
  left: number;
  top: number;
  advance: number;
  /** width*height coverage bytes, row-major */
  alpha: Uint8Array;
}

/** fs_stat layout: u32 is_dir @0, u32 attributes @4, f64 size @8, f64 ctime @16, f64 mtime @24, f64 atime @32. */
export function packStat(s: StatRecord): Uint8Array {
  const out = new Uint8Array(STAT_SIZE);
  const v = new DataView(out.buffer);
  v.setUint32(0, s.isDir ? 1 : 0, true);
  v.setUint32(4, s.attributes >>> 0, true);
  v.setFloat64(8, s.size, true);
  v.setFloat64(16, s.ctime, true);
  v.setFloat64(24, s.mtime, true);
  v.setFloat64(32, s.atime, true);
  return out;
}

export function unpackStat(b: Uint8Array): StatRecord {
  const v = new DataView(b.buffer, b.byteOffset, STAT_SIZE);
  return {
    isDir: v.getUint32(0, true) !== 0,
    attributes: v.getUint32(4, true),
    size: v.getFloat64(8, true),
    ctime: v.getFloat64(16, true),
    mtime: v.getFloat64(24, true),
    atime: v.getFloat64(32, true),
  };
}

/** font_metrics layout: 5 i32. */
export function packMetrics(m: FontMetricsRecord): Uint8Array {
  const out = new Uint8Array(METRICS_SIZE);
  const v = new DataView(out.buffer);
  [m.ascent, m.descent, m.internalLeading, m.avgCharWidth, m.maxCharWidth].forEach((x, i) =>
    v.setInt32(i * 4, x | 0, true),
  );
  return out;
}

/** font_glyph layout: 5 i32 (width, height, left, top, advance), then the alpha bytes. */
export function packGlyph(g: GlyphRecord): Uint8Array {
  const n = g.width * g.height;
  if (g.alpha.length < n) throw new Error(`glyph alpha has ${g.alpha.length} bytes, needs ${n}`);
  const out = new Uint8Array(GLYPH_HEADER_SIZE + n);
  const v = new DataView(out.buffer);
  [g.width, g.height, g.left, g.top, g.advance].forEach((x, i) => v.setInt32(i * 4, x | 0, true));
  out.set(g.alpha.subarray(0, n), GLYPH_HEADER_SIZE);
  return out;
}

export function unpackGlyph(b: Uint8Array): GlyphRecord {
  const v = new DataView(b.buffer, b.byteOffset, GLYPH_HEADER_SIZE);
  const [width, height, left, top, advance] = [0, 1, 2, 3, 4].map((i) => v.getInt32(i * 4, true));
  return { width, height, left, top, advance, alpha: b.slice(GLYPH_HEADER_SIZE, GLYPH_HEADER_SIZE + width * height) };
}

/**
 * The needed-length convention: copy `data` to dest[outPtr..] only if it fits in `cap`, and return its length either
 * way, so the caller can grow its buffer and call again. `null` data returns RESULT_MISSING.
 */
export function writeNeeded(dest: Uint8Array, outPtr: number, cap: number, data: Uint8Array | null): number {
  if (data === null) return RESULT_MISSING;
  if (data.length <= cap) dest.set(data, outPtr);
  return data.length;
}

/**
 * Calls `fn(ptr, cap)` with a growing buffer until the result fits; for exports that follow the needed-length
 * convention. `alloc`/`free` manage the buffer; `read` copies the result out. Returns null on RESULT_MISSING.
 */
export function callNeeded(
  alloc: (len: number) => number,
  free: (ptr: number, len: number) => void,
  fn: (ptr: number, cap: number) => number,
  read: (ptr: number, len: number) => Uint8Array,
  initialCap: number,
): Uint8Array | null {
  let cap = Math.max(1, initialCap);
  // The answer may change between calls (a directory filling up), so retry, but not forever.
  for (let attempt = 0; ; attempt++) {
    if (attempt >= NEEDED_MAX_ATTEMPTS) throw new Error(`needed-length call did not settle after ${attempt} attempts`);
    const allocated = cap;
    const ptr = alloc(allocated);
    let needed: number;
    try {
      needed = fn(ptr, allocated);
      if (needed < 0) return null;
      if (needed <= allocated) return read(ptr, needed);
    } finally {
      free(ptr, allocated);
    }
    cap = needed;
  }
}

const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8');

export function utf8(s: string): Uint8Array {
  return encoder.encode(s);
}

export function fromUtf8(b: Uint8Array): string {
  return decoder.decode(b);
}
