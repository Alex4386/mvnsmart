/** Mounted storage and a browser over the guest file system (through the worker's 'list'). */
import { AppWindow, ArrowUp, File, Folder, HardDrive, MoreHorizontal, Play, RefreshCw, SquareTerminal, Unplug } from 'lucide-react';
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { Badge } from '@/components/reui/badge';
import { Button } from '@/components/ui/button';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu';
import { Input } from '@/components/ui/input';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { cn } from '@/lib/utils';
import type { DirEntry } from '../../shared/protocol';
import { CE_ROOT } from '../constants';
import type { MountInfo, ShellController } from '../controller';
import { ceJoin, ceParent, formatSize, isExe } from '../mount-paths';
import { useShell } from './hooks';

interface Props {
  ctrl: ShellController;
  path: string;
  onPath: (path: string) => void;
  /** Ask for arguments, then run. */
  onRunWithArgs: (exe: string) => void;
  /** Ask for a whole command line. */
  onRunCommand: () => void;
}

function sortEntries(list: DirEntry[]): DirEntry[] {
  return [...list].sort((a, b) => (a.isDir !== b.isDir ? (a.isDir ? -1 : 1) : a.name.localeCompare(b.name, undefined, { sensitivity: 'base' })));
}

function MountRow({ m, active, busy, onOpen, onUnmount }: { m: MountInfo; active: boolean; busy: boolean; onOpen: () => void; onUnmount: () => void }) {
  const status =
    m.status === 'mounted' ? (
      <Badge variant="success-light" size="sm">
        {m.persistent ? 'saved' : 'in memory'}
      </Badge>
    ) : m.status === 'mounting' ? (
      <Badge variant="info-light" size="sm">
        mounting
      </Badge>
    ) : (
      <Badge variant="destructive-light" size="sm">
        failed
      </Badge>
    );
  return (
    <li className={cn('flex items-center gap-2 rounded-lg border px-2 py-1.5', active && 'border-ring bg-accent')}>
      <button type="button" className="flex min-w-0 flex-1 items-center gap-2 text-left outline-none focus-visible:underline" onClick={onOpen}>
        <HardDrive className="size-4 shrink-0 text-muted-foreground" />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-sm font-medium">{m.name}</span>
          <span className="block truncate font-mono text-xs text-muted-foreground">
            {m.cePath} · {m.files} files
          </span>
        </span>
      </button>
      {status}
      <Tooltip>
        <TooltipTrigger asChild>
          <Button variant="ghost" size="icon-xs" aria-label={`Unmount ${m.cePath}`} disabled={busy} onClick={onUnmount}>
            <Unplug />
          </Button>
        </TooltipTrigger>
        <TooltipContent>{m.note ?? 'Unmount'}</TooltipContent>
      </Tooltip>
    </li>
  );
}

