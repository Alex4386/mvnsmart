/** Pure path helpers for mounting folders and browsing the CE namespace. */
import { CE_ROOT, STORAGE_CARD_BASE } from './constants';

/** First free storage-card path: "\Storage Card", then "\Storage Card2", "\Storage Card3", ... (case-insensitive). */
export function nextMountPath(existing: readonly string[]): string {
  const taken = new Set(existing.map((p) => p.toLowerCase()));
  if (!taken.has(STORAGE_CARD_BASE.toLowerCase())) return STORAGE_CARD_BASE;
  for (let n = 2; ; n++) {
    const p = `${STORAGE_CARD_BASE}${n}`;
    if (!taken.has(p.toLowerCase())) return p;
  }
}

/** "Top/sub/file.txt" → "sub/file.txt" (webkitRelativePath includes the picked folder's name). */
export function stripTopFolder(rel: string): string {
  const s = rel.replace(/\\/g, '/');
  const i = s.indexOf('/');
  return i < 0 ? s : s.slice(i + 1);
}

/** The top folder name of a webkitRelativePath. */
export function topFolder(rel: string): string {
  const s = rel.replace(/\\/g, '/');
  const i = s.indexOf('/');
  return i < 0 ? '' : s.slice(0, i);
}

/** Every ancestor directory of the given file paths (relative, '/' separated), sorted, without ''. */
export function dirsFromFiles(paths: readonly string[]): string[] {
  const dirs = new Set<string>();
  for (const p of paths) {
    const parts = p.split('/');
    for (let i = 1; i < parts.length; i++) dirs.add(parts.slice(0, i).join('/'));
  }
  return [...dirs].sort();
}

/** Joins a CE directory path and a name: ceJoin("\\", "Windows") = "\\Windows". */
export function ceJoin(dir: string, name: string): string {
  return dir.endsWith('\\') ? dir + name : `${dir}\\${name}`;
}

/** Parent of a CE path; the root's parent is the root. */
export function ceParent(path: string): string {
  const p = path.replace(/\\+$/, '');
  const i = p.lastIndexOf('\\');
  return i <= 0 ? CE_ROOT : p.slice(0, i);
}

/** Last component of a CE path ("\\" for the root). */
export function ceBaseName(path: string): string {
  const p = path.replace(/\\+$/, '');
  if (p === '') return CE_ROOT;
  return p.slice(p.lastIndexOf('\\') + 1);
}

/** Splits a command line typed in a Run box into the executable path and its arguments ("quoted paths" allowed). */
export function splitCommandLine(text: string): { exe: string; args: string } {
  const t = text.trim();
  if (t.startsWith('"')) {
    const end = t.indexOf('"', 1);
    if (end < 0) return { exe: t.slice(1), args: '' };
    return { exe: t.slice(1, end), args: t.slice(end + 1).trim() };
  }
  // An unquoted path may contain spaces ("\Storage Card\Bin\x.exe"): split after the first ".exe".
  const m = /^(.*?\.exe)(\s+.*)?$/i.exec(t);
  if (m) return { exe: m[1], args: (m[2] ?? '').trim() };
  const sp = t.search(/\s/);
  return sp < 0 ? { exe: t, args: '' } : { exe: t.slice(0, sp), args: t.slice(sp + 1).trim() };
}

export function isExe(name: string): boolean {
  return /\.exe$/i.test(name);
}

export function formatSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10 * 1024 ? 1 : 0)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${(n / 1024 / 1024 / 1024).toFixed(2)} GB`;
}
