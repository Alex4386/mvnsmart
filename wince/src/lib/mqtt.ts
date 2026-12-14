/**
 * A minimal MQTT 3.1.1 client over WebSocket: connect, subscribe and publish at QoS 0, which is all a short-lived
 * relay needs. Packet layouts follow the OASIS MQTT 3.1.1 specification (section 3).
 */

/** Control packet types (high nibble of the fixed header). */
export const MQTT_CONNECT = 1;
export const MQTT_CONNACK = 2;
export const MQTT_PUBLISH = 3;
export const MQTT_SUBSCRIBE = 8;
export const MQTT_SUBACK = 9;
export const MQTT_PINGREQ = 12;
export const MQTT_PINGRESP = 13;
export const MQTT_DISCONNECT = 14;

/** SUBSCRIBE has the reserved flags 0b0010 (spec 3.8.1). */
const SUBSCRIBE_FLAGS = 0b0010;
const PROTOCOL_LEVEL_311 = 4;
const CONNECT_CLEAN_SESSION = 0x02;
/** Largest value the variable-length "remaining length" can hold (four bytes). */
const MAX_REMAINING_LENGTH = 268_435_455;
/** WebSocket subprotocol for MQTT (spec 6). */
const WS_PROTOCOL = 'mqtt';

/** Bytes backed by a plain ArrayBuffer (what WebSocket.send and the parsers take). */
export type Bytes = Uint8Array<ArrayBuffer>;

const enc = new TextEncoder();
const dec = new TextDecoder();

function utf8Field(s: string): number[] {
  const b = enc.encode(s);
  return [b.length >> 8, b.length & 0xff, ...b];
}

function remainingLength(n: number): number[] {
  if (n > MAX_REMAINING_LENGTH) throw new Error('MQTT packet too large');
  const out: number[] = [];
  do {
    let d = n % 128;
    n = Math.floor(n / 128);
    if (n > 0) d |= 0x80;
    out.push(d);
  } while (n > 0);
  return out;
}

function packet(type: number, flags: number, body: ArrayLike<number>): Bytes {
  const head = [(type << 4) | flags, ...remainingLength(body.length)];
  const out = new Uint8Array(head.length + body.length);
  out.set(head);
  out.set(body, head.length);
  return out;
}

export function connectPacket(clientId: string, keepAliveS: number): Bytes {
  return packet(MQTT_CONNECT, 0, [
    ...utf8Field('MQTT'),
    PROTOCOL_LEVEL_311,
    CONNECT_CLEAN_SESSION,
    keepAliveS >> 8,
    keepAliveS & 0xff,
    ...utf8Field(clientId),
  ]);
}

export function subscribePacket(packetId: number, topic: string): Bytes {
  return packet(MQTT_SUBSCRIBE, SUBSCRIBE_FLAGS, [packetId >> 8, packetId & 0xff, ...utf8Field(topic), 0 /* QoS 0 */]);
}

export function publishPacket(topic: string, payload: Bytes): Bytes {
  const t = utf8Field(topic);
  const body = new Uint8Array(t.length + payload.length);
  body.set(t);
  body.set(payload, t.length);
  return packet(MQTT_PUBLISH, 0, body);
}

export interface MqttPacket {
  type: number;
  flags: number;
  body: Bytes;
}

/**
 * Splits a byte stream into packets. Returns the complete packets and the bytes of an incomplete one, to be
 * prefixed to the next chunk.
 */
export function splitPackets(buf: Bytes): { packets: MqttPacket[]; rest: Bytes } {
  const packets: MqttPacket[] = [];
  let pos = 0;
  for (;;) {
    if (buf.length - pos < 2) break;
    let len = 0;
    let mul = 1;
    let i = pos + 1;
    let complete = false;
    for (let n = 0; n < 4 && i < buf.length; n++, i++) {
      len += (buf[i] & 0x7f) * mul;
      mul *= 128;
      if ((buf[i] & 0x80) === 0) {
        complete = true;
        i++;
        break;
      }
    }
    if (!complete || buf.length - i < len) break;
    packets.push({ type: buf[pos] >> 4, flags: buf[pos] & 0x0f, body: buf.slice(i, i + len) });
    pos = i + len;
  }
  return { packets, rest: buf.slice(pos) };
}

