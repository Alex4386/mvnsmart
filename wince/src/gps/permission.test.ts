import { afterEach, describe, expect, it, vi } from 'vitest';
import { GpsController } from './controller';

const POSITION = { timestamp: 1, coords: { latitude: 37.5, longitude: 127, altitude: null, speed: null, heading: null, accuracy: 5 } };
const DENIED = { code: 1, PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3, message: 'User denied Geolocation' };

/**
 * A geolocation that records calls and never answers (like Safari ignoring a request made outside a gesture).
 * `answer` settles the latest one-off request.
 */
function fakeGeo(secure = true) {
  const calls: string[] = [];
  let id = 0;
  let pending: { ok: (p: unknown) => void; err: (e: unknown) => void } | null = null;
  vi.stubGlobal('window', { isSecureContext: secure });
  vi.stubGlobal('navigator', {
    geolocation: {
      watchPosition: () => (calls.push('watch'), ++id),
      clearWatch: () => calls.push('clear'),
      getCurrentPosition: (ok: (p: unknown) => void, err: (e: unknown) => void) => {
        calls.push('get');
        pending = { ok, err };
      },
    },
  });
  return {
    calls,
    grant: () => pending?.ok(POSITION),
    deny: () => pending?.err(DENIED),
    timeout: () => pending?.err({ ...DENIED, code: 3, message: 'Timeout expired' }),
  };
}

afterEach(() => vi.unstubAllGlobals());

describe('location permission', () => {
  it('asks again on the first user gesture, restarting the watch only once access is granted', () => {
    const g = fakeGeo();
    const gps = new GpsController(() => undefined);
    gps.setMode('browser'); // page load: no gesture
    expect(g.calls).toEqual(['watch']);
    gps.userGesture();
    expect(g.calls).toEqual(['watch', 'get']); // the prompt is open: the watch is left alone
    gps.userGesture(); // once per start
    expect(g.calls).toHaveLength(2);
    g.grant();
    expect(g.calls).toEqual(['watch', 'get', 'clear', 'watch']);
    expect(gps.status().permission).toBe('granted');
    gps.requestPermission(); // the panel button always asks
    expect(g.calls.filter((c) => c === 'get')).toHaveLength(2);
    gps.dispose();
  });

  it('restarts the watch when the one-off request times out (access was given, no fix yet)', () => {
    const g = fakeGeo();
    const gps = new GpsController(() => undefined);
    gps.setMode('browser');
    gps.userGesture();
    g.timeout();
    expect(g.calls).toEqual(['watch', 'get', 'clear', 'watch']);
    expect(gps.status().permission).toBe('granted');
    gps.dispose();
  });

  it("shows the browser's own reason for a denial", () => {
    const g = fakeGeo();
    const gps = new GpsController(() => undefined);
    gps.setMode('browser');
    gps.requestPermission();
    g.deny();
    expect(gps.status().permission).toBe('denied');
    expect(gps.status().error).toBe('Permission denied: User denied Geolocation');
    gps.dispose();
  });

  it('reports a plain-http page instead of asking (browsers deny it without a prompt)', () => {
    const g = fakeGeo(false);
    const gps = new GpsController(() => undefined);
    gps.setMode('browser');
    gps.requestPermission();
    expect(g.calls).toEqual([]);
    expect(gps.status().permission).toBe('insecure');
    expect(gps.status().error).toMatch(/https/);
    gps.dispose();
  });

  it('does nothing in other modes', () => {
    const g = fakeGeo();
    const gps = new GpsController(() => undefined);
    gps.setMode('sim');
    gps.userGesture();
    gps.requestPermission();
    expect(g.calls).toEqual([]);
    gps.dispose();
  });
});
