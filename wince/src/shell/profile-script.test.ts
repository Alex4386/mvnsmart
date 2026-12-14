import { describe, expect, it } from 'vitest';
import { HostDllSet, type GuestAccess } from '../host/host-dlls';
import { parseProfile, parseProfileFile, parseProfileScript, parseProfileText, profileFromSettings, settingsFromProfile } from './profiles';
import { DEFAULT_SETTINGS, toEmulatorConfig } from './settings';

const SCRIPT = `
let opens = 0;
const ID = 'ABC';
export default {
  name: 'Script device',
  screenWidth: 480,
  screenHeight: 272,
  mounts: [{ cePath: '\\\\Storage Card' }],
  hostDlls: [
    { name: 'oemdev.dll', exports: {
      OEM_Open() { return ++opens; },
      OEM_IOControl(ctx, h, code, inBuf, inLen, out) { ctx.mem.writeWString(out, ID); return 1; },
      OEM_Text: '(ctx) => 9',
    } },
  ],
};
`;

const mem = (): GuestAccess & { b: Uint8Array } => {
  const b = new Uint8Array(64);
  return { b, read: (a, n) => b.slice(a, a + n), write: (a, d) => (b.set(d, a), true) };
};
const args = (...w: number[]) => Uint32Array.from([...w, 0, 0, 0, 0, 0, 0, 0, 0].slice(0, 8));

describe('profile scripts', () => {
  it('reads the plain fields and keeps the source', async () => {
    const r = await parseProfileScript(SCRIPT);
    expect(r.ok).toBe(true);
    if (!r.ok) return;
    expect(r.profile).toMatchObject({ name: 'Script device', screenWidth: 480, screenHeight: 272, mounts: [{ cePath: '\\Storage Card' }] });
    expect(r.profile.hostDlls).toBeUndefined();
    expect(r.profile.script).toBe(SCRIPT);
    // Saved/exported as JSON with the source, and back.
    const s = { ...DEFAULT_SETTINGS, ...settingsFromProfile(r.profile) };
    expect(toEmulatorConfig(s).profileScript).toBe(SCRIPT);
    const again = parseProfile(JSON.stringify(profileFromSettings(s, {})));
    expect(again.ok && again.profile.script).toBe(SCRIPT);
    expect(settingsFromProfile({}).profileScript).toBe('');
  });

  it('accepts a function default export and rejects non-profiles', async () => {
    const r = await parseProfileFile('x.wince-profile.js', 'export default async () => ({ screenWidth: 320, screenHeight: 240 })');
    expect(r.ok && r.profile.screenWidth).toBe(320);
    expect((await parseProfileScript('export default 5')).ok).toBe(false);
    expect((await parseProfileScript('throw new Error("boom")')).ok).toBe(false);
    expect((await parseProfileScript('export default { screenWidth: 1 }')).ok).toBe(false);
    expect((await parseProfileFile('p.json', '{"screenWidth":320,"screenHeight":240}')).ok).toBe(true);
  });

  it('reads pasted text as JSON or as a script', async () => {
    const j = await parseProfileText('  {"name":"J","screenWidth":320,"screenHeight":240}');
    expect(j.ok && [j.profile.name, j.profile.script]).toEqual(['J', undefined]);
    const js = await parseProfileText('export default { name: "S", screenWidth: 480, screenHeight: 272 };');
    expect(js.ok && [js.profile.name, js.profile.screenHeight, typeof js.profile.script]).toEqual(['S', 272, 'string']);
    expect((await parseProfileText('   ')).ok).toBe(false);
    expect((await parseProfileText('{ not json')).ok).toBe(false);
  });

  it('gives the worker real functions with module state', async () => {
    const logs: string[] = [];
    const set = await HostDllSet.create(
      { hostDlls: [{ name: 'oemdev.dll', exports: { Old: '() => 1' } }, { name: 'img.dll', image: 'TVo=' }], profileScript: SCRIPT },
      (_l, t) => logs.push(t),
    );
    expect(logs).toEqual([]);
    expect(set.config).toEqual([
      { name: 'img.dll', image: 'TVo=' },
      { name: 'oemdev.dll', exports: ['OEM_Open', 'OEM_IOControl', 'OEM_Text'] },
    ]);
    const m = mem();
    expect(set.call('oemdev.dll', 'OEM_Open', args(), m)).toEqual({ ret: 1 });
    expect(set.call('oemdev.dll', 'OEM_Open', args(), m)).toEqual({ ret: 2 });
    expect(set.call('oemdev.dll', 'OEM_IOControl', args(0, 0, 0, 0, 8), m)).toEqual({ ret: 1 });
    expect(new TextDecoder('utf-16le').decode(m.b.subarray(8, 14))).toBe('ABC');
    expect(set.call('oemdev.dll', 'OEM_Text', args(), m)).toEqual({ ret: 9 });
    expect(set.call('oemdev.dll', 'Old', args(), m)).toBeNull();
  });

  it('logs a broken script and keeps the config entries', async () => {
    const logs: string[] = [];
    const set = await HostDllSet.create({ hostDlls: [{ name: 'a.dll', exports: { A: '() => 1' } }], profileScript: 'export default {' }, (_l, t) => logs.push(t));
    expect(set.config).toEqual([{ name: 'a.dll', exports: ['A'] }]);
    expect(logs[0]).toMatch(/^profile script:/);
  });
});