/** Topic and payload of a QoS 0 PUBLISH body (QoS 1/2 would carry a packet id after the topic). */
export function parsePublish(p: MqttPacket): { topic: string; payload: Bytes } {
  const n = (p.body[0] << 8) | p.body[1];
  const qos = (p.flags >> 1) & 0b11;
  const start = 2 + n + (qos > 0 ? 2 : 0);
  return { topic: dec.decode(p.body.subarray(2, 2 + n)), payload: p.body.slice(start) };
}

export interface MqttHandlers {
  onMessage(topic: string, payload: Bytes): void;
  onClose(reason: string): void;
}

export class MqttClient {
  private rest = new Uint8Array(0);
  private nextId = 1;
  private ping: ReturnType<typeof setInterval> | null = null;
  private closed = false;

  private constructor(
    private readonly ws: WebSocket,
    private readonly handlers: MqttHandlers,
  ) {}

  /** Opens the socket and completes CONNECT; rejects when the broker cannot be reached or refuses within `timeoutMs`. */
  static connect(url: string, clientId: string, keepAliveS: number, timeoutMs: number, handlers: MqttHandlers): Promise<MqttClient> {
    return new Promise((resolve, reject) => {
      let ws: WebSocket;
      try {
        ws = new WebSocket(url, [WS_PROTOCOL]);
      } catch (e) {
        reject(e instanceof Error ? e : new Error(String(e)));
        return;
      }
      ws.binaryType = 'arraybuffer';
      const c = new MqttClient(ws, handlers);
      let settled = false;
      const fail = (m: string) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        c.close();
        reject(new Error(m));
      };
      const timer = setTimeout(() => fail('The relay server did not answer'), timeoutMs);
      ws.addEventListener('open', () => ws.send(connectPacket(clientId, keepAliveS)));
      ws.addEventListener('error', () => fail('Could not reach the relay server'));
      ws.addEventListener('close', () => {
        if (!settled) fail('The relay server closed the connection');
        else c.shutdown('The relay connection closed');
      });
      ws.addEventListener('message', (e) => {
        if (!(e.data instanceof ArrayBuffer)) return;
        const buf = new Uint8Array(c.rest.length + e.data.byteLength);
        buf.set(c.rest);
        buf.set(new Uint8Array(e.data), c.rest.length);
        const { packets, rest } = splitPackets(buf);
        c.rest = rest;
        for (const p of packets) {
          if (p.type === MQTT_CONNACK && !settled) {
            // Body: acknowledge flags, return code (0 = accepted).
            if (p.body[1] !== 0) {
              fail(`The relay server refused the connection (code ${p.body[1]})`);
              return;
            }
            settled = true;
            clearTimeout(timer);
            c.ping = setInterval(() => c.send(packet(MQTT_PINGREQ, 0, [])), (keepAliveS * 1000) / 2);
            resolve(c);
          } else if (p.type === MQTT_PUBLISH) {
            const { topic, payload } = parsePublish(p);
            handlers.onMessage(topic, payload);
          }
        }
      });
    });
  }

  subscribe(topic: string): void {
    const id = this.nextId;
    this.nextId = (this.nextId % 0xffff) + 1;
    this.send(subscribePacket(id, topic));
  }

  publish(topic: string, payload: Bytes): void {
    this.send(publishPacket(topic, payload));
  }

  close(): void {
    if (this.ws.readyState === WebSocket.OPEN) this.ws.send(packet(MQTT_DISCONNECT, 0, []));
    this.ws.close();
    this.shutdown(null);
  }

  private send(p: Bytes): void {
    if (this.ws.readyState === WebSocket.OPEN) this.ws.send(p);
  }

  private shutdown(reason: string | null): void {
    if (this.closed) return;
    this.closed = true;
    if (this.ping !== null) clearInterval(this.ping);
    if (reason) this.handlers.onClose(reason);
  }
}
