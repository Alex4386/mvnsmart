import { describe, expect, it } from 'vitest';
import { bearingDeg, distanceM, interpolate, parseLatLon, parseWaypoints } from './geo';
import { GpsSimulator, Route } from './simulator';

describe('geo', () => {
  it('distance of one degree of latitude ≈ 111.2 km', () => {
    expect(distanceM({ lat: 0, lon: 0 }, { lat: 1, lon: 0 })).toBeCloseTo(111_195, -1);
  });

  it('bearings in the four directions', () => {
    const o = { lat: 37, lon: 127 };
    expect(bearingDeg(o, { lat: 38, lon: 127 })).toBeCloseTo(0, 6);
    expect(bearingDeg(o, { lat: 36, lon: 127 })).toBeCloseTo(180, 6);
    expect(bearingDeg(o, { lat: 37, lon: 127.01 })).toBeCloseTo(90, 1);
    expect(bearingDeg(o, { lat: 37, lon: 126.99 })).toBeCloseTo(270, 1);
  });

  it('interpolation midpoint is equidistant', () => {
    const a = { lat: 37.5663, lon: 126.9779 };
    const b = { lat: 37.4979, lon: 127.0276 };
    const m = interpolate(a, b, 0.5);
    expect(distanceM(a, m)).toBeCloseTo(distanceM(m, b), 3);
    expect(interpolate(a, b, 0)).toEqual(expect.objectContaining({ lat: expect.closeTo(a.lat, 9) }));
  });

  it('crosses the antimeridian', () => {
    const m = interpolate({ lat: 0, lon: 179.5 }, { lat: 0, lon: -179.5 }, 0.5);
    expect(Math.abs(m.lon)).toBeCloseTo(180, 6);
    expect(distanceM({ lat: 0, lon: 179.5 }, { lat: 0, lon: -179.5 })).toBeCloseTo(111_195, -1);
  });

  it('parses waypoints', () => {
    expect(parseLatLon('37.5, 127')).toEqual({ lat: 37.5, lon: 127 });
    expect(parseLatLon('-33.1 151.2')).toEqual({ lat: -33.1, lon: 151.2 });
    expect(parseLatLon('91, 0')).toBeNull();
    const r = parseWaypoints('# route\n37.5,127\n\nbogus\n37.6,127.1');
    expect(r.points.length).toBe(2);
    expect(r.errors).toEqual([4]);
  });
});

describe('Route', () => {
  const pts = [
    { lat: 37.0, lon: 127.0 },
    { lat: 37.01, lon: 127.0 }, // north
    { lat: 37.01, lon: 127.01 }, // east
  ];

  it('positions and headings along segments', () => {
    const r = new Route(pts);
    const seg1 = distanceM(pts[0], pts[1]);
    const p1 = r.at(seg1 / 2, false);
    expect(p1.heading).toBeCloseTo(0, 3);
    expect(p1.pos.lat).toBeCloseTo(37.005, 5);
    const p2 = r.at(seg1 + 10, false);
    expect(p2.heading!).toBeGreaterThan(89);
    expect(p2.heading!).toBeLessThan(91);
    expect(p2.finished).toBe(false);
  });

  it('clamps at the end without loop and wraps with loop', () => {
    const r = new Route(pts);
    const end = r.at(r.length + 500, false);
    expect(end.finished).toBe(true);
    expect(end.pos.lat).toBeCloseTo(37.01, 6);
    expect(end.pos.lon).toBeCloseTo(127.01, 6);
    const wrapped = r.at(r.length + 1, true);
    expect(wrapped.finished).toBe(false);
    expect(distanceM(wrapped.pos, pts[0])).toBeCloseTo(1, 3);
  });

  it('handles duplicate waypoints and single points', () => {
    const r = new Route([pts[0], pts[0], pts[1], pts[1]]);
    expect(r.at(0, false).heading).toBeCloseTo(0, 3);
    expect(r.at(r.length, false).heading).toBeCloseTo(0, 3);
    const single = new Route([pts[0]]);
    expect(single.at(100, false)).toEqual({ pos: pts[0], heading: null, finished: true });
  });
});

describe('GpsSimulator', () => {
  it('static position', () => {
    const s = new GpsSimulator();
    s.setPosition({ lat: 1, lon: 2 });
    const f = s.fix(1000);
    expect(f).toMatchObject({ lat: 1, lon: 2, speed: 0, heading: null, time: 1000 });
  });

  it('moves at the set speed and pauses', () => {
    const s = new GpsSimulator();
    const a = { lat: 37.0, lon: 127.0 };
    const b = { lat: 37.1, lon: 127.0 }; // ~11.1 km north
    s.startRoute([a, b], 36, false, 0); // 36 km/h = 10 m/s
    s.fix(10_000);
    expect(s.snapshot().distance).toBeCloseTo(100, 6);
    s.pause(10_000);
    const paused = s.fix(70_000);
    expect(s.snapshot().distance).toBeCloseTo(100, 6);
    expect(paused.speed).toBe(0);
    s.resume(70_000);
    const f = s.fix(80_000);
    expect(s.snapshot().distance).toBeCloseTo(200, 6);
    expect(distanceM(a, f)).toBeCloseTo(200, 3);
    expect(f.speed).toBeCloseTo(10, 9);
    expect(f.heading).toBeCloseTo(0, 3);
  });

  it('speed changes integrate piecewise', () => {
    const s = new GpsSimulator();
    s.startRoute([{ lat: 0, lon: 0 }, { lat: 0, lon: 1 }], 36, false, 0);
    s.setSpeed(72, 10_000); // 100 m at 10 m/s, then 20 m/s
    s.fix(20_000);
    expect(s.snapshot().distance).toBeCloseTo(300, 6);
  });

  it('stops at the end of a non-looping route', () => {
    const s = new GpsSimulator();
    s.startRoute([{ lat: 0, lon: 0 }, { lat: 0, lon: 0.001 }], 360, false, 0);
    const f = s.fix(60_000);
    expect(f.speed).toBe(0);
    expect(f.lon).toBeCloseTo(0.001, 9);
    expect(s.snapshot().finished).toBe(true);
  });
});
