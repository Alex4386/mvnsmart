import { describe, expect, it } from 'vitest';
import type { GpsFix } from '../shared/protocol';
import {
  constellation,
  formatDate,
  formatLat,
  formatLon,
  formatTime,
  generateNmea,
  gpgga,
  gpgsa,
  gpgsv,
  gprmc,
  gpvtg,
  hdopFromAccuracy,
  nmeaChecksum,
  parseCoord,
  parseNmeaFix,
  parseSentence,
  splitSentences,
} from './nmea';

const T = Date.UTC(2024, 4, 17, 8, 30, 15, 250); // 2024-05-17 08:30:15.25Z

function fix(over: Partial<GpsFix> = {}): GpsFix {
  return { time: T, lat: 37.5663, lon: 126.9779, alt: 38, speed: 10, heading: 90, accuracy: 5, ...over };
}

describe('checksum', () => {
  it('matches known sentences', () => {
    // Widely published reference sentences.
    expect(nmeaChecksum('GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,')).toBe('47');
    expect(nmeaChecksum('GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W')).toBe('6A');
  });

  it('every generated sentence is well formed with a valid checksum and CRLF', () => {
    const text = generateNmea(fix());
    expect(text.endsWith('\r\n')).toBe(true);
    const lines = text.split('\r\n');
    expect(lines.pop()).toBe('');
    for (const l of lines) {
      expect(l).toMatch(/^\$GP[A-Z]{3},.*\*[0-9A-F]{2}$/);
      expect(parseSentence(l)!.checksumValid).toBe(true);
    }
    expect(lines.map((l) => parseSentence(l)!.type)).toEqual(['RMC', 'GGA', 'GSA', 'GSV', 'GSV', 'GSV', 'VTG']);
  });

  it('detects a corrupted sentence', () => {
    const s = gprmc(fix(), T).replace('3733', '3734');
    expect(parseSentence(s)!.checksumValid).toBe(false);
  });
});

describe('coordinates', () => {
  it('formats ddmm.mmmm / dddmm.mmmm', () => {
    expect(formatLat(37.5663)).toEqual(['3733.9780', 'N']);
    expect(formatLon(126.9779)).toEqual(['12658.6740', 'E']);
    expect(formatLon(5.5)).toEqual(['00530.0000', 'E']);
  });

  it('southern and western hemispheres', () => {
    expect(formatLat(-33.8688)).toEqual(['3352.1280', 'S']);
    expect(formatLon(-70.6693)).toEqual(['07040.1580', 'W']);
    expect(formatLon(-0.1276)).toEqual(['00007.6560', 'W']);
  });

  it('zero latitude and longitude', () => {
    expect(formatLat(0)).toEqual(['0000.0000', 'N']);
    expect(formatLon(0)).toEqual(['00000.0000', 'E']);
    // A tiny negative value that rounds to zero is not reported as S/W.
    expect(formatLat(-1e-9)).toEqual(['0000.0000', 'N']);
    expect(formatLon(-1e-9)).toEqual(['00000.0000', 'E']);
  });

  it('carries minutes that round to 60 into the degrees', () => {
    // 59.99999.. minutes rounds to 60.0000 → next degree.
    expect(formatLat(37.9999999)).toEqual(['3800.0000', 'N']);
    expect(formatLon(-126.9999999)).toEqual(['12700.0000', 'W']);
    expect(formatLat(89.99999999)).toEqual(['9000.0000', 'N']);
  });

  it('round-trips through the parser', () => {
    for (const [lat, lon] of [[37.5663, 126.9779], [-33.8688, 151.2093], [51.4779, -0.0015], [-22.9068, -43.1729]]) {
      const [la, ns] = formatLat(lat);
      const [lo, ew] = formatLon(lon);
      expect(parseCoord(la, ns)).toBeCloseTo(lat, 5);
      expect(parseCoord(lo, ew)).toBeCloseTo(lon, 5);
    }
  });
});

describe('time and date', () => {
  it('formats UTC hhmmss.ss and ddmmyy', () => {
    expect(formatTime(T)).toBe('083015.25');
    expect(formatDate(T)).toBe('170524');
  });

  it('rolls the date over when the time rounds up to midnight', () => {
    const t = Date.UTC(2024, 11, 31, 23, 59, 59, 996);
    expect(formatTime(t)).toBe('000000.00');
    expect(formatDate(t)).toBe('010125');
    const rmc = parseSentence(gprmc(fix({ time: t }), t))!;
    expect(rmc.fields[0]).toBe('000000.00');
    expect(rmc.fields[8]).toBe('010125');
  });

  it('does not roll over just before midnight', () => {
    const t = Date.UTC(2024, 1, 29, 23, 59, 59, 994);
    expect(formatTime(t)).toBe('235959.99');
    expect(formatDate(t)).toBe('290224');
  });
});

