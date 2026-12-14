/**
 * Device profiles: the same document as the native runner's wince-profile.json (an EmulatorConfig plus name, mounts
 * and autorun), so a profile moves between the runner and the browser unchanged. In the browser a mount is either an
 * archive `url` (mounted on apply) or a path the user is asked to fill (the next folder or archive mounted goes there);
 * `hostDir` is kept for the runner but unused here. Saved profiles live in localStorage only: they hold device values
 * such as model ids and are never part of the repository.
 * A profile may also be a script (wince-profile.js, shared/profile-script.ts): its plain fields are read here and its
 * source is kept in `script`, which the emulator worker runs for the host DLL functions. Saved and exported, such a
 * profile is JSON with the source in "script".
 */
import type { BinaryPatch, GpsOutput, HostDllSpec, RegistrySeedEntry } from '../shared/protocol';
import {
  MAX_SCREEN_DIM,
  MIN_SCREEN_DIM,
  PROFILES_STORAGE_KEY,
  RESOLUTION_CUSTOM,
  RESOLUTION_PRESETS,
} from './constants';
import { hostDllsToText, validateHostDllList, validateHostDlls } from './host-dlls';
import { patchesToText, validatePatchList, validatePatches } from './patches';
import { entriesToText } from './registry-seed';
import { evaluateProfileScript } from '../shared/profile-script';
import { DEFAULT_SETTINGS, normalizeGpsDevice, resolveResolution, sanitizeGpsOutputs, validateRegistrySeed, type ShellSettings } from './settings';

export interface ProfileMount {
  /** CE path, e.g. "\\Storage Card". */
  cePath: string;
  /** Native runner only. */
  hostDir?: string;
  /** zip/7z archive URL mounted on apply (browser only). */
  url?: string;
}

/** The mount without its archive URL: applying the profile then asks for the folder or archive instead. */
export function withoutUrl(m: ProfileMount): ProfileMount {
  const { url: _url, ...rest } = m;
  return rest;
}

export interface Autorun {
  exe: string;
  args: string;
}

export interface DeviceProfile {
  name?: string;
  screenWidth?: number;
  screenHeight?: number;
  registrySeed?: RegistrySeedEntry[];
  gpsOutputs?: GpsOutput[];
  gpsApi?: boolean;
  traceApi?: boolean;
  hostDlls?: HostDllSpec[];
  /** Binary patches of module images (patches.ts). */
  patches?: BinaryPatch[];
  /** SPI_GETOEMINFO string (device model). */
  oemInfo?: string;
  /** Profile script source (its hostDlls run in the worker). */
  script?: string;
  mounts?: ProfileMount[];
  autorun?: Autorun;
}

export interface SavedProfile {
  id: string;
  name: string;
  /** ms since the Unix epoch */
  savedAt: number;
  profile: DeviceProfile;
}

export type ProfileParse = { ok: true; profile: DeviceProfile } | { ok: false; error: string };

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

function isHttpUrl(s: string): boolean {
  try {
    const u = new URL(s);
    return u.protocol === 'http:' || u.protocol === 'https:';
  } catch {
    return false;
  }
}

/** The runner also takes REG_DWORD as "0x.."/decimal strings and REG_BINARY as byte arrays; the shell keeps numbers and hex. */
function normalizeSeedEntry(e: unknown): unknown {
  if (!isObj(e)) return e;
  if (e.type === 'REG_DWORD' && typeof e.data === 'string') {
    const t = e.data.trim();
    const n = /^0x[0-9a-f]+$/i.test(t) ? parseInt(t.slice(2), 16) : /^-?\d+$/.test(t) ? Number(t) : NaN;
    return Number.isFinite(n) ? { ...e, data: n } : e;
  }
  if (e.type === 'REG_BINARY' && Array.isArray(e.data) && e.data.every((b) => Number.isInteger(b) && b >= 0 && b <= 0xff)) {
    return { ...e, data: (e.data as number[]).map((b) => b.toString(16).padStart(2, '0')).join('') };
  }
  return e;
}

