/**
 * Chooses the GPS source (browser, simulator or off), generates NMEA once per second and hands it to a sink
 * (the shell sends it to the worker as { type: 'nmea' }). Main thread only.
 */
import type { GpsFix } from '../shared/protocol';
import { NMEA_INTERVAL_MS } from './constants';
import { GeolocationSource, type GeoPermission } from './geolocation';
import { generateNmea } from './nmea';
import { GpsSimulator, type SimulatorSnapshot } from './simulator';

export type GpsMode = 'off' | 'browser' | 'sim';

/** A browser fix older than this is no longer reported as valid. */
export const BROWSER_FIX_STALE_MS = 30_000;

export interface GpsStatus {
  mode: GpsMode;
  /** The fix last reported (null = no fix). */
  fix: GpsFix | null;
  permission: GeoPermission;
  error: string | null;
  /** The NMEA burst sent last. */
  lastNmea: string;
  sentCount: number;
  sim: SimulatorSnapshot;
}

export class GpsController {
  readonly sim = new GpsSimulator();
  private mode: GpsMode = 'off';
  private geo: GeolocationSource | null = null;
  private browserFix: GpsFix | null = null;
  private browserFixAt = 0;
  private permission: GeoPermission = 'unknown';
  private error: string | null = null;
  private lastFix: GpsFix | null = null;
  private lastNmea = '';
  private sentCount = 0;
  private timer: ReturnType<typeof setInterval> | null = null;
  private listeners = new Set<(s: GpsStatus) => void>();

  constructor(private readonly sink: (nmea: string) => void) {}

  getMode(): GpsMode {
    return this.mode;
  }

  setMode(mode: GpsMode): void {
    if (mode === this.mode) return;
    this.mode = mode;
    this.error = null;
    if (mode === 'browser') {
      this.geo = new GeolocationSource({
        onFix: (f) => {
          this.browserFix = f;
          this.browserFixAt = Date.now();
          this.error = null;
          this.emit();
        },
        onError: (m) => {
          this.error = m;
          this.emit();
        },
        onPermission: (p) => {
          this.permission = p;
          this.emit();
        },
      });
      this.geo.start();
    } else {
      this.geo?.stop();
      this.geo = null;
      this.browserFix = null;
    }
    if (mode === 'off') {
      this.stopTimer();
      this.lastFix = null;
    } else {
      this.startTimer();
      this.tick();
    }
    this.emit();
  }

  /** Call after changing the simulator so the panel and the stream update immediately. */
  simChanged(): void {
    if (this.mode === 'sim') this.tick();
    else this.emit();
  }

  subscribe(fn: (s: GpsStatus) => void): () => void {
    this.listeners.add(fn);
    fn(this.status());
    return () => this.listeners.delete(fn);
  }

  status(): GpsStatus {
    return {
      mode: this.mode,
      fix: this.lastFix,
      permission: this.permission,
      error: this.error,
      lastNmea: this.lastNmea,
      sentCount: this.sentCount,
      sim: this.sim.snapshot(),
    };
  }

  dispose(): void {
    this.stopTimer();
    this.geo?.stop();
    this.geo = null;
    this.listeners.clear();
  }

  private startTimer(): void {
    if (this.timer === null) this.timer = setInterval(() => this.tick(), NMEA_INTERVAL_MS);
  }

  private stopTimer(): void {
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
  }

  private tick(): void {
    const now = Date.now();
    let fix: GpsFix | null = null;
    if (this.mode === 'sim') {
      fix = this.sim.fix(now);
    } else if (this.mode === 'browser') {
      // A receiver keeps reporting its last solution with the current time; drop it once it is stale.
      if (this.browserFix && now - this.browserFixAt < BROWSER_FIX_STALE_MS) fix = { ...this.browserFix, time: now };
    } else {
      return;
    }
    this.lastFix = fix;
    this.lastNmea = generateNmea(fix, now);
    this.sentCount++;
    this.sink(this.lastNmea);
    this.emit();
  }

  private emit(): void {
    const s = this.status();
    for (const fn of this.listeners) fn(s);
  }
}
