/**
 * The emulator worker's 7z support: one 7-Zip instance per worker (loaded with the first mount that has 7z entries),
 * and one SevenZipReader per such mount.
 */
import wasmUrl from '7z-wasm/7zz.wasm?url';
import type { MountSpec } from '../shared/protocol';
import { fileReaderSyncReader } from './base-layer';
import { SevenZipSession } from './sevenzip';
import type { BusyProgress } from '../shared/busy';
import { SevenZipReader } from './sevenzip-reader';

let session: Promise<SevenZipSession> | null = null;

/** A reader for the mount's 7z entries, or null when it has none. */
export async function sevenZipReaderFor(
  spec: MountSpec,
  onBusy: (progress: BusyProgress | null) => void,
  cancelled?: () => boolean,
): Promise<SevenZipReader | null> {
  if (!spec.files.some((f) => f.sevenZip)) return null;
  session ??= SevenZipSession.load(wasmUrl).catch((e: unknown) => {
    session = null;
    throw e;
  });
  return new SevenZipReader(await session, { readBlob: fileReaderSyncReader(), onBusy, cancelled });
}
