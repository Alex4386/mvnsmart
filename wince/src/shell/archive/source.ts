/** Random access to archive bytes: a local File (Blob.slice) or a URL (HTTP Range, see http.ts). */

export interface RangeSource {
  /** Total size in bytes. */
  readonly size: number;
  /** Display name used in errors. */
  readonly label: string;
  /** Reads bytes [start, end); the result is exactly end - start bytes long (throws otherwise). */
  read(start: number, end: number): Promise<Uint8Array>;
}

export function blobSource(blob: Blob, label: string): RangeSource {
  return {
    size: blob.size,
    label,
    async read(start, end) {
      const buf = new Uint8Array(await blob.slice(start, end).arrayBuffer());
      if (buf.length !== end - start) throw new Error(`${label}: unexpected end of data at offset ${start}`);
      return buf;
    },
  };
}

export function view(bytes: Uint8Array): DataView {
  return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

/** Reads an unsigned 64-bit little-endian value as a Number (exact up to 2^53). */
export function u64(v: DataView, off: number): number {
  const n = v.getBigUint64(off, true);
  if (n > BigInt(Number.MAX_SAFE_INTEGER)) throw new Error('64-bit zip field is too large');
  return Number(n);
}

export function startsWith(bytes: Uint8Array, magic: readonly number[], at = 0): boolean {
  if (bytes.length < at + magic.length) return false;
  return magic.every((b, i) => bytes[at + i] === b);
}

/** Runs `fn` over `items` with at most `limit` calls in flight; results keep the input order. */
export async function mapLimit<T, R>(items: readonly T[], limit: number, fn: (item: T, index: number) => Promise<R>): Promise<R[]> {
  const out = new Array<R>(items.length);
  let next = 0;
  const worker = async (): Promise<void> => {
    while (next < items.length) {
      const i = next++;
      out[i] = await fn(items[i], i);
    }
  };
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, worker));
  return out;
}