/** Validates a profile document (text of wince-profile.json). Unknown keys are ignored, as the runner does. */
export function parseProfile(text: string): ProfileParse {
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch (e) {
    return { ok: false, error: `Invalid JSON: ${(e as Error).message}` };
  }
  if (!isObj(raw)) return { ok: false, error: 'A profile is a JSON object' };
  const p: DeviceProfile = {};
  if (raw.name != null) {
    if (typeof raw.name !== 'string') return { ok: false, error: '"name" must be a string' };
    if (raw.name.trim()) p.name = raw.name.trim();
  }

  const w = raw.screenWidth;
  const h = raw.screenHeight;
  if (w != null || h != null) {
    const dim = (v: unknown) => typeof v === 'number' && Number.isInteger(v) && v >= MIN_SCREEN_DIM && v <= MAX_SCREEN_DIM;
    if (!dim(w) || !dim(h)) return { ok: false, error: `screenWidth and screenHeight must both be integers from ${MIN_SCREEN_DIM} to ${MAX_SCREEN_DIM}` };
    p.screenWidth = w as number;
    p.screenHeight = h as number;
  }

  if (raw.registrySeed != null) {
    if (!Array.isArray(raw.registrySeed)) return { ok: false, error: '"registrySeed" must be an array' };
    const v = validateRegistrySeed(JSON.stringify(raw.registrySeed.map(normalizeSeedEntry)));
    if (!v.ok) return { ok: false, error: `registrySeed: ${v.errors[0]}` };
    p.registrySeed = v.entries;
  }

  // gpsPorts is the older form: each port carries NMEA.
  const outputs = raw.gpsOutputs ?? (Array.isArray(raw.gpsPorts) ? raw.gpsPorts.map((device) => ({ device, protocol: 'nmea' })) : null);
  if (outputs != null) {
    if (!Array.isArray(outputs)) return { ok: false, error: '"gpsOutputs" must be an array' };
    const clean = sanitizeGpsOutputs(outputs.map((o) => (isObj(o) && o.protocol == null ? { ...o, protocol: 'nmea' } : o)));
    if (clean.length !== outputs.length) {
      const bad = outputs.find((o) => !isObj(o) || typeof o.device !== 'string' || !normalizeGpsDevice(o.device));
      return { ok: false, error: bad ? `GPS output ${JSON.stringify(bad)} has no valid device name` : 'gpsOutputs has a duplicate device or an unknown protocol' };
    }
    p.gpsOutputs = clean;
  }
  for (const k of ['gpsApi', 'traceApi'] as const) {
    if (raw[k] == null) continue;
    if (typeof raw[k] !== 'boolean') return { ok: false, error: `"${k}" must be true or false` };
    p[k] = raw[k] as boolean;
  }

  if (raw.hostDlls != null) {
    const v = validateHostDllList(raw.hostDlls);
    if (!v.ok) return { ok: false, error: `hostDlls: ${v.errors[0]}` };
    if (v.dlls.length) p.hostDlls = v.dlls;
  }

  if (raw.patches != null) {
    const v = validatePatchList(raw.patches);
    if (!v.ok) return { ok: false, error: `patches: ${v.errors[0]}` };
    if (v.patches.length) p.patches = v.patches;
  }

  if (raw.oemInfo != null) {
    if (typeof raw.oemInfo !== 'string') return { ok: false, error: '"oemInfo" must be a string' };
    if (raw.oemInfo.trim()) p.oemInfo = raw.oemInfo;
  }

  if (raw.script != null) {
    if (typeof raw.script !== 'string') return { ok: false, error: '"script" must be the source of a profile script' };
    if (raw.script.trim()) p.script = raw.script;
  }

  if (raw.mounts != null) {
    if (!Array.isArray(raw.mounts)) return { ok: false, error: '"mounts" must be an array' };
    const mounts: ProfileMount[] = [];
    for (const m of raw.mounts) {
      if (!isObj(m) || typeof m.cePath !== 'string' || !m.cePath.startsWith('\\') || m.cePath.length < 2) {
        return { ok: false, error: 'Each mount needs a "cePath" like "\\\\Storage Card"' };
      }
      const cePath = m.cePath.replace(/\\+$/, '');
      if (mounts.some((x) => x.cePath.toLowerCase() === cePath.toLowerCase())) return { ok: false, error: `Mount ${cePath} is listed twice` };
      const out: ProfileMount = { cePath };
      if (typeof m.hostDir === 'string') out.hostDir = m.hostDir;
      if (m.url != null) {
        if (typeof m.url !== 'string' || !isHttpUrl(m.url)) return { ok: false, error: `Mount ${cePath}: "url" must be an http(s) URL` };
        out.url = m.url;
      }
      mounts.push(out);
    }
    if (mounts.length) p.mounts = mounts;
  }

  if (raw.autorun != null) {
    const a = raw.autorun;
    if (!isObj(a) || typeof a.exe !== 'string' || !a.exe.trim()) return { ok: false, error: '"autorun" needs an "exe" path' };
    if (a.args != null && typeof a.args !== 'string') return { ok: false, error: '"autorun.args" must be a string' };
    p.autorun = { exe: a.exe.trim(), args: (a.args as string | undefined) ?? '' };
  }
  return { ok: true, profile: p };
}

