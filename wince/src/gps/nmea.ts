/**
 * NMEA 0183 generator (and a small parser for round-trip tests and the GPS panel).
 * Pure functions, no DOM. Produces $GPRMC, $GPGGA, $GPGSA, $GPGSV and $GPVTG for a GpsFix, each ending in "\r\n".
 */
import type { GpsFix } from '../shared/protocol';
import {
  DEFAULT_SATELLITES,
  GGA_QUALITY_GPS,
  GGA_QUALITY_INVALID,
  GSA_FIX_2D,
  GSA_FIX_3D,
  GSA_FIX_NONE,
  GSA_MAX_PRNS,
  GSV_SATS_PER_SENTENCE,
  HDOP_DEFAULT,
  HDOP_MAX,
  HDOP_MIN,
  MS_TO_KMH,
  MS_TO_KNOTS,
  NMEA_EOL,
  NMEA_TALKER,
  UERE_M,
  VDOP_PER_HDOP,
} from './constants';
import { nmeaChecksum } from './nmea-parse';

// ───────────────────────────── Low-level formatting ─────────────────────────────

/** Builds "$<body>*CS\r\n" from the body (talker+type and fields, without '$'). */
export function nmeaSentence(body: string): string {
  return `$${body}*${nmeaChecksum(body)}${NMEA_EOL}`;
}

function pad(n: number, width: number): string {
  return String(n).padStart(width, '0');
}

/**
 * Formats |value| degrees as d..dmm.mmmm with degDigits degree digits. Minutes are rounded to 4 decimals and a
 * rounding up to 60 minutes carries into the degrees.
 */
function formatDegMin(value: number, degDigits: number): { text: string; zero: boolean } {
  const abs = Math.abs(value);
  let deg = Math.floor(abs);
  // Minutes in 1/10000 units, rounded once (avoids double rounding).
  let units = Math.round((abs - deg) * 60 * 10000);
  if (units >= 60 * 10000) {
    deg += 1;
    units -= 60 * 10000;
  }
  const mm = Math.floor(units / 10000);
  const frac = units % 10000;
  return { text: `${pad(deg, degDigits)}${pad(mm, 2)}.${pad(frac, 4)}`, zero: deg === 0 && units === 0 };
}

/** Latitude as ["ddmm.mmmm", "N"|"S"]. Zero (after rounding) is reported as N. */
export function formatLat(lat: number): [string, 'N' | 'S'] {
  const f = formatDegMin(lat, 2);
  return [f.text, lat < 0 && !f.zero ? 'S' : 'N'];
}

/** Longitude as ["dddmm.mmmm", "E"|"W"]. Zero (after rounding) is reported as E. */
export function formatLon(lon: number): [string, 'E' | 'W'] {
  const f = formatDegMin(lon, 3);
  return [f.text, lon < 0 && !f.zero ? 'W' : 'E'];
}

/** Rounds a timestamp to the centisecond NMEA reports, so time and date roll over together. */
function roundToCentis(timeMs: number): Date {
  return new Date(Math.round(timeMs / 10) * 10);
}

/** UTC "hhmmss.ss". */
export function formatTime(timeMs: number): string {
  const d = roundToCentis(timeMs);
  const cs = Math.floor(d.getUTCMilliseconds() / 10);
  return `${pad(d.getUTCHours(), 2)}${pad(d.getUTCMinutes(), 2)}${pad(d.getUTCSeconds(), 2)}.${pad(cs, 2)}`;
}

/** UTC "ddmmyy". */
export function formatDate(timeMs: number): string {
  const d = roundToCentis(timeMs);
  return `${pad(d.getUTCDate(), 2)}${pad(d.getUTCMonth() + 1, 2)}${pad(d.getUTCFullYear() % 100, 2)}`;
}

/** HDOP derived from the horizontal accuracy (accuracy ≈ HDOP × UERE), clamped to a plausible range. */
export function hdopFromAccuracy(accuracy: number | null): number {
  if (accuracy === null || !Number.isFinite(accuracy) || accuracy <= 0) return HDOP_DEFAULT;
  return Math.min(HDOP_MAX, Math.max(HDOP_MIN, accuracy / UERE_M));
}

