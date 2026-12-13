/**
 * GPS simulator: a fixed position, or playback along a polyline of waypoints at a set speed with pause/resume.
 * Pure logic (time is passed in), so it can be unit tested.
 */
import type { GpsFix } from '../shared/protocol';
import { SEOUL_CITY_HALL } from './constants';
import { bearingDeg, distanceM, interpolate, type LatLon } from './geo';

/** Accuracy the simulator reports (metres). */
export const SIM_ACCURACY_M = 4;
/** Altitude the simulator reports (metres above sea level). */
export const SIM_ALTITUDE_M = 38;

export interface RoutePosition {
  pos: LatLon;
  /** Heading along the route at this point (degrees), or null for a degenerate route. */
  heading: number | null;
  /** True when a non-looping route has reached its last waypoint. */
  finished: boolean;
}

/** A polyline with precomputed cumulative distances. */
export class Route {
  readonly points: LatLon[];
  /** cum[i] = distance from points[0] to points[i]. */
  readonly cum: number[];

  constructor(points: LatLon[]) {
    if (points.length === 0) throw new Error('route needs at least one waypoint');
    this.points = points.map((p) => ({ lat: p.lat, lon: p.lon }));
    this.cum = [0];
    for (let i = 1; i < this.points.length; i++) {
      this.cum.push(this.cum[i - 1] + distanceM(this.points[i - 1], this.points[i]));
    }
  }

  get length(): number {
    return this.cum[this.cum.length - 1];
  }

  /** Position at a distance along the route. Looping routes wrap; others clamp at the ends. */
  at(distance: number, loop: boolean): RoutePosition {
    const total = this.length;
    if (this.points.length === 1 || total <= 0) return { pos: { ...this.points[0] }, heading: null, finished: !loop };
    let d = distance;
    let finished = false;
    if (loop) {
      d = ((d % total) + total) % total;
    } else if (d >= total) {
      d = total;
      finished = true;
    } else if (d < 0) {
      d = 0;
    }
    // Last segment whose start is <= d, skipping zero-length segments.
    let i = 0;
    while (i < this.points.length - 2 && this.cum[i + 1] <= d) i++;
    while (i > 0 && this.cum[i + 1] - this.cum[i] <= 0) i--;
    const segLen = this.cum[i + 1] - this.cum[i];
    const t = segLen > 0 ? Math.min(1, Math.max(0, (d - this.cum[i]) / segLen)) : 0;
    const a = this.points[i];
    const b = this.points[i + 1];
    const pos = interpolate(a, b, t);
    // Heading toward the segment end from here (the great-circle course changes along the segment).
    const heading = t < 1 - 1e-9 && distanceM(pos, b) > 0.01 ? bearingDeg(pos, b) : bearingDeg(a, b);
    return { pos, heading, finished };
  }
}

export type SimMode = 'static' | 'route';

export interface SimulatorSnapshot {
  mode: SimMode;
  position: LatLon;
  speedKmh: number;
  paused: boolean;
  loop: boolean;
  /** Metres travelled along the route. */
  distance: number;
  routeLength: number;
  finished: boolean;
}

export class GpsSimulator {
  private mode: SimMode = 'static';
  private position: LatLon = { lat: SEOUL_CITY_HALL.lat, lon: SEOUL_CITY_HALL.lon };
  private route: Route | null = null;
  private loop = false;
  private speedKmh = 60;
  private paused = false;
  private distance = 0;
  /** Time up to which `distance` has been integrated. */
  private lastMs: number | null = null;

  /** Static mode at the given position. */
  setPosition(p: LatLon): void {
    this.mode = 'static';
    this.position = { lat: p.lat, lon: p.lon };
    this.route = null;
  }

  /** Starts playback of a route from its first waypoint. */
  startRoute(points: LatLon[], speedKmh: number, loop: boolean, nowMs: number): void {
    this.route = new Route(points);
    this.mode = 'route';
    this.loop = loop;
    this.speedKmh = Math.max(0, speedKmh);
    this.distance = 0;
    this.paused = false;
    this.lastMs = nowMs;
    this.position = this.route.at(0, loop).pos;
  }

  /** Changes the speed; the distance so far is integrated at the old speed first. */
  setSpeed(kmh: number, nowMs: number): void {
    this.advance(nowMs);
    this.speedKmh = Math.max(0, kmh);
  }

  setLoop(loop: boolean, nowMs: number): void {
    this.advance(nowMs);
    this.loop = loop;
  }

  pause(nowMs: number): void {
    this.advance(nowMs);
    this.paused = true;
  }

  resume(nowMs: number): void {
    this.advance(nowMs);
    this.paused = false;
  }

  private advance(nowMs: number): void {
    if (this.mode !== 'route' || !this.route) return;
    if (this.lastMs !== null && !this.paused && nowMs > this.lastMs) {
      this.distance += ((this.speedKmh * 1000) / 3600) * ((nowMs - this.lastMs) / 1000);
      if (!this.loop && this.distance > this.route.length) this.distance = this.route.length;
      if (this.loop && this.route.length > 0) this.distance %= this.route.length;
    }
    this.lastMs = nowMs;
  }

  /** Advances the simulation to nowMs and returns the fix there. */
  fix(nowMs: number): GpsFix {
    this.advance(nowMs);
    let heading: number | null = null;
    let speed = 0;
    if (this.mode === 'route' && this.route) {
      const r = this.route.at(this.distance, this.loop);
      this.position = r.pos;
      heading = r.heading;
      speed = this.paused || r.finished ? 0 : (this.speedKmh * 1000) / 3600;
    }
    return {
      time: nowMs,
      lat: this.position.lat,
      lon: this.position.lon,
      alt: SIM_ALTITUDE_M,
      speed,
      heading,
      accuracy: SIM_ACCURACY_M,
    };
  }

  snapshot(): SimulatorSnapshot {
    const finished = this.mode === 'route' && !!this.route && !this.loop && this.distance >= this.route.length;
    return {
      mode: this.mode,
      position: { ...this.position },
      speedKmh: this.speedKmh,
      paused: this.paused,
      loop: this.loop,
      distance: this.distance,
      routeLength: this.route ? this.route.length : 0,
      finished,
    };
  }
}
