/**
 * Browser location source: navigator.geolocation.watchPosition → GpsFix. Main thread only.
 * Safari only shows the permission prompt for a request made in a user gesture: a watch started at page load (the
 * GPS mode restored from settings) gets no prompt, so request() repeats the request from a click or tap.
 */
import type { GpsFix } from '../shared/protocol';

/** 'insecure': the page is plain http, where browsers never grant location. */
export type GeoPermission = 'granted' | 'denied' | 'prompt' | 'unsupported' | 'insecure' | 'unknown';

export interface GeolocationCallbacks {
  onFix(fix: GpsFix): void;
  onError(message: string): void;
  onPermission(state: GeoPermission): void;
}

/** Converts a GeolocationPosition. Speed and heading are null when the browser does not know them (heading is NaN when stationary). */
export function fixFromPosition(p: GeolocationPosition): GpsFix {
  const c = p.coords;
  const finiteOrNull = (v: number | null): number | null => (v === null || !Number.isFinite(v) ? null : v);
  return {
    time: p.timestamp,
    lat: c.latitude,
    lon: c.longitude,
    alt: finiteOrNull(c.altitude),
    speed: finiteOrNull(c.speed),
    heading: finiteOrNull(c.heading),
    accuracy: finiteOrNull(c.accuracy),
  };
}

/** The error kind plus the browser's own message, which tells a user denial from a blocked origin or a system-wide off switch. */
export function errorText(e: GeolocationPositionError): string {
  let kind: string;
  switch (e.code) {
    case e.PERMISSION_DENIED:
      kind = 'Permission denied';
      break;
    case e.POSITION_UNAVAILABLE:
      kind = 'Position unavailable';
      break;
    case e.TIMEOUT:
      kind = 'Timed out waiting for a fix';
      break;
    default:
      return e.message || 'Unknown geolocation error';
  }
  return e.message ? `${kind}: ${e.message}` : kind;
}

/** Browsers deny geolocation outright on an insecure (plain http, non-localhost) page, without a prompt. */
export function insecurePage(): boolean {
  return typeof window !== 'undefined' && window.isSecureContext === false;
}

export class GeolocationSource {
  private watchId: number | null = null;
  private permStatus: PermissionStatus | null = null;

  static supported(): boolean {
    return typeof navigator !== 'undefined' && 'geolocation' in navigator;
  }

  constructor(private readonly cb: GeolocationCallbacks) {}

  start(): void {
    if (this.watchId !== null) return;
    if (!GeolocationSource.supported()) {
      this.cb.onPermission('unsupported');
      this.cb.onError('Geolocation is not available in this browser');
      return;
    }
    if (insecurePage()) {
      this.cb.onPermission('insecure');
      this.cb.onError('Location needs a secure page: open this site over https (or localhost), not plain http');
      return;
    }
    void this.watchPermission();
    this.watchId = navigator.geolocation.watchPosition(
      (p) => {
        this.cb.onFix(fixFromPosition(p));
        this.cb.onPermission('granted');
      },
      (e) => {
        this.cb.onError(errorText(e));
        if (e.code === e.PERMISSION_DENIED) this.cb.onPermission('denied');
      },
      { enableHighAccuracy: true, maximumAge: 0, timeout: 30_000 },
    );
  }

  /**
   * Asks again from a user gesture with a one-off position request (which prompts). Once the prompt is answered
   * with access, the watch is restarted: the one started without a gesture may never be answered (Safari). That is
   * also the case when the one-off request itself fails with a timeout or no position, since the browser only
   * measures after access was given. Restarting it alongside the request would race the open prompt.
   */
  request(): void {
    if (!GeolocationSource.supported() || insecurePage()) return;
    const restartWatch = () => {
      if (this.watchId !== null) navigator.geolocation.clearWatch(this.watchId);
      this.watchId = null;
      this.start();
    };
    navigator.geolocation.getCurrentPosition(
      (p) => {
        restartWatch();
        // After the restart, which reports 'unknown' where the Permissions API is missing.
        this.cb.onFix(fixFromPosition(p));
        this.cb.onPermission('granted');
      },
      (e) => {
        if (e.code === e.PERMISSION_DENIED) {
          this.cb.onError(errorText(e));
          this.cb.onPermission('denied');
          return;
        }
        restartWatch();
        this.cb.onError(errorText(e));
        this.cb.onPermission('granted');
      },
      { enableHighAccuracy: true, maximumAge: 0, timeout: 30_000 },
    );
  }

  stop(): void {
    if (this.watchId !== null) navigator.geolocation.clearWatch(this.watchId);
    this.watchId = null;
    if (this.permStatus) this.permStatus.onchange = null;
    this.permStatus = null;
  }

  private async watchPermission(): Promise<void> {
    if (!navigator.permissions?.query) {
      this.cb.onPermission('unknown');
      return;
    }
    try {
      const st = await navigator.permissions.query({ name: 'geolocation' });
      if (this.watchId === null) return;
      this.permStatus = st;
      this.cb.onPermission(st.state);
      st.onchange = () => this.cb.onPermission(st.state);
    } catch {
      this.cb.onPermission('unknown');
    }
  }
}
