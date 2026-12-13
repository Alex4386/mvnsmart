/** Turns raw archive entries into a CollectedFolder: filtering, top-folder stripping, directory list. */
import type { MountFile } from '../../shared/protocol';
import { dirsFromFiles } from '../mount-paths';
import type { CollectedFolder } from '../mount';
import { IGNORED_DIR_PREFIX, IGNORED_FILE_NAME } from './constants';
import { archiveBaseName, normalizeArchivePath } from './names';

/** An entry path from an archive, before normalisation. */
export interface RawEntry {
  name: string;
  isDir: boolean;
}

/** macOS metadata: anything under __MACOSX/, and .DS_Store files. */
export function isIgnoredPath(path: string): boolean {
  if (path === IGNORED_DIR_PREFIX.slice(0, -1) || path.startsWith(IGNORED_DIR_PREFIX)) return true;
  const base = path.slice(path.lastIndexOf('/') + 1);
  return base === IGNORED_FILE_NAME;
}

/**
 * Normalises an entry name; null when the entry is to be skipped (ignored metadata, empty, or escaping the root).
 */
export function entryPath(raw: RawEntry): string | null {
  const p = normalizeArchivePath(raw.name);
  if (!p || isIgnoredPath(p)) return null;
  return p;
}

/** The single top-level folder every entry lives under, or null. Files at the top level prevent stripping. */
export function commonTopFolder(files: readonly string[], dirs: readonly string[]): string | null {
  const all = [...files, ...dirs];
  if (all.length === 0) return null;
  const first = all[0];
  const top = first.includes('/') ? first.slice(0, first.indexOf('/')) : first;
  if (files.some((f) => !f.startsWith(`${top}/`))) return null;
  if (dirs.some((d) => d !== top && !d.startsWith(`${top}/`))) return null;
  return top;
}

/**
 * Builds the folder. `files` paths and `dirs` must already be normalised (see entryPath).
 * If everything lives under one top folder it is stripped and becomes the name, as if that folder had been picked.
 */
export function assembleFolder(archiveName: string, files: MountFile[], explicitDirs: string[]): CollectedFolder {
  const top = commonTopFolder(
    files.map((f) => f.path),
    explicitDirs,
  );
  let name = archiveBaseName(archiveName);
  let outFiles = files;
  let dirs = explicitDirs;
  if (top !== null) {
    name = top;
    const cut = top.length + 1;
    outFiles = files.map((f) => ({ ...f, path: f.path.slice(cut) }));
    dirs = explicitDirs.filter((d) => d !== top).map((d) => d.slice(cut));
  }
  const all = new Set([...dirs, ...dirsFromFiles(dirs), ...dirsFromFiles(outFiles.map((f) => f.path))]);
  return { name, files: outFiles, dirs: [...all].sort() };
}