describe('sentences', () => {
  it('RMC: status, speed in knots, course, date', () => {
    const f = parseSentence(gprmc(fix({ speed: 10, heading: 370 }), T))!.fields;
    expect(f[1]).toBe('A');
    expect(f[6]).toBe('19.44'); // 10 m/s = 19.438 kn
    expect(f[7]).toBe('10.0'); // 370° normalised
    expect(f[11]).toBe('A');
  });

  it('VTG: knots and km/h', () => {
    const f = parseSentence(gpvtg(fix({ speed: 10, heading: 45.25 })))!.fields;
    expect(f[0]).toBe('45.3');
    expect(f[1]).toBe('T');
    expect(f[4]).toBe('19.44');
    expect(f[5]).toBe('N');
    expect(f[6]).toBe('36.00');
    expect(f[7]).toBe('K');
  });

  it('null speed and heading', () => {
    const f = parseSentence(gprmc(fix({ speed: null, heading: null }), T))!.fields;
    expect(f[6]).toBe('0.00');
    expect(f[7]).toBe('');
  });

  it('GGA: quality 1, satellites, HDOP from accuracy, altitude', () => {
    const f = parseSentence(gpgga(fix({ accuracy: 12, satellites: 6 }), T))!.fields;
    expect(f[5]).toBe('1');
    expect(f[6]).toBe('06');
    expect(f[7]).toBe('2.4');
    expect(f[8]).toBe('38.0');
    expect(f[9]).toBe('M');
  });

  it('HDOP is clamped', () => {
    expect(hdopFromAccuracy(0.1)).toBe(0.5);
    expect(hdopFromAccuracy(10_000)).toBe(99.9);
    expect(hdopFromAccuracy(null)).toBe(1);
  });

  it('GSA lists the used satellites and pads to 12', () => {
    const f = parseSentence(gpgsa(fix({ satellites: 5 })))!.fields;
    expect(f[0]).toBe('A');
    expect(f[1]).toBe('3');
    expect(f.slice(2, 14).filter((x) => x !== '').length).toBe(5);
    expect(f.length).toBe(17);
    expect(parseSentence(gpgsa(fix({ alt: null })))!.fields[1]).toBe('2');
  });

  it('GSV: consistent counts and a stable sky', () => {
    const a = gpgsv(fix({ satellites: 8 }));
    const b = gpgsv(fix({ satellites: 8, time: T + 60_000, lat: 10 }));
    expect(a).toEqual(b);
    const parsed = a.map((s) => parseSentence(s)!);
    const inView = Number(parsed[0].fields[2]);
    expect(inView).toBe(12);
    expect(parsed.every((p) => p.fields[0] === String(a.length))).toBe(true);
    const sats = parsed.reduce((n, p) => n + (p.fields.length - 3) / 4, 0);
    expect(sats).toBe(inView);
    expect(constellation(fix({ satellites: 8 })).filter((s) => s.snr !== null).length).toBe(8);
    expect(constellation(fix({ satellites: 40 })).filter((s) => s.snr !== null).length).toBe(12);
  });

  it('no fix: void status, quality 0', () => {
    const text = generateNmea(null, T);
    const p = parseNmeaFix(text);
    expect(p.valid).toBe(false);
    expect(p.badChecksums).toBe(0);
    expect(parseSentence(splitSentences(text)[1])!.fields[5]).toBe('0');
  });
});

describe('round trip', () => {
  it('parseNmeaFix recovers the fix', () => {
    const f = fix({ lat: -12.3456789, lon: -45.6789012, speed: 27.5, heading: 271.3, alt: 1234.5, satellites: 9 });
    const p = parseNmeaFix(generateNmea(f));
    expect(p.valid).toBe(true);
    expect(p.badChecksums).toBe(0);
    expect(p.time).toBe(T);
    expect(p.lat).toBeCloseTo(f.lat, 5);
    expect(p.lon).toBeCloseTo(f.lon, 5);
    expect(p.speed!).toBeCloseTo(27.5, 1);
    expect(p.heading).toBeCloseTo(271.3, 1);
    expect(p.alt).toBe(1234.5);
    expect(p.satellitesUsed).toBe(9);
  });
});
