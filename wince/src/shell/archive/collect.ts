/** Mounting a local archive File: format detection and dispatch. */
import type { CollectedFolder, ProgressFn } from '../mount';
import { SNIFF_BYTES } from './constants';
import { type ArchiveKind, archiveKindFromBytes, archiveKindFromMime, archiveKindFromName } from './detect';
import { collectTar } from './tar';
import { collectZip } from './zip';

/** True for .zip, .7z and .tar files (by extension, else by MIME type). Magic bytes are checked by collectFromArchive. */
export function isArchiveFile(file: File): boolean {
  return (archiveKindFromName(file.name) ?? archiveKindFromMime(file.type)) !== null;
}

/** The archive format of a File: magic bytes first, then extension, then MIME type. */
export async function archiveKindOf(file: File): Promise<ArchiveKind | null> {
  const head = new Uint8Array(await file.slice(0, SNIFF_BYTES).arrayBuffer());
  return archiveKindFromBytes(head) ?? archiveKindFromName(file.name) ?? archiveKindFromMime(file.type);
}

/**
 * Mounts a .zip, .7z or .tar archive as if it were a folder. If every entry lives under one top-level folder, that
 * folder is stripped and named the mount; otherwise the archive name without its extension is used.
 */
export async function collectFromArchive(file: File, onProgress?: ProgressFn): Promise<CollectedFolder> {
  const kind = await archiveKindOf(file);
  switch (kind) {
    case 'zip':
      return collectZip(file, onProgress);
    case 'tar':
      return collectTar(file, onProgress);
    case '7z': {
      const { collect7z } = await import('./sevenzip');
      return collect7z(file, onProgress);
    }
    default:
      throw new Error(`${file.name} is not a zip, 7z or tar archive`);
  }
}