function fixed(n: number, digits: number): string {
  return n.toFixed(digits);
}

function normHeading(h: number): number {
  const v = h % 360;
  return v < 0 ? v + 360 : v;
}

// ───────────────────────────── Satellite constellation ─────────────────────────────

export interface SatelliteInfo {
  prn: number;
  /** degrees above the horizon */
  elevation: number;
  /** degrees clockwise from true north */
  azimuth: number;
  /** dB-Hz, or null when not tracked */
  snr: number | null;
}

/**
 * An invented, fixed sky: 16 satellites sorted by elevation (highest first). Always the same, so the
 * satellite view does not jump between sentences.
 */
const SKY: ReadonlyArray<{ prn: number; elevation: number; azimuth: number; snr: number }> = [
  { prn: 12, elevation: 78, azimuth: 41, snr: 47 },
  { prn: 25, elevation: 66, azimuth: 233, snr: 46 },
  { prn: 5, elevation: 59, azimuth: 118, snr: 45 },
  { prn: 29, elevation: 52, azimuth: 302, snr: 44 },
  { prn: 2, elevation: 47, azimuth: 175, snr: 43 },
  { prn: 18, elevation: 41, azimuth: 76, snr: 42 },
  { prn: 21, elevation: 36, azimuth: 261, snr: 40 },
  { prn: 15, elevation: 31, azimuth: 349, snr: 39 },
  { prn: 26, elevation: 27, azimuth: 145, snr: 37 },
  { prn: 10, elevation: 22, azimuth: 204, snr: 36 },
  { prn: 31, elevation: 18, azimuth: 19, snr: 34 },
  { prn: 8, elevation: 14, azimuth: 286, snr: 33 },
  { prn: 16, elevation: 11, azimuth: 98, snr: 31 },
  { prn: 23, elevation: 8, azimuth: 322, snr: 29 },
  { prn: 3, elevation: 6, azimuth: 160, snr: 27 },
  { prn: 27, elevation: 4, azimuth: 250, snr: 25 },
];

/** Satellites used in the solution (highest first). */
export function satellitesUsed(fix: GpsFix | null): number {
  if (!fix) return 0;
  const n = fix.satellites ?? DEFAULT_SATELLITES;
  return Math.max(0, Math.min(GSA_MAX_PRNS, Math.floor(n)));
}

/** The satellites in view: the used ones with strong signals, plus a few more low ones that are not tracked. */
export function constellation(fix: GpsFix | null): SatelliteInfo[] {
  const used = satellitesUsed(fix);
  const inView = Math.min(SKY.length, Math.max(used + 4, used === 0 ? 6 : 0));
  return SKY.slice(0, inView).map((s, i) => ({
    prn: s.prn,
    elevation: s.elevation,
    azimuth: s.azimuth,
    snr: i < used ? s.snr : null,
  }));
}

// ───────────────────────────── Sentences ─────────────────────────────

function latLonFields(fix: GpsFix | null): string[] {
  if (!fix) return ['', '', '', ''];
  const [lat, ns] = formatLat(fix.lat);
  const [lon, ew] = formatLon(fix.lon);
  return [lat, ns, lon, ew];
}

function speedMs(fix: GpsFix | null): number {
  return fix && fix.speed !== null && Number.isFinite(fix.speed) && fix.speed > 0 ? fix.speed : 0;
}

function courseField(fix: GpsFix | null): string {
  return fix && fix.heading !== null && Number.isFinite(fix.heading) ? fixed(normHeading(fix.heading), 1) : '';
}

/** $GPRMC: recommended minimum data (NMEA 2.3 with mode indicator). */
export function gprmc(fix: GpsFix | null, nowMs: number): string {
  const t = fix ? fix.time : nowMs;
  const fields = [
    `${NMEA_TALKER}RMC`,
    formatTime(t),
    fix ? 'A' : 'V',
    ...latLonFields(fix),
    fix ? fixed(speedMs(fix) * MS_TO_KNOTS, 2) : '',
    courseField(fix),
    formatDate(t),
    '', // magnetic variation
    '', // its direction
    fix ? 'A' : 'N', // mode: autonomous / not valid
  ];
  return nmeaSentence(fields.join(','));
}

