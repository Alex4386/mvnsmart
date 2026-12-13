/** Emulator statistics and mounted folders. */
import { useEffect, useState } from 'preact/hooks';
import type { ShellController } from '../controller';
import { useShell } from './ce';

function uptime(ms: number): string {
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 3600)}:${String(Math.floor(s / 60) % 60).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
}

export function StatsPanel({ ctrl }: { ctrl: ShellController }) {
  const state = useShell(ctrl);
  const [, setNow] = useState(0);
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, []);
  const st = state.stats;

  return (
    <div class="flex flex-col gap-4 text-sm">
      <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 font-mono text-xs">
        <dt class="text-neutral-400">State</dt>
        <dd>{state.phase === 'running' ? `running ${state.running}` : state.phase}</dd>
        <dt class="text-neutral-400">Uptime</dt>
        <dd>{st.startedAt ? uptime(Date.now() - st.startedAt) : '-'}</dd>
        <dt class="text-neutral-400">MIPS</dt>
        <dd>{st.mips.toFixed(2)}</dd>
        <dt class="text-neutral-400">Frames/s</dt>
        <dd>{st.fps}</dd>
        <dt class="text-neutral-400">API calls</dt>
        <dd>{st.apiCalls}</dd>
        <dt class="text-neutral-400">Screen</dt>
        <dd>
          {state.screen.width}×{state.screen.height}
          {state.frameFallback ? ' (frames by message)' : ''}
        </dd>
        <dt class="text-neutral-400">Isolation</dt>
        <dd>{globalThis.crossOriginIsolated ? 'cross-origin isolated' : 'not isolated'}</dd>
      </dl>

      <section aria-label="Mounted folders">
        <h3 class="mb-1 font-semibold">Mounted folders</h3>
        {state.mounts.length === 0 && <p class="text-xs text-neutral-400">None.</p>}
        <ul class="flex flex-col gap-1">
          {state.mounts.map((m) => (
            <li key={m.cePath} class="flex items-center gap-2 text-xs">
              <span class="font-mono">{m.cePath}</span>
              <span class="text-neutral-400">
                {m.name}, {m.files} files, {m.status}
                {m.status === 'mounted' ? (m.persistent ? ', writes saved (OPFS)' : ', writes in memory') : ''}
              </span>
              {m.note && <span class="text-amber-300">{m.note}</span>}
              <span class="flex-1" />
              <button type="button" class="panel-btn" disabled={state.running !== null} onClick={() => ctrl.unmount(m.cePath)}>
                Unmount
              </button>
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
