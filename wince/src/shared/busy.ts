/** Progress of a long blocking operation in the worker (extracting from a 7z archive, inflating a remote zip entry). */
export interface BusyProgress {
  action: 'Extracting' | 'Decompressing';
  /** The file the program asked for (archive path). */
  file: string;
  /** The archive it comes from, when known. */
  archive?: string;
  /** Bytes produced so far and the bytes this operation produces in all (a solid 7z block can hold more than `file`). */
  done: number;
  total: number;
}

const MIB = 1024 * 1024;
const GIB = 1024 * MIB;

/** 1.2 GB / 340.5 MB / 12 KB. */
export function formatBytes(n: number): string {
  if (n >= GIB) return `${(n / GIB).toFixed(2)} GB`;
  if (n >= MIB) return `${(n / MIB).toFixed(1)} MB`;
  return `${Math.ceil(n / 1024)} KB`;
}

/** Whole percent done, 0..100 (0 for an empty total). */
export function busyPercent(p: BusyProgress): number {
  return p.total > 0 ? Math.min(100, Math.floor((p.done / p.total) * 100)) : 0;
}

/** The last path component, for the one-line view. */
export function baseName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.at(-1) ?? path;
}

/** One line for logs and tests: "Extracting a/b.txt from x.7z: 1.0 MB of 4.0 MB (25%)". */
export function busyText(p: BusyProgress): string {
  return `${p.action} ${p.file}${p.archive ? ` from ${p.archive}` : ''}: ${formatBytes(p.done)} of ${formatBytes(p.total)} (${busyPercent(p)}%)`;
}