/** Reads a profile script: runs it for its plain fields and keeps its source. */
export async function parseProfileScript(source: string): Promise<ProfileParse> {
  let obj: Record<string, unknown>;
  try {
    obj = await evaluateProfileScript(source);
  } catch (e) {
    return { ok: false, error: `Profile script: ${(e as Error).message ?? e}` };
  }
  // Host DLLs hold functions: they stay in the script, which the worker runs.
  const { hostDlls, script: _nested, ...plain } = obj;
  if (hostDlls != null && !Array.isArray(hostDlls)) return { ok: false, error: '"hostDlls" must be an array' };
  let text: string;
  try {
    // Byte arrays (Uint8Array) become plain arrays; patches.ts turns them into hex.
    text = JSON.stringify(plain, (_k, v: unknown) => (ArrayBuffer.isView(v) ? Array.from(v as Uint8Array) : v));
  } catch (e) {
    return { ok: false, error: `Profile script: the profile is not plain data (${(e as Error).message})` };
  }
  const r = parseProfile(text);
  if (r.ok) r.profile.script = source;
  return r;
}

/** Parses pasted profile text: JSON when it is a JSON object, otherwise a profile script. */
export function parseProfileText(text: string): Promise<ProfileParse> {
  const t = text.trim();
  if (!t) return Promise.resolve({ ok: false, error: 'Nothing to import' });
  if (t.startsWith('{')) {
    try {
      JSON.parse(t);
      return Promise.resolve(parseProfile(t));
    } catch {
      // Not JSON: an object literal or other script.
    }
  }
  return parseProfileScript(t);
}

/** Parses a profile file by its name: a script (.js/.mjs) or JSON. */
export function parseProfileFile(name: string, text: string): Promise<ProfileParse> {
  return /\.m?js$/i.test(name) ? parseProfileScript(text) : Promise.resolve(parseProfile(text));
}

/** The current settings as a profile (device fields always written, so applying it reproduces them). */
export function profileFromSettings(s: ShellSettings, extra: { name?: string; mounts?: ProfileMount[]; autorun?: Autorun | null }): DeviceProfile {
  const { width, height } = resolveResolution(s);
  const seed = validateRegistrySeed(s.registrySeedText);
  const p: DeviceProfile = {};
  if (extra.name?.trim()) p.name = extra.name.trim();
  p.screenWidth = width;
  p.screenHeight = height;
  p.registrySeed = seed.ok ? seed.entries : [];
  p.gpsOutputs = s.gpsOutputs;
  p.gpsApi = s.gpsApi;
  if (s.traceApi) p.traceApi = true;
  const dlls = validateHostDlls(s.hostDllsText);
  if (dlls.ok && dlls.dlls.length) p.hostDlls = dlls.dlls;
  const patches = validatePatches(s.patchesText);
  if (patches.ok && patches.patches.length) p.patches = patches.patches;
  if (s.oemInfo.trim()) p.oemInfo = s.oemInfo;
  if (s.profileScript.trim()) p.script = s.profileScript;
  if (extra.mounts?.length) p.mounts = extra.mounts;
  if (extra.autorun) p.autorun = extra.autorun;
  return p;
}

