/** GPS: source selection (browser / remote device / simulator / off), simulator controls and the live fix and NMEA. */
import { MapPin, Pause, Play, RotateCcw } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { Badge } from '@/components/reui/badge';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Switch } from '@/components/ui/switch';
import { Textarea } from '@/components/ui/textarea';
import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group';
import { MS_TO_KMH } from '../../gps/constants';
import type { GpsMode, GpsStatus } from '../../gps/controller';
import { parseWaypoints } from '../../gps/geo';
import type { ShellController } from '../controller';
import { useGpsStatus, useShell } from './hooks';
import { RemoteGpsSection } from './RemoteGpsSection';

const MODES: Array<{ id: GpsMode; label: string }> = [
  { id: 'off', label: 'Off' },
  { id: 'browser', label: 'Browser' },
  { id: 'remote', label: 'Remote' },
  { id: 'sim', label: 'Simulator' },
];

function Field({ id, label, children }: { id: string; label: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1">
      <Label htmlFor={id} className="text-xs text-muted-foreground">
        {label}
      </Label>
      {children}
    </div>
  );
}

/** A short label and badge variant for the GPS state (also used in the top bar). */
export function gpsBadge(s: GpsStatus): { variant: 'secondary' | 'destructive-light' | 'warning-light' | 'success-light'; text: string } {
  if (s.mode === 'off') return { variant: 'secondary', text: 'GPS off' };
  if (s.error && !s.fix) return { variant: 'destructive-light', text: 'GPS error' };
  if (!s.fix) return { variant: 'warning-light', text: 'GPS searching' };
  return { variant: 'success-light', text: s.mode === 'sim' ? 'GPS sim' : s.mode === 'remote' ? 'GPS remote' : 'GPS fix' };
}

