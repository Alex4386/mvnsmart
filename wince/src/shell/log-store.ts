/** Log ring buffer for the console panel: a line cap, filtering and change notification. Pure (no DOM). */
import type { LogLevel } from '../shared/protocol';
import { MAX_LOG_LINES } from './constants';

export interface LogLine {
  id: number;
  /** ms since epoch */
  time: number;
  level: LogLevel;
  source: string;
  text: string;
}

export interface LogFilter {
  levels: ReadonlySet<LogLevel>;
  /** Empty set = all sources. */
  sources: ReadonlySet<string>;
  search: string;
}

export const LOG_LEVELS: readonly LogLevel[] = ['debug', 'info', 'warn', 'error'];

export class LogStore {
  private lines: LogLine[] = [];
  private nextId = 1;
  private readonly sourceSet = new Set<string>();
  private listeners = new Set<() => void>();
  /** Bumped on every change, so views can cheaply tell whether to re-render. */
  version = 0;

  constructor(private readonly cap: number = MAX_LOG_LINES) {}

  add(level: LogLevel, source: string, text: string, time = Date.now()): void {
    this.lines.push({ id: this.nextId++, time, level, source, text });
    if (this.lines.length > this.cap) this.lines.splice(0, this.lines.length - this.cap);
    this.sourceSet.add(source);
    this.changed();
  }

  clear(): void {
    this.lines = [];
    this.changed();
  }

  all(): readonly LogLine[] {
    return this.lines;
  }

  sources(): string[] {
    return [...this.sourceSet].sort();
  }

  filter(f: LogFilter): LogLine[] {
    const q = f.search.trim().toLowerCase();
    return this.lines.filter(
      (l) =>
        f.levels.has(l.level) &&
        (f.sources.size === 0 || f.sources.has(l.source)) &&
        (q === '' || l.text.toLowerCase().includes(q) || l.source.toLowerCase().includes(q)),
    );
  }

  subscribe(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private changed(): void {
    this.version++;
    for (const fn of this.listeners) fn();
  }
}

export function formatLogLine(l: LogLine): string {
  const d = new Date(l.time);
  const ts = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}:${String(
    d.getSeconds(),
  ).padStart(2, '0')}.${String(d.getMilliseconds()).padStart(3, '0')}`;
  return `${ts} ${l.level.toUpperCase().padEnd(5)} [${l.source}] ${l.text}`;
}