/**
 * The settings a profile sets. A device field the profile leaves out goes back to its default, as in the runner
 * (missing = default); traceApi, a debugging switch, is only changed when the profile names it.
 */
export function settingsFromProfile(p: DeviceProfile): Partial<ShellSettings> {
  const out: Partial<ShellSettings> = {};
  const w = p.screenWidth ?? RESOLUTION_PRESETS[0].width;
  const h = p.screenHeight ?? RESOLUTION_PRESETS[0].height;
  const preset = RESOLUTION_PRESETS.find((r) => r.width === w && r.height === h);
  out.resolution = preset ? preset.id : RESOLUTION_CUSTOM;
  out.customWidth = w;
  out.customHeight = h;
  out.registrySeedText = entriesToText(p.registrySeed ?? []);
  // A profile that says nothing about GPS keeps the ports set up now: clearing them would cut the program off.
  if (p.gpsOutputs !== undefined) out.gpsOutputs = p.gpsOutputs;
  if (p.gpsApi !== undefined) out.gpsApi = p.gpsApi;
  out.hostDllsText = hostDllsToText(p.hostDlls ?? []);
  out.patchesText = patchesToText(p.patches ?? []);
  out.oemInfo = p.oemInfo ?? '';
  out.profileScript = p.script ?? '';
  if (p.traceApi !== undefined) out.traceApi = p.traceApi;
  return out;
}

/** The document written by Export: pretty JSON with the runner's key order. */
export function profileToText(p: DeviceProfile): string {
  return `${JSON.stringify(p, null, 2)}\n`;
}

/** A file name for an exported profile. */
export function profileFileName(name: string | undefined): string {
  const base = (name ?? '').trim().replace(/[\\/:*?"<>|\s]+/g, '-').replace(/^-+|-+$/g, '');
  return base ? `${base}.wince-profile.json` : 'wince-profile.json';
}

// ── Saved profiles (localStorage) ──

function sanitizeSaved(raw: unknown): SavedProfile[] {
  if (!Array.isArray(raw)) return [];
  const out: SavedProfile[] = [];
  for (const r of raw) {
    if (!isObj(r) || typeof r.id !== 'string' || typeof r.name !== 'string') continue;
    const parsed = parseProfile(JSON.stringify(r.profile ?? null));
    if (!parsed.ok) continue;
    out.push({ id: r.id, name: r.name, savedAt: typeof r.savedAt === 'number' ? r.savedAt : 0, profile: parsed.profile });
  }
  return out;
}

export function loadProfiles(): SavedProfile[] {
  try {
    const text = globalThis.localStorage?.getItem(PROFILES_STORAGE_KEY);
    return text ? sanitizeSaved(JSON.parse(text)) : [];
  } catch {
    return [];
  }
}

export function storeProfiles(list: SavedProfile[]): void {
  try {
    globalThis.localStorage?.setItem(PROFILES_STORAGE_KEY, JSON.stringify(list));
  } catch {
    // Storage full or disabled: profiles just don't persist.
  }
}

/** Adds a profile, replacing a saved one of the same name (case-insensitive). Returns the new list and the entry. */
export function upsertProfile(list: SavedProfile[], name: string, profile: DeviceProfile, now: number): { list: SavedProfile[]; saved: SavedProfile } {
  const trimmed = name.trim() || 'Profile';
  const prev = list.find((x) => x.name.toLowerCase() === trimmed.toLowerCase());
  const saved: SavedProfile = { id: prev?.id ?? `p${now.toString(36)}${Math.random().toString(36).slice(2, 6)}`, name: trimmed, savedAt: now, profile: { ...profile, name: trimmed } };
  return { list: prev ? list.map((x) => (x.id === prev.id ? saved : x)) : [...list, saved], saved };
}
