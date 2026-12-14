/**
 * The remote GPS link's signalling without a server: each side's SDP (with all ICE candidates) travels as a short
 * code the user moves between the devices (a link for the offer, copy/paste for the answer). A code is the SDP
 * deflated and base64url-encoded behind a one-letter kind. Also the messages sent over the data channel.
 */
import { deflateSync, inflateSync, strFromU8, strToU8 } from 'fflate';
import type { GpsFix } from '../shared/protocol';
import { REMOTE_GPS_HASH } from './constants';

export type SdpKind = 'offer' | 'answer';

const PREFIX: Record<SdpKind, string> = { offer: 'O', answer: 'A' };

export function toBase64Url(b: Uint8Array): string {
  let s = '';
  for (const x of b) s += String.fromCharCode(x);
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export function fromBase64Url(s: string): Uint8Array<ArrayBuffer> {
  const b64 = s.replace(/-/g, '+').replace(/_/g, '/');
  const bin = atob(b64 + '='.repeat((4 - (b64.length % 4)) % 4));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}

export function encodeSdp(kind: SdpKind, sdp: string): string {
  return PREFIX[kind] + toBase64Url(deflateSync(strToU8(sdp), { level: 9 }));
}

/** The SDP in a code of the given kind; throws with a readable message otherwise. Whitespace (line breaks from chat apps) is ignored. */
export function decodeSdp(kind: SdpKind, code: string): string {
  const c = code.replace(/\s+/g, '');
  if (!c) throw new Error('The code is empty');
  if (c[0] !== PREFIX[kind]) {
    const other = c[0] === PREFIX.offer ? 'a connection link code' : c[0] === PREFIX.answer ? 'an answer code' : 'not a GPS link code';
    throw new Error(`This is ${other}, not ${kind === 'offer' ? 'a connection link code' : 'an answer code'}`);
  }
  let sdp: string;
  try {
    sdp = strFromU8(inflateSync(fromBase64Url(c.slice(1))));
  } catch {
    throw new Error('The code is damaged (copy all of it)');
  }
  if (!sdp.startsWith('v=0')) throw new Error('The code is damaged (copy all of it)');
  return sdp;
}

/** The sender page's link for a code: an offer code (codes by hand) or a pairing code (automatic, pairing.ts). */
export function senderLink(base: string, code: string): string {
  return `${base.replace(/#.*$/, '')}#${REMOTE_GPS_HASH}=${code}`;
}

/** The code in a page hash (`#gps-send=...`: an offer or a pairing code), or null. */
export function codeFromHash(hash: string): string | null {
  const m = new RegExp(`^#${REMOTE_GPS_HASH}=(.+)$`).exec(hash);
  return m ? decodeURIComponent(m[1]) : null;
}

/** Messages on the data channel (JSON). */
export type RemoteMessage = { t: 'fix'; fix: GpsFix } | { t: 'nofix'; reason: string };

const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);

/** Parses and checks a message from the other side; null when it is not one. */
export function parseRemoteMessage(text: string): RemoteMessage | null {
  let o: unknown;
  try {
    o = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof o !== 'object' || o === null) return null;
  const m = o as Record<string, unknown>;
  if (m.t === 'nofix') return { t: 'nofix', reason: typeof m.reason === 'string' ? m.reason.slice(0, 200) : '' };
  if (m.t !== 'fix' || typeof m.fix !== 'object' || m.fix === null) return null;
  const f = m.fix as Record<string, unknown>;
  const lat = num(f.lat);
  const lon = num(f.lon);
  if (lat === null || lon === null || Math.abs(lat) > 90 || Math.abs(lon) > 180) return null;
  return {
    t: 'fix',
    fix: {
      time: num(f.time) ?? Date.now(),
      lat,
      lon,
      alt: num(f.alt),
      speed: num(f.speed),
      heading: num(f.heading),
      accuracy: num(f.accuracy),
    },
  };
}
