/** Archive format detection by name, MIME type and magic bytes. */
import { SEVENZIP_MAGIC, TAR_MAGIC, TAR_MAGIC_OFFSET, ZIP_MAGIC_EMPTY, ZIP_MAGIC_LOCAL } from './constants';
import { startsWith } from './source';

export type ArchiveKind = 'zip' | '7z' | 'tar';

const MIME_KINDS: Record<string, ArchiveKind> = {
  'application/zip': 'zip',
  'application/x-zip-compressed': 'zip',
  'application/x-7z-compressed': '7z',
  'application/x-tar': 'tar',
};

/** By file name extension (case-insensitive; a URL's query/fragment is ignored). */
export function archiveKindFromName(name: string): ArchiveKind | null {
  const m = /\.(zip|7z|tar)$/i.exec(name.replace(/[?#].*$/, ''));
  return m ? (m[1].toLowerCase() as ArchiveKind) : null;
}

export function archiveKindFromMime(type: string): ArchiveKind | null {
  return MIME_KINDS[type.toLowerCase()] ?? null;
}

/** By signature: zip local header / empty-zip EOCD, 7z signature, or "ustar" at offset 257. */
export function archiveKindFromBytes(head: Uint8Array): ArchiveKind | null {
  if (startsWith(head, ZIP_MAGIC_LOCAL) || startsWith(head, ZIP_MAGIC_EMPTY)) return 'zip';
  if (startsWith(head, SEVENZIP_MAGIC)) return '7z';
  if (startsWith(head, TAR_MAGIC, TAR_MAGIC_OFFSET)) return 'tar';
  return null;
}
