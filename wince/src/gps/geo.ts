/** Spherical-earth geodesy helpers (pure). Angles in degrees, distances in metres. */
import { EARTH_RADIUS_M } from './constants';

export interface LatLon {
  lat: number;
  lon: number;
}

const RAD = Math.PI / 180;
const DEG = 180 / Math.PI;

/** Great-circle distance (haversine). */
export function distanceM(a: LatLon, b: LatLon): number {
  const dLat = (b.lat - a.lat) * RAD;
  const dLon = (b.lon - a.lon) * RAD;
  const h = Math.sin(dLat / 2) ** 2 + Math.cos(a.lat * RAD) * Math.cos(b.lat * RAD) * Math.sin(dLon / 2) ** 2;
  return 2 * EARTH_RADIUS_M * Math.asin(Math.min(1, Math.sqrt(h)));
}

/** Initial bearing from a to b, 0..360 clockwise from true north. */
export function bearingDeg(a: LatLon, b: LatLon): number {
  const f1 = a.lat * RAD;
  const f2 = b.lat * RAD;
  const dl = (b.lon - a.lon) * RAD;
  const y = Math.sin(dl) * Math.cos(f2);
  const x = Math.cos(f1) * Math.sin(f2) - Math.sin(f1) * Math.cos(f2) * Math.cos(dl);
  return normalizeDeg(Math.atan2(y, x) * DEG);
}

export function normalizeDeg(d: number): number {
  const v = d % 360;
  return v < 0 ? v + 360 : v;
}

/** Wraps a longitude to [-180, 180). */
export function wrapLon(lon: number): number {
  return ((((lon + 180) % 360) + 360) % 360) - 180;
}

/** Point at fraction t (0..1) along the great circle from a to b. */
export function interpolate(a: LatLon, b: LatLon, t: number): LatLon {
  const d = distanceM(a, b) / EARTH_RADIUS_M;
  if (d < 1e-12) return { lat: a.lat, lon: a.lon };
  const sinD = Math.sin(d);
  const A = Math.sin((1 - t) * d) / sinD;
  const B = Math.sin(t * d) / sinD;
  const f1 = a.lat * RAD;
  const f2 = b.lat * RAD;
  const l1 = a.lon * RAD;
  const l2 = b.lon * RAD;
  const x = A * Math.cos(f1) * Math.cos(l1) + B * Math.cos(f2) * Math.cos(l2);
  const y = A * Math.cos(f1) * Math.sin(l1) + B * Math.cos(f2) * Math.sin(l2);
  const z = A * Math.sin(f1) + B * Math.sin(f2);
  return { lat: Math.atan2(z, Math.sqrt(x * x + y * y)) * DEG, lon: wrapLon(Math.atan2(y, x) * DEG) };
}

/** Parses "lat, lon" (or "lat lon"). Returns null if invalid or out of range. */
export function parseLatLon(text: string): LatLon | null {
  const m = text.trim().match(/^(-?\d+(?:\.\d+)?)\s*[,\s]\s*(-?\d+(?:\.\d+)?)$/);
  if (!m) return null;
  const lat = Number(m[1]);
  const lon = Number(m[2]);
  if (!(lat >= -90 && lat <= 90 && lon >= -180 && lon <= 180)) return null;
  return { lat, lon };
}

/** Parses one waypoint per line ("lat, lon"); blank lines and lines starting with # are ignored. */
export function parseWaypoints(text: string): { points: LatLon[]; errors: number[] } {
  const points: LatLon[] = [];
  const errors: number[] = [];
  text.split(/\r?\n/).forEach((line, i) => {
    const t = line.trim();
    if (!t || t.startsWith('#')) return;
    const p = parseLatLon(t);
    if (p) points.push(p);
    else errors.push(i + 1);
  });
  return { points, errors };
}
