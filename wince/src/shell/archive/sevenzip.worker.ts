/**
 * 7z worker: runs one SevenZipRequest (see sevenzip-run.ts) and exits. Archives are read synchronously and lazily:
 * a File through FileReaderSync, a URL through synchronous HTTP Range requests; neither is copied into memory.
 */
import wasmUrl from '7z-wasm/7zz.wasm?url';
import type { SevenZipArchive } from '../../shared/protocol';
import type { ByteSource } from '../../host/sevenzip';
import { SevenZipSession } from '../../host/sevenzip';
import { remoteByteSource } from '../../host/sevenzip-reader';
import { syncXhrRangeFetcher } from '../../host/remote-zip';
import { type SevenZipMessage, type SevenZipRequest, run7z } from './sevenzip-run';

const post = (m: SevenZipMessage): void => (self as unknown as Worker).postMessage(m);

const reader = new FileReaderSync();
const readBlob = (blob: Blob, pos: number, len: number): Uint8Array => new Uint8Array(reader.readAsArrayBuffer(blob.slice(pos, pos + len)));

function source(a: SevenZipArchive): ByteSource {
  if (a.file) {
    const file = a.file;
    return { size: file.size, read: (pos, len) => readBlob(file, pos, len) };
  }
  if (a.url) return remoteByteSource(a.url, a.size, syncXhrRangeFetcher(), (parts) => new Blob(parts as BlobPart[]), readBlob);
  throw new Error(`${a.name}: the archive has neither a file nor a URL`);
}

self.onmessage = async (ev: MessageEvent<SevenZipRequest>) => {
  try {
    const session = await SevenZipSession.load(wasmUrl);
    run7z(ev.data, { session, source, readBlob, post });
  } catch (e) {
    post({ type: 'error', message: e instanceof Error ? e.message : String(e) });
  }
};
