import { describe, expect, it } from 'vitest';
import { decodeSdp, encodeSdp, offerFromHash, parseRemoteMessage, senderLink } from './remote-code';

const SDP = [
  'v=0',
  'o=- 4611731400430051336 2 IN IP4 127.0.0.1',
  's=-',
  't=0 0',
  'a=group:BUNDLE 0',
  'm=application 9 UDP/DTLS/SCTP webrtc-datachannel',
  'c=IN IP4 0.0.0.0',
  'a=candidate:1 1 udp 2122260223 192.168.0.10 50000 typ host',
  'a=candidate:2 1 udp 1686052607 203.0.113.5 50000 typ srflx raddr 192.168.0.10 rport 50000',
  'a=ice-ufrag:abcd',
  'a=ice-pwd:0123456789abcdefghijklmn',
  'a=fingerprint:sha-256 AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99',
  'a=setup:actpass',
  'a=mid:0',
  'a=sctp-port:5000',
  '',
].join('\r\n');

describe('remote GPS codes', () => {
  it('round-trips an SDP and keeps it shorter than the text', () => {
    const code = encodeSdp('offer', SDP);
    expect(code.startsWith('O')).toBe(true);
    expect(code).toMatch(/^[A-Za-z0-9_-]+$/);
    expect(code.length).toBeLessThan(SDP.length);
    expect(decodeSdp('offer', code)).toBe(SDP);
    // Line breaks a chat app inserted are ignored.
    expect(decodeSdp('offer', `${code.slice(0, 20)}\n ${code.slice(20)}`)).toBe(SDP);
  });

  it('tells which code it got and rejects damaged ones', () => {
    const answer = encodeSdp('answer', SDP);
    expect(() => decodeSdp('offer', answer)).toThrow(/answer code/);
    expect(() => decodeSdp('answer', encodeSdp('offer', SDP))).toThrow(/connection link/);
    expect(() => decodeSdp('answer', answer.slice(0, 30))).toThrow(/damaged/);
    expect(() => decodeSdp('answer', '  ')).toThrow(/empty/);
    expect(() => decodeSdp('answer', 'hello')).toThrow(/not a GPS link code/);
  });

  it('puts the offer in the page hash', () => {
    const link = senderLink('https://example.test/app/?x=1#old', 'Oabc_-');
    expect(link).toBe('https://example.test/app/?x=1#gps-send=Oabc_-');
    expect(offerFromHash(new URL(link).hash)).toBe('Oabc_-');
    expect(offerFromHash('#other')).toBeNull();
    expect(offerFromHash('')).toBeNull();
  });

  it('checks channel messages', () => {
    const fix = { time: 1, lat: 37.5, lon: 127, alt: null, speed: 3, heading: 90, accuracy: 5 };
    expect(parseRemoteMessage(JSON.stringify({ t: 'fix', fix }))).toEqual({ t: 'fix', fix });
    const odd = parseRemoteMessage(JSON.stringify({ t: 'fix', fix: { lat: 1, lon: 2, speed: 'fast', extra: 1 } }));
    expect(odd?.t === 'fix' && [odd.fix.speed, odd.fix.alt, 'extra' in odd.fix]).toEqual([null, null, false]);
    expect(parseRemoteMessage(JSON.stringify({ t: 'fix', fix: { lat: 91, lon: 0 } }))).toBeNull();
    expect(parseRemoteMessage(JSON.stringify({ t: 'nofix', reason: 'denied' }))).toEqual({ t: 'nofix', reason: 'denied' });
    expect(parseRemoteMessage('not json')).toBeNull();
    expect(parseRemoteMessage('[1]')).toBeNull();
  });
});
