/**
 * One mounted folder: a read-only base layer (the user's files) under a copy-on-write overlay.
 *
 * Rules:
 * - An overlay entry at a path wins over the base. A whiteout hides the base path and everything below it.
 * - A base path is visible only if no ancestor is overlaid by a file, a whiteout or an opaque directory.
 * - Data is copied up on the first write (or truncation) only. Renaming a base file, or changing its times, creates an
 *   overlay entry that still reads the base data (`src`) until it is written.
 * All paths are relative ('/' separators); lookups are case-insensitive.
 */
import { BaseLayer, type BaseNode } from './base-layer';
import { OPEN_CREATE, OPEN_TRUNCATE, OPEN_WRITE } from './constants';
import { OverlayStore, type OverlayEntry } from './overlay-store';
import { ancestors, baseName, isUnder, joinPath, normPath, parentPath } from './paths';
import type { StatRecord } from './structs';

export type Resolved = { kind: 'overlay'; entry: OverlayEntry } | { kind: 'base'; node: BaseNode };

export interface ListEntry extends StatRecord {
  name: string;
}

export class MountFs {
  constructor(
    readonly base: BaseLayer,
    readonly store: OverlayStore,
    private readonly now: () => number = Date.now,
  ) {}

  // ── Resolution ──

  /** The base node at `key` if nothing in the overlay hides it (ignoring an overlay entry at `key` itself). */
  private baseBelow(key: string): BaseNode | null {
    for (const a of ancestors(key)) {
      const e = this.store.get(a);
      if (e && (e.kind !== 'dir' || e.opaque)) return null;
    }
    return this.base.get(key);
  }

  resolve(rel: string): Resolved | null {
    const key = normPath(rel).toLowerCase();
    const e = this.store.get(key);
    if (e) return e.kind === 'whiteout' ? null : { kind: 'overlay', entry: e };
    const b = this.baseBelow(key);
    return b ? { kind: 'base', node: b } : null;
  }

  private isDir(r: Resolved | null): boolean {
    return !!r && (r.kind === 'overlay' ? r.entry.kind === 'dir' : r.node.isDir);
  }

  /** Canonical path (original case) of a resolved node. */
  private pathOf(r: Resolved): string {
    return r.kind === 'overlay' ? r.entry.path : r.node.path;
  }

  /** Normalizes and returns [path, key]. The new name's case comes from the request. */
  private norm(rel: string): [string, string] {
    const p = normPath(rel);
    return [p, p.toLowerCase()];
  }

  // ── Queries ──

  stat(rel: string): StatRecord | null {
    const r = this.resolve(rel);
    return r ? this.statOf(r) : null;
  }

  private statOf(r: Resolved): StatRecord {
    if (r.kind === 'overlay') {
      const e = r.entry;
      return { isDir: e.kind === 'dir', attributes: 0, size: e.kind === 'dir' ? 0 : (e.size ?? 0), ctime: e.ctime, mtime: e.mtime, atime: e.atime };
    }
    const n = r.node;
    return { isDir: n.isDir, attributes: 0, size: n.isDir ? 0 : n.size, ctime: n.mtime, mtime: n.mtime, atime: n.mtime };
  }

  list(rel: string): ListEntry[] | null {
    const [, key] = this.norm(rel);
    const r = this.resolve(key);
    if (!this.isDir(r)) return null;
    const out = new Map<string, ListEntry>();
    const opaque = r!.kind === 'overlay' && !!r!.entry.opaque;
    const b = opaque ? null : this.baseBelow(key);
    if (b?.isDir && b.children) {
      for (const [ck, child] of b.children) {
        const childKey = joinPath(key, ck);
        if (this.store.get(childKey)) continue;
        out.set(ck, { name: child.name, ...this.statOf({ kind: 'base', node: child }) });
      }
    }
    for (const [ek, e] of this.store.entries) {
      if (e.kind === 'whiteout' || parentPath(ek) !== key || ek === '') continue;
      out.set(baseName(ek), { name: baseName(e.path), ...this.statOf({ kind: 'overlay', entry: e }) });
    }
    return [...out.values()].sort((x, y) => x.name.localeCompare(y.name));
  }

  // ── Directory operations ──

  mkdir(rel: string): boolean {
    const [path, key] = this.norm(rel);
    if (key === '' || this.resolve(key) || !this.isDir(this.resolve(parentPath(key)))) return false;
    const t = this.now();
    const prev = this.store.get(key);
    this.store.set({ path, kind: 'dir', opaque: prev?.kind === 'whiteout' ? true : undefined, ctime: t, mtime: t, atime: t });
    return true;
  }

  /** Removes the overlay entry at `key` and hides a base node that would show through. */
  private hide(key: string, path: string): void {
    const e = this.store.get(key);
    if (e) this.store.release(e);
    if (this.baseBelow(key)) {
      const t = this.now();
      this.store.set({ path, kind: 'whiteout', ctime: t, mtime: t, atime: t });
    } else {
      this.store.delete(key);
    }
  }

  rmdir(rel: string): boolean {
    const [, key] = this.norm(rel);
    const r = this.resolve(key);
    if (key === '' || !this.isDir(r)) return false;
    if (this.list(key)!.length > 0) return false;
    // Only whiteouts can remain below an empty directory; they are moot once it is gone.
    for (const k of [...this.store.entries.keys()]) if (isUnder(k, key)) this.store.delete(k);
    this.hide(key, this.pathOf(r!));
    return true;
  }

  remove(rel: string): boolean {
    const [, key] = this.norm(rel);
    const r = this.resolve(key);
    if (!r || this.isDir(r)) return false;
    this.hide(key, this.pathOf(r));
    return true;
  }

