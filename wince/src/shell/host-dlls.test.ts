import { describe, expect, it } from 'vitest';
import { hostDllFromFile, validateHostDlls } from './host-dlls';
import { parseProfile, profileFromSettings, settingsFromProfile } from './profiles';
import { DEFAULT_SETTINGS, toEmulatorConfig } from './settings';

const JS = { name: 'OemDev', data: { id: 'x' }, exports: { OEM_Init: '() => 1' } };

describe('host DLL settings', () => {
  it('validates and normalizes entries', () => {
    const v = validateHostDlls(JSON.stringify([JS, { name: 'b.dll', exports: ['A'] }, { name: 'img.dll', image: 'TVqQ' }]));
    expect(v).toEqual({
      ok: true,
      dlls: [
        { name: 'oemdev.dll', data: { id: 'x' }, exports: { OEM_Init: '() => 1' } },
        { name: 'b.dll', exports: { A: '' } },
        { name: 'img.dll', image: 'TVqQ' },
      ],
    });
    for (const bad of [
      '{}',
      '[{"name":"a\\\\b.dll","exports":{}}]',
      '[{"name":"a","exports":{}},{"name":"A.DLL","exports":{}}]',
      '[{"name":"a","image":"AAAA"}]',
      '[{"name":"a","wasm":"TVqQ"}]',
      '[{"name":"a","image":"TVqQ","exports":{}}]',
      '[{"name":"a","exports":{"f":1}}]',
    ]) {
      expect(validateHostDlls(bad).ok, bad).toBe(false);
    }
  });

  it('turns picked files into entries', () => {
    expect(hostDllFromFile('C:/x/OEM.DLL', Uint8Array.of(0x4d, 0x5a, 0x90))).toEqual({ name: 'oem.dll', image: 'TVqQ' });
    expect(hostDllFromFile('oem.wasm', Uint8Array.of(0, 0x61, 0x73, 0x6d, 1, 0, 0, 0))).toEqual({ name: 'oem.dll', wasm: 'AGFzbQEAAAA=' });
    expect(typeof hostDllFromFile('a.txt', Uint8Array.of(1, 2))).toBe('string');
  });

  it('goes from settings to the config and through profiles', () => {
    const s = { ...DEFAULT_SETTINGS, hostDllsText: JSON.stringify([JS]) };
    expect(toEmulatorConfig(s).hostDlls).toEqual([{ name: 'oemdev.dll', data: { id: 'x' }, exports: { OEM_Init: '() => 1' } }]);
    expect(toEmulatorConfig({ ...s, hostDllsText: '[bad' }).hostDlls).toBeUndefined();
    expect(toEmulatorConfig(DEFAULT_SETTINGS).hostDlls).toBeUndefined();
    const p = profileFromSettings(s, {});
    const r = parseProfile(JSON.stringify(p));
    expect(r.ok && r.profile.hostDlls).toEqual(p.hostDlls);
    expect(JSON.parse(settingsFromProfile(p).hostDllsText!)).toEqual(p.hostDlls);
    // A profile without host DLLs clears them.
    expect(settingsFromProfile({}).hostDllsText).toBe('[]');
    expect(parseProfile('{"hostDlls":[{"name":"a"}]}').ok).toBe(false);
  });
});
