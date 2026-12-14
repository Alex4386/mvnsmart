/**
 * Automatic exchange of the remote GPS link codes. The emulator page makes a pairing code (a random room id and an
 * AES-GCM key) and shows it in the QR link; both pages join the room on a public MQTT broker and swap the offer and
 * answer codes, encrypted, so the user does not have to carry the answer code back by hand.
 *
 *   phone -> emulator: hello (repeated until the offer comes)
 *   emulator -> phone: offer
 *   phone -> emulator: answer
 */
import { type Bytes, MqttClient } from '../lib/mqtt';
import {
  PAIR_BROKER_URL,
  PAIR_CONNECT_TIMEOUT_MS,
  PAIR_IV_BYTES,
  PAIR_KEEPALIVE_S,
  PAIR_KEY_BYTES,
  PAIR_ROOM_BYTES,
  PAIR_TOPIC_ROOT,
} from './constants';
import { fromBase64Url, toBase64Url } from './remote-code';

/** First letter of a pairing code (offer codes start with 'O', answer codes with 'A'). */
export const PAIR_PREFIX = 'P';

export interface Pairing {
  room: Bytes;
  key: Bytes;
}

export type PairSide = 'emu' | 'phone';

export type PairMessage = { t: 'hello' } | { t: 'offer'; code: string } | { t: 'answer'; code: string };

export function newPairing(): Pairing {
  return { room: crypto.getRandomValues(new Uint8Array(PAIR_ROOM_BYTES)), key: crypto.getRandomValues(new Uint8Array(PAIR_KEY_BYTES)) };
}

export function pairingCode(p: Pairing): string {
  const b = new Uint8Array(PAIR_ROOM_BYTES + PAIR_KEY_BYTES);
  b.set(p.room);
  b.set(p.key, PAIR_ROOM_BYTES);
  return PAIR_PREFIX + toBase64Url(b);
}

/** The pairing in a code, or null when it is not one. */
export function parsePairingCode(code: string): Pairing | null {
  const c = code.replace(/\s+/g, '');
  if (c[0] !== PAIR_PREFIX) return null;
  let b: Bytes;
  try {
    b = fromBase64Url(c.slice(1));
  } catch {
    return null;
  }
  if (b.length !== PAIR_ROOM_BYTES + PAIR_KEY_BYTES) return null;
  return { room: b.slice(0, PAIR_ROOM_BYTES), key: b.slice(PAIR_ROOM_BYTES) };
}

const hex = (b: Uint8Array) => Array.from(b, (x) => x.toString(16).padStart(2, '0')).join('');

/** The topic a side listens on. */
export function pairTopic(room: Bytes, side: PairSide): string {
  return `${PAIR_TOPIC_ROOT}/${hex(room)}/${side}`;
}

/** Checks a decrypted message; null when it is not one. */
export function parsePairMessage(text: string): PairMessage | null {
  let o: unknown;
  try {
    o = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof o !== 'object' || o === null) return null;
  const m = o as Record<string, unknown>;
  if (m.t === 'hello') return { t: 'hello' };
  if ((m.t === 'offer' || m.t === 'answer') && typeof m.code === 'string') return { t: m.t, code: m.code };
  return null;
}

export function pairingSupported(): boolean {
  return typeof WebSocket !== 'undefined' && typeof crypto !== 'undefined' && crypto.subtle !== undefined;
}

export async function sealMessage(key: CryptoKey, m: PairMessage): Promise<Bytes> {
  const iv = crypto.getRandomValues(new Uint8Array(PAIR_IV_BYTES));
  const ct = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, key, new TextEncoder().encode(JSON.stringify(m))));
  const out = new Uint8Array(iv.length + ct.length);
  out.set(iv);
  out.set(ct, iv.length);
  return out;
}

/** The message in a sealed payload; null when it does not decrypt (someone else's traffic, or tampered). */
export async function openMessage(key: CryptoKey, payload: Bytes): Promise<PairMessage | null> {
  if (payload.length <= PAIR_IV_BYTES) return null;
  try {
    const pt = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: payload.slice(0, PAIR_IV_BYTES) }, key, payload.slice(PAIR_IV_BYTES));
    return parsePairMessage(new TextDecoder().decode(pt));
  } catch {
    return null;
  }
}

export function importPairKey(raw: Bytes): Promise<CryptoKey> {
  return crypto.subtle.importKey('raw', raw, 'AES-GCM', false, ['encrypt', 'decrypt']);
}

/** One side of a pairing room: listens on its own topic and sends to the other side's. */
export class PairChannel {
  private constructor(
    private readonly client: MqttClient,
    private readonly key: CryptoKey,
    private readonly peerTopic: string,
  ) {}

  /** Joins the room; rejects with a readable message when the relay cannot be reached. */
  static async join(p: Pairing, side: PairSide, onMessage: (m: PairMessage) => void, onClose: (reason: string) => void): Promise<PairChannel> {
    if (!pairingSupported()) throw new Error('Automatic pairing needs a secure (https) page');
    const key = await importPairKey(p.key);
    const clientId = `${PAIR_TOPIC_ROOT}-${side}-${hex(crypto.getRandomValues(new Uint8Array(6)))}`;
    const client = await MqttClient.connect(PAIR_BROKER_URL, clientId, PAIR_KEEPALIVE_S, PAIR_CONNECT_TIMEOUT_MS, {
      onMessage: (_topic, payload) => {
        void openMessage(key, payload).then((m) => m && onMessage(m));
      },
      onClose,
    });
    client.subscribe(pairTopic(p.room, side));
    return new PairChannel(client, key, pairTopic(p.room, side === 'emu' ? 'phone' : 'emu'));
  }

  async send(m: PairMessage): Promise<void> {
    this.client.publish(this.peerTopic, await sealMessage(this.key, m));
  }

  close(): void {
    this.client.close();
  }
}
