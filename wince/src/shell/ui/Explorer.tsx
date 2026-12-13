/** A CE Explorer window browsing the guest file system through the worker's 'list'. */
import { useEffect, useRef, useState } from 'preact/hooks';
import type { DirEntry } from '../../shared/protocol';
import type { ShellController } from '../controller';
import { CE_ROOT } from '../constants';
import { ceBaseName, ceJoin, ceParent, formatSize, isExe } from '../mount-paths';
import { CeButton, CeWindow, Icon, useShell } from './ce';

interface Props {
  ctrl: ShellController;
  path: string;
  onPath: (path: string) => void;
  onClose: () => void;
  /** Ask for arguments, then run. */
  onRunWithArgs: (exe: string) => void;
  style?: preact.JSX.CSSProperties;
}

function typeName(e: DirEntry): string {
  if (e.isDir) return 'Folder';
  if (isExe(e.name)) return 'Application';
  const dot = e.name.lastIndexOf('.');
  return dot > 0 ? `${e.name.slice(dot + 1).toUpperCase()} File` : 'File';
}

function sortEntries(list: DirEntry[]): DirEntry[] {
  return [...list].sort((a, b) => (a.isDir !== b.isDir ? (a.isDir ? -1 : 1) : a.name.localeCompare(b.name, undefined, { sensitivity: 'base' })));
}

export function Explorer({ ctrl, path, onPath, onClose, onRunWithArgs, style }: Props) {
  const state = useShell(ctrl);
  const [entries, setEntries] = useState<DirEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sel, setSel] = useState(0);
  const [address, setAddress] = useState(path);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setAddress(path);
    let live = true;
    setError(null);
    if (state.phase === 'starting' || state.phase === 'error') {
      setEntries(null);
      return;
    }
    ctrl
      .list(path)
      .then((l) => {
        if (!live) return;
        setEntries(sortEntries(l));
        setSel(0);
      })
      .catch((e: Error) => {
        if (!live) return;
        setEntries(null);
        setError(e.message);
      });
    return () => {
      live = false;
    };
  }, [ctrl, path, state.fsVersion, state.phase === 'ready' || state.phase === 'running']);

  const open = (e: DirEntry, askArgs = false) => {
    const full = ceJoin(path, e.name);
    if (e.isDir) onPath(full);
    else if (isExe(e.name)) {
      if (askArgs) onRunWithArgs(full);
      else ctrl.run(full, '');
    }
  };

  const onKey = (ev: KeyboardEvent) => {
    const n = entries?.length ?? 0;
    if (ev.key === 'ArrowDown') setSel((s) => Math.max(0, Math.min(n - 1, s + 1)));
    else if (ev.key === 'ArrowUp') setSel((s) => Math.max(0, s - 1));
    else if (ev.key === 'Home') setSel(0);
    else if (ev.key === 'End') setSel(Math.max(0, n - 1));
    else if (ev.key === 'Enter' && entries?.[sel]) open(entries[sel], ev.shiftKey);
    else if (ev.key === 'Backspace') onPath(ceParent(path));
    else return;
    ev.preventDefault();
  };

  useEffect(() => {
    listRef.current?.querySelector(`[data-idx="${sel}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [sel]);

  const selected = entries?.[sel];
  const title = path === CE_ROOT ? 'My Device' : ceBaseName(path);

  return (
    <CeWindow
      title={title}
      onClose={onClose}
      style={style}
      toolbar={
        <>
          <CeButton aria-label="Up one level" title="Up" disabled={path === CE_ROOT} onClick={() => onPath(ceParent(path))} class="flex items-center px-1">
            <Icon kind="up" size={16} />
          </CeButton>
          <form
            class="flex flex-1"
            onSubmit={(e) => {
              e.preventDefault();
              onPath(address.trim() || CE_ROOT);
            }}
          >
            <label class="sr-only" for={`addr-${title}`}>
              Address
            </label>
            <input
              id={`addr-${title}`}
              class="ce-input min-w-0 flex-1 py-[1px]"
              value={address}
              onInput={(e) => setAddress((e.target as HTMLInputElement).value)}
            />
          </form>
          <CeButton
            disabled={!selected || selected.isDir || !isExe(selected.name) || state.phase !== 'ready'}
            onClick={() => selected && open(selected, true)}
            title="Run the selected program with arguments (Shift+Enter)"
          >
            Run...
          </CeButton>
        </>
      }
    >
      <div
        ref={listRef}
        role="listbox"
        aria-label={`Contents of ${path}`}
        aria-activedescendant={selected ? `${title}-item-${sel}` : undefined}
        tabIndex={0}
        onKeyDown={onKey}
        class="ce-sunken ce-focus min-h-0 flex-1 overflow-auto bg-white p-[2px]"
      >
        <div class="sticky top-0 grid grid-cols-[1fr_64px_80px] bg-ce-face" aria-hidden="true">
          <span class="ce-raised px-1">Name</span>
          <span class="ce-raised px-1 text-right">Size</span>
          <span class="ce-raised px-1">Type</span>
        </div>
        {error && <p class="p-2 text-red-800">{error}</p>}
        {!error && entries === null && <p class="p-2 text-ce-shadow">{state.phase === 'error' ? 'The emulator is not available.' : 'Loading...'}</p>}
        {entries?.length === 0 && <p class="p-2 text-ce-shadow">This folder is empty.</p>}
        {entries?.map((e, i) => (
          <div
            key={e.name}
            id={`${title}-item-${i}`}
            data-idx={i}
            role="option"
            aria-selected={i === sel}
            class={`grid cursor-default grid-cols-[1fr_64px_80px] items-center ${i === sel ? 'ce-selected' : ''}`}
            onClick={() => setSel(i)}
            onDblClick={(ev) => open(e, ev.shiftKey)}
            title={e.mtime ? new Date(e.mtime).toLocaleString() : undefined}
          >
            <span class="flex min-w-0 items-center gap-1 px-1">
              <Icon kind={e.isDir ? 'folder' : isExe(e.name) ? 'exe' : 'file'} size={16} />
              <span class="truncate">{e.name}</span>
            </span>
            <span class="px-1 text-right">{e.isDir ? '' : formatSize(e.size)}</span>
            <span class="truncate px-1">{typeName(e)}</span>
          </div>
        ))}
      </div>
      <div class="ce-thin-sunken mt-[2px] truncate px-1">
        {entries ? `${entries.length} object(s)` : ''}
        {selected && !selected.isDir ? ` | ${selected.name} ${formatSize(selected.size)}` : ''}
      </div>
    </CeWindow>
  );
}
