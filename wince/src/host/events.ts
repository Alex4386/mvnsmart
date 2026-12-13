/** Parsing of the JSON the wasm emits (emit import, wce_emu_list) into protocol messages. Pure. */
import type { DirEntry, FromWorker } from '../shared/protocol';

export type StatsEvent = { mips: number; frames: number; apiCalls: number };

export type EmitEvent =
  | { kind: 'state'; msg: Extract<FromWorker, { type: 'state' }> }
  | { kind: 'crash'; msg: Extract<FromWorker, { type: 'crash' }> }
  | { kind: 'stats'; stats: StatsEvent }
  | { kind: 'unknown'; text: string };

const STATES = ['idle', 'running', 'exited', 'crashed'] as const;

const num = (v: unknown, d = 0): number => (typeof v === 'number' && Number.isFinite(v) ? v : d);

export function parseEmit(json: string): EmitEvent {
  let o: Record<string, unknown>;
  try {
    const v: unknown = JSON.parse(json);
    if (typeof v !== 'object' || v === null) return { kind: 'unknown', text: json };
    o = v as Record<string, unknown>;
  } catch {
    return { kind: 'unknown', text: json };
  }
  switch (o.type) {
    case 'state': {
      const st = STATES.find((s) => s === o.state);
      if (!st) return { kind: 'unknown', text: json };
      return { kind: 'state', msg: { type: 'state', state: st, detail: typeof o.detail === 'string' ? o.detail : undefined } };
    }
    case 'crash':
      return {
        kind: 'crash',
        msg: {
          type: 'crash',
          reason: typeof o.reason === 'string' ? o.reason : 'unknown crash',
          pc: num(o.pc) >>> 0,
          regs: Array.isArray(o.regs) ? o.regs.map((r) => num(r) >>> 0) : [],
          backtrace: Array.isArray(o.backtrace) ? o.backtrace.map((b) => String(b)) : [],
        },
      };
    case 'stats':
      return { kind: 'stats', stats: { mips: num(o.mips), frames: num(o.frames), apiCalls: num(o.apiCalls ?? o.api_calls) } };
    default:
      return { kind: 'unknown', text: json };
  }
}

/** wce_emu_list output → DirEntry[]. Accepts camelCase or snake_case field names. */
export function parseList(v: unknown): DirEntry[] {
  if (!Array.isArray(v)) throw new Error('directory listing is not an array');
  return v
    .filter((e): e is Record<string, unknown> => typeof e === 'object' && e !== null && typeof (e as { name?: unknown }).name === 'string')
    .map((e) => ({
      name: e.name as string,
      isDir: Boolean(e.isDir ?? e.is_dir),
      size: num(e.size),
      mtime: num(e.mtime ?? e.mtime_ms),
    }));
}
