/**
 * Collects a host folder as File objects for a MountSpec: <input webkitdirectory>, showDirectoryPicker or drag & drop.
 * Main thread only.
 *
 * The File System Access API is the last resort: Chromium runs every file met while iterating a picked directory
 * through its sensitive-entry check and silently leaves out what fails it, which drops the .dll files of a program
 * folder. A folder upload (webkitdirectory) and the drag & drop Entries API list every file.
 */
import type { MountFile } from '../shared/protocol';
import { dirsFromFiles, stripTopFolder, topFolder } from './mount-paths';

export interface CollectedFolder {
  name: string;
  files: MountFile[];
  dirs: string[];
}

export type ProgressFn = (filesFound: number, current: string) => void;

/** The parts of the File System Access API we use (not in every TS DOM lib). */
interface FsFileHandle {
  readonly kind: 'file';
  readonly name: string;
  getFile(): Promise<File>;
}
interface FsDirHandle {
  readonly kind: 'directory';
  readonly name: string;
  values(): AsyncIterable<FsFileHandle | FsDirHandle>;
}
type PickerWindow = { showDirectoryPicker?: (opts?: { mode?: 'read' | 'readwrite'; id?: string }) => Promise<FsDirHandle> };
type HandleItem = { getAsFileSystemHandle?: () => Promise<FsFileHandle | FsDirHandle | null> };

const PROGRESS_EVERY = 25;

export function hasDirectoryPicker(): boolean {
  return typeof (globalThis as PickerWindow).showDirectoryPicker === 'function';
}

/** Whether <input type=file webkitdirectory> can pick a whole folder here. */
export function hasFolderInput(): boolean {
  return typeof HTMLInputElement !== 'undefined' && 'webkitdirectory' in HTMLInputElement.prototype && !isAppleMobile();
}

async function walkHandle(dir: FsDirHandle, onProgress: ProgressFn): Promise<CollectedFolder> {
  const files: MountFile[] = [];
  const dirs: string[] = [];
  const walk = async (h: FsDirHandle, prefix: string): Promise<void> => {
    for await (const child of h.values()) {
      const rel = prefix ? `${prefix}/${child.name}` : child.name;
      if (child.kind === 'directory') {
        dirs.push(rel);
        await walk(child, rel);
      } else {
        files.push({ path: rel, file: await child.getFile() });
        if (files.length % PROGRESS_EVERY === 0) onProgress(files.length, rel);
      }
    }
  };
  await walk(dir, '');
  onProgress(files.length, '');
  return { name: dir.name, files, dirs: dirs.sort() };
}

/** Opens the directory picker. Resolves null if the user cancelled. */
export async function pickFolderWithPicker(onProgress: ProgressFn): Promise<CollectedFolder | null> {
  const picker = (globalThis as PickerWindow).showDirectoryPicker;
  if (!picker) throw new Error('showDirectoryPicker is not available');
  let handle: FsDirHandle;
  try {
    handle = await picker.call(globalThis, { mode: 'read', id: 'wince-mount' });
  } catch (e) {
    if ((e as DOMException).name === 'AbortError') return null;
    throw e;
  }
  return walkHandle(handle, onProgress);
}

/** From <input type=file webkitdirectory>: strips the top folder from webkitRelativePath. Empty folders are not visible this way. */
export function collectFromFileList(list: FileList | File[]): CollectedFolder | null {
  const arr = Array.from(list);
  if (arr.length === 0) return null;
  const name = topFolder(arr[0].webkitRelativePath) || 'Folder';
  const files = arr.map((file) => ({ path: stripTopFolder(file.webkitRelativePath || file.name), file }));
  return { name, files, dirs: dirsFromFiles(files.map((f) => f.path)) };
}

function readAllEntries(dir: FileSystemDirectoryEntry): Promise<FileSystemEntry[]> {
  const reader = dir.createReader();
  const out: FileSystemEntry[] = [];
  return new Promise((resolve, reject) => {
    // readEntries returns results in batches (100 in Chromium) until an empty batch.
    const next = (): void =>
      reader.readEntries((batch) => {
        if (batch.length === 0) resolve(out);
        else {
          out.push(...batch);
          next();
        }
      }, reject);
    next();
  });
}

function entryFile(e: FileSystemFileEntry): Promise<File> {
  return new Promise((resolve, reject) => e.file(resolve, reject));
}

async function walkEntry(root: FileSystemDirectoryEntry, onProgress: ProgressFn): Promise<CollectedFolder> {
  const files: MountFile[] = [];
  const dirs: string[] = [];
  const walk = async (d: FileSystemDirectoryEntry, prefix: string): Promise<void> => {
    for (const child of await readAllEntries(d)) {
      const rel = prefix ? `${prefix}/${child.name}` : child.name;
      if (child.isDirectory) {
        dirs.push(rel);
        await walk(child as FileSystemDirectoryEntry, rel);
      } else if (child.isFile) {
        files.push({ path: rel, file: await entryFile(child as FileSystemFileEntry) });
        if (files.length % PROGRESS_EVERY === 0) onProgress(files.length, rel);
      }
    }
  };
  await walk(root, '');
  onProgress(files.length, '');
  return { name: root.name, files, dirs: dirs.sort() };
}

/**
 * Collects every folder dropped onto the page, and returns plain files (e.g. archives) as File objects. Must be called
 * synchronously from the drop handler: DataTransfer items are only readable during the event, so the handles/entries
 * are taken before the first await.
 */
export function collectFromDrop(dt: DataTransfer, onProgress: ProgressFn): Promise<{ folders: CollectedFolder[]; files: File[] }> {
  const items = Array.from(dt.items).filter((i) => i.kind === 'file');
  const handlePromises = items.map((i) => (i as unknown as HandleItem).getAsFileSystemHandle?.() ?? null);
  const entries = items.map((i) => i.webkitGetAsEntry?.() ?? null);
  const plain = items.map((i) => i.getAsFile());
  return (async () => {
    const folders: CollectedFolder[] = [];
    const files: File[] = [];
    for (let i = 0; i < items.length; i++) {
      // Entries first: they list every file (see the top of this file); handles only where entries are missing.
      const entry = entries[i];
      if (entry?.isDirectory) {
        folders.push(await walkEntry(entry as FileSystemDirectoryEntry, onProgress));
        continue;
      }
      if (entry?.isFile) {
        files.push(await entryFile(entry as FileSystemFileEntry));
        continue;
      }
      const hp = handlePromises[i];
      const handle = hp ? await hp.catch(() => null) : null;
      if (handle) {
        if (handle.kind === 'directory') folders.push(await walkHandle(handle, onProgress));
        else files.push(await handle.getFile());
      } else if (plain[i]) {
        files.push(plain[i]!);
      }
    }
    return { folders, files };
  })();
}

/** iOS/iPadOS browsers (all WebKit) expose webkitdirectory but only let the user pick files. */
function isAppleMobile(): boolean {
  const nav = globalThis.navigator;
  if (!nav) return false;
  return /iPhone|iPad|iPod/.test(nav.userAgent) || (/Macintosh/.test(nav.userAgent) && nav.maxTouchPoints > 1);
}

/** Whether a whole folder can be chosen here (otherwise archives are the way to bring files in). */
export function canPickFolder(): boolean {
  return hasFolderInput() || hasDirectoryPicker();
}
