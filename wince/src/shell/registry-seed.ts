/**
 * Form rows for the registry seed editor and their conversion to and from RegistrySeedEntry. Every field is kept as
 * typed text so half-edited values are not lost; a row becomes an entry only when it validates.
 */
import type { RegistrySeedEntry } from '../shared/protocol';
import { REG_TYPES, REGISTRY_HIVES, U32_MAX } from './constants';
import { validateRegistrySeed } from './settings';

export type RegType = (typeof REG_TYPES)[number];

export interface SeedRow {
  id: number;
  /** One of REGISTRY_HIVES. */
  hive: string;
  /** Key path below the hive, '\' separated, no leading backslash. */
  path: string;
  /** Value name; '' = the key's default value. */
  value: string;
  type: RegType;
  /** REG_SZ: the string. REG_DWORD: decimal or 0x hex. REG_BINARY: hex bytes. REG_MULTI_SZ: one string per line. */
  data: string;
}

/** Short hive names for the picker. */
export const HIVE_SHORT: Record<string, string> = {
  HKEY_LOCAL_MACHINE: 'HKLM',
  HKEY_CURRENT_USER: 'HKCU',
  HKEY_CLASSES_ROOT: 'HKCR',
  HKEY_USERS: 'HKU',
};

let nextRowId = 1;

export function emptyRow(): SeedRow {
  return { id: nextRowId++, hive: REGISTRY_HIVES[0], path: '', value: '', type: 'REG_SZ', data: '' };
}

/** Splits "HKEY_...\path" (also accepting the short hive names) into hive and path. */
export function splitKey(key: string): { hive: string; path: string } {
  const trimmed = key.replace(/^\\+/, '');
  const cut = trimmed.indexOf('\\');
  const head = (cut < 0 ? trimmed : trimmed.slice(0, cut)).toUpperCase();
  const rest = cut < 0 ? '' : trimmed.slice(cut + 1);
  const full = REGISTRY_HIVES.find((h) => h === head || HIVE_SHORT[h] === head);
  return full ? { hive: full, path: rest.replace(/\\+$/, '') } : { hive: REGISTRY_HIVES[0], path: trimmed };
}

function dataText(e: RegistrySeedEntry): string {
  switch (e.type) {
    case 'REG_DWORD':
      return typeof e.data === 'number' ? String(e.data >>> 0) : String(e.data);
    case 'REG_MULTI_SZ':
      return Array.isArray(e.data) ? e.data.join('\n') : String(e.data);
    case 'REG_BINARY':
      return String(e.data).replace(/(..)(?!$)/g, '$1 ').toUpperCase();
    default:
      return String(e.data);
  }
}

export function entryToRow(e: RegistrySeedEntry): SeedRow {
  const { hive, path } = splitKey(e.key);
  return { id: nextRowId++, hive, path, value: e.value, type: e.type, data: dataText(e) };
}

/** Parses a DWORD typed as decimal (negative allowed) or 0x hex. */
export function parseDword(text: string): number | null {
  const t = text.trim();
  if (/^0x[0-9a-f]{1,8}$/i.test(t)) return parseInt(t.slice(2), 16);
  if (/^-?\d+$/.test(t)) {
    const n = Number(t);
    if (n >= -0x80000000 && n <= U32_MAX) return n;
  }
  return null;
}

/** Converts a row to an entry, or returns the reason it is invalid. */
export function rowToEntry(r: SeedRow): { entry: RegistrySeedEntry } | { error: string } {
  const path = r.path.trim().replace(/^\\+|\\+$/g, '');
  if (!path) return { error: 'Enter a key path' };
  let data: RegistrySeedEntry['data'];
  switch (r.type) {
    case 'REG_DWORD': {
      const n = parseDword(r.data);
      if (n === null) return { error: 'DWORD must be a 32-bit number (decimal or 0x hex)' };
      data = n;
      break;
    }
    case 'REG_BINARY':
      data = r.data.replace(/\s+/g, '');
      break;
    case 'REG_MULTI_SZ':
      data = r.data === '' ? [] : r.data.split(/\r?\n/);
      break;
    default:
      data = r.data;
  }
  const entry: RegistrySeedEntry = { key: `${r.hive}\\${path}`, value: r.value, type: r.type, data };
  const v = validateRegistrySeed(JSON.stringify([entry]));
  if (!v.ok) return { error: v.errors[0].replace(/^Entry 1: /, '') };
  return { entry: v.entries[0] };
}

/** Rows from the stored JSON text; null if the text is not a valid seed. */
export function rowsFromText(text: string): SeedRow[] | null {
  const v = validateRegistrySeed(text);
  return v.ok ? v.entries.map(entryToRow) : null;
}

/** The JSON text stored in the settings for a list of entries. */
export function entriesToText(entries: RegistrySeedEntry[]): string {
  return entries.length ? JSON.stringify(entries, null, 2) : '[]';
}