/** $GPGGA: fix data. */
export function gpgga(fix: GpsFix | null, nowMs: number): string {
  const t = fix ? fix.time : nowMs;
  const used = satellitesUsed(fix);
  const hasAlt = !!fix && fix.alt !== null && Number.isFinite(fix.alt);
  const fields = [
    `${NMEA_TALKER}GGA`,
    formatTime(t),
    ...latLonFields(fix),
    String(fix ? GGA_QUALITY_GPS : GGA_QUALITY_INVALID),
    pad(used, 2),
    fix ? fixed(hdopFromAccuracy(fix.accuracy), 1) : '',
    hasAlt ? fixed(fix!.alt as number, 1) : '',
    'M',
    hasAlt ? '0.0' : '', // geoid separation: the altitude is already reported above mean sea level
    'M',
    '', // age of DGPS data
    '', // DGPS station id
  ];
  return nmeaSentence(fields.join(','));
}

/** $GPGSA: DOP and active satellites. */
export function gpgsa(fix: GpsFix | null): string {
  const used = constellation(fix).filter((s) => s.snr !== null);
  const prns: string[] = [];
  for (let i = 0; i < GSA_MAX_PRNS; i++) prns.push(i < used.length ? pad(used[i].prn, 2) : '');
  let dops = ['', '', ''];
  let mode = GSA_FIX_NONE;
  if (fix) {
    const h = hdopFromAccuracy(fix.accuracy);
    const v = Math.min(HDOP_MAX, h * VDOP_PER_HDOP);
    const p = Math.min(HDOP_MAX, Math.sqrt(h * h + v * v));
    dops = [fixed(p, 1), fixed(h, 1), fixed(v, 1)];
    mode = fix.alt !== null && Number.isFinite(fix.alt) ? GSA_FIX_3D : GSA_FIX_2D;
  }
  return nmeaSentence([`${NMEA_TALKER}GSA`, 'A', String(mode), ...prns, ...dops].join(','));
}

/** $GPGSV: satellites in view, 4 per sentence. */
export function gpgsv(fix: GpsFix | null): string[] {
  const sats = constellation(fix);
  const total = Math.max(1, Math.ceil(sats.length / GSV_SATS_PER_SENTENCE));
  const out: string[] = [];
  for (let m = 0; m < total; m++) {
    const fields = [`${NMEA_TALKER}GSV`, String(total), String(m + 1), pad(sats.length, 2)];
    for (const s of sats.slice(m * GSV_SATS_PER_SENTENCE, (m + 1) * GSV_SATS_PER_SENTENCE)) {
      fields.push(pad(s.prn, 2), pad(s.elevation, 2), pad(s.azimuth, 3), s.snr === null ? '' : pad(s.snr, 2));
    }
    out.push(nmeaSentence(fields.join(',')));
  }
  return out;
}

/** $GPVTG: track made good and ground speed. */
export function gpvtg(fix: GpsFix | null): string {
  const v = speedMs(fix);
  const fields = [
    `${NMEA_TALKER}VTG`,
    courseField(fix),
    'T',
    '', // magnetic course
    'M',
    fix ? fixed(v * MS_TO_KNOTS, 2) : '',
    'N',
    fix ? fixed(v * MS_TO_KMH, 2) : '',
    'K',
    fix ? 'A' : 'N',
  ];
  return nmeaSentence(fields.join(','));
}

/**
 * One second's worth of NMEA for a fix (or for "no fix" when fix is null): RMC, GGA, GSA, GSV..., VTG.
 * nowMs is used for the time fields only when there is no fix.
 */
export function generateNmea(fix: GpsFix | null, nowMs: number = fix ? fix.time : Date.now()): string {
  return [gprmc(fix, nowMs), gpgga(fix, nowMs), gpgsa(fix), ...gpgsv(fix), gpvtg(fix)].join('');
}

export * from './nmea-parse';
