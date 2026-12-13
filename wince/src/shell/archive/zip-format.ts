/**
 * Zip central directory reader over ranged reads (APPNOTE.TXT): EOCD search in the tail, ZIP64 (locator, ZIP64 EOCD,
 * ZIP64 extra field), name decoding (UTF-8 flag, Info-ZIP Unicode Path field, EUC-KR/CP437 fallbacks), and data
 * offsets from the local headers.
 */
import {
  DOS_EPOCH_YEAR,
  ZIP64_EOCD_MIN_SIZE,
  ZIP64_EOCD_SIG,
  ZIP64_LOCATOR_SIG,
  ZIP64_LOCATOR_SIZE,
  ZIP_CENTRAL_HEADER_SIZE,
  ZIP_CENTRAL_SIG,
  ZIP_EOCD_SEARCH,
  ZIP_EOCD_SIG,
  ZIP_EOCD_SIZE,
  ZIP_EXTRA_UNICODE_PATH,
  ZIP_EXTRA_ZIP64,
  ZIP_FLAG_ENCRYPTED,
  ZIP_FLAG_UTF8,
  ZIP_LOCAL_HEADER_SIZE,
  ZIP_LOCAL_SIG,
  ZIP_METHOD_AES,
  ZIP_METHOD_DEFLATE,
  ZIP_METHOD_STORED,
  ZIP_U16_MAX,
  ZIP_U32_MAX,
} from './constants';
import { crc32 } from './crc32';
import { decodeZipName } from './names';
import { type RangeSource, u64, view } from './source';

export interface ZipEntry {
  /** Decoded name as stored (may end with '/'). */
  name: string;
  isDir: boolean;
  method: number;
  flags: number;
  crc: number;
  csize: number;
  size: number;
  /** Absolute offset of the local header (corrected for data prepended to the archive). */
  headerOffset: number;
  /** ms since the Unix epoch (DOS time is local time). */
  mtime: number;
}

interface Directory {
  count: number;
  cdOffset: number;
  cdSize: number;
  /** Bytes prepended to the archive (self-extractor stubs): add to every recorded offset. */
  delta: number;
}

export function dosTimeToMs(time: number, date: number): number {
  const year = DOS_EPOCH_YEAR + (date >>> 9);
  const month = ((date >>> 5) & 0xf) - 1;
  const day = date & 0x1f;
  const ms = new Date(year, month, day || 1, time >>> 11, (time >>> 5) & 0x3f, (time & 0x1f) * 2).getTime();
  return Number.isFinite(ms) ? ms : 0;
}

async function findDirectory(src: RangeSource): Promise<Directory> {
  const tailLen = Math.min(src.size, ZIP_EOCD_SEARCH + ZIP64_LOCATOR_SIZE);
  const tailStart = src.size - tailLen;
  const tail = await src.read(tailStart, src.size);
  const tv = view(tail);
  let i = tail.length - ZIP_EOCD_SIZE;
  for (; i >= 0; i--) {
    if (tv.getUint32(i, true) === ZIP_EOCD_SIG && i + ZIP_EOCD_SIZE + tv.getUint16(i + 20, true) <= tail.length) break;
  }
  if (i < 0) throw new Error(`${src.label}: not a zip archive (no end of central directory record)`);
  const eocdAbs = tailStart + i;
  let count = tv.getUint16(i + 10, true);
  let cdSize = tv.getUint32(i + 12, true);
  let cdOffset = tv.getUint32(i + 16, true);

  // ZIP64 locator: immediately before the EOCD.
  const locAbs = eocdAbs - ZIP64_LOCATOR_SIZE;
  if (locAbs >= 0) {
    const loc = locAbs >= tailStart ? tail.subarray(locAbs - tailStart, i) : await src.read(locAbs, eocdAbs);
    const lv = view(loc);
    if (lv.getUint32(0, true) === ZIP64_LOCATOR_SIG) {
      let recAbs = u64(lv, 8);
      let rec = await readZip64Eocd(src, recAbs);
      let delta = 0;
      if (!rec) {
        // Prepended data shifts the recorded offset; the record usually sits right before the locator.
        recAbs = locAbs - ZIP64_EOCD_MIN_SIZE;
        rec = recAbs >= 0 ? await readZip64Eocd(src, recAbs) : null;
        if (!rec) throw new Error(`${src.label}: ZIP64 end of central directory record not found`);
      }
      count = u64(rec, 32);
      cdSize = u64(rec, 40);
      cdOffset = u64(rec, 48);
      delta = recAbs - (cdOffset + cdSize);
      if (delta < 0) throw new Error(`${src.label}: corrupt ZIP64 central directory offsets`);
      return { count, cdOffset, cdSize, delta };
    }
  }
  if (count === ZIP_U16_MAX || cdSize === ZIP_U32_MAX || cdOffset === ZIP_U32_MAX) {
    throw new Error(`${src.label}: ZIP64 archive without a ZIP64 locator`);
  }
  const delta = eocdAbs - (cdOffset + cdSize);
  if (delta < 0) throw new Error(`${src.label}: corrupt central directory offsets (is the archive truncated?)`);
  return { count, cdOffset, cdSize, delta };
}

