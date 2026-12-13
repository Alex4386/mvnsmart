/** Mount ids and host file descriptors behind the fs_* imports. */
import { OPEN_WRITE } from './constants';
import type { ListEntry, MountFs } from './overlay-fs';
import { isUnder, normPath } from './paths';
import type { StatRecord } from './structs';

export interface MountRecord {
  id: number;
  cePath: string;
  fs: MountFs;
  /** True if the overlay lives in OPFS, false for the in-memory fallback. */
  persistent: boolean;
}

interface OpenFile {
  mount: MountRecord;
  key: string;
  writable: boolean;
}

export class MountRegistry {
  private readonly mounts = new Map<number, MountRecord>();
  private readonly fds = new Map<number, OpenFile>();
  private nextMount = 1;
  private nextFd = 1;

  add(cePath: string, fs: MountFs, persistent: boolean): MountRecord {
    const rec: MountRecord = { id: this.nextMount++, cePath, fs, persistent };
    this.mounts.set(rec.id, rec);
    return rec;
  }

  byPath(cePath: string): MountRecord | undefined {
    const k = cePath.toLowerCase();
    for (const m of this.mounts.values()) if (m.cePath.toLowerCase() === k) return m;
    return undefined;
  }

  all(): MountRecord[] {
    return [...this.mounts.values()];
  }

  /** Forgets a mount: closes its descriptors and its overlay. */
  unmount(id: number): void {
    const m = this.mounts.get(id);
    if (!m) return;
    for (const [fd, f] of this.fds) if (f.mount === m) this.fds.delete(fd);
    this.mounts.delete(id);
    m.fs.close();
  }

  /** Closes every descriptor (the emulator that owned them is gone); mounts stay. */
  closeAllFds(): void {
    this.fds.clear();
    this.syncAll();
  }

  syncAll(): void {
    for (const m of this.mounts.values()) m.fs.sync();
  }

  closeAll(): void {
    for (const id of [...this.mounts.keys()]) this.unmount(id);
  }

  private fs(mount: number): MountFs | null {
    return this.mounts.get(mount)?.fs ?? null;
  }

  stat(mount: number, rel: string): StatRecord | null {
    return this.fs(mount)?.stat(rel) ?? null;
  }

  list(mount: number, rel: string): ListEntry[] | null {
    return this.fs(mount)?.list(rel) ?? null;
  }

  /** Returns a descriptor, or -1. */
  open(mount: number, rel: string, flags: number): number {
    const m = this.mounts.get(mount);
    const key = m?.fs.open(rel, flags);
    if (!m || key == null) return -1;
    const fd = this.nextFd++;
    this.fds.set(fd, { mount: m, key, writable: (flags & OPEN_WRITE) !== 0 });
    return fd;
  }

  read(fd: number, pos: number, len: number): Uint8Array {
    const f = this.fds.get(fd);
    return f ? f.mount.fs.read(f.key, pos, len) : new Uint8Array(0);
  }

  write(fd: number, pos: number, data: Uint8Array): number {
    const f = this.fds.get(fd);
    return f?.writable ? f.mount.fs.write(f.key, pos, data) : 0;
  }

  size(fd: number): number {
    const f = this.fds.get(fd);
    return f ? f.mount.fs.size(f.key) : 0;
  }

  truncate(fd: number, len: number): boolean {
    const f = this.fds.get(fd);
    return !!f?.writable && f.mount.fs.truncate(f.key, len);
  }

  flush(fd: number): void {
    this.fds.get(fd)?.mount.fs.sync();
  }

  close(fd: number): void {
    const f = this.fds.get(fd);
    if (!f) return;
    this.fds.delete(fd);
    if (f.writable) f.mount.fs.sync();
  }

  mkdir(mount: number, rel: string): boolean {
    return this.fs(mount)?.mkdir(rel) ?? false;
  }

  removeFile(mount: number, rel: string): boolean {
    return this.fs(mount)?.remove(rel) ?? false;
  }

  rmdir(mount: number, rel: string): boolean {
    return this.fs(mount)?.rmdir(rel) ?? false;
  }

  /** Renames and re-points descriptors open on the old path (or below it). */
  rename(mount: number, from: string, to: string): boolean {
    const m = this.mounts.get(mount);
    if (!m || !m.fs.rename(from, to)) return false;
    const fromKey = normPath(from).toLowerCase();
    const toKey = normPath(to).toLowerCase();
    for (const f of this.fds.values()) {
      if (f.mount !== m) continue;
      if (f.key === fromKey) f.key = toKey;
      else if (isUnder(f.key, fromKey)) f.key = toKey + f.key.slice(fromKey.length);
    }
    return true;
  }

  setTimes(mount: number, rel: string, ctime: number, atime: number, mtime: number): boolean {
    return this.fs(mount)?.setTimes(rel, ctime, atime, mtime) ?? false;
  }

  openCount(): number {
    return this.fds.size;
  }
}
