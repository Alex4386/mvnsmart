/** Log console: level and source filters, search, autoscroll, copy and clear. */
import { Check, Copy, Trash2 } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Switch } from '@/components/ui/switch';
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group';
import { cn } from '@/lib/utils';
import type { LogLevel } from '../../shared/protocol';
import { formatLogLine, LOG_LEVELS, type LogStore } from '../log-store';

const LEVEL_COLORS: Record<LogLevel, string> = {
  debug: 'text-muted-foreground',
  info: 'text-foreground',
  warn: 'text-warning',
  error: 'text-destructive',
};
/** Select value for "every source" (Radix Select items cannot have an empty value). */
const ALL_SOURCES = '*';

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
  const [levels, setLevels] = useState<LogLevel[]>(['info', 'warn', 'error']);
  const [source, setSource] = useState(ALL_SOURCES);
  const [search, setSearch] = useState('');
  const [auto, setAuto] = useState(true);
  const [copied, setCopied] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);

  const lines = useMemo(
    () => store.filter({ levels: new Set(levels), sources: source === ALL_SOURCES ? new Set() : new Set([source]), search }),
    [store, version, levels, source, search],
  );
  const sources = useMemo(() => store.sources(), [store, version]);

  useEffect(() => {
    if (auto && listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight;
  }, [lines, auto]);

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
    <div className="flex h-full min-h-0 flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2" role="toolbar" aria-label="Log filters">
        <ToggleGroup type="multiple" variant="outline" size="sm" value={levels} onValueChange={(v) => setLevels(v as LogLevel[])} aria-label="Levels">
          {LOG_LEVELS.map((l) => (
            <ToggleGroupItem key={l} value={l} className="px-2 text-xs">
              {l}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
        <Select value={source} onValueChange={setSource}>
          <SelectTrigger size="sm" aria-label="Source" className="w-36">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={ALL_SOURCES}>All sources</SelectItem>
            {sources.map((s) => (
              <SelectItem key={s} value={s}>
                {s}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Input type="search" className="h-7 min-w-[120px] flex-1" placeholder="Search" aria-label="Search the log" value={search} onChange={(e) => setSearch(e.target.value)} />
      </div>
      <div className="flex items-center gap-2 text-xs text-muted-foreground">
        <Switch id="log-auto" size="sm" checked={auto} onCheckedChange={setAuto} />
        <Label htmlFor="log-auto" className="text-xs font-normal">
          Autoscroll
        </Label>
        <span aria-live="polite" className="tabular-nums">
          {lines.length} / {store.all().length} lines
        </span>
        <span className="flex-1" />
        <Button variant="ghost" size="xs" onClick={() => void copy()}>
          {copied ? <Check /> : <Copy />}
          {copied ? 'Copied' : 'Copy'}
        </Button>
        <Button variant="ghost" size="xs" onClick={() => store.clear()}>
          <Trash2 />
          Clear
        </Button>
      </div>
      <div
        ref={listRef}
        role="log"
        aria-label="Emulator log"
        tabIndex={0}
        className="min-h-[160px] flex-1 overflow-auto rounded-lg border bg-muted/30 p-2 font-mono text-[11px] leading-[1.4] outline-none focus-visible:ring-3 focus-visible:ring-ring/50"
        onScroll={(e) => {
          const el = e.currentTarget;
          const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 4;
          if (auto !== atBottom) setAuto(atBottom);
        }}
      >
        {lines.map((l) => (
          <div key={l.id} className={cn('break-all whitespace-pre-wrap', LEVEL_COLORS[l.level])}>
            {formatLogLine(l)}
          </div>
        ))}
      </div>
    </div>
  );
}
