import { describe, expect, it } from 'vitest';
import { PAIR_TOPIC_ROOT } from './constants';
import {
  importPairKey,
  newPairing,
  openMessage,
  pairingCode,
  pairTopic,
  parsePairingCode,
  parsePairMessage,
  sealMessage,
} from './pairing';
import { codeFromHash, senderLink } from './remote-code';

describe('pairing codes', () => {
  it('round-trips through the sender link', () => {
    const p = newPairing();
    const code = pairingCode(p);
    expect(code[0]).toBe('P');
    const back = parsePairingCode(codeFromHash(new URL(senderLink('https://x.test/app/', code)).hash)!);
    expect(back).toEqual(p);
  });

  it('rejects offer codes and damaged codes', () => {
    expect(parsePairingCode('Oabc')).toBeNull();
    expect(parsePairingCode('Pabc')).toBeNull();
    expect(parsePairingCode('')).toBeNull();
  });

  it('gives each side its own topic in the room', () => {
    const room = new Uint8Array(16).fill(0xab);
    expect(pairTopic(room, 'emu')).toBe(`${PAIR_TOPIC_ROOT}/${'ab'.repeat(16)}/emu`);
    expect(pairTopic(room, 'phone')).toBe(`${PAIR_TOPIC_ROOT}/${'ab'.repeat(16)}/phone`);
  });
});

describe('pairing messages', () => {
  it('seals and opens with the room key only', async () => {
    const key = await importPairKey(newPairing().key);
    const other = await importPairKey(newPairing().key);
    const sealed = await sealMessage(key, { t: 'offer', code: 'O123' });
    expect(await openMessage(key, sealed)).toEqual({ t: 'offer', code: 'O123' });
    expect(await openMessage(other, sealed)).toBeNull();
    sealed[sealed.length - 1] ^= 1;
    expect(await openMessage(key, sealed)).toBeNull();
    expect(await openMessage(key, new Uint8Array(4))).toBeNull();
  });

  it('accepts only known messages', () => {
    expect(parsePairMessage('{"t":"hello"}')).toEqual({ t: 'hello' });
    expect(parsePairMessage('{"t":"answer","code":"A1"}')).toEqual({ t: 'answer', code: 'A1' });
    expect(parsePairMessage('{"t":"answer"}')).toBeNull();
    expect(parsePairMessage('{"t":"x"}')).toBeNull();
    expect(parsePairMessage('nope')).toBeNull();
  });
});
