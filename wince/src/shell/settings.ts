/** Shell settings: defaults, validation, conversion to EmulatorConfig and localStorage persistence. */
import type { EmulatorConfig, GpsOutput, RegistrySeedEntry } from '../shared/protocol';
import type { GpsMode } from '../gps/controller';
import { SEOUL_CITY_HALL } from '../gps/constants';
import {
  COM_PORTS,
  GPS_PROTOCOLS,
  NMEA_SENTENCES,
  MAX_SCREEN_DIM,
  MIN_SCREEN_DIM,
  REG_TYPES,
  REGISTRY_HIVES,
  RESOLUTION_CUSTOM,
  RESOLUTION_PRESETS,
  SETTINGS_STORAGE_KEY,
  U32_MAX,
  ZOOM_OPTIONS,
  type ZoomOption,
} from './constants';
import { validateHostDlls } from './host-dlls';
import { validatePatches } from './patches';

export interface ShellSettings {
  /** A RESOLUTION_PRESETS id or RESOLUTION_CUSTOM. */
  resolution: string;
  customWidth: number;
  customHeight: number;
  /** Serial devices that carry GPS data. Empty = every COMn: port carries NMEA. */
  gpsOutputs: GpsOutput[];
  /** Provide gpsapi.dll (GPS Intermediate Driver). */
  gpsApi: boolean;
  /** Raw JSON text of a RegistrySeedEntry[] (kept as typed so invalid drafts are not lost). */
  registrySeedText: string;
  /** Raw JSON text of a HostDllSpec[] (kept as typed so invalid drafts are not lost). */
  hostDllsText: string;
  /** Source of the applied profile script (its host DLLs run in the worker); "" = none. */
  profileScript: string;
  /** Raw JSON text of a BinaryPatch[] (kept as typed so invalid drafts are not lost). */
  patchesText: string;
  /** SPI_GETOEMINFO string; "" = the emulator's default. */
  oemInfo: string;
  traceApi: boolean;
  zoom: ZoomOption;
  gpsMode: GpsMode;
  simLat: number;
  simLon: number;
  waypointsText: string;
  speedKmh: number;
  loopRoute: boolean;
  /**
   * Archives at a URL (zip, 7z): read them on demand with HTTP Range requests (true), or download the whole archive
   * into a Blob first and mount it like a local file (false).
   */
  streamArchives: boolean;
}

export const DEFAULT_SETTINGS: ShellSettings = {
  resolution: RESOLUTION_PRESETS[0].id,
  customWidth: RESOLUTION_PRESETS[0].width,
  customHeight: RESOLUTION_PRESETS[0].height,
  gpsOutputs: [],
  gpsApi: false,
  registrySeedText: '[]',
  hostDllsText: '[]',
  profileScript: '',
  patchesText: '[]',
  oemInfo: '',
  traceApi: false,
  zoom: 'fit',
  gpsMode: 'off',
  simLat: SEOUL_CITY_HALL.lat,
  simLon: SEOUL_CITY_HALL.lon,
  // City Hall → Gwanghwamun → Jongno 1-ga → back to City Hall.
  waypointsText: '37.5663, 126.9779\n37.5710, 126.9769\n37.5702, 126.9831\n37.5663, 126.9779',
  speedKmh: 40,
  loopRoute: true,
  streamArchives: true,
};

export function resolveResolution(s: ShellSettings): { width: number; height: number } {
  const p = RESOLUTION_PRESETS.find((r) => r.id === s.resolution);
  if (p) return { width: p.width, height: p.height };
  return { width: clampDim(s.customWidth), height: clampDim(s.customHeight) };
}

export function clampDim(n: number): number {
  if (!Number.isFinite(n)) return MIN_SCREEN_DIM;
  return Math.min(MAX_SCREEN_DIM, Math.max(MIN_SCREEN_DIM, Math.round(n)));
}

export type SeedValidation = { ok: true; entries: RegistrySeedEntry[] } | { ok: false; errors: string[] };

const HEX_RE = /^(?:[0-9a-fA-F]{2})*$/;

/** Validates the registry seed editor text: a JSON array of RegistrySeedEntry. */
export function validateRegistrySeed(text: string): SeedValidation {
  let raw: unknown;
  try {
    raw = JSON.parse(text.trim() === '' ? '[]' : text);
  } catch (e) {
    return { ok: false, errors: [`Invalid JSON: ${(e as Error).message}`] };
  }
  if (!Array.isArray(raw)) return { ok: false, errors: ['Expected a JSON array of entries'] };
  const errors: string[] = [];
  const entries: RegistrySeedEntry[] = [];
  raw.forEach((item: unknown, i) => {
    const at = `Entry ${i + 1}`;
    if (typeof item !== 'object' || item === null || Array.isArray(item)) {
      errors.push(`${at}: expected an object`);
      return;
    }
    const o = item as Record<string, unknown>;
    const key = o.key;
    const value = o.value ?? '';
    const type = o.type;
    const data = o.data;
    if (typeof key !== 'string' || !REGISTRY_HIVES.includes(key.split('\\')[0].toUpperCase())) {
      errors.push(`${at}: "key" must start with one of ${REGISTRY_HIVES.join(', ')}`);
      return;
    }
    if (typeof value !== 'string') {
      errors.push(`${at}: "value" must be a string ("" = default value)`);
      return;
    }
    if (typeof type !== 'string' || !(REG_TYPES as readonly string[]).includes(type)) {
      errors.push(`${at}: "type" must be one of ${REG_TYPES.join(', ')}`);
      return;
    }
    switch (type) {
      case 'REG_SZ':
        if (typeof data !== 'string') return void errors.push(`${at}: REG_SZ data must be a string`);
        break;
      case 'REG_DWORD':
        if (typeof data !== 'number' || !Number.isInteger(data) || data < -0x80000000 || data > U32_MAX)
          return void errors.push(`${at}: REG_DWORD data must be an integer that fits in 32 bits`);
        break;
      case 'REG_BINARY':
        if (typeof data !== 'string' || !HEX_RE.test(data.replace(/\s+/g, '')))
          return void errors.push(`${at}: REG_BINARY data must be a hex string with whole bytes, e.g. "0A1B"`);
        break;
      case 'REG_MULTI_SZ':
        if (!Array.isArray(data) || !data.every((x) => typeof x === 'string'))
          return void errors.push(`${at}: REG_MULTI_SZ data must be an array of strings`);
        break;
    }
    const normData = type === 'REG_BINARY' ? (data as string).replace(/\s+/g, '') : (data as RegistrySeedEntry['data']);
    entries.push({ key, value, type: type as RegistrySeedEntry['type'], data: normData });
  });
  return errors.length ? { ok: false, errors } : { ok: true, entries };
}