export function FilesPanel({ ctrl, path, onPath, onRunWithArgs, onRunCommand }: Props) {
  const state = useShell(ctrl);
  const [entries, setEntries] = useState<DirEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sel, setSel] = useState(0);
  const [address, setAddress] = useState(path);
  const [reload, setReload] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  const live = state.phase === 'ready' || state.phase === 'running';
  const canRun = state.phase === 'ready';

  useEffect(() => {
    setAddress(path);
    setError(null);
    if (!live) {
      setEntries(null);
      return;
    }
    let current = true;
    ctrl.list(path).then(
      (l) => {
        if (!current) return;
        setEntries(sortEntries(l));
        setSel(0);
      },
      (e: Error) => {
        if (!current) return;
        setEntries(null);
        setError(e.message);
      },
    );
    return () => {
      current = false;
    };
  }, [ctrl, path, state.fsVersion, live, reload]);

  useEffect(() => {
    listRef.current?.querySelector(`[data-idx="${sel}"]`)?.scrollIntoView({ block: 'nearest' });
  }, [sel]);

  const open = (e: DirEntry, askArgs = false) => {
    const full = ceJoin(path, e.name);
    if (e.isDir) onPath(full);
    else if (isExe(e.name) && canRun) {
      if (askArgs) onRunWithArgs(full);
      else ctrl.run(full, '');
    }
  };

  const onKey = (ev: KeyboardEvent<HTMLDivElement>) => {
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

  const selected = entries?.[sel];

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <section aria-label="Mounted storage" className="flex flex-col gap-1.5">
        <h3 className="text-xs font-medium text-muted-foreground">Storage</h3>
        {state.mounts.length === 0 ? (
          <p className="text-xs text-muted-foreground">Nothing mounted yet.</p>
        ) : (
          <ul className="flex flex-col gap-1.5">
            {state.mounts.map((m) => (
              <MountRow
                key={m.cePath}
                m={m}
                active={path === m.cePath || path.toLowerCase().startsWith(`${m.cePath.toLowerCase()}\\`)}
                busy={state.running !== null}
                onOpen={() => onPath(m.cePath)}
                onUnmount={() => {
                  if (path.toLowerCase().startsWith(m.cePath.toLowerCase())) onPath(CE_ROOT);
                  ctrl.unmount(m.cePath);
                }}
              />
            ))}
          </ul>
        )}
      </section>

      <section aria-label="Browse" className="flex min-h-0 flex-1 flex-col gap-1.5">
        <div className="flex items-center gap-1">
          <Button variant="outline" size="icon-sm" aria-label="Up one level" disabled={path === CE_ROOT} onClick={() => onPath(ceParent(path))}>
            <ArrowUp />
          </Button>
          <form
            className="min-w-0 flex-1"
            onSubmit={(e) => {
              e.preventDefault();
              onPath(address.trim() || CE_ROOT);
            }}
          >
            <Input aria-label="Path" className="h-7 font-mono text-xs" value={address} onChange={(e) => setAddress(e.target.value)} />
          </form>
          <Button variant="outline" size="icon-sm" aria-label="Refresh" disabled={!live} onClick={() => setReload((r) => r + 1)}>
            <RefreshCw />
          </Button>
          <Tooltip>
            <TooltipTrigger asChild>
              <Button variant="outline" size="icon-sm" aria-label="Run a command line" disabled={!canRun} onClick={onRunCommand}>
                <SquareTerminal />
              </Button>
            </TooltipTrigger>
            <TooltipContent>Run…</TooltipContent>
          </Tooltip>
        </div>

        <div
          ref={listRef}
          role="listbox"
          aria-label={`Contents of ${path}`}
          aria-activedescendant={selected ? `entry-${sel}` : undefined}
          tabIndex={0}
          onKeyDown={onKey}
          className="min-h-[160px] flex-1 overflow-auto rounded-lg border outline-none focus-visible:ring-3 focus-visible:ring-ring/50"
        >
          {error && <p className="p-3 text-xs text-destructive">{error}</p>}
          {!error && entries === null && (
            <p className="p-3 text-xs text-muted-foreground">{state.phase === 'error' ? 'The emulator is not available.' : 'Loading…'}</p>
          )}
          {entries?.length === 0 && <p className="p-3 text-xs text-muted-foreground">This folder is empty.</p>}
          {entries?.map((e, i) => {
            const exe = !e.isDir && isExe(e.name);
            const Icon = e.isDir ? Folder : exe ? AppWindow : File;
            return (
              <div
                key={e.name}
                id={`entry-${i}`}
                data-idx={i}
                role="option"
                aria-selected={i === sel}
                title={e.mtime ? new Date(e.mtime).toLocaleString() : undefined}
                className={cn(
                  'group flex h-8 cursor-default items-center gap-2 px-2 text-sm select-none',
                  i === sel ? 'bg-accent text-accent-foreground' : 'hover:bg-muted/60',
                )}
                onClick={() => setSel(i)}
                onDoubleClick={(ev) => open(e, ev.shiftKey)}
              >
                <Icon className={cn('size-4 shrink-0', e.isDir ? 'text-info' : exe ? 'text-success' : 'text-muted-foreground')} />
                <span className="min-w-0 flex-1 truncate">{e.name}</span>
                <span className="shrink-0 text-xs text-muted-foreground tabular-nums">{e.isDir ? '' : formatSize(e.size)}</span>
                {exe && (
                  <DropdownMenu>
                    <DropdownMenuTrigger asChild>
                      <Button
                        variant="ghost"
                        size="icon-xs"
                        aria-label={`Actions for ${e.name}`}
                        className="opacity-0 group-hover:opacity-100 group-aria-selected:opacity-100 focus-visible:opacity-100 aria-expanded:opacity-100"
                        onClick={(ev) => ev.stopPropagation()}
                      >
                        <MoreHorizontal />
                      </Button>
                    </DropdownMenuTrigger>
                    <DropdownMenuContent align="end">
                      <DropdownMenuItem disabled={!canRun} onSelect={() => open(e)}>
                        <Play />
                        Run
                      </DropdownMenuItem>
                      <DropdownMenuItem disabled={!canRun} onSelect={() => open(e, true)}>
                        <SquareTerminal />
                        Run with arguments…
                      </DropdownMenuItem>
                    </DropdownMenuContent>
                  </DropdownMenu>
                )}
              </div>
            );
          })}
        </div>
        <p className="truncate text-xs text-muted-foreground" aria-live="polite">
          {entries ? `${entries.length} item(s)` : ''}
          {selected && !selected.isDir ? ` · ${selected.name} ${formatSize(selected.size)}` : ''}
          {selected && isExe(selected.name) ? ' · double-click to run, Shift for arguments' : ''}
        </p>
      </section>
    </div>
  );
}
