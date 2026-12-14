import { describe, expect, it } from 'vitest';
import { parseProfile, profileFileName, profileFromSettings, settingsFromProfile, upsertProfile, withoutUrl } from './profiles';
import { DEFAULT_SETTINGS, toEmulatorConfig } from './settings';

describe('device profiles', () => {
  it('reads a runner profile (dword strings, byte arrays, gpsPorts, hostDir)', () => {
    const r = parseProfile(
      JSON.stringify({
        name: ' Test device ',
        screenWidth: 480,
        screenHeight: 272,
        registrySeed: [
          { key: 'HKEY_LOCAL_MACHINE\\SOFTWARE\\Vendor', value: 'Id', type: 'REG_DWORD', data: '0x10' },
          { key: 'HKEY_LOCAL_MACHINE\\SOFTWARE\\Vendor', value: 'Bin', type: 'REG_BINARY', data: [1, 255] },
        ],
        gpsPorts: ['com2'],
        mounts: [{ cePath: '\\Storage Card\\', hostDir: 'card' }, { cePath: '\\SDMMC', url: 'https://example.com/a.zip' }],
        autorun: { exe: '\\Storage Card\\App.exe' },
        unknownKey: 1,
      }),
    );
    expect(r.ok).toBe(true);
    if (!r.ok) return;
    expect(r.profile.name).toBe('Test device');
    expect(r.profile.registrySeed?.map((e) => e.data)).toEqual([16, '01ff']);
    expect(r.profile.gpsOutputs).toEqual([{ device: 'COM2:', protocol: 'nmea' }]);
    expect(r.profile.mounts).toEqual([
      { cePath: '\\Storage Card', hostDir: 'card' },
      { cePath: '\\SDMMC', url: 'https://example.com/a.zip' },
    ]);
    expect(r.profile.autorun).toEqual({ exe: '\\Storage Card\\App.exe', args: '' });
  });

  it('rejects bad profiles with a reason', () => {
    expect(parseProfile('[]').ok).toBe(false);
    expect(parseProfile('{"screenWidth":480}').ok).toBe(false);
    expect(parseProfile('{"mounts":[{"cePath":"Storage"}]}').ok).toBe(false);
    expect(parseProfile('{"mounts":[{"cePath":"\\\\A"},{"cePath":"\\\\a"}]}').ok).toBe(false);
    expect(parseProfile('{"mounts":[{"cePath":"\\\\A","url":"file:///x"}]}').ok).toBe(false);
    expect(parseProfile('{"gpsOutputs":[{"device":"nope"}]}').ok).toBe(false);
    expect(parseProfile('{"gpsOutputs":[{"device":"COM1:","protocol":"garmin"}]}').ok).toBe(false);
    expect(parseProfile('{"autorun":{"exe":""}}').ok).toBe(false);
    const bad = parseProfile('{"registrySeed":[{"key":"HKLM\\\\X","type":"REG_SZ","data":"x"}]}');
    expect(bad.ok ? '' : bad.error).toMatch(/registrySeed/);
  });

  it('round-trips through the settings', () => {
    const s = { ...DEFAULT_SETTINGS, resolution: 'wqvga', gpsApi: true, oemInfo: 'Model X', gpsOutputs: [{ device: 'GPD0:', protocol: 'ubx' as const }] };
    const p = profileFromSettings(s, { name: 'X', mounts: [{ cePath: '\\Storage Card' }], autorun: { exe: '\\a.exe', args: '-v' } });
    const again = parseProfile(JSON.stringify(p));
    expect(again.ok && again.profile).toEqual(p);
    const back = { ...DEFAULT_SETTINGS, ...settingsFromProfile(p) };
    expect(toEmulatorConfig(back)).toEqual(toEmulatorConfig(s));
    expect(toEmulatorConfig(s).oemInfo).toBe('Model X');
    expect(toEmulatorConfig(DEFAULT_SETTINGS).oemInfo).toBeUndefined();
    expect(parseProfile('{"oemInfo":3}').ok).toBe(false);
  });

  it('resets device fields a profile leaves out, keeps the GPS setup, and maps odd sizes to custom', () => {
    const patch = settingsFromProfile({ screenWidth: 400, screenHeight: 234 });
    expect(patch).toMatchObject({ resolution: 'custom', customWidth: 400, customHeight: 234, registrySeedText: '[]' });
    expect('traceApi' in patch).toBe(false);
    // No GPS in the profile: the ports configured now stay (clearing them silenced the program's GPS).
    expect('gpsOutputs' in patch).toBe(false);
    expect('gpsApi' in patch).toBe(false);
    expect(settingsFromProfile({ gpsOutputs: [], gpsApi: false })).toMatchObject({ gpsOutputs: [], gpsApi: false });
  });

  it('replaces a saved profile with the same name', () => {
    const a = upsertProfile([], 'Car', { screenWidth: 480, screenHeight: 272 }, 1);
    const b = upsertProfile(a.list, 'car', { screenWidth: 800, screenHeight: 480 }, 2);
    expect(b.list).toHaveLength(1);
    expect(b.saved.id).toBe(a.saved.id);
    expect(b.list[0].profile.screenWidth).toBe(800);
    expect(profileFileName('My car / 2')).toBe('My-car-2.wince-profile.json');
    expect(profileFileName(undefined)).toBe('wince-profile.json');
  });

  it('drops only the archive URL from a mount, so applying asks for it', () => {
    const m = withoutUrl({ cePath: '\\Storage Card', hostDir: 'card', url: 'https://example.com/card.zip' });
    expect(m).toEqual({ cePath: '\\Storage Card', hostDir: 'card' });
    const r = parseProfile(JSON.stringify({ name: 'x', mounts: [m] }));
    expect(r.ok && r.profile.mounts).toEqual([{ cePath: '\\Storage Card', hostDir: 'card' }]);
  });
});