async function readZip64Eocd(src: RangeSource, at: number): Promise<DataView | null> {
  if (at < 0 || at + ZIP64_EOCD_MIN_SIZE > src.size) return null;
  const v = view(await src.read(at, at + ZIP64_EOCD_MIN_SIZE));
  return v.getUint32(0, true) === ZIP64_EOCD_SIG ? v : null;
}

/** Applies the ZIP64 extended information extra field to the 0xFFFFFFFF fields, in the order the spec gives. */
function applyExtra(e: ZipEntry, extra: DataView, rawName: Uint8Array, label: string): void {
  let p = 0;
  while (p + 4 <= extra.byteLength) {
    const id = extra.getUint16(p, true);
    const len = extra.getUint16(p + 2, true);
    const body = p + 4;
    if (body + len > extra.byteLength) break;
    if (id === ZIP_EXTRA_ZIP64) {
      let q = body;
      const take = (): number => {
        if (q + 8 > body + len) throw new Error(`${label}: bad ZIP64 extra field for "${e.name}"`);
        const n = u64(extra, q);
        q += 8;
        return n;
      };
      if (e.size === ZIP_U32_MAX) e.size = take();
      if (e.csize === ZIP_U32_MAX) e.csize = take();
      if (e.headerOffset === ZIP_U32_MAX) e.headerOffset = take();
    } else if (id === ZIP_EXTRA_UNICODE_PATH && len > 5 && extra.getUint8(body) === 1) {
      if (extra.getUint32(body + 1, true) === crc32(rawName)) {
        const bytes = new Uint8Array(extra.buffer, extra.byteOffset + body + 5, len - 5);
        e.name = new TextDecoder('utf-8').decode(bytes);
      }
    }
    p = body + len;
  }
}

/** Reads every central directory entry. */
export async function readZipDirectory(src: RangeSource): Promise<ZipEntry[]> {
  const dir = await findDirectory(src);
  const cdStart = dir.cdOffset + dir.delta;
  if (cdStart + dir.cdSize > src.size) throw new Error(`${src.label}: central directory lies past the end of the file (truncated archive?)`);
  const cd = await src.read(cdStart, cdStart + dir.cdSize);
  const v = view(cd);
  const out: ZipEntry[] = [];
  let p = 0;
  while (p + ZIP_CENTRAL_HEADER_SIZE <= cd.length && v.getUint32(p, true) === ZIP_CENTRAL_SIG) {
    const flags = v.getUint16(p + 8, true);
    const nameLen = v.getUint16(p + 28, true);
    const extraLen = v.getUint16(p + 30, true);
    const commentLen = v.getUint16(p + 32, true);
    const nameStart = p + ZIP_CENTRAL_HEADER_SIZE;
    if (nameStart + nameLen + extraLen > cd.length) break;
    const rawName = cd.subarray(nameStart, nameStart + nameLen);
    const e: ZipEntry = {
      name: decodeZipName(rawName, (flags & ZIP_FLAG_UTF8) !== 0),
      isDir: false,
      method: v.getUint16(p + 10, true),
      flags,
      crc: v.getUint32(p + 16, true),
      csize: v.getUint32(p + 20, true),
      size: v.getUint32(p + 24, true),
      headerOffset: v.getUint32(p + 42, true),
      mtime: dosTimeToMs(v.getUint16(p + 12, true), v.getUint16(p + 14, true)),
    };
    applyExtra(e, new DataView(cd.buffer, cd.byteOffset + nameStart + nameLen, extraLen), rawName, src.label);
    e.headerOffset += dir.delta;
    e.isDir = /[/\\]$/.test(e.name);
    out.push(e);
    p = nameStart + nameLen + extraLen + commentLen;
  }
  // Some writers store the count modulo 65536 without ZIP64, so only fewer entries than announced is an error.
  if (out.length < dir.count && dir.count !== ZIP_U16_MAX) {
    throw new Error(`${src.label}: central directory has ${out.length} entries, expected ${dir.count} (corrupt or split archive?)`);
  }
  return out;
}

/** Throws a clear error for entries we cannot read. */
export function checkSupported(e: ZipEntry): void {
  if (e.flags & ZIP_FLAG_ENCRYPTED || e.method === ZIP_METHOD_AES) throw new Error(`"${e.name}" is encrypted; password-protected zip archives are not supported`);
  if (e.method !== ZIP_METHOD_STORED && e.method !== ZIP_METHOD_DEFLATE) {
    throw new Error(`"${e.name}" uses compression method ${e.method}; only stored (0) and deflate (8) are supported`);
  }
}

/** Offset of an entry's data, from its local header (whose name/extra lengths can differ from the central directory). */
export async function dataOffsetOf(src: RangeSource, e: ZipEntry): Promise<number> {
  const h = view(await src.read(e.headerOffset, e.headerOffset + ZIP_LOCAL_HEADER_SIZE));
  if (h.getUint32(0, true) !== ZIP_LOCAL_SIG) throw new Error(`${src.label}: no local header for "${e.name}" at offset ${e.headerOffset}`);
  const start = e.headerOffset + ZIP_LOCAL_HEADER_SIZE + h.getUint16(26, true) + h.getUint16(28, true);
  if (start + e.csize > src.size) throw new Error(`${src.label}: data of "${e.name}" lies past the end of the file (truncated archive?)`);
  return start;
}
