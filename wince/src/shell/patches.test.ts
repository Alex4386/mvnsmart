import { describe, expect, it } from 'vitest';
import { normalizeHex, patchPlace, validatePatchList, validatePatches } from './patches';
import { parseProfile, parseProfileScript, profileFromSettings, settingsFromProfile } from './profiles';
import { DEFAULT_SETTINGS, toEmulatorConfig } from './settings';

describe('binary patches', () => {
  it('normalizes hex strings and byte arrays', () => {
    expect(normalizeHex('1E FF-2f:E1')).toBe('1eff2fe1');
    expect(normalizeHex([0x1e, 255])).toBe('1eff');
    expect(normalizeHex(Uint8Array.from([1, 2]))).toBe('0102');
    expect(normalizeHex('abc')).toBeNull();
    expect(normalizeHex('zz')).toBeNull();
    expect(normalizeHex([])).toBeNull();
    expect(normalizeHex([256])).toBeNull();
  });

  it('validates entries and keeps the module file name only', () => {
    const v = validatePatchList([
      { name: 'skip', module: '\\Storage Card\\Bin\\Engine.dll', addr: '0x1001A2B0', expect: '04 e0 2d e5', bytes: '1e ff 2f e1' },
      { module: 'app.exe', rva: 4096, bytes: [0] },
    ]);
    expect(v).toEqual({
      ok: true,
      patches: [
        { name: 'skip', module: 'Engine.dll', addr: 0x1001a2b0, expect: '04e02de5', bytes: '1eff2fe1' },
        { module: 'app.exe', rva: 4096, bytes: '00' },
      ],
    });
    if (v.ok) expect(v.patches.map(patchPlace)).toEqual(['Engine.dll @0x1001A2B0', 'app.exe+0x1000']);
  });

  it('rejects incomplete or inconsistent patches', () => {
    const errs = (p: unknown) => {
      const v = validatePatchList([p]);
      return v.ok ? [] : v.errors;
    };
    expect(errs({ rva: 1, bytes: '00' })[0]).toMatch(/module/);
    expect(errs({ module: 'a.dll', bytes: '00' })[0]).toMatch(/one of "rva" or "addr"/);
    expect(errs({ module: 'a.dll', rva: 1, addr: 2, bytes: '00' })[0]).toMatch(/one of/);
    expect(errs({ module: 'a.dll', rva: '0x1g', bytes: '00' })[0]).toMatch(/32-bit/);
    expect(errs({ module: 'a.dll', rva: 1, bytes: '0' })[0]).toMatch(/"bytes"/);
    expect(errs({ module: 'a.dll', rva: 1, bytes: '0011', expect: '00' })[0]).toMatch(/length/);
    expect(validatePatches('{').ok).toBe(false);
    expect(validatePatches('{}').ok).toBe(false);
  });

  it('travels from a profile through the settings into the emulator config and back', () => {
    const r = parseProfile(JSON.stringify({ patches: [{ module: 'a.dll', rva: '0x10', bytes: 'ff' }] }));
    expect(r.ok).toBe(true);
    if (!r.ok) return;
    const s = { ...DEFAULT_SETTINGS, ...settingsFromProfile(r.profile) };
    expect(toEmulatorConfig(s).patches).toEqual([{ module: 'a.dll', rva: 16, bytes: 'ff' }]);
    expect(profileFromSettings(s, {}).patches).toEqual([{ module: 'a.dll', rva: 16, bytes: 'ff' }]);
    // A profile without patches clears them, like the other device fields.
    const cleared = { ...s, ...settingsFromProfile({}) };
    expect(toEmulatorConfig(cleared).patches).toBeUndefined();
    expect(parseProfile(JSON.stringify({ patches: [{ module: 'a.dll' }] })).ok).toBe(false);
  });

  it('a profile script can compute patches and give the bytes as a Uint8Array', async () => {
    const r = await parseProfileScript(`
      const nop = (n) => new Uint8Array(n * 4).map((_, i) => [0x00, 0x00, 0xa0, 0xe1][i % 4]);
      export default () => ({ patches: [{ name: 'nops', module: 'engine.dll', rva: 0x2000, bytes: nop(2) }] });
    `);
    expect(r.ok && r.profile.patches).toEqual([{ name: 'nops', module: 'engine.dll', rva: 0x2000, bytes: '0000a0e10000a0e1' }]);
  });
});
