/** Settings: screen resolution, GPS COM ports, registry seed (validated JSON) and API tracing. Persisted. */
import { useState } from 'preact/hooks';
import type { ShellController } from '../controller';
import { COM_PORTS, MAX_SCREEN_DIM, MIN_SCREEN_DIM, RESOLUTION_CUSTOM, RESOLUTION_PRESETS } from '../constants';
import { clampDim, validateRegistrySeed } from '../settings';
import { useShell } from './ce';

const SEED_EXAMPLE = `[
  { "key": "HKEY_LOCAL_MACHINE\\\\SOFTWARE\\\\Example", "value": "Port", "type": "REG_SZ", "data": "COM2:" },
  { "key": "HKEY_LOCAL_MACHINE\\\\SOFTWARE\\\\Example", "value": "Baud", "type": "REG_DWORD", "data": 4800 }
]`;

export function SettingsPanel({ ctrl }: { ctrl: ShellController }) {
  const state = useShell(ctrl);
  const s = state.settings;
  const [seedText, setSeedText] = useState(s.registrySeedText);
  const seed = validateRegistrySeed(seedText);
  const pending = state.running !== null;

  return (
    <form class="flex flex-col gap-4 text-sm" onSubmit={(e) => e.preventDefault()}>
      {pending && <p class="rounded bg-amber-900/40 p-2 text-xs text-amber-200">Changes apply when the next program starts.</p>}

      <fieldset class="flex flex-col gap-2">
        <legend class="mb-1 font-semibold">Screen</legend>
        <label class="flex items-center gap-2">
          Resolution
          <select class="panel-input" value={s.resolution} onChange={(e) => ctrl.updateSettings({ resolution: (e.target as HTMLSelectElement).value })}>
            {RESOLUTION_PRESETS.map((r) => (
              <option key={r.id} value={r.id}>
                {r.label}
              </option>
            ))}
            <option value={RESOLUTION_CUSTOM}>Custom</option>
          </select>
        </label>
        {s.resolution === RESOLUTION_CUSTOM && (
          <div class="flex items-center gap-2">
            <label class="flex items-center gap-1">
              Width
              <input
                type="number"
                class="panel-input w-20"
                min={MIN_SCREEN_DIM}
                max={MAX_SCREEN_DIM}
                value={s.customWidth}
                onChange={(e) => ctrl.updateSettings({ customWidth: clampDim(Number((e.target as HTMLInputElement).value)) })}
              />
            </label>
            <label class="flex items-center gap-1">
              Height
              <input
                type="number"
                class="panel-input w-20"
                min={MIN_SCREEN_DIM}
                max={MAX_SCREEN_DIM}
                value={s.customHeight}
                onChange={(e) => ctrl.updateSettings({ customHeight: clampDim(Number((e.target as HTMLInputElement).value)) })}
              />
            </label>
          </div>
        )}
      </fieldset>

      <fieldset class="flex flex-col gap-1">
        <legend class="mb-1 font-semibold">GPS serial ports</legend>
        <p class="text-xs text-neutral-400">Ports that deliver NMEA. None checked = every COMn: port.</p>
        <div class="flex flex-wrap gap-3">
          {COM_PORTS.map((p) => (
            <label key={p} class="flex items-center gap-1">
              <input
                type="checkbox"
                checked={s.gpsPorts.includes(p)}
                onChange={(e) => {
                  const on = (e.target as HTMLInputElement).checked;
                  const ports = on ? [...s.gpsPorts, p] : s.gpsPorts.filter((x) => x !== p);
                  ctrl.updateSettings({ gpsPorts: COM_PORTS.filter((x) => ports.includes(x)) });
                }}
              />
              {p}
            </label>
          ))}
        </div>
      </fieldset>

      <fieldset class="flex flex-col gap-1">
        <legend class="mb-1 font-semibold">Registry seed</legend>
        <p class="text-xs text-neutral-400">
          JSON array of values created before the program starts. Types: REG_SZ (string), REG_DWORD (number), REG_BINARY (hex string),
          REG_MULTI_SZ (string array).
        </p>
        <textarea
          class="panel-input h-32 font-mono text-xs"
          spellcheck={false}
          aria-label="Registry seed JSON"
          aria-invalid={!seed.ok}
          aria-describedby="seed-status"
          placeholder={SEED_EXAMPLE}
          value={seedText}
          onInput={(e) => {
            const text = (e.target as HTMLTextAreaElement).value;
            setSeedText(text);
            // Only valid drafts reach the emulator; invalid ones stay in the editor.
            if (validateRegistrySeed(text).ok) ctrl.updateSettings({ registrySeedText: text });
          }}
        />
        <div id="seed-status" aria-live="polite" class="text-xs">
          {seed.ok ? (
            <span class="text-green-400">
              Valid: {seed.entries.length} value{seed.entries.length === 1 ? '' : 's'}
            </span>
          ) : (
            <ul class="list-disc pl-4 text-red-400">
              {seed.errors.map((er) => (
                <li key={er}>{er}</li>
              ))}
            </ul>
          )}
        </div>
      </fieldset>

      <fieldset class="flex flex-col gap-1">
        <legend class="mb-1 font-semibold">Debugging</legend>
        <label class="flex items-center gap-2">
          <input type="checkbox" checked={s.traceApi} onChange={(e) => ctrl.updateSettings({ traceApi: (e.target as HTMLInputElement).checked })} />
          Trace every API call (very slow; enable the debug level in the log)
        </label>
      </fieldset>
    </form>
  );
}
