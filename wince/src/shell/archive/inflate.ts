/** Streams a raw-deflate Blob through DecompressionStream into a Blob, checking size and CRC-32. */
import { BLOB_PART_BYTES } from './constants';
import { crc32Update } from './crc32';

/**
 * Inflates `compressed` (raw deflate, no zlib header). Output chunks are gathered into Blob parts of about
 * BLOB_PART_BYTES so no single large ArrayBuffer is built and the browser may move the data to its blob store.
 */
export async function inflateToBlob(compressed: Blob, expectedSize: number, expectedCrc: number, name: string): Promise<Blob> {
  const stream = compressed.stream().pipeThrough(new DecompressionStream('deflate-raw'));
  const reader = stream.getReader();
  const parts: Blob[] = [];
  let pending: Uint8Array[] = [];
  let pendingBytes = 0;
  let total = 0;
  let crc = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      total += value.length;
      if (total > expectedSize) throw new Error(`"${name}" inflates to more than its recorded size of ${expectedSize} bytes`);
      crc = crc32Update(crc, value);
      pending.push(value);
      pendingBytes += value.length;
      if (pendingBytes >= BLOB_PART_BYTES) {
        parts.push(new Blob(pending as BlobPart[]));
        pending = [];
        pendingBytes = 0;
      }
    }
  } catch (e) {
    await reader.cancel().catch(() => undefined);
    if (e instanceof Error && e.message.startsWith(`"${name}"`)) throw e;
    throw new Error(`"${name}": corrupt deflate data (${(e as Error).message})`);
  }
  if (pending.length) parts.push(new Blob(pending as BlobPart[]));
  if (total !== expectedSize) throw new Error(`"${name}" inflated to ${total} bytes, expected ${expectedSize}`);
  if (crc !== expectedCrc) throw new Error(`"${name}": CRC-32 mismatch (corrupt archive)`);
  return new Blob(parts);
}
