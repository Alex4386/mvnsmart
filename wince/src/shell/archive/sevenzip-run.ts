/**
 * The 7z operations, shared by the archive worker (sevenzip.worker.ts) and the in-thread fallback (Node, tests):
 * - list: the archive's items (only its headers are read);
 * - read: one entry's data (profile files), extracted on demand.
 * They are synchronous over a ByteSource: FileReaderSync / synchronous Range requests in the worker, memory otherwise.
 */
import type { SevenZipArchive, SevenZipEntry } from '../../shared/protocol';
import type { BlobReader } from '../../host/read-cache';
import { type ByteSource, type ListedEntry, SevenZipSession } from '../../host/sevenzip';
import { SevenZipReader } from '../../host/sevenzip-reader';

export type SevenZipRequest =
  | { op: 'list'; archive: SevenZipArchive }
  | { op: 'read'; entry: SevenZipEntry };

export type SevenZipMessage =
  | { type: 'listed'; entries: ListedEntry[] }
  | { type: 'data'; file: File }
  | { type: 'error'; message: string };

export interface RunEnv {
  session: SevenZipSession;
  /** A synchronous source over the archive's bytes. */
  source(a: SevenZipArchive): ByteSource;
  readBlob: BlobReader;
  /** Builds Blobs that readBlob can read (defaults to new Blob). */
  makeBlob?: (parts: (Uint8Array | Blob)[]) => Blob;
  post(m: SevenZipMessage): void;
}

function baseName(p: string): string {
  return p.slice(p.lastIndexOf('/') + 1);
}

export function run7z(req: SevenZipRequest, env: RunEnv): void {
  const { session } = env;
  switch (req.op) {
    case 'list': {
      env.post({ type: 'listed', entries: session.list(session.attach(env.source(req.archive))) });
      return;
    }
    case 'read': {
      const e = req.entry;
      const reader = new SevenZipReader(session, { readBlob: env.readBlob, makeBlob: env.makeBlob, sourceFor: env.source });
      const blob = e.size === 0 ? new Blob([]) : reader.blobOf(e);
      env.post({ type: 'data', file: new File([blob], baseName(e.path), { lastModified: e.mtime }) });
      return;
    }
  }
}
