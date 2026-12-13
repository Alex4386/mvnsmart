import { describe, expect, it } from 'vitest';
import { volumeToGain } from './audio';
import { VK_A, VK_BACK, VK_F1, VK_NUMPAD0, VK_RETURN } from './constants';
import { mapKey, vkFromCode } from './keymap';
import { LogStore } from './log-store';
import { ceJoin, ceParent, dirsFromFiles, nextMountPath, splitCommandLine, stripTopFolder, topFolder } from './mount-paths';
import { clockText, formatRegisters, mapPointer, zoomScale } from './screen';
import { DEFAULT_SETTINGS, sanitizeSettings, toEmulatorConfig, validateRegistrySeed } from './settings';

describe('screen geometry', () => {
  it('computes integer zoom and fit', () => {
    expect(zoomScale('2', 480, 272, 100, 100)).toBe(2);
    expect(zoomScale('fit', 480, 272, 1500, 900)).toBe(3);
    expect(zoomScale('fit', 480, 272, 960, 2000)).toBe(2);
    expect(zoomScale('fit', 480, 272, 240, 1000)).toBe(0.5);
    expect(zoomScale('fill', 480, 272, 1200, 2000)).toBe(2.5);
    expect(zoomScale('fill', 480, 272, 2000, 680)).toBe(2.5);
  });

  it('maps pointer positions to clamped guest pixels', () => {
    const rect = { left: 10, top: 20, width: 960, height: 544 };
    expect(mapPointer(10, 20, rect, 480, 272)).toEqual({ x: 0, y: 0 });
    expect(mapPointer(10 + 961, 20 + 543, rect, 480, 272)).toEqual({ x: 479, y: 271 });
    expect(mapPointer(10 + 201, 20 + 101, rect, 480, 272)).toEqual({ x: 100, y: 50 });
    expect(mapPointer(-50, -50, rect, 480, 272)).toEqual({ x: 0, y: 0 });
  });

  it('formats the clock and registers', () => {
    expect(clockText(new Date(2024, 0, 1, 7, 5))).toBe('07:05');
    const regs = formatRegisters(Array.from({ length: 17 }, (_, i) => i));
    expect(regs[13]).toBe('sp   = 0x0000000d');
    expect(regs[15]).toBe('pc   = 0x0000000f');
    expect(regs[16]).toBe('cpsr = 0x00000010');
  });
});

describe('mount paths', () => {
  it('assigns storage cards in order', () => {
    expect(nextMountPath([])).toBe('\\Storage Card');
    expect(nextMountPath(['\\storage card'])).toBe('\\Storage Card2');
    expect(nextMountPath(['\\Storage Card', '\\Storage Card2'])).toBe('\\Storage Card3');
  });

  it('strips the picked folder from webkitRelativePath', () => {
    expect(stripTopFolder('App/Bin/a.exe')).toBe('Bin/a.exe');
    expect(topFolder('App/Bin/a.exe')).toBe('App');
    expect(dirsFromFiles(['Bin/a.exe', 'Data/Map/x.dat'])).toEqual(['Bin', 'Data', 'Data/Map']);
  });

  it('joins CE paths and splits command lines', () => {
    expect(ceJoin('\\', 'Windows')).toBe('\\Windows');
    expect(ceJoin('\\Storage Card', 'Bin')).toBe('\\Storage Card\\Bin');
    expect(ceParent('\\Storage Card\\Bin')).toBe('\\Storage Card');
    expect(ceParent('\\Storage Card')).toBe('\\');
    expect(splitCommandLine('\\Storage Card\\Bin\\App.exe -x 1')).toEqual({ exe: '\\Storage Card\\Bin\\App.exe', args: '-x 1' });
    expect(splitCommandLine('"\\A B\\c.exe" arg')).toEqual({ exe: '\\A B\\c.exe', args: 'arg' });
  });
});

describe('keyboard map', () => {
  it('maps codes to VKs and chars', () => {
    expect(vkFromCode('KeyA')).toBe(VK_A);
    expect(vkFromCode('Numpad0')).toBe(VK_NUMPAD0);
    expect(vkFromCode('F1')).toBe(VK_F1);
    expect(vkFromCode('MetaLeft')).toBeNull();
    expect(mapKey({ code: 'KeyA', key: 'A' })).toEqual({ vk: VK_A, char: 'A' });
    expect(mapKey({ code: 'KeyA', key: 'a', ctrlKey: true })).toEqual({ vk: VK_A });
    expect(mapKey({ code: 'Enter', key: 'Enter' })).toEqual({ vk: VK_RETURN, char: '\r' });
    expect(mapKey({ code: 'Backspace', key: 'Backspace' })).toEqual({ vk: VK_BACK, char: '\b' });
  });
});

describe('settings', () => {
  it('validates registry seeds', () => {
    expect(validateRegistrySeed('[]')).toEqual({ ok: true, entries: [] });
    const ok = validateRegistrySeed('[{"key":"HKEY_LOCAL_MACHINE\\\\SOFTWARE\\\\X","value":"v","type":"REG_BINARY","data":"0a 1B"}]');
    expect(ok).toEqual({ ok: true, entries: [{ key: 'HKEY_LOCAL_MACHINE\\SOFTWARE\\X', value: 'v', type: 'REG_BINARY', data: '0a1B' }] });
    expect(validateRegistrySeed('{').ok).toBe(false);
    expect(validateRegistrySeed('[{"key":"HKLM\\\\X","type":"REG_SZ","data":"x"}]').ok).toBe(false);
    expect(validateRegistrySeed('[{"key":"HKEY_CURRENT_USER\\\\X","type":"REG_DWORD","data":1.5}]').ok).toBe(false);
  });

  it('builds the emulator config and sanitizes stored settings', () => {
    expect(toEmulatorConfig(DEFAULT_SETTINGS)).toEqual({
      screenWidth: 320,
      screenHeight: 240,
      registrySeed: [],
      gpsOutputs: [],
      gpsApi: false,
      traceApi: false,
    });
    const s = sanitizeSettings({ zoom: '7', resolution: 'custom', customWidth: 99999, customHeight: 300, gpsPorts: ['COM2:', 'bad'], traceApi: 'yes' });
    expect(s.zoom).toBe(DEFAULT_SETTINGS.zoom);
    expect(s.gpsOutputs).toEqual([{ device: 'COM2:', protocol: 'nmea' }]);
    expect(s.traceApi).toBe(false);
    expect(toEmulatorConfig(s).screenWidth).toBe(2048);
  });
});

describe('audio and logs', () => {
  it('uses the louder channel of the CE volume', () => {
    expect(volumeToGain(0xffff0000)).toBe(1);
    expect(volumeToGain(0x00008000)).toBeCloseTo(0x8000 / 0xffff);
    expect(volumeToGain(0)).toBe(0);
  });

  it('caps and filters log lines', () => {
    const store = new LogStore(3);
    for (let i = 0; i < 5; i++) store.add(i % 2 ? 'warn' : 'info', i < 3 ? 'a' : 'b', `line ${i}`);
    expect(store.all().map((l) => l.text)).toEqual(['line 2', 'line 3', 'line 4']);
    expect(store.filter({ levels: new Set(['warn']), sources: new Set(), search: '' }).map((l) => l.text)).toEqual(['line 3']);
    expect(store.filter({ levels: new Set(['info', 'warn']), sources: new Set(['b']), search: '4' }).map((l) => l.text)).toEqual(['line 4']);
  });
});
