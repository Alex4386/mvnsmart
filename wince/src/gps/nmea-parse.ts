/** NMEA 0183 parsing: checksum validation and decoding of the sentences nmea.ts produces. Pure, no DOM. */
import { MS_TO_KNOTS } from './constants';

/** XOR of every character between '$' and '*', as two upper-case hex digits. */
export function nmeaChecksum(body: string): string {
  let x = 0;
  for (let i = 0; i < body.length; i++) x ^= body.charCodeAt(i) & 0xff;
  return x.toString(16).toUpperCase().padStart(2, '0');
}

export interface NmeaSentence {
  /** e.g. "GP" */
  talker: string;
  /** e.g. "RMC" */
  type: string;
  /** Fields after the address field. */
  fields: string[];
  checksumValid: boolean;
}

/** Parses one sentence ("$GPRMC,...*CS", with or without the trailing CRLF). Returns null if malformed. */
export function parseSentence(line: string): NmeaSentence | null {
  const s = line.trim();
  if (!s.startsWith('$')) return null;
  const star = s.lastIndexOf('*');
  const body = star >= 0 ? s.slice(1, star) : s.slice(1);
  const cs = star >= 0 ? s.slice(star + 1) : '';
  const parts = body.split(',');
  const addr = parts[0];
  if (addr.length < 3) return null;
  return {
    talker: addr.slice(0, addr.length - 3),
    type: addr.slice(-3),
    fields: parts.slice(1),
    checksumValid: cs.length === 2 && cs.toUpperCase() === nmeaChecksum(body),
  };
}

/** Splits a stream into sentences (on CR/LF), ignoring empty lines. */
export function splitSentences(text: string): string[] {
  return text.split(/\r?\n|\r/).filter((l) => l.trim().length > 0);
}

/** "3733.9780","N" → 37.56630. Returns NaN for empty or malformed input. */
export function parseCoord(value: string, hemi: string): number {
  if (!value) return NaN;
  const dot = value.indexOf('.');
  const intLen = dot < 0 ? value.length : dot;
  if (intLen < 3) return NaN;
  const deg = Number(value.slice(0, intLen - 2));
  const min = Number(value.slice(intLen - 2));
  if (!Number.isFinite(deg) || !Number.isFinite(min)) return NaN;
  const v = deg + min / 60;
  return hemi === 'S' || hemi === 'W' ? -v : v;
}

/** "hhmmss.ss" + "ddmmyy" → ms since epoch (UTC). Two-digit years map to 2000-2099. */
export function parseDateTime(time: string, date: string): number {
  if (time.length < 6 || date.length !== 6) return NaN;
  const hh = Number(time.slice(0, 2));
  const mi = Number(time.slice(2, 4));
  const ss = Number(time.slice(4));
  const dd = Number(date.slice(0, 2));
  const mo = Number(date.slice(2, 4));
  const yy = Number(date.slice(4, 6));
  return Date.UTC(2000 + yy, mo - 1, dd, hh, mi, 0) + Math.round(ss * 1000);
}

export interface ParsedFix {
  valid: boolean;
  time: number;
  lat: number;
  lon: number;
  /** m/s */
  speed: number | null;
  heading: number | null;
  alt: number | null;
  hdop: number | null;
  satellitesUsed: number | null;
  satellitesInView: number | null;
  /** Sentence types seen, in order. */
  types: string[];
  /** Count of sentences whose checksum did not match. */
  badChecksums: number;
}

function numOrNull(s: string | undefined): number | null {
  if (s === undefined || s === '') return null;
  const n = Number(s);
  return Number.isFinite(n) ? n : null;
}

/** Decodes a burst of sentences (one epoch) into a fix. */
export function parseNmeaFix(text: string): ParsedFix {
  const out: ParsedFix = {
    valid: false,
    time: NaN,
    lat: NaN,
    lon: NaN,
    speed: null,
    heading: null,
    alt: null,
    hdop: null,
    satellitesUsed: null,
    satellitesInView: null,
    types: [],
    badChecksums: 0,
  };
  for (const line of splitSentences(text)) {
    const s = parseSentence(line);
    if (!s) continue;
    out.types.push(s.type);
    if (!s.checksumValid) {
      out.badChecksums++;
      continue;
    }
    const f = s.fields;
    switch (s.type) {
      case 'RMC': {
        out.valid = f[1] === 'A';
        out.time = parseDateTime(f[0], f[8]);
        out.lat = parseCoord(f[2], f[3]);
        out.lon = parseCoord(f[4], f[5]);
        const kn = numOrNull(f[6]);
        out.speed = kn === null ? null : kn / MS_TO_KNOTS;
        out.heading = numOrNull(f[7]);
        break;
      }
      case 'GGA':
        out.satellitesUsed = numOrNull(f[6]);
        out.hdop = numOrNull(f[7]);
        out.alt = numOrNull(f[8]);
        break;
      case 'GSV':
        out.satellitesInView = numOrNull(f[2]);
        break;
      default:
        break;
    }
  }
  return out;
}
