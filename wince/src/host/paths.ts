/**
 * Host-relative path helpers. The HLE passes paths relative to a mount root with '/' separators and no leading
 * slash ("" = the root). Lookups are case-insensitive like the CE file system; the original case is preserved.
 */

/** Splits a relative path into components, tolerating '\\', repeated or leading/trailing separators, '.' and '..'. */
export function splitPath(rel: string): string[] {
  const out: string[] = [];
  for (const part of rel.split(/[\\/]+/)) {
    if (part === '' || part === '.') continue;
    if (part === '..') out.pop();
    else out.push(part);
  }
  return out;
}

/** Canonical form: components joined by '/'. */
export function normPath(rel: string): string {
  return splitPath(rel).join('/');
}

/** Case-folded lookup key of a path. */
export function pathKey(rel: string): string {
  return normPath(rel).toLowerCase();
}

/** Parent of a normalized path ("" for top-level entries and for the root itself). */
export function parentPath(norm: string): string {
  const i = norm.lastIndexOf('/');
  return i < 0 ? '' : norm.slice(0, i);
}

/** Last component of a normalized path ("" for the root). */
export function baseName(norm: string): string {
  return norm.slice(norm.lastIndexOf('/') + 1);
}

export function joinPath(dir: string, name: string): string {
  return dir === '' ? name : `${dir}/${name}`;
}

/** Every strict ancestor of a normalized path, nearest first, excluding the root. */
export function ancestors(norm: string): string[] {
  const out: string[] = [];
  let p = parentPath(norm);
  while (p !== '') {
    out.push(p);
    p = parentPath(p);
  }
  return out;
}

/** True if `key` lies strictly below `dirKey` (both case-folded and normalized). */
export function isUnder(key: string, dirKey: string): boolean {
  return dirKey === '' ? key !== '' : key.startsWith(`${dirKey}/`);
}

/** Turns an arbitrary key (folder name, storage key) into a safe single OPFS file/directory name. */
export function safeName(key: string): string {
  // Fixed-width escapes of UTF-16 code units keep the mapping injective ('%' itself is escaped too).
  const s = key.replace(/[^A-Za-z0-9._-]/g, (c) => `%${c.charCodeAt(0).toString(16).padStart(4, '0')}`);
  if (s === '') return '%';
  return s === '.' || s === '..' ? s.replace(/\./g, '%002e') : s;
}
