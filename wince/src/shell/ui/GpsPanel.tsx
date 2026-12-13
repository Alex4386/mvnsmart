/** GPS: source selection (browser / simulator / off), simulator controls and the live fix and NMEA. */
import { useEffect, useState } from 'preact/hooks';
import { MS_TO_KMH } from '../../gps/constants';
import type { GpsMode, GpsStatus } from '../../gps/controller';
import { parseWaypoints } from '../../gps/geo';
import type { ShellController } from '../controller';
import { useShell } from './ce';

const MODES: Array<{ id: GpsMode; label: string }> = [
  { id: 'off', label: 'Off' },
  { id: 'browser', label: 'Browser location' },
  { id: 'sim', label: 'Simulator' },
];

function Field({ label, children }: { label: string; children: preact.ComponentChildren }) {
  return (
    <label class="flex flex-col gap-1 text-xs text-neutral-400">
      {label}
      {children}
    </label>
  );
}

export function GpsPanel({ ctrl }: { ctrl: ShellController }) {
  const { settings } = useShell(ctrl);
  const [st, setSt] = useState<GpsStatus>(() => ctrl.gps.status());
  useEffect(() => ctrl.gps.subscribe(setSt), [ctrl]);
  const [lat, setLat] = useState(String(settings.simLat));
  const [lon, setLon] = useState(String(settings.simLon));
  const wp = parseWaypoints(settings.waypointsText);
  const latN = Number(lat);
  const lonN = Number(lon);
  const posValid = lat.trim() !== '' && lon.trim() !== '' && latN >= -90 && latN <= 90 && lonN >= -180 && lonN <= 180;
  const sim = st.sim;
  const now = () => Date.now();

  const setPosition = () => {
    if (!posValid) return;
    ctrl.gps.sim.setPosition({ lat: latN, lon: lonN });
    ctrl.updateSettings({ simLat: latN, simLon: lonN });
    ctrl.gps.simChanged();
  };
  const startRoute = () => {
    if (wp.points.length === 0 || wp.errors.length) return;
    ctrl.gps.sim.startRoute(wp.points, settings.speedKmh, settings.loopRoute, now());
    ctrl.gps.simChanged();
  };

  return (
    <div class="flex flex-col gap-3 text-sm">
      <fieldset class="flex flex-wrap gap-3">
        <legend class="mb-1 text-xs text-neutral-400">Source</legend>
        {MODES.map((m) => (
          <label key={m.id} class="flex items-center gap-1">
            <input type="radio" name="gps-mode" checked={settings.gpsMode === m.id} onChange={() => ctrl.updateSettings({ gpsMode: m.id })} />
            {m.label}
          </label>
        ))}
      </fieldset>

      <section aria-label="Current fix" class="rounded border border-neutral-700 p-2 font-mono text-xs">
        {st.mode === 'off' && <p>GPS is off; the COM port delivers no data.</p>}
        {st.mode === 'browser' && <p>Permission: {st.permission}</p>}
        {st.error && <p class="text-red-400">{st.error}</p>}
        {st.mode !== 'off' && !st.fix && <p class="text-amber-300">No fix (sending empty sentences)</p>}
        {st.fix && (
          <dl class="grid grid-cols-[auto_1fr] gap-x-3">
            <dt>Position</dt>
            <dd>
              {st.fix.lat.toFixed(6)}, {st.fix.lon.toFixed(6)}
            </dd>
            <dt>Speed</dt>
            <dd>{st.fix.speed === null ? '-' : `${(st.fix.speed * MS_TO_KMH).toFixed(1)} km/h`}</dd>
            <dt>Heading</dt>
            <dd>{st.fix.heading === null ? '-' : `${st.fix.heading.toFixed(1)}°`}</dd>
            <dt>Accuracy</dt>
            <dd>{st.fix.accuracy === null ? '-' : `${st.fix.accuracy.toFixed(0)} m`}</dd>
            <dt>Sent</dt>
            <dd>{st.sentCount} bursts</dd>
          </dl>
        )}
      </section>

      {settings.gpsMode === 'sim' && (
        <>
          <section aria-label="Fixed position" class="flex flex-wrap items-end gap-2">
            <Field label="Latitude">
              <input class="panel-input w-28" inputMode="decimal" value={lat} onInput={(e) => setLat((e.target as HTMLInputElement).value)} />
            </Field>
            <Field label="Longitude">
              <input class="panel-input w-28" inputMode="decimal" value={lon} onInput={(e) => setLon((e.target as HTMLInputElement).value)} />
            </Field>
            <button type="button" class="panel-btn" disabled={!posValid} onClick={setPosition}>
              Set position
            </button>
          </section>

          <section aria-label="Route playback" class="flex flex-col gap-2">
            <Field label="Waypoints (one 'lat, lon' per line)">
              <textarea
                class="panel-input h-24 font-mono text-xs"
                value={settings.waypointsText}
                aria-invalid={wp.errors.length > 0}
                onInput={(e) => ctrl.updateSettings({ waypointsText: (e.target as HTMLTextAreaElement).value })}
              />
            </Field>
            {wp.errors.length > 0 && <p class="text-xs text-red-400">Invalid waypoint on line {wp.errors.join(', ')}</p>}
            <div class="flex flex-wrap items-end gap-2">
              <Field label="Speed (km/h)">
                <input
                  type="number"
                  min={0}
                  max={400}
                  class="panel-input w-20"
                  value={settings.speedKmh}
                  onInput={(e) => {
                    const v = Number((e.target as HTMLInputElement).value);
                    if (Number.isFinite(v) && v >= 0) {
                      ctrl.updateSettings({ speedKmh: v });
                      ctrl.gps.sim.setSpeed(v, now());
                    }
                  }}
                />
              </Field>
              <label class="flex items-center gap-1">
                <input
                  type="checkbox"
                  checked={settings.loopRoute}
                  onChange={(e) => {
                    const v = (e.target as HTMLInputElement).checked;
                    ctrl.updateSettings({ loopRoute: v });
                    ctrl.gps.sim.setLoop(v, now());
                  }}
                />
                Loop
              </label>
              <button type="button" class="panel-btn" disabled={wp.points.length === 0 || wp.errors.length > 0} onClick={startRoute}>
                {sim.mode === 'route' ? 'Restart route' : 'Start route'}
              </button>
              {sim.mode === 'route' && (
                <button
                  type="button"
                  class="panel-btn"
                  onClick={() => {
                    if (sim.paused) ctrl.gps.sim.resume(now());
                    else ctrl.gps.sim.pause(now());
                    ctrl.gps.simChanged();
                  }}
                >
                  {sim.paused ? 'Resume' : 'Pause'}
                </button>
              )}
            </div>
            {sim.mode === 'route' && (
              <p class="text-xs text-neutral-400" aria-live="polite">
                {(sim.distance / 1000).toFixed(2)} / {(sim.routeLength / 1000).toFixed(2)} km{sim.finished ? ' (finished)' : ''}
                {sim.paused ? ' (paused)' : ''}
              </p>
            )}
          </section>
        </>
      )}

      {st.lastNmea && (
        <details>
          <summary class="cursor-pointer text-xs text-neutral-400">Last NMEA burst</summary>
          <pre class="mt-1 overflow-auto rounded bg-black/60 p-1 text-[10px]">{st.lastNmea}</pre>
        </details>
      )}
    </div>
  );
}
