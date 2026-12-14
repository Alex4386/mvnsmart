/**
 * Mount sources: a folder (File System Access picker, or <input webkitdirectory> where the picker is missing), a zip/7z
 * archive file (the fallback on platforms without folder access, e.g. iOS), an archive URL streamed over HTTP range
 * requests, and drag & drop of folders or archives. Progress and errors are reported as toasts.
 */
import { useCallback, useEffect, useRef, useState } from 'react';
import { toast } from 'sonner';
import { collectFromArchive, collectFromUrl, isArchiveFile } from '../archive';
import { LOG_SOURCE_SHELL } from '../constants';
import type { ShellController } from '../controller';
import { collectFromDrop, collectFromFileList, hasFolderInput, pickFolderWithPicker, type CollectedFolder } from '../mount';
import { findProfileFile, readMountText } from '../profile-file';
import { parseProfileFile, type DeviceProfile } from '../profiles';

/** Extensions offered by the archive file picker. */
export const ARCHIVE_ACCEPT = '.zip,.7z,.tar,application/zip,application/x-7z-compressed,application/x-tar';

export interface MountActions {
  /** A folder: the webkitdirectory input where available (it lists every file), else the directory picker. */
  pickFolder: () => void;
  pickArchive: () => void;
  /** Mounts an archive URL; at a given CE path (a profile mount) or where mountFolder picks. */
  mountUrl: (url: string, at?: string) => void;
  /** Set while a mount is being read. */
  busy: boolean;
  /** True while files are dragged over the page. */
  dragging: boolean;
  folderInput: React.RefObject<HTMLInputElement | null>;
  archiveInput: React.RefObject<HTMLInputElement | null>;
  onFolderInput: (files: FileList | null) => void;
  onArchiveInput: (files: FileList | null) => void;
}

/** Archive/folder progress as a toast line. */
const progressText = (n: number, current: string) => current || `${n} files`;

/** A wince-profile.json found at the root of something just mounted. */
export interface FoundProfile {
  folder: CollectedFolder;
  /** Where the folder holding it was mounted. */
  cePath: string;
  profile: DeviceProfile;
}

export function useMount(ctrl: ShellController, onProfileFound?: (found: FoundProfile) => void): MountActions {
  const [busy, setBusy] = useState(false);
  const [dragging, setDragging] = useState(false);
  const folderInput = useRef<HTMLInputElement>(null);
  const archiveInput = useRef<HTMLInputElement>(null);

  const mountCollected = useCallback(
    (f: CollectedFolder | null, opts: { at?: string; url?: string } = {}) => {
      if (!f) return;
      if (f.files.length === 0 && f.dirs.length === 0) {
        toast.warning(`"${f.name}" is empty; nothing mounted`);
        return;
      }
      const cePath = ctrl.mountFolder(f, opts);
      toast.success(`Mounted "${f.name}" at ${cePath}`, { description: `${f.files.length} files` });
      // A profile at the root is offered, unless a profile is already driving the mounts.
      const pf = findProfileFile(f);
      if (!pf || !onProfileFound || ctrl.state.profile) return;
      readMountText(pf)
        .then(async (text) => {
          const r = await parseProfileFile(pf.path, text);
          if (r.ok) onProfileFound({ folder: f, cePath, profile: r.profile });
          else toast.warning(`${pf.path} in "${f.name}" is not a valid profile`, { description: r.error });
        })
        .catch((e: Error) => ctrl.log('warn', LOG_SOURCE_SHELL, `Reading ${pf.path}: ${e.message}`));
    },
    [ctrl, onProfileFound],
  );

  /** Runs one collection job with a loading toast that turns into an error toast on failure. */
  const job = useCallback(
    async <T,>(title: string, work: (update: (text: string) => void) => Promise<T>): Promise<T | null> => {
      setBusy(true);
      const id = toast.loading(title);
      try {
        const out = await work((text) => toast.loading(title, { id, description: text }));
        toast.dismiss(id);
        return out;
      } catch (e) {
        const msg = (e as Error).message ?? String(e);
        toast.error(`${title} failed`, { id, description: msg });
        ctrl.log('error', LOG_SOURCE_SHELL, `${title}: ${msg}`);
        return null;
      } finally {
        setBusy(false);
      }
    },
    [ctrl],
  );

  const mountArchives = useCallback(
    async (files: File[]) => {
      for (const file of files) {
        if (!isArchiveFile(file)) {
          toast.warning(`"${file.name}" is not a folder or a zip/7z archive`);
          continue;
        }
        mountCollected(await job(`Opening ${file.name}`, (update) => collectFromArchive(file, (n, cur) => update(progressText(n, cur)))));
      }
    },
    [job, mountCollected],
  );

  const pickFolder = useCallback(() => {
    if (hasFolderInput()) {
      folderInput.current?.click();
      return;
    }
    void job('Reading folder', (update) =>
      pickFolderWithPicker((n, current) => update(`${n} files${current ? ` · ${current}` : ''}`)),
    ).then((f) => mountCollected(f));
  }, [job, mountCollected]);

  const mountUrl = useCallback(
    (url: string, at?: string) => {
      void job(`Opening ${url}`, (update) => collectFromUrl(url, (n, cur) => update(progressText(n, cur)), { stream: ctrl.state.settings.streamArchives })).then((f) => mountCollected(f, { at, url }));
    },
    [ctrl, job, mountCollected],
  );

  // Drag & drop of folders and archives anywhere on the page.
  useEffect(() => {
    let depth = 0;
    const hasFiles = (e: DragEvent) => !!e.dataTransfer && Array.from(e.dataTransfer.types).includes('Files');
    const enter = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      depth++;
      setDragging(true);
    };
    const leave = () => {
      depth = Math.max(0, depth - 1);
      if (depth === 0) setDragging(false);
    };
    const over = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      e.dataTransfer!.dropEffect = 'copy';
    };
    const drop = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      depth = 0;
      setDragging(false);
      const pending = collectFromDrop(e.dataTransfer!, () => {});
      void job('Reading dropped items', () => pending).then((r) => {
        if (!r) return;
        for (const f of r.folders) mountCollected(f);
        void mountArchives(r.files);
      });
    };
    window.addEventListener('dragenter', enter);
    window.addEventListener('dragleave', leave);
    window.addEventListener('dragover', over);
    window.addEventListener('drop', drop);
    return () => {
      window.removeEventListener('dragenter', enter);
      window.removeEventListener('dragleave', leave);
      window.removeEventListener('dragover', over);
      window.removeEventListener('drop', drop);
    };
  }, [job, mountArchives, mountCollected]);

  return {
    pickFolder,
    pickArchive: () => archiveInput.current?.click(),
    mountUrl,
    busy,
    dragging,
    folderInput,
    archiveInput,
    onFolderInput: (files) => files && mountCollected(collectFromFileList(files)),
    onArchiveInput: (files) => files && void mountArchives(Array.from(files)),
  };
}
