/** Emulator statistics. */
import type { ShellController } from '../controller';
import { useShell, useTicker } from './hooks';

function uptime(ms: number): string {
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
}

function Stat({ label, value }: { label: string; value: string | number }) {
  return (
    <div className="rounded-lg border p-3">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="mt-0.5 font-mono text-lg font-medium tabular-nums">{value}</div>
    </div>
  );
}

export function StatsPanel({ ctrl }: { ctrl: ShellController }) {
  const state = useShell(ctrl);
  useTicker(1000);
  const st = state.stats;

  return (
    <div className="flex flex-col gap-3 text-sm">
      <div className="grid grid-cols-2 gap-2">
        <Stat label="MIPS" value={st.mips.toFixed(2)} />
        <Stat label="Frames/s" value={st.fps} />
        <Stat label="API calls" value={st.apiCalls} />
        <Stat label="Uptime" value={st.startedAt ? uptime(Date.now() - st.startedAt) : '-'} />
      </div>
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-xs">
        <dt className="text-muted-foreground">State</dt>
        <dd className="font-mono">{state.phase === 'running' ? `running ${state.running}` : state.phase}</dd>
        <dt className="text-muted-foreground">Screen</dt>
        <dd className="font-mono">
          {state.screen.width}×{state.screen.height}
          {state.frameFallback ? ' (frames by message)' : ''}
        </dd>
        <dt className="text-muted-foreground">Isolation</dt>
        <dd className="font-mono">{globalThis.crossOriginIsolated ? 'cross-origin isolated' : 'not isolated'}</dd>
      </dl>
    </div>
  );
}
