/**
 * Mounting archives as folders (for browsers that cannot pick folders, e.g. iOS Safari): local .zip/.7z/.tar Files and
 * archives at a URL. Framework-free; the 7z library is loaded only when a 7z archive is mounted.
 */
export { archiveKindOf, collectFromArchive, isArchiveFile } from './collect';
export { type ArchiveKind, archiveKindFromName } from './detect';
export type { UrlOptions } from './http';
export { archiveKindFromUrl, collectFromUrl } from './url';