export function GpsPanel({ ctrl }: { ctrl: ShellController }) {
  const { settings } = useShell(ctrl);
  const st = useGpsStatus(ctrl);
  const [lat, setLat] = useState(String(settings.simLat));
  const [lon, setLon] = useState(String(settings.simLon));
  const wp = parseWaypoints(settings.waypointsText);
  const latN = Number(lat);
  const lonN = Number(lon);
  const posValid = lat.trim() !== '' && lon.trim() !== '' && latN >= -90 && latN <= 90 && lonN >= -180 && lonN <= 180;
  const sim = st.sim;
  const badge = gpsBadge(st);

  const setPosition = () => {
    if (!posValid) return;
    ctrl.gps.sim.setPosition({ lat: latN, lon: lonN });
    ctrl.updateSettings({ simLat: latN, simLon: lonN });
    ctrl.gps.simChanged();
  };
  const startRoute = () => {
    if (wp.points.length === 0 || wp.errors.length) return;
    ctrl.gps.sim.startRoute(wp.points, settings.speedKmh, settings.loopRoute, Date.now());
    ctrl.gps.simChanged();
  };

  return (
    <div className="flex flex-col gap-4 text-sm">
      <div className="flex items-center gap-2">
        <ToggleGroup
          type="single"
          variant="outline"
          size="sm"
          value={settings.gpsMode}
          onValueChange={(v) => v && ctrl.updateSettings({ gpsMode: v as GpsMode })}
          aria-label="GPS source"
        >
          {MODES.map((m) => (
            <ToggleGroupItem key={m.id} value={m.id} className="px-3">
              {m.label}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
        <span className="flex-1" />
        <Badge variant={badge.variant}>{badge.text}</Badge>
      </div>

      {settings.gpsMode === 'remote' && <RemoteGpsSection ctrl={ctrl} st={st} />}

      <section aria-label="Current fix" className="rounded-lg border p-3 font-mono text-xs">
        {st.mode === 'off' && <p className="text-muted-foreground">GPS is off; the COM port delivers no data.</p>}
        {st.mode === 'browser' && (
          <div className="flex flex-wrap items-center gap-2">
            <p className="text-muted-foreground">Permission: {st.permission}</p>
            {st.permission !== 'granted' && st.permission !== 'insecure' && st.permission !== 'unsupported' && !st.fix && (
              <Button variant="outline" size="xs" onClick={() => ctrl.gps.requestPermission()}>
                <MapPin />
                Allow location access
              </Button>
            )}
          </div>
        )}
        {st.mode === 'browser' && st.permission === 'denied' && (
          <div className="text-muted-foreground">
            <p>Location access is blocked. Check, then press the button again (Safari may need a reload):</p>
            <ul className="list-disc pl-4">
              <li>This site: Safari ᴀA → Website Settings → Location; Chrome: the icon left of the address.</li>
              <li>iPhone/iPad: Settings → Privacy &amp; Security → Location Services → on, and Safari Websites → While Using.</li>
              <li>Mac: System Settings → Privacy &amp; Security → Location Services → the browser on.</li>
              <li>Windows: Settings → Privacy &amp; security → Location → on, and desktop apps allowed.</li>
            </ul>
          </div>
        )}
        {st.error && <p className="text-destructive">{st.error}</p>}
        {st.mode !== 'off' && !st.fix && <p className="text-warning">No fix (sending empty sentences)</p>}
        {st.fix && (
          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-0.5">
            <dt className="text-muted-foreground">Position</dt>
            <dd>
              {st.fix.lat.toFixed(6)}, {st.fix.lon.toFixed(6)}
            </dd>
            <dt className="text-muted-foreground">Speed</dt>
            <dd>{st.fix.speed === null ? '-' : `${(st.fix.speed * MS_TO_KMH).toFixed(1)} km/h`}</dd>
            <dt className="text-muted-foreground">Heading</dt>
            <dd>{st.fix.heading === null ? '-' : `${st.fix.heading.toFixed(1)}°`}</dd>
            <dt className="text-muted-foreground">Accuracy</dt>
            <dd>{st.fix.accuracy === null ? '-' : `${st.fix.accuracy.toFixed(0)} m`}</dd>
            <dt className="text-muted-foreground">Sent</dt>
            <dd>{st.sentCount} bursts</dd>
          </dl>
        )}
      </section>

      {settings.gpsMode === 'sim' && (
        <>
          <section aria-label="Fixed position" className="flex flex-wrap items-end gap-2">
            <Field id="gps-lat" label="Latitude">
              <Input id="gps-lat" className="w-32" inputMode="decimal" value={lat} onChange={(e) => setLat(e.target.value)} />
            </Field>
            <Field id="gps-lon" label="Longitude">
              <Input id="gps-lon" className="w-32" inputMode="decimal" value={lon} onChange={(e) => setLon(e.target.value)} />
            </Field>
            <Button variant="outline" disabled={!posValid} onClick={setPosition}>
              <MapPin />
              Set position
            </Button>
          </section>

          <section aria-label="Route playback" className="flex flex-col gap-2">
            <Field id="gps-wp" label="Waypoints (one 'lat, lon' per line)">
              <Textarea
                id="gps-wp"
                className="h-24 font-mono text-xs"
                value={settings.waypointsText}
                aria-invalid={wp.errors.length > 0}
                onChange={(e) => ctrl.updateSettings({ waypointsText: e.target.value })}
              />
            </Field>
            {wp.errors.length > 0 && <p className="text-xs text-destructive">Invalid waypoint on line {wp.errors.join(', ')}</p>}
            <div className="flex flex-wrap items-end gap-3">
              <Field id="gps-speed" label="Speed (km/h)">
                <Input
                  id="gps-speed"
                  type="number"
                  min={0}
                  max={400}
                  className="w-24"
                  value={settings.speedKmh}
                  onChange={(e) => {
                    const v = Number(e.target.value);
                    if (Number.isFinite(v) && v >= 0) {
                      ctrl.updateSettings({ speedKmh: v });
                      ctrl.gps.sim.setSpeed(v, Date.now());
                    }
                  }}
                />
              </Field>
              <div className="flex h-8 items-center gap-2">
                <Switch
                  id="gps-loop"
                  checked={settings.loopRoute}
                  onCheckedChange={(v) => {
                    ctrl.updateSettings({ loopRoute: v });
                    ctrl.gps.sim.setLoop(v, Date.now());
                  }}
                />
                <Label htmlFor="gps-loop">Loop</Label>
              </div>
              <Button disabled={wp.points.length === 0 || wp.errors.length > 0} onClick={startRoute}>
                {sim.mode === 'route' ? <RotateCcw /> : <Play />}
                {sim.mode === 'route' ? 'Restart route' : 'Start route'}
              </Button>
              {sim.mode === 'route' && (
                <Button
                  variant="outline"
                  onClick={() => {
                    if (sim.paused) ctrl.gps.sim.resume(Date.now());
                    else ctrl.gps.sim.pause(Date.now());
                    ctrl.gps.simChanged();
                  }}
                >
                  {sim.paused ? <Play /> : <Pause />}
                  {sim.paused ? 'Resume' : 'Pause'}
                </Button>
              )}
            </div>
            {sim.mode === 'route' && (
              <p className="text-xs text-muted-foreground tabular-nums" aria-live="polite">
                {(sim.distance / 1000).toFixed(2)} / {(sim.routeLength / 1000).toFixed(2)} km{sim.finished ? ' (finished)' : ''}
                {sim.paused ? ' (paused)' : ''}
              </p>
            )}
          </section>
        </>
      )}

    </div>
  );
}
