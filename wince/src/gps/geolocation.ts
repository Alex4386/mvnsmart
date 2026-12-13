/** Browser location source: navigator.geolocation.watchPosition → GpsFix. Main thread only. */
import type { GpsFix } from '../shared/protocol';

export type GeoPermission = 'granted' | 'denied' | 'prompt' | 'unsupported' | 'unknown';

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

function errorText(e: GeolocationPositionError): string {
  switch (e.code) {
    case e.PERMISSION_DENIED:
      return 'Permission denied';
    case e.POSITION_UNAVAILABLE:
      return 'Position unavailable';
    case e.TIMEOUT:
      return 'Timed out waiting for a fix';
    default:
      return e.message || 'Unknown geolocation error';
  }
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
