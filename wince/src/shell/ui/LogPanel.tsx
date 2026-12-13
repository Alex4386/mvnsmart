/** Log console: level and source filters, search, autoscroll, copy and clear. */
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { LogLevel } from '../../shared/protocol';
import { formatLogLine, LOG_LEVELS, type LogStore } from '../log-store';

const LEVEL_COLORS: Record<LogLevel, string> = {
  debug: 'text-neutral-500',
  info: 'text-neutral-200',
  warn: 'text-amber-300',
  error: 'text-red-400',
};

/** Re-renders at most once per animation frame while lines stream in. */
function useLogVersion(store: LogStore): number {
  const [v, setV] = useState(store.version);
  useEffect(() => {
    let raf = 0;
    const off = store.subscribe(() => {
      if (raf) return;
      raf = requestAnimationFrame(() => {
        raf = 0;
        setV(store.version);
      });
    });
    return () => {
      off();
      if (raf) cancelAnimationFrame(raf);
    };
  }, [store]);
  return v;
}

export function LogPanel({ store }: { store: LogStore }) {
  const version = useLogVersion(store);
  const [levels, setLevels] = useState<Set<LogLevel>>(() => new Set<LogLevel>(['info', 'warn', 'error']));
  const [source, setSource] = useState('');
  const [search, setSearch] = useState('');
  const [auto, setAuto] = useState(true);
  const [copied, setCopied] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);

  const lines = useMemo(
    () => store.filter({ levels, sources: source ? new Set([source]) : new Set(), search }),
    [store, version, levels, source, search],
  );
  const sources = useMemo(() => store.sources(), [store, version]);

  useEffect(() => {
    if (auto && listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight;
  }, [lines, auto]);

  const toggle = (l: LogLevel) =>
    setLevels((s) => {
      const n = new Set(s);
      if (n.has(l)) n.delete(l);
      else n.add(l);
      return n;
    });

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(lines.map(formatLogLine).join('\n'));
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopied(false);
    }
  };

  return (
    <div class="flex h-full min-h-0 flex-col gap-2">
      <div class="flex flex-wrap items-center gap-2" role="toolbar" aria-label="Log filters">
        {LOG_LEVELS.map((l) => (
          <button key={l} type="button" class="panel-btn" aria-pressed={levels.has(l)} onClick={() => toggle(l)}>
            {l}
          </button>
        ))}
        <label class="flex items-center gap-1">
          <span class="sr-only">Source</span>
          <select class="panel-input" value={source} onChange={(e) => setSource((e.target as HTMLSelectElement).value)} aria-label="Source">
            <option value="">All sources</option>
            {sources.map((s) => (
              <option key={s} value={s}>
                {s}
              </option>
            ))}
          </select>
        </label>
        <input
          type="search"
          class="panel-input min-w-[120px] flex-1"
          placeholder="Search"
          aria-label="Search the log"
          value={search}
          onInput={(e) => setSearch((e.target as HTMLInputElement).value)}
        />
      </div>
      <div class="flex flex-wrap items-center gap-2 text-xs text-neutral-400">
        <label class="flex items-center gap-1">
          <input type="checkbox" checked={auto} onChange={(e) => setAuto((e.target as HTMLInputElement).checked)} />
          Autoscroll
        </label>
        <span aria-live="polite">
          {lines.length} / {store.all().length} lines
        </span>
        <span class="flex-1" />
        <button type="button" class="panel-btn" onClick={() => void copy()}>
          {copied ? 'Copied' : 'Copy'}
        </button>
        <button type="button" class="panel-btn" onClick={() => store.clear()}>
          Clear
        </button>
      </div>
      <div
        ref={listRef}
        role="log"
        aria-label="Emulator log"
        tabIndex={0}
        class="min-h-0 flex-1 overflow-auto rounded border border-neutral-700 bg-black/60 p-1 font-mono text-[11px] leading-[1.35] focus-visible:outline-2 focus-visible:outline-blue-500"
        onScroll={(e) => {
          const el = e.currentTarget as HTMLDivElement;
          const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 4;
          if (auto !== atBottom) setAuto(atBottom);
        }}
      >
        {lines.map((l) => (
          <div key={l.id} class={`whitespace-pre-wrap break-all ${LEVEL_COLORS[l.level]}`}>
            {formatLogLine(l)}
          </div>
        ))}
      </div>
    </div>
  );
}
