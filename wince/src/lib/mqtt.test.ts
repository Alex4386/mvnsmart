import { describe, expect, it } from 'vitest';
import {
  connectPacket,
  MQTT_CONNACK,
  MQTT_PUBLISH,
  parsePublish,
  publishPacket,
  splitPackets,
  subscribePacket,
} from './mqtt';

const bytes = (...b: number[]) => new Uint8Array(b);

describe('MQTT packets', () => {
  it('encodes CONNECT (spec 3.1: protocol name, level 4, clean session, keep-alive, client id)', () => {
    expect(Array.from(connectPacket('ab', 60))).toEqual([
      0x10, 14, 0, 4, 0x4d, 0x51, 0x54, 0x54, 4, 0x02, 0, 60, 0, 2, 0x61, 0x62,
    ]);
  });

  it('encodes SUBSCRIBE with the reserved flags and QoS 0', () => {
    expect(Array.from(subscribePacket(1, 't'))).toEqual([0x82, 6, 0, 1, 0, 1, 0x74, 0]);
  });

  it('encodes a two-byte remaining length (spec 2.2.3: 321 = 0xC1 0x02)', () => {
    const p = publishPacket('t', new Uint8Array(318));
    expect(Array.from(p.slice(0, 3))).toEqual([0x30, 0xc1, 0x02]);
    expect(p.length).toBe(3 + 321);
  });

  it('splits a stream into packets and keeps an incomplete tail', () => {
    const pub = publishPacket('a/b', bytes(1, 2, 3));
    const connack = bytes(0x20, 2, 0, 0);
    const stream = new Uint8Array([...connack, ...pub, 0x30, 9, 0]);
    const { packets, rest } = splitPackets(stream);
    expect(packets.map((p) => p.type)).toEqual([MQTT_CONNACK, MQTT_PUBLISH]);
    expect(Array.from(rest)).toEqual([0x30, 9, 0]);
    const m = parsePublish(packets[1]);
    expect(m.topic).toBe('a/b');
    expect(Array.from(m.payload)).toEqual([1, 2, 3]);
  });

  it('waits for the rest of a length field split across chunks', () => {
    const p = publishPacket('t', new Uint8Array(200));
    expect(splitPackets(p.slice(0, 2)).packets).toEqual([]);
    expect(splitPackets(p).packets).toHaveLength(1);
  });

  it('skips the packet id of a QoS 1 PUBLISH', () => {
    const body = bytes(0, 1, 0x74, 0, 7, 9);
    expect(Array.from(parsePublish({ type: MQTT_PUBLISH, flags: 0b0010, body }).payload)).toEqual([9]);
  });
});