  rename(fromRel: string, toRel: string): boolean {
    const [, fromKey] = this.norm(fromRel);
    const [toPath, toKey] = this.norm(toRel);
    const r = this.resolve(fromKey);
    if (!r || fromKey === '' || toKey === '') return false;
    if (isUnder(toKey, fromKey)) return false;
    if (toKey !== fromKey && this.resolve(toKey)) return false;
    if (!this.isDir(this.resolve(parentPath(toKey)))) return false;

    if (toKey === fromKey) {
      // Case-only rename: the overlay entry carries the new spelling.
      if (r.kind === 'overlay') {
        r.entry.path = toPath;
        this.store.touch(true);
      } else {
        this.store.set(this.entryForBase(r.node, toPath));
      }
      return true;
    }

    if (this.isDir(r)) {
      const st = this.statOf(r);
      if (!this.mkdir(toPath)) return false;
      const made = this.store.get(toKey)!;
      made.ctime = st.ctime;
      made.mtime = st.mtime;
      made.atime = st.atime;
      for (const child of this.list(fromKey) ?? []) {
        if (!this.rename(joinPath(fromKey, child.name), joinPath(toPath, child.name))) return false;
      }
      return this.rmdir(fromKey);
    }

    const moved: OverlayEntry = r.kind === 'overlay' ? { ...r.entry, path: toPath } : this.entryForBase(r.node, toPath);
    if (r.kind === 'overlay') this.store.entries.delete(fromKey); // keep the extent: it moves with the entry
    this.store.set(moved);
    if (this.baseBelow(fromKey)) this.hide(fromKey, this.pathOf(r));
    else this.store.touch(true);
    return true;
  }

  /** An overlay entry standing in for a base node, still reading the base data. */
  private entryForBase(n: BaseNode, path: string): OverlayEntry {
    if (n.isDir) return { path, kind: 'dir', ctime: n.mtime, mtime: n.mtime, atime: n.mtime };
    return { path, kind: 'file', src: n.path, size: n.size, ctime: n.mtime, mtime: n.mtime, atime: n.mtime };
  }

  /** NaN = unchanged. */
  setTimes(rel: string, ctime: number, atime: number, mtime: number): boolean {
    const [, key] = this.norm(rel);
    const r = this.resolve(key);
    if (!r) return false;
    let e: OverlayEntry;
    if (r.kind === 'overlay') e = r.entry;
    else {
      if (key === '') return false; // the mount root's times belong to the host
      e = this.entryForBase(r.node, r.node.path);
      this.store.set(e);
    }
    if (!Number.isNaN(ctime)) e.ctime = ctime;
    if (!Number.isNaN(atime)) e.atime = atime;
    if (!Number.isNaN(mtime)) e.mtime = mtime;
    this.store.touch(true);
    return true;
  }

  // ── Files ──

  /** Opens (and with OPEN_CREATE creates) a file. Returns its key, or null. */
  open(rel: string, flags: number): string | null {
    const [path, key] = this.norm(rel);
    const r = this.resolve(key);
    if (r && this.isDir(r)) return null;
    if (!r) {
      if (!(flags & OPEN_CREATE) || key === '' || !this.isDir(this.resolve(parentPath(key)))) return null;
      const t = this.now();
      this.store.set({ path, kind: 'file', size: 0, ctime: t, mtime: t, atime: t });
    } else if (flags & OPEN_TRUNCATE && flags & OPEN_WRITE) {
      this.truncate(key, 0);
    }
    return key;
  }

  size(key: string): number {
    const r = this.resolve(key);
    if (!r || this.isDir(r)) return 0;
    return r.kind === 'overlay' ? (r.entry.size ?? 0) : r.node.size;
  }

  read(key: string, pos: number, len: number): Uint8Array {
    const r = this.resolve(key);
    if (!r || this.isDir(r)) return new Uint8Array(0);
    if (r.kind === 'base') return this.base.read(r.node, pos, len);
    const e = r.entry;
    if (e.src !== undefined) {
      const src = this.base.get(e.src.toLowerCase());
      if (!src) return new Uint8Array(0);
      return this.base.read(src, pos, Math.min(len, (e.size ?? 0) - pos));
    }
    return this.store.read(e, pos, len);
  }

  /**
   * The overlay entry of a file with its own data, copying it up first. `keep` bytes of the old content are copied
   * (all of it by default).
   */
  private writable(key: string, keep = Infinity): OverlayEntry | null {
    const r = this.resolve(key);
    if (!r || this.isDir(r)) return null;
    let e: OverlayEntry;
    let srcNode: BaseNode | null;
    if (r.kind === 'base') {
      e = this.entryForBase(r.node, r.node.path);
      srcNode = r.node;
      this.store.entries.set(key, e);
    } else {
      e = r.entry;
      if (e.src === undefined) return e;
      srcNode = this.base.get(e.src.toLowerCase());
    }
    const size = Math.min(keep, e.size ?? 0);
    this.store.materialize(e, size, (pos, len) => (srcNode ? this.base.read(srcNode, pos, len) : new Uint8Array(len)));
    return e;
  }

  write(key: string, pos: number, data: Uint8Array): number {
    const e = this.writable(key);
    if (!e) return 0;
    const n = this.store.write(e, pos, data);
    e.mtime = this.now();
    return n;
  }

  truncate(key: string, len: number): boolean {
    const e = this.writable(key, len);
    if (!e) return false;
    this.store.truncate(e, len);
    e.mtime = this.now();
    return true;
  }

  sync(): void {
    this.store.sync();
  }

  close(): void {
    this.base.dropCache();
    this.store.close();
  }
}