/**
 * A stream-driver name ("com2", "gpd0:") normalized to upper-case "XXXn:", or null when it is not one. Mirrors the
 * HLE's rule so the shell rejects what the emulator would.
 */
export function normalizeGpsDevice(name: string): string | null {
  const m = /^([A-Za-z]{3})(\d{1,3}):?$/.exec(name.trim());
  return m ? `${m[1].toUpperCase()}${Number(m[2])}:` : null;
}

/** Keeps well-formed outputs (first one per device wins), normalizing device names and sentence lists. */
export function sanitizeGpsOutputs(raw: unknown): GpsOutput[] {
  if (!Array.isArray(raw)) return [];
  const out: GpsOutput[] = [];
  for (const r of raw) {
    if (typeof r !== 'object' || r === null) continue;
    const o = r as Record<string, unknown>;
    const device = typeof o.device === 'string' ? normalizeGpsDevice(o.device) : null;
    const protocol = GPS_PROTOCOLS.find((p) => p === o.protocol);
    if (!device || !protocol || out.some((x) => x.device === device)) continue;
    const item: GpsOutput = { device, protocol };
    if (protocol === 'nmea' && Array.isArray(o.sentences)) {
      const picked = NMEA_SENTENCES.filter((s) => (o.sentences as unknown[]).includes(s));
      if (picked.length && picked.length < NMEA_SENTENCES.length) item.sentences = picked;
    }
    out.push(item);
  }
  return out;
}

export function toEmulatorConfig(s: ShellSettings): EmulatorConfig {
  const { width, height } = resolveResolution(s);
  const seed = validateRegistrySeed(s.registrySeedText);
  const dlls = validateHostDlls(s.hostDllsText);
  const patches = validatePatches(s.patchesText);
  return {
    screenWidth: width,
    screenHeight: height,
    registrySeed: seed.ok ? seed.entries : [],
    gpsOutputs: sanitizeGpsOutputs(s.gpsOutputs),
    gpsApi: s.gpsApi,
    traceApi: s.traceApi,
    ...(dlls.ok && dlls.dlls.length ? { hostDlls: dlls.dlls } : {}),
    ...(s.profileScript.trim() ? { profileScript: s.profileScript } : {}),
    ...(patches.ok && patches.patches.length ? { patches: patches.patches } : {}),
    ...(s.oemInfo.trim() ? { oemInfo: s.oemInfo.trim() } : {}),
  };
}

/** Merges stored JSON over the defaults, dropping fields of the wrong type. */
export function sanitizeSettings(raw: unknown): ShellSettings {
  const out: ShellSettings = { ...DEFAULT_SETTINGS, gpsOutputs: [] };
  if (typeof raw !== 'object' || raw === null) return out;
  const o = raw as Record<string, unknown>;
  const d = DEFAULT_SETTINGS as unknown as Record<string, unknown>;
  const w = out as unknown as Record<string, unknown>;
  for (const k of Object.keys(DEFAULT_SETTINGS)) {
    const v = o[k];
    if (k === 'gpsOutputs') {
      out.gpsOutputs = sanitizeGpsOutputs(v);
    } else if (typeof v === typeof d[k] && (typeof v !== 'number' || Number.isFinite(v))) {
      w[k] = v;
    }
  }
  // Settings saved before outputs had protocols: each checked COM port carried NMEA.
  if (!Array.isArray(o.gpsOutputs) && Array.isArray(o.gpsPorts)) {
    out.gpsOutputs = sanitizeGpsOutputs(o.gpsPorts.map((device) => ({ device, protocol: 'nmea' })));
  }
  if (!ZOOM_OPTIONS.includes(out.zoom)) out.zoom = DEFAULT_SETTINGS.zoom;
  if (!['off', 'browser', 'remote', 'sim'].includes(out.gpsMode)) out.gpsMode = DEFAULT_SETTINGS.gpsMode;
  if (out.resolution !== RESOLUTION_CUSTOM && !RESOLUTION_PRESETS.some((p) => p.id === out.resolution)) {
    out.resolution = DEFAULT_SETTINGS.resolution;
  }
  return out;
}

export function loadSettings(): ShellSettings {
  try {
    const text = globalThis.localStorage?.getItem(SETTINGS_STORAGE_KEY);
    return sanitizeSettings(text ? JSON.parse(text) : null);
  } catch {
    return sanitizeSettings(null);
  }
}

export function saveSettings(s: ShellSettings): void {
  try {
    globalThis.localStorage?.setItem(SETTINGS_STORAGE_KEY, JSON.stringify(s));
  } catch {
    // Storage full or disabled: settings just don't persist.
  }
}
